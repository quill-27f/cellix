//! Project setup on the state route. The window owns the caret, unsent edits, scroll
//! and hit map. Only a press that changes the page needs the server.
use super::{Hit, Out, Window};
use crate::{
    field::TextBox,
    look::Look,
    setup_page::{self as draw, Form, Laid},
    state::replica::Replica,
    tabs,
};
use cellix_input::Key;
use cellix_render::{Bounds, Grid, Icon, Measure, Rect, Rgb};
use cellix_wire::{
    Input, MouseKind,
    setup::{Field, Gesture, Hit as Control, Page, Press, Shown, Step},
    state::{Action, SETUP},
};
use std::collections::VecDeque;
use std::time::Instant;

pub(super) struct Part {
    form: Form,
    confirmation: Option<(u64, Rect)>,
    since: Option<Instant>,
    step: Step,
    painted: Option<(u64, Laid)>,
    reveal: bool,
    pending: Option<(u64, Control)>,
    queued: VecDeque<Control>,
    // Approval may follow a click on "Start the lead" before its echo. Only that
    // exact checkbox change may intervene, never a new proposal or approval.
    expected: Option<Box<Shown>>,
}

impl std::fmt::Debug for Part {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Setup")
            .field("step", &self.step)
            .finish_non_exhaustive()
    }
}

impl Part {
    pub(super) fn reset_wait(&mut self) {
        self.since = None;
    }

    pub(super) fn unseen(&mut self) {
        self.reset_wait();
        self.confirmation = None;
    }

    pub(super) fn presented(&mut self, now: Instant) {
        if self.confirmation.is_some() {
            self.since.get_or_insert(now);
        }
    }

    pub(super) fn hit(&self, x: u16, y: u16) -> Option<Control> {
        self.painted.as_ref()?.1.at(x, y)
    }
    fn field(&mut self) -> Option<&mut TextBox> {
        match self.form.focus.as_ref()?.field()? {
            Field::Objective if self.step == Step::Review => self.form.editing.as_mut(),
            Field::Objective => Some(&mut self.form.objective),
            Field::Criterion => self.form.criterion.as_mut(),
            Field::Reason => Some(&mut self.form.reason),
        }
    }

    fn edits(&self, shown: &Shown) -> Vec<(Field, String)> {
        let form = &self.form;
        let mut edits = Vec::new();
        let mut add = |field, local: &TextBox, remote: &str| {
            if local.text() != remote {
                edits.push((field, local.text().to_owned()));
            }
        };
        if shown.step == Step::Outcome {
            add(Field::Objective, &form.objective, &shown.objective);
        }
        if let (Some(local), Some(remote)) = (&form.editing, &shown.editing) {
            add(Field::Objective, local, remote);
        }
        if let (Some(local), Some(remote)) = (&form.criterion, &shown.criterion) {
            add(Field::Criterion, local, remote);
        }
        if shown.ask.is_some() {
            add(Field::Reason, &form.reason, &shown.reason);
        }
        edits
    }

    fn step_focus(&mut self, back: bool) {
        let Some((_, laid)) = &self.painted else {
            return;
        };
        let stops = laid.stops();
        if stops.is_empty() {
            return;
        }
        let at = stops
            .iter()
            .position(|hit| self.form.focus.as_ref() == Some(hit));
        let next = if back {
            (at.unwrap_or(0) + stops.len() - 1) % stops.len()
        } else {
            at.map_or(0, |i| (i + 1) % stops.len())
        };
        self.form.focus = Some(stops[next].clone());
        self.reveal = true;
    }

    fn scroll(&mut self, by: i32) {
        if let Some((_, laid)) = &self.painted {
            self.form.top =
                (i32::from(self.form.top) + by).clamp(0, i32::from(draw::most(laid))) as u16;
        }
    }
}

impl Window {
    pub(super) fn take_setup(&mut self, replica: &Replica, changed: bool) {
        let typed = if self
            .opening_setup
            .as_ref()
            .is_some_and(|(serial, _)| *serial <= replica.through)
        {
            self.opening_setup.take().map(|(_, text)| text)
        } else {
            None
        };
        let Some(page) = &replica.setup else {
            self.setup = None;
            return;
        };
        let shown = &page.shown;
        if changed {
            if let Some(part) = &mut self.setup
                && part.step == shown.step
            {
                // Preserve local typing across a refresh of Manage. An Enter in a
                // criterion box starts another criterion, even when it stays open.
                let mut form = Form::new(shown);
                form.top = part.form.top;
                if shown.step == Step::Outcome {
                    form.objective = std::mem::take(&mut part.form.objective);
                }
                if shown.ask.is_some() && part.form.focus == Some(Control::Field(Field::Reason)) {
                    form.reason = std::mem::take(&mut part.form.reason);
                }
                part.reveal = form.focus != part.form.focus;
                part.form = form;
            } else {
                self.setup = Some(Box::new(Part {
                    form: Form::new(shown),
                    confirmation: None,
                    since: None,
                    step: shown.step,
                    painted: None,
                    reveal: true,
                    pending: None,
                    expected: None,
                    queued: VecDeque::new(),
                }));
                self.side.focused = false;
            }
        }
        if let Some(text) = typed {
            self.setup_text(&text);
        }
    }

    pub(super) fn draw_setup(
        &mut self,
        look: Look,
        replica: &Replica,
        tabs_area: Rect,
        grid: &mut Grid,
    ) {
        let Some(area) = Self::compass_area(&self.layout()) else {
            return;
        };
        let Some(page) = replica.setup.as_ref().filter(|_| self.setup.is_some()) else {
            return;
        };
        let shown = &page.shown;
        let name = if shown.step == Step::Manage {
            "Manage harness"
        } else {
            "Project setup"
        };
        grid.fill(tabs_area, look.theme.tab);
        grid.hairline(
            Bounds::cells(
                tabs_area.x.into(),
                f32::from(tabs_area.y) + 1.,
                tabs_area.w.into(),
                0.,
            ),
            look.theme.border,
        );
        // Desktop has the button in its own bar.
        let row = if self.foot.framed {
            self.draw_sidebar_button(grid, look, tabs_area)
        } else {
            tabs_area
        };
        let Some(part) = &mut self.setup else {
            return;
        };
        let tab = tabs::draw_page(grid, look, row, name, Icon::Layers);
        let x = tab.right().saturating_sub(3).max(tab.x);
        self.hits
            .push((Rect::new(x, tab.y, tab.right() - x, 1), Hit::Close(SETUP)));
        self.hits.push((tab, Hit::Tab(SETUP)));
        self.hits.push((area, Hit::Setup));
        let look = draw::Look {
            hover: self.hover,
            theme: look.theme,
            measure: look.measure,
        };
        if part.reveal || part.form.top > 0 {
            let laid = draw::lay(None, area, &part.form.page(shown), &look);
            if part.reveal
                && let Some(hit) = &part.form.focus
            {
                part.form.top = draw::reveal(&laid, part.form.top, hit);
            }
            part.form.top = part.form.top.min(draw::most(&laid));
            part.reveal = false;
        }
        let laid = draw::lay(Some(grid), area, &part.form.page(shown), &look);
        if part.painted.as_ref().map(|(rev, _)| *rev) != Some(page.revision)
            && let Some(menu) = &page.menu
            && let Some(rect) = laid.rect(&menu.from)
        {
            let items: Vec<_> = menu
                .rows
                .iter()
                .enumerate()
                .map(|(row, item)| {
                    use crate::menu::Item;
                    if item.heading {
                        return Item::heading(item.label.clone());
                    }
                    let mut out = Item::new(
                        item.label.clone(),
                        super::LinkPick::Setup {
                            revision: page.revision,
                            row,
                        },
                    );
                    if let Some(icon) = item.icon {
                        out = out.icon(icon, crate::icons::icon_colour(icon, look.theme));
                    }
                    if let Some(note) = item.note.as_deref().and_then(crate::give::note) {
                        out = out.note(note);
                    }
                    if let Some(detail) = &item.detail {
                        out = out.detail(detail.clone());
                    }
                    out
                })
                .collect();
            let screen = Rect::new(0, 0, self.size.0, self.size.1);
            // End at the button's right edge to stay over Manage, clear of the terminal.
            let width = crate::menu::Menu::width(&items, look.measure);
            let x = rect.right().saturating_sub(width).max(area.x);
            self.menu = Some(crate::menu::Menu::new(
                (x, rect.bottom()),
                items,
                look.measure,
                screen,
            ));
        }
        let confirmation = if shown.ask == Some(cellix_wire::setup::Ask::SetAside) {
            laid.rect(&Control::Confirm)
                .map(|rect| (page.revision, rect))
        } else {
            None
        };
        if confirmation != part.confirmation {
            part.unseen();
            part.confirmation = confirmation;
        }
        part.painted = Some((page.revision, laid));
    }

    pub(super) fn setup_text(&mut self, text: &str) -> bool {
        let line = text.split(['\r', '\n']).next().unwrap_or_default();
        if let Some((_, typed)) = &mut self.opening_setup {
            typed.push_str(line);
            return true;
        }
        if self.side.focused {
            return false;
        }
        let Some(part) = &mut self.setup else {
            return false;
        };
        if let Some(field) = part.field() {
            field.insert(line);
        }
        true
    }

    fn send_setup(&mut self, page: &Page, gesture: Gesture) -> Vec<Out> {
        let Some(part) = &mut self.setup else {
            return Vec::new();
        };
        self.serial += 1;
        if let Gesture::Press(hit) = &gesture {
            if *hit == Control::StartLead {
                let mut expected = Box::new(page.shown.clone());
                expected.start_lead = !expected.start_lead;
                expected.focus = None;
                part.expected = Some(expected);
            }
            part.pending = Some((self.serial, hit.clone()));
        }
        let press = Press {
            edits: part.edits(&page.shown),
            gesture,
        };
        vec![self.send(SETUP, page.revision, Action::Setup(Box::new(press)))]
    }

    // Only the Team questions and the start checkbox can be answered in quick
    // succession. Never replay a press by position against a new page.
    pub(super) fn continue_setup(&mut self, replica: &Replica) -> Vec<Out> {
        let (Some(part), Some(page)) = (&mut self.setup, &replica.setup) else {
            return Vec::new();
        };
        if !part
            .pending
            .as_ref()
            .is_some_and(|(serial, _)| *serial <= replica.through)
        {
            return Vec::new();
        }
        part.pending = None;
        if let Some(expected) = part.expected.take()
            && *expected != page.shown
        {
            if !part.queued.is_empty() {
                self.said = Some("Check the updated proposal before approving".into());
            }
            part.queued.clear();
        }
        if let Some(hit) = part.queued.pop_front() {
            return self.send_setup(page, Gesture::Press(hit));
        }
        Vec::new()
    }

    pub(super) fn choose_setup(
        &mut self,
        replica: &Replica,
        revision: u64,
        row: usize,
    ) -> Vec<Out> {
        if let Some(page) = &replica.setup
            && page.revision == revision
            && let Some(menu) = &page.menu
        {
            return self.send_setup(
                page,
                Gesture::Choose {
                    from: menu.from.clone(),
                    row,
                },
            );
        }
        self.said = Some("The agents changed. Open the menu again".into());
        Vec::new()
    }

    pub(super) fn close_setup(&mut self, replica: &Replica) -> Vec<Out> {
        let Some(page) = &replica.setup else {
            return Vec::new();
        };
        self.serial += 1;
        vec![self.send(SETUP, page.revision, Action::Close)]
    }

    pub(super) fn setup_input(
        &mut self,
        replica: &mut Replica,
        input: &Input,
        measure: &dyn Measure,
    ) -> Option<Vec<Out>> {
        if self.opening_setup.is_some() {
            match input {
                Input::Key { key, mods, .. }
                    if self.bindings.command(cellix_wire::key_event(*key, *mods))
                        == Some(cellix_input::Command::CommandPalette) =>
                {
                    return self.key_command(replica, cellix_input::Command::CommandPalette);
                }
                Input::Text(text) => {
                    self.setup_text(text);
                }
                Input::Key {
                    key: cellix_wire::Key::Char(c),
                    mods,
                    ..
                } if !mods.ctrl && !mods.cmd && !mods.alt => {
                    self.setup_text(&c.to_string());
                }
                _ => {}
            }
            return Some(Vec::new());
        }
        let page = replica.setup.as_ref()?;
        let gesture = match input {
            Input::Mouse {
                x, y, kind, steps, ..
            } => {
                let at = (x.max(0.) as u16, y.max(0.) as u16);
                match (self.hit(at.0, at.1), kind) {
                    (Some(Hit::Close(SETUP)), MouseKind::Left | MouseKind::Middle)
                    | (Some(Hit::Tab(SETUP)), MouseKind::Middle) => {
                        return Some(self.close_setup(replica));
                    }
                    (Some(Hit::Tab(SETUP)), _) => return Some(Vec::new()),
                    (Some(Hit::Setup), MouseKind::ScrollUp | MouseKind::ScrollDown) => {
                        let by = if *kind == MouseKind::ScrollUp { -3 } else { 3 };
                        self.setup.as_mut()?.scroll(by * i32::from((*steps).max(1)));
                        return Some(Vec::new());
                    }
                    (Some(Hit::Setup), MouseKind::Left) => {
                        self.side.focused = false;
                        let part = self.setup.as_mut()?;
                        let Some(hit) = part.hit(at.0, at.1) else {
                            return Some(Vec::new());
                        };
                        if hit.field().is_some() {
                            let rect = part.painted.as_ref().and_then(|(_, laid)| laid.rect(&hit));
                            part.form.focus = Some(hit);
                            if let Some(rect) = rect
                                && let Some(text) = part.field()
                            {
                                let field = crate::palette::Input::of(text, "", true, Rgb(0, 0, 0));
                                text.set_caret(crate::palette::input_press(
                                    rect, &field, *x, measure,
                                ));
                            }
                            return Some(Vec::new());
                        }
                        Gesture::Press(hit)
                    }
                    (Some(Hit::Setup), _) => return Some(Vec::new()),
                    _ => return None,
                }
            }
            _ if self.side.focused && self.layout().side.is_some() => return None,
            Input::Text(text) => {
                self.setup_text(text);
                return Some(Vec::new());
            }
            Input::Key { key, mods, .. } => {
                let key = cellix_wire::key_event(*key, *mods);
                let part = self.setup.as_mut()?;
                if !mods.cmd
                    && (!mods.ctrl && !mods.alt || crate::field::takes_word(key))
                    && !matches!(key.key, Key::Enter | Key::Tab | Key::BackTab | Key::Esc)
                    && part.field().is_some_and(|text| text.line_key(key))
                {
                    return Some(Vec::new());
                }
                if mods.ctrl || mods.cmd || mods.alt {
                    return None;
                }
                match key.key {
                    Key::Esc => Gesture::Escape,
                    Key::Enter | Key::Char(' ') => match part.form.focus.clone() {
                        Some(Control::Field(field)) => Gesture::Enter(field),
                        Some(hit) => Gesture::Press(hit),
                        None if key.key == Key::Enter
                            && matches!(part.step, Step::Outcome | Step::Team) =>
                        {
                            Gesture::Press(Control::Next)
                        }
                        _ => return Some(Vec::new()),
                    },
                    Key::Tab | Key::Right | Key::Down | Key::BackTab | Key::Left | Key::Up => {
                        part.step_focus(matches!(key.key, Key::BackTab | Key::Left | Key::Up));
                        return Some(Vec::new());
                    }
                    Key::PageDown | Key::PageUp => {
                        let by = part.painted.as_ref().map_or(1, |(_, l)| l.shown.max(1));
                        part.scroll(if key.key == Key::PageDown {
                            i32::from(by)
                        } else {
                            -i32::from(by)
                        });
                        return Some(Vec::new());
                    }
                    _ => return Some(Vec::new()),
                }
            }
        };
        let part = self.setup.as_mut()?;
        if gesture == Gesture::Press(Control::Confirm)
            && page.shown.ask == Some(cellix_wire::setup::Ask::SetAside)
            && part
                .since
                .is_none_or(|since| since.elapsed() < super::QUESTION_WAIT)
        {
            self.said = Some("Check the question, then press Set aside again".into());
            return Some(Vec::new());
        }
        if let Some((_, pending)) = &part.pending {
            if let Gesture::Press(hit) = gesture
                && part.queued.len() < 16
                && ((part.step == Step::Team
                    && matches!(pending, Control::Lead(_) | Control::Workflow(_))
                    && matches!(hit, Control::Lead(_) | Control::Workflow(_) | Control::Next))
                    || (*pending == Control::StartLead
                        && hit == Control::Approve
                        && part.queued.is_empty()))
            {
                part.queued.push_back(hit);
            } else {
                self.said = Some("Project setup is updating".into());
            }
            return Some(Vec::new());
        }
        if part.painted.as_ref().map(|(revision, _)| *revision) != Some(page.revision) {
            self.said = Some("Project setup changed. Check the page and try again".into());
            return Some(Vec::new());
        }
        Some(self.send_setup(page, gesture))
    }
}
