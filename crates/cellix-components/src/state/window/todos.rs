//! Each window owns its To-dos scroll position, folds and the buttons
//! that reached its screen. Only the task rows come from the server.
use super::{Applied, Out, QUESTION_WAIT, Replica, Window};
use crate::todos::{Button, Hit, RowDrawn, RowSeen, View};
use cellix_render::{Grid, Measure, Rect};
use cellix_wire::compass::Giver;
use cellix_wire::review::todos::{Edit, Item, Press, Target, effective_states};
use cellix_wire::state::{Action, SHELL, TODOS_SINCE};
use cellix_wire::{Input, Key, MouseKind};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Instant;

#[derive(Debug)]
pub(super) struct Choice {
    pub label: String,
    pub owner: String,
    pub target: Target,
}

type Versions = Arc<HashMap<String, u64>>;

#[derive(Default, Debug)]
pub(super) struct Panel {
    pub shown: bool,
    pub deletion_drawn: Option<u64>,
    pub deletion_visible: Option<u64>,
    give_supported: bool,
    drawn_giver: Option<Giver>,
    visible_giver: Option<Giver>,
    pub(super) giving: Option<u64>,
    watching: bool,
    loaded: bool,
    view: View,
    versions: Vec<u64>,
    current: Versions,
    painted: Versions,
    displayed: Versions,
    pub drawn: Vec<RowDrawn>,
    visible: Vec<(RowDrawn, Instant)>,
}

impl Panel {
    pub(super) fn linked_task(&self, id: &str) -> Option<Target> {
        let at = self.view.items.iter().position(|t| t.id == id)?;
        Some(Target::Existing {
            id: id.into(),
            version: *self.versions.get(at)?,
        })
    }

    pub(super) fn in_progress(&self) -> usize {
        if self.loaded {
            self.view.in_progress()
        } else {
            0
        }
    }

    pub(super) fn choices(&self) -> Option<Vec<Choice>> {
        self.loaded.then(|| {
            self.view
                .ordered()
                .into_iter()
                .map(|at| {
                    let item = &self.view.items[at];
                    let (label, owner) = crate::todos::picker_words(item);
                    Choice {
                        label,
                        owner,
                        target: Target::Existing {
                            id: item.id.clone(),
                            version: self.versions[at],
                        },
                    }
                })
                .collect()
        })
    }

    pub(super) fn form_give(
        &self,
    ) -> Option<(String, Option<(cellix_render::Icon, cellix_render::Rgb)>)> {
        self.give_supported.then(|| {
            self.view.give.as_ref().map_or_else(
                || ("Give to…".to_string(), None),
                |label| (label.label.clone(), label.icon),
            )
        })
    }

    pub(super) fn offer(&mut self, replica: &Replica, theme: &crate::theme::Theme) {
        self.give_supported = replica.minor >= cellix_wire::state::TODO_GIVE_SINCE;
        self.drawn_giver = recipients(replica).and_then(|list| list.default.clone());
        self.view.give = self
            .drawn_giver
            .as_ref()
            .map(|giver| crate::todos::GiveLabel {
                label: giver.label.clone(),
                icon: giver.icon.map(|i| (i, crate::icons::icon_colour(i, theme))),
            });
    }

    pub fn take(&mut self, applied: &Applied) {
        if applied.snapshot {
            self.giving = None;
            self.visible_giver = None;
            self.watching = false;
            self.loaded = false;
            self.visible.clear();
        }
        let Some(patch) = applied.todos.as_ref().filter(|_| self.watching) else {
            return;
        };
        if patch.reset {
            self.view.items.clear();
            self.versions.clear();
        }
        let from = patch.first as usize;
        let to = from.saturating_add(patch.remove as usize);
        if to > self.view.items.len() || (!patch.reset && !self.loaded) {
            self.watching = false;
            self.loaded = false;
            return;
        }
        self.versions
            .splice(from..to, patch.rows.iter().map(|r| r.version));
        self.view.items.splice(
            from..to,
            patch.rows.iter().map(|r| Item {
                id: r.id.clone(),
                number: r.number,
                kept: true,
                text: r.text.clone(),
                active: r.active.clone(),
                state: r.state,
                effective: r.state,
                owner: r.owner.clone(),
                parent: r.parent.clone(),
                priority: r.priority,
                source: String::new(),
                description: String::new(),
                comment: None,
                at: 0,
            }),
        );
        for (index, link) in &applied.todo_links {
            if (*index as usize) < patch.rows.len() {
                self.view.items[from + *index as usize].comment = Some(link.clone());
            }
        }
        let effective = effective_states(&self.view.items);
        for (item, state) in self.view.items.iter_mut().zip(effective) {
            item.effective = state;
        }
        self.current = Arc::new(
            self.view
                .items
                .iter()
                .zip(&self.versions)
                .map(|(item, v)| (item.id.clone(), *v))
                .collect(),
        );
        self.loaded = true;
    }

    pub fn draw(
        &mut self,
        grid: &mut Grid,
        area: Rect,
        hover: Option<(u16, u16)>,
        measure: &dyn Measure,
        theme: &crate::theme::Theme,
    ) {
        self.view.draw(grid, area, hover, (theme, measure));
        if self.loaded {
            self.painted = self.current.clone();
            self.drawn = self.view.rows_drawn(area, hover, measure);
        }
    }

    /// Draw within the sidebar so a long task never covers the file beside it.
    pub fn draw_tip(
        &self,
        grid: &mut Grid,
        area: Rect,
        hover: (u16, u16),
        measure: &dyn Measure,
        theme: &crate::theme::Theme,
    ) {
        use cellix_render::{Bounds, Font, Style};
        let (x, y) = hover;
        if !self.loaded || area.w < 10 || area.h < 3 {
            return;
        }
        let Some(Hit::Words { at } | Hit::Box { at } | Hit::Remove { at } | Hit::AddChild { at }) =
            self.view.hit(area, x, y, measure)
        else {
            return;
        };
        let font = Font {
            size: 92,
            ..Font::default()
        };
        let wide = |text: &str| measure.width(text, font);
        let Some(mut lines) = self.view.tip_lines(at, f32::from(area.w - 4), &wide) else {
            return;
        };
        let below = area.bottom().saturating_sub(y + 1);
        let above = y - area.y;
        let capacity = below.max(above);
        lines.truncate(usize::from(capacity));
        let height = lines.len() as u16;
        let top = if height <= below { y + 1 } else { y - height };
        let tip = Rect::new(area.x + 1, top, area.w - 2, height);
        let style = Style {
            fg: theme.text.fg,
            bg: theme.popup_ground(measure.in_cells()),
            ..theme.bar
        };
        grid.clear_paint_in(tip);
        grid.fill(tip, style);
        grid.panel(
            Bounds::cells(tip.x.into(), top.into(), tip.w.into(), height.into()),
            8,
            Some(style.bg),
            Some(theme.popup_border),
        );
        for (i, line) in lines.iter().enumerate() {
            grid.label_at(
                f32::from(tip.x + 1),
                tip.x + 1,
                top + i as u16,
                line,
                style,
                tip.right() - 1,
                font.size,
            );
        }
    }

    pub fn unseen(&mut self) {
        self.visible_giver = None;
        self.deletion_visible = None;
        self.visible.clear();
        self.displayed = Versions::default();
    }

    pub fn presented(&mut self, now: Instant) {
        self.visible_giver = self.drawn_giver.clone();
        self.deletion_visible = self.deletion_drawn;
        self.displayed = self.painted.clone();
        self.visible = self
            .drawn
            .iter()
            .map(|row| {
                let since = self
                    .visible
                    .iter()
                    .find(|(prev, _)| prev.0 == row.0 && prev.1.id() == row.1.id())
                    .map_or(now, |(_, since)| *since);
                (row.clone(), since)
            })
            .collect();
    }

    fn seen(
        &self,
        area: Rect,
        x: u16,
        y: u16,
        hit: Hit,
        pressed: Instant,
    ) -> Result<RowSeen, &'static str> {
        let changed =
            "The to-dos changed as you pressed, so nothing was done. Check the list and try again.";
        let ((_, was, buttons), since) = self
            .visible
            .iter()
            .find(|((r, ..), _)| *r == y)
            .ok_or(changed)?;
        let button = buttons
            .iter()
            .find(|(_, from, to)| (*from..*to).contains(&x))
            .map(|(b, ..)| *b);
        let now = self.view.row_seen(area, y).ok_or(changed)?;
        if !was.holds(&now, hit) {
            return Err(changed);
        }
        if button != Button::of(hit) {
            return Err("That button wasn't showing yet, so nothing was done. Press it again.");
        }
        if matches!(hit, Hit::Box { .. } | Hit::Remove { .. } | Hit::Give { .. })
            && pressed.saturating_duration_since(*since) < QUESTION_WAIT
        {
            return Err(
                "That row has just changed, so nothing was done. Press again if it's the to-do you mean.",
            );
        }
        Ok(was.clone())
    }
}

impl Window {
    /// The sidebar as laid out here, including this window's own folds.
    pub fn todo_view(&self) -> Option<&View> {
        (self.todos.shown && !self.tree_hidden).then_some(&self.todos.view)
    }
    pub(super) fn show_todos(&mut self, replica: &Replica) -> Vec<Out> {
        self.compass.sidebar = false;
        self.source.shown = false;
        self.side.focused = false;
        self.project.shown = false;
        self.project.panel.focus = None;
        self.project.target = None;
        self.tree_hidden = false;
        self.outline.shown = false;
        self.agent_context.shown = false;
        self.todos.shown = true;
        self.todos.view.top = 0;
        self.lay_out();
        self.watch_todos(replica)
    }

    pub(super) fn watch_todos(&mut self, replica: &Replica) -> Vec<Out> {
        if replica.minor < TODOS_SINCE {
            self.todos = Panel::default();
            return Vec::new();
        }
        let open = (self.todos.shown && !self.tree_hidden)
            || self.palette.choosing_todo()
            || self.compass.page.as_ref().is_some_and(|page| {
                page.view == crate::compass::view::View::Brief
                    && !page.brief.preview
                    && page.project.as_ref().is_some_and(|root| {
                        replica.compass.as_ref().is_some_and(|c| {
                            c.shown
                                .projects
                                .iter()
                                .any(|p| &p.root == root && !p.brief_states.is_empty())
                        })
                    })
            });
        if open == self.todos.watching {
            return Vec::new();
        }
        self.todos.watching = open;
        self.todos.loaded = false;
        self.todos.visible.clear();
        self.todos.view.items.clear();
        self.todos.versions.clear();
        self.act_on(replica, SHELL, Action::Todo(Press::Watch(open)))
    }

    pub(super) fn todos_input(
        &mut self,
        replica: &Replica,
        input: &Input,
        measure: &dyn Measure,
        now: Instant,
    ) -> Option<Vec<Out>> {
        if !self.todos.shown || self.tree_hidden {
            return None;
        }
        let area = self.layout().tree?;
        if matches!(input, Input::Key { key: Key::Esc, .. })
            && self.compact()
            && !self.side.focused
            && self.over().is_none()
        {
            self.todos.shown = false;
            return Some(Vec::new());
        }
        let Input::Mouse {
            x, y, kind, steps, ..
        } = input
        else {
            return None;
        };
        let (x, y) = (*x as u16, *y as u16);
        if !area.contains(x, y) {
            return None;
        }
        let panel = &mut self.todos;
        let mut out = Vec::new();
        if matches!(kind, MouseKind::ScrollUp | MouseKind::ScrollDown) {
            let by = 3 * isize::from((*steps).max(1));
            panel.view.scroll_by(if *kind == MouseKind::ScrollUp {
                -by
            } else {
                by
            });
        } else if *kind == MouseKind::Right
            && replica.minor >= cellix_wire::state::TODO_DIALOG_SINCE
            && panel.loaded
            && let Some(
                Hit::Words { at } | Hit::Box { at } | Hit::Remove { at } | Hit::AddChild { at },
            ) = panel.view.hit(area, x, y, measure)
        {
            use super::LinkPick;
            use crate::menu::{Item as MenuItem, Menu};
            let Some(((_, was, _), _)) = panel.visible.iter().find(|((r, ..), _)| *r == y) else {
                return Some(out);
            };
            let task = &panel.view.items[at];
            let id = task.id.clone();
            let Some(&version) = panel.displayed.get(&id).filter(|v| {
                panel.current.get(&id) == Some(*v)
                    && panel
                        .view
                        .row_seen(area, y)
                        .is_some_and(|now| was.holds(&now, Hit::Words { at }))
            }) else {
                self.said = Some("The to-dos changed. Open the menu again".into());
                return Some(out);
            };
            let mut items = vec![MenuItem::new(
                "Open To-do",
                LinkPick::OpenTodo(id.clone(), version),
            )];
            if let Some(link) = &task.comment {
                items.push(MenuItem::new(
                    "Open Discussion",
                    LinkPick::Discussion(link.clone()),
                ));
            }
            items.push(MenuItem::new(
                "Copy ID",
                LinkPick::Copy(id.clone(), "Copied the to-do's id"),
            ));
            items.push(MenuItem::new("Remove", LinkPick::RemoveTodo(id, version)));
            let screen = Rect::new(0, 0, self.size.0, self.size.1);
            self.menu = Some(Menu::new((x, y + 1), items, measure, screen));
        } else if *kind == MouseKind::Left
            && panel.loaded
            && let Some(hit) = panel.view.hit(area, x, y, measure)
        {
            let seen = if matches!(hit, Hit::Add | Hit::Fold) {
                None
            } else {
                match panel.seen(area, x, y, hit, now) {
                    Ok(row) => Some(row),
                    Err(why) => {
                        self.said = Some(why.into());
                        return Some(out);
                    }
                }
            };
            match hit {
                Hit::Give { at } | Hit::GiveMenu { at } => {
                    let id = panel.view.items[at].id.clone();
                    let version = *panel.displayed.get(&id)?;
                    out = self.choose_giver(
                        replica,
                        Some((id, version)),
                        matches!(hit, Hit::GiveMenu { .. }),
                        (x, y + 1),
                        measure,
                    );
                }
                Hit::Remove { at } if replica.minor >= cellix_wire::state::TODO_DIALOG_SINCE => {
                    let id = panel.view.items[at].id.clone();
                    let version = panel.displayed[&id];
                    out = self.act_on(
                        replica,
                        SHELL,
                        Action::EditTodo(Edit::RemoveRow { id, version }),
                    );
                }
                Hit::Add => out = self.begin_todo(replica, Target::New),
                Hit::Words { at } | Hit::AddChild { at } => {
                    let id = panel.view.items[at].id.clone();
                    // Opening is read-only. Once the visible id and title
                    // match, show the current task even if a child changed.
                    // Mutating actions still require the displayed version.
                    let version = if matches!(hit, Hit::Words { .. }) {
                        panel.current[&id]
                    } else {
                        panel.displayed[&id]
                    };
                    let target = if matches!(hit, Hit::AddChild { .. }) {
                        panel.view.unfold(&id);
                        Target::Child { id, version }
                    } else {
                        Target::Existing { id, version }
                    };
                    out = self.begin_todo(replica, target);
                }
                Hit::Fold => panel.view.done_open = !panel.view.done_open,
                Hit::ChildFold { at } => {
                    let id = &panel.view.items[at].id;
                    if !panel.view.children_done_open.remove(id) {
                        panel.view.children_done_open.insert(id.clone());
                    }
                }
                Hit::Children { at } => {
                    let id = panel.view.items[at].id.clone();
                    panel.view.toggle_children(&id);
                }
                Hit::Box { at } => {
                    let press = Press::Toggle {
                        id: panel.view.items[at].id.clone(),
                        version: *panel.displayed.get(&panel.view.items[at].id)?,
                    };
                    out = self.act_on(replica, SHELL, Action::Todo(press));
                }
                Hit::Clear => {
                    if let Some(RowSeen::Fold(ids)) = seen {
                        let done = ids
                            .into_iter()
                            .map(|id| {
                                let version = panel.displayed[&id];
                                (id, version)
                            })
                            .collect();
                        panel.view.done_open = false;
                        out = self.act_on(replica, SHELL, Action::Todo(Press::Clear(done)));
                    }
                }
                _ => {}
            }
        }
        Some(out)
    }
}

fn recipients(replica: &Replica) -> Option<&cellix_wire::compass::Givers> {
    if replica.minor < cellix_wire::state::TODO_GIVE_SINCE {
        return None;
    }
    replica.compass.as_ref()?.shown.give.as_ref()
}

impl Window {
    /// Only Give's main button uses the default. The arrow always opens
    /// the menu, even if there's only one available recipient.
    pub(super) fn choose_giver(
        &mut self,
        replica: &Replica,
        row: Option<(String, u64)>,
        menu: bool,
        at: (u16, u16),
        measure: &dyn Measure,
    ) -> Vec<Out> {
        let Some(list) = recipients(replica) else {
            return Vec::new();
        };
        if !menu && let Some(giver) = &list.default {
            if self.todos.visible_giver.as_ref() != Some(giver) {
                self.said =
                    Some("The default agent changed. Check who will receive the to-do".into());
                return Vec::new();
            }
            return self.give_task(replica, row, giver.clone(), true);
        }
        let items =
            crate::give::recipient_items(list, &self.theme, |g| super::LinkPick::GiveTodo {
                row: row.clone(),
                recipient: Box::new(g.clone()),
            });
        if items.is_empty() {
            self.said = Some("Set up an agent to give it a to-do".into());
        } else {
            let screen = Rect::new(0, 0, self.size.0, self.size.1);
            self.menu = Some(crate::menu::Menu::new(at, items, measure, screen));
        }
        Vec::new()
    }

    pub(super) fn give_task(
        &mut self,
        replica: &Replica,
        row: Option<(String, u64)>,
        recipient: Giver,
        default: bool,
    ) -> Vec<Out> {
        use cellix_wire::review::todos::{Give, GiveFrom};
        if self.todos.giving.is_some() {
            return Vec::new();
        }
        let from = if let Some((id, version)) = row {
            GiveFrom::Row { id, version }
        } else {
            let Some(source) = self.todo_to_give() else {
                return Vec::new();
            };
            source
        };
        let give = Give {
            from,
            recipient,
            default,
        };
        self.todos.giving = Some(self.serial + 1);
        self.act_on(replica, SHELL, Action::GiveTodo(Box::new(give)))
    }
}
