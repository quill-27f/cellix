//! The plan stays a normal document. Only the window actually showing that
//! document can decide it. Its answer names the request it presented.
use std::time::Instant;

use cellix_render::{Grid, Measure, Rect, Style};
use cellix_wire::setup::Mode;
use cellix_wire::state::{Action, Plan, PlanDecision};
use cellix_wire::{Input, Key, MouseKind};

use super::{LinkPick, Out, QUESTION_WAIT, Replica, Window};
use crate::{field::TextBox, measures, palette};

#[derive(Debug, Clone, Copy)]
enum Button {
    Open,
    Choose(Mode),
    Approve,
    Back,
    Machines,
}

#[derive(Debug, Default)]
pub(super) struct Bar {
    pending: Option<Plan>,
    mode: Option<Mode>,
    hits: Vec<(Rect, Button)>,
    drawn: bool,
    since: Option<Instant>,
    /// An open palette must never answer a request that arrived behind it.
    picked: Option<Plan>,
    pub feedback: Option<TextBox>,
    draft_for: Option<Plan>,
    prompt_drawn: bool,
    prompt_shown: bool,
    remote: bool,
    pub(super) choosing: Option<u64>,
    machines: Option<Vec<(String, String)>>,
}

impl Bar {
    pub fn take(&mut self, plan: Option<&Plan>, minor: u16) {
        self.remote = minor >= cellix_wire::state::PLAN_MACHINE_SINCE;
        if self.pending.as_ref() != plan {
            self.unseen();
            self.pending = plan.cloned();
            self.mode = plan.and_then(|p| p.preview.as_ref().map(|(_, mode)| *mode));
        }
    }

    pub fn unseen(&mut self) {
        self.hits.clear();
        self.since = None;
        self.drawn = false;
        self.prompt_drawn = false;
        self.prompt_shown = false;
    }

    /// Whether it stands on the screen now.
    pub fn up(&self) -> bool {
        self.since.is_some()
    }

    pub fn presented(&mut self, now: Instant) {
        if self.drawn {
            self.since.get_or_insert(now);
        } else {
            self.since = None;
        }
        self.prompt_shown = self.prompt_drawn;
    }

    pub fn points(&self, x: u16, y: u16) -> bool {
        self.hits.iter().any(|(r, _)| r.contains(x, y))
    }

    pub fn palette(&mut self) -> bool {
        self.picked = self.pending.clone().filter(|_| self.since.is_some());
        self.picked.is_some()
    }

    pub fn same_choice(&self) -> bool {
        self.picked.is_some() && self.picked == self.pending
    }
}

impl Window {
    /// Reserve space below the editor so every line can still be scrolled into view.
    pub(super) fn plan_rows(&self, width: u16) -> u16 {
        if self.plan.feedback.is_some() {
            return 4.min(self.size.1.saturating_sub(2));
        }
        let Some(plan) = self.plan.pending.as_ref() else {
            return 0;
        };
        if width < 26 || self.size.1 < 10 || self.over().is_some() {
            return 0;
        }
        if self.file() != Some(plan.document) {
            return 3;
        }
        let rows = if plan.preview.is_some() {
            if width < 72 { 9 } else { 7 }
        } else {
            4
        };
        rows + u16::from(self.plan.remote && width < 44)
    }

    fn plan_area(&self) -> Rect {
        let layout = self.layout();
        let height = self.plan_rows(layout.tabs.w);
        Rect::new(
            layout.tabs.x,
            layout.status.y.saturating_sub(height),
            layout.tabs.w,
            height,
        )
    }

    fn plan_ready(&self, replica: &Replica) -> bool {
        let Some(plan) = replica.shell.plan.as_deref() else {
            return false;
        };
        self.file() == Some(plan.document)
            && !self.side.focused
            && self.pending() == 0
            && self.waiting.is_empty()
            && replica.doc(plan.document).is_some_and(|doc| {
                doc.known
                    && doc.head.revision == plan.revision
                    && (self.page_is_of(replica, plan.document, plan.revision))
                        .unwrap_or_else(|| doc.line(self.panes[self.focus].view().top).is_some())
            })
    }

    pub(super) fn draw_plan(
        &mut self,
        replica: &Replica,
        grid: &mut Grid,
        measure: &dyn Measure,
        clear: bool,
    ) {
        if self.plan.pending.is_none() && self.plan.feedback.is_none() {
            return;
        }
        let area = self.plan_area();
        self.plan.hits.clear();
        self.plan.drawn = false;
        // Feedback replaces the controls, even if another window has
        // answered. Keep the draft local until Escape, never in the file.
        if self.plan.feedback.is_some() {
            self.plan.drawn = self.plan_ready(replica) && self.plan.draft_for == self.plan.pending;
            return;
        }
        let Some(plan) = replica.shell.plan.as_deref().filter(|_| area.h > 0) else {
            return;
        };
        let theme = &self.theme;
        let base = Style {
            fg: theme.text.fg,
            bg: theme.popup,
            ..theme.bar
        };
        let dim = Style {
            fg: theme.status.fg,
            ..base
        };
        grid.fill(area, base);
        let x = area.x + 2;
        let right = area.right() - 2;
        let y = area.y + 1;
        let ready = self.plan_ready(replica);
        let open = self.file() == Some(plan.document);
        let mut buttons = Vec::new();
        let mut add = |label: &str, at: u16, row: u16, button, primary| {
            let cells = measures::button_cells(label, measure);
            let spot = Rect::new(at, row, cells.chars().count() as u16, 1);
            if spot.right() <= right {
                buttons.push((spot, button, primary, cells, label.to_string()));
            }
            spot.right() + 2
        };
        let mut complete = true;
        if !open {
            let next = add("Review plan", x, y, Button::Open, false);
            if next < right {
                grid.label(next, y, &format!("{} is waiting", plan.author), dim, right);
            }
        } else {
            let title = format!("{} is waiting on this plan", plan.author);
            grid.label(
                x,
                y,
                &measures::clip_as(&title, (right - x) as f32, Default::default(), measure),
                base,
                right,
            );
            if let Some((words, _)) = &plan.preview {
                let width = f32::from(right - x);
                let lines =
                    measures::wrap_words(words, width, &|s| measure.width(s, Default::default()));
                let compact = area.w < 72;
                let rows = if compact { 2 } else { 1 };
                complete = lines.len() <= rows;
                for (i, line) in lines.iter().take(rows).enumerate() {
                    grid.label(x, y + 1 + i as u16, line, base, right);
                }
                let row = y + if compact { 4 } else { 3 };
                let mut next = x;
                for mode in [Mode::Subagents, Mode::Team] {
                    next = add(
                        mode.label(),
                        next,
                        row,
                        Button::Choose(mode),
                        self.plan.mode == Some(mode),
                    );
                }
                if let Some(mode) = self.plan.mode {
                    let (at, row) = if compact { (x, row + 1) } else { (next, row) };
                    if at < right {
                        grid.label(
                            at,
                            row,
                            &measures::clip_as(
                                mode.line(),
                                (right - at) as f32,
                                Default::default(),
                                measure,
                            ),
                            dim,
                            right,
                        );
                    }
                }
            }
            let row = area.bottom() - 2;
            if !complete || self.size.1 < area.h + 5 {
                grid.label(x, row, "Enlarge to review the plan", dim, right);
                return;
            }
            let left = |label: &str, end: u16| {
                end.saturating_sub(measures::button_cells(label, measure).chars().count() as u16)
            };
            let approve = left("Approve", right);
            let together = self.plan.remote && area.w >= 44;
            let on = left(
                "Approve on…",
                if together {
                    approve.saturating_sub(2)
                } else {
                    right
                },
            );
            let back = left(
                "Send back",
                (if together { on } else { approve }).saturating_sub(2),
            );
            if back < x {
                grid.label(x, row, "Widen to review the plan", dim, right);
                return;
            }
            if back > x + 12 {
                let count = match plan.comments {
                    0 => "No comments".into(),
                    1 => "1 comment".into(),
                    n => format!("{n} comments"),
                };
                grid.label(x, row, &count, dim, back - 2);
            }
            add("Send back", back, row, Button::Back, false);
            if self.plan.remote {
                add(
                    "Approve on…",
                    on,
                    if together { row } else { row - 1 },
                    Button::Machines,
                    false,
                );
            }
            add("Approve", approve, row, Button::Approve, true);
            // Keep the already presented request while filtering the palette.
            // A replacement under it starts with no presentation time.
            self.plan.drawn =
                ready && (clear || (self.palette.is_open() && self.plan.same_choice()));
        }
        for (rect, button, primary, cells, label) in buttons {
            let live = ready || matches!(button, Button::Open);
            let mut fill = if primary && live {
                theme.button
            } else {
                theme.quiet_button(theme.popup)
            };
            if live && self.hover.is_some_and(|(x, y)| rect.contains(x, y)) {
                fill = theme.quiet_button(fill);
            }
            let style = if !live {
                dim
            } else if primary {
                Style {
                    fg: theme.button_text,
                    bg: if measure.in_cells() { fill } else { base.bg },
                    ..base
                }
            } else {
                base
            };
            grid.button(rect.x, rect.y, &cells, &label, fill, style);
            if clear {
                self.plan.hits.push((rect, button));
            }
        }
    }

    pub(super) fn plan_mouse(&mut self, replica: &mut Replica, input: &Input) -> Option<Vec<Out>> {
        let Input::Mouse { kind, x, y, .. } = input else {
            return None;
        };
        self.plan.pending.as_ref()?;
        let (x, y) = (x.max(0.) as u16, y.max(0.) as u16);
        if !self.plan_area().contains(x, y) {
            return None;
        }
        if *kind != MouseKind::Left {
            return Some(Vec::new());
        }
        let button = self
            .plan
            .hits
            .iter()
            .find(|(r, _)| r.contains(x, y))
            .map(|(_, button)| *button);
        match button {
            Some(Button::Open) => {
                if let Some(p) = replica.shell.plan.as_deref() {
                    self.pick(Some(p.document));
                    self.side.focused = false;
                    return Some(self.watch(replica));
                }
            }
            Some(Button::Machines) => {
                let out = self.answer_plan(replica, PlanDecision::Machines);
                if !out.is_empty() {
                    self.plan.choosing = Some(self.serial);
                }
                return Some(out);
            }
            Some(Button::Choose(mode)) => {
                self.side.focused = false;
                self.plan.mode = Some(mode);
                self.plan.since = None;
            }
            Some(Button::Approve | Button::Back) => {
                self.side.focused = false;
                return Some(self.plan_command(replica, matches!(button, Some(Button::Approve))));
            }
            None => {}
        }
        Some(Vec::new())
    }

    pub(super) fn plan_command(&mut self, replica: &Replica, approve: bool) -> Vec<Out> {
        if approve {
            return self.answer_plan(replica, PlanDecision::Approve(self.plan.mode));
        }
        if self.plan_ready(replica) && self.plan.since.is_some() {
            self.plan.feedback = Some(TextBox::default());
            self.plan.draft_for = self.plan.pending.clone();
            self.plan.prompt_shown = false;
        }
        Vec::new()
    }

    fn answer_plan(&mut self, replica: &Replica, decision: PlanDecision) -> Vec<Out> {
        let Some(plan) = replica.shell.plan.as_deref() else {
            return Vec::new();
        };
        let ms = self.plan.since.map_or(0, |t| t.elapsed().as_millis());
        if !self.plan_ready(replica) || ms < QUESTION_WAIT.as_millis() {
            self.said = Some("Check the current plan before answering".into());
            return Vec::new();
        }
        self.plan.unseen();
        self.act_on(
            replica,
            plan.document,
            Action::Plan {
                seen: Box::new(plan.clone()),
                decision,
                ms: ms.min(u32::MAX as u128) as u32,
            },
        )
    }

    pub(super) fn take_machines(
        &mut self,
        replica: &Replica,
        applied: &crate::state::replica::Applied,
    ) {
        let Some(serial) = self.plan.choosing else {
            return;
        };
        if applied.snapshot || self.plan.pending.as_ref() != replica.shell.plan.as_deref() {
            self.close_machines();
        } else if let Some(reply) = &applied.plan_machines
            && reply.serial == serial
        {
            self.plan.machines = Some(reply.machines.clone());
            self.plan.since = None;
        } else if replica.through >= serial && self.menu.is_none() && self.plan.machines.is_none() {
            self.close_machines();
        }
    }

    pub(super) fn close_machines(&mut self) {
        if self.plan.choosing.take().is_some() {
            self.menu = None;
            self.plan.machines = None;
            self.plan.unseen();
        }
    }

    pub(super) fn machine_menu(&mut self, measure: &dyn Measure, clear: bool) {
        use crate::menu::{Item, Menu};
        let Some(serial) = self.plan.choosing else {
            return;
        };
        let Some((spot, _)) = self
            .plan
            .hits
            .iter()
            .find(|(_, button)| matches!(button, Button::Machines))
        else {
            self.close_machines();
            return;
        };
        if !clear || !self.plan.drawn {
            self.close_machines();
            return;
        }
        let Some(machines) = self.plan.machines.take() else {
            self.plan.drawn &= self.menu.is_some();
            return;
        };
        let x = spot.x;
        let mut items: Vec<_> = machines
            .into_iter()
            .enumerate()
            .map(|(index, (name, address))| {
                let detail = name != address;
                let item = Item::new(
                    name,
                    LinkPick::Machine {
                        serial,
                        index: index as u32,
                    },
                );
                if detail { item.detail(address) } else { item }
            })
            .collect();
        if items.is_empty() {
            items.push(Item::words_only(
                "Add a machine in Desktop or ~/.ssh/config",
            ));
        }
        let screen = Rect::new(0, 0, self.size.0, self.size.1);
        let bounds = Menu::new((x, 0), items.clone(), measure, screen).area();
        // Keep the menu close to the button wherever the space above it
        // is free. Leave the author and the team preview readable.
        let bar = self.plan_area();
        let beside_title = self.plan.pending.as_ref().is_some_and(|p| {
            let title = format!("{} is waiting on this plan", p.author);
            p.preview.is_none()
                && f32::from(bounds.x.saturating_sub(bar.x + 4))
                    >= measure.width(&title, Default::default())
        });
        let bottom = if beside_title { spot.y } else { bar.y };
        let y = bottom.saturating_sub(bounds.h).max(1);
        let mut menu = Menu::new((x, y), items, measure, screen);
        menu.over(f32::from(x), measure, screen);
        self.menu = Some(menu);
    }

    pub(super) fn choose_machine(
        &mut self,
        replica: &Replica,
        serial: u64,
        index: u32,
    ) -> Vec<Out> {
        if self.plan.choosing != Some(serial) {
            return Vec::new();
        }
        self.answer_plan(replica, PlanDecision::On { serial, index })
    }

    fn feedback_area(&self) -> (Rect, Rect) {
        let bar = self.plan_area();
        palette::prompt_in(Rect::new(bar.x + 1, bar.y + 1, bar.w.saturating_sub(2), 2))
    }

    pub(super) fn draw_plan_feedback(
        &mut self,
        grid: &mut Grid,
        measure: &dyn Measure,
        clear: bool,
    ) {
        let Some(field) = &self.plan.feedback else {
            self.plan.prompt_drawn = false;
            return;
        };
        let bar = self.plan_area();
        self.plan.prompt_drawn = clear && bar.h >= 3 && bar.w >= 12;
        self.plan.drawn &= self.plan.prompt_drawn;
        if !self.plan.prompt_drawn {
            return;
        }
        let (area, line) = self.feedback_area();
        let parts = palette::prompt_bar(grid, area, &self.theme);
        let label = if self.plan.draft_for != self.plan.pending {
            "Plan changed. Esc cancels"
        } else if line.w < 48 {
            "What should change?"
        } else {
            "What should change? Comments go too"
        };
        palette::prompt_label(grid, area, label, &self.theme);
        let shown = palette::Input::of(field, "", true, self.theme.popup);
        palette::prompt_field(grid, line, &shown, parts, (measure, &self.theme));
    }

    pub(super) fn plan_feedback_input(
        &mut self,
        replica: &Replica,
        input: &Input,
        measure: &dyn Measure,
    ) -> Vec<Out> {
        let (area, line) = self.feedback_area();
        let Some(field) = &mut self.plan.feedback else {
            return Vec::new();
        };
        match input {
            Input::Key { key: Key::Esc, .. } => {}
            Input::Key {
                key: Key::Enter,
                repeat: false,
                ..
            } if self.plan.prompt_shown && self.plan.draft_for == self.plan.pending => {
                let note = field.text().trim().to_owned();
                let out = self.answer_plan(replica, PlanDecision::SendBack(note));
                if !out.is_empty() {
                    self.plan.feedback = None;
                    self.plan.draft_for = None;
                }
                return out;
            }
            Input::Key {
                key: Key::Enter, ..
            } => return Vec::new(),
            Input::Key { key, mods, .. } => {
                field.key(cellix_wire::key_event(*key, *mods));
                return Vec::new();
            }
            Input::Text(text) => {
                field.insert(text.split(['\r', '\n']).next().unwrap_or_default());
                return Vec::new();
            }
            Input::Mouse {
                kind: MouseKind::Left,
                x,
                y,
                ..
            } => {
                let at = (x.max(0.) as u16, y.max(0.) as u16);
                if area.contains(at.0, at.1) {
                    if line.contains(at.0, at.1) {
                        let shown = palette::Input::of(field, "", true, self.theme.popup);
                        field.set_caret(palette::input_press(line, &shown, *x, measure));
                    }
                    return Vec::new();
                }
            }
            _ => return Vec::new(),
        }
        self.plan.feedback = None;
        self.plan.draft_for = None;
        Vec::new()
    }
}
