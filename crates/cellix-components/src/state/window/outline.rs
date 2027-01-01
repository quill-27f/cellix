//! The server keeps the paths. This window owns the choice of document,
//! scroll position, current heading and the list that reached the screen.
use super::{Input, Key, MouseKind, Out, Replica, Window};
use crate::outline::{self, Heading, Outline};
use crate::state::replica::Applied;
use crate::theme::Theme;
use cellix_render::{Grid, Measure, Rect};
use cellix_wire::state::{Action, OUTLINE_SINCE, ObjectId, SHELL};

#[derive(Debug, Default)]
pub(super) struct Panel {
    pub shown: bool,
    watching: Option<ObjectId>,
    view: Outline<()>,
    serial: u64,
    here: Option<usize>,
    pub drawn: Option<(u64, usize, Rect)>,
    pub visible: Option<(u64, usize, Rect)>,
}

impl Panel {
    pub fn take(&mut self, applied: &Applied) {
        if applied.snapshot {
            *self = Self {
                shown: self.shown,
                ..Default::default()
            };
        }
        let Some(list) = &applied.outline else { return };
        if self.watching != Some(list.id) {
            return;
        }
        self.serial = list.serial;
        self.view.headings = list
            .rows
            .iter()
            .map(|h| Heading {
                title: h.title.clone(),
                level: h.level,
                line: h.line.unwrap_or_default() as usize,
                file: h.line.is_none().then_some(()),
            })
            .collect();
        self.view.scroll_by(0);
        self.here = None;
    }

    pub fn draw(
        &mut self,
        grid: &mut Grid,
        area: Rect,
        line: Option<u32>,
        hover: Option<(u16, u16)>,
        measure: &dyn Measure,
        theme: &Theme,
    ) {
        let here = line
            .and_then(|n| outline::current(&self.view.headings, n as usize))
            .or_else(|| (!self.view.headings.is_empty()).then_some(0));
        if here != self.here
            && let Some(index) = here
        {
            let rows = area.h.saturating_sub(self.view.header_rows()).max(1) as usize;
            if index < self.view.top || index >= self.view.top + rows {
                self.view.top = index.saturating_sub(rows / 2);
            }
        }
        self.here = here;
        self.view.draw(
            grid,
            area,
            (here, self.watching.is_some()),
            hover,
            (theme, measure),
        );
        self.drawn = Some((self.serial, self.view.top, area));
    }
}

impl Window {
    pub(super) fn show_outline(&mut self, replica: &Replica) -> Vec<Out> {
        self.compass.sidebar = false;
        self.source.shown = false;
        self.side.focused = false;
        self.project.shown = false;
        self.project.panel.focus = None;
        self.project.target = None;
        self.todos.shown = false;
        self.agent_context.shown = false;
        self.tree_hidden = self.outline.shown && !self.tree_hidden;
        self.outline.shown = true;
        self.lay_out();
        let mut out = self.watch_todos(replica);
        out.extend(self.watch_outline(replica));
        out
    }

    pub(super) fn watch_outline(&mut self, replica: &Replica) -> Vec<Out> {
        if replica.minor < OUTLINE_SINCE {
            self.outline = Panel::default();
            return Vec::new();
        }
        let doc = self
            .active()
            .filter(|_| self.outline.shown && !self.tree_hidden && self.over().is_none());
        if self.outline.watching == doc {
            return Vec::new();
        }
        self.outline = Panel {
            shown: self.outline.shown,
            watching: doc,
            ..Default::default()
        };
        self.act_on(replica, doc.unwrap_or(SHELL), Action::WatchOutline)
    }

    pub(super) fn outline_input(&mut self, replica: &Replica, input: &Input) -> Option<Vec<Out>> {
        if !self.outline.shown || self.tree_hidden || self.over().is_some() {
            return None;
        }
        let area = self.layout().tree?;
        if self.compact() && !self.side.focused && matches!(input, Input::Key { key: Key::Esc, .. })
        {
            self.tree_hidden = true;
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
        let panel = &mut self.outline;
        match kind {
            MouseKind::ScrollDown | MouseKind::ScrollUp => {
                let by = isize::from((*steps).max(1)) * 3;
                panel.view.scroll_by(if *kind == MouseKind::ScrollUp {
                    -by
                } else {
                    by
                });
            }
            MouseKind::Left => {
                if panel.visible != Some((panel.serial, panel.view.top, area)) {
                    self.said = Some("The outline changed. Choose a heading again.".into());
                } else if let Some(id) = panel.watching
                    && panel.view.at(area, y).is_some()
                {
                    let index = panel.view.top + usize::from(y - area.y - panel.view.header_rows());
                    let action = Action::PickHeading {
                        serial: panel.serial,
                        index: index as u32,
                    };
                    self.side.focused = false;
                    if self.compact() {
                        self.tree_hidden = true;
                    }
                    return Some(self.act_on(replica, id, action));
                }
            }
            _ => {}
        }
        Some(Vec::new())
    }
}
