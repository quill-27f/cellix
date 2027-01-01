//! A file's tab dragged along its strip, onto a pane or beside one, as on frames. The order is
//! this window's; the server is told it for a new window and the next run (1.107).
use cellix_render::Grid;
use cellix_wire::state::{Action, ObjectId};
use cellix_wire::{Input, Key, MouseKind};

use super::{Out, Pane, Window};
use crate::look::Look;
use crate::state::replica::Replica;
use crate::tab_drag::{self, LEAST_PANE, OnPane};

/// The first server that keeps the order.
const KEPT_SINCE: u16 = 107;

/// Where a file's tab would go.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Landing {
    /// Before the strip's tab of this place.
    Tabs(usize),
    Pane(usize, OnPane),
}

impl Window {
    fn room_to_split(&self) -> bool {
        let count = self.panes.len() as u16 + 1;
        !self.compact() && self.layout().tabs.w / count >= LEAST_PANE
    }

    fn file_landing(&self, id: ObjectId, (x, y): (u16, u16)) -> Option<Landing> {
        let layout = self.layout();
        if layout.tabs.contains(x, y) {
            return Some(Landing::Tabs(self.chrome.slot(x)));
        }
        let pane = (layout.panes.iter()).position(|area| area.contains(x, y))?;
        let here = self.panes.get(pane)?.doc == Some(id);
        tab_drag::on_pane(layout.panes[pane], x, here, self.room_to_split())
            .map(|on| Landing::Pane(pane, on))
    }

    /// Follows a held tab, and lands it when it's let go. None where none is held, or the
    /// press was only a click.
    pub(super) fn drag_tab(&mut self, replica: &Replica, input: &Input) -> Option<Vec<Out>> {
        let (id, mut held) = self.tab_held?;
        match input {
            Input::Mouse {
                kind: kind @ (MouseKind::Drag | MouseKind::Up),
                x,
                y,
                ..
            } => {
                let at = (x.max(0.0) as u16, y.max(0.0) as u16);
                if *kind == MouseKind::Drag || held.moving {
                    held.follow(at, x.max(0.0));
                }
                if *kind == MouseKind::Up {
                    self.tab_held = None;
                    if !held.moving {
                        return None;
                    }
                    self.said = None;
                    let landing = self.file_landing(id, at);
                    return Some(landing.map_or_else(Vec::new, |to| self.land(replica, id, to)));
                }
                self.tab_held = Some((id, held));
                if held.moving {
                    self.said = Some(match self.file_landing(id, at) {
                        Some(Landing::Tabs(_)) => tab_drag::DROP_TAB.into(),
                        Some(Landing::Pane(_, OnPane::Show)) => tab_drag::DROP_SHOW.into(),
                        Some(Landing::Pane(_, OnPane::Split(right))) => tab_drag::drop_split(right),
                        None => tab_drag::DROP_NOWHERE.into(),
                    });
                }
                Some(Vec::new())
            }
            Input::Key { key: Key::Esc, .. } => {
                self.tab_held = None;
                held.moving.then(|| {
                    self.said = None;
                    Vec::new()
                })
            }
            // The button came up unseen, outside the window.
            Input::Mouse { .. } => {
                self.tab_held = None;
                None
            }
            _ => None,
        }
    }

    fn land(&mut self, replica: &Replica, id: ObjectId, landing: Landing) -> Vec<Out> {
        // Closed by another window while it was held.
        if !replica.shell.tabs.iter().any(|tab| tab.id == id) {
            return Vec::new();
        }
        match landing {
            Landing::Tabs(slot) => {
                let before = self.chrome.nth_file(slot);
                if !self.chrome.move_tab(id, before) || replica.minor < KEPT_SINCE {
                    return Vec::new();
                }
                return self.act_on(replica, id, Action::MoveTab(before));
            }
            Landing::Pane(pane, on) => {
                // It moves rather than copies: what showed it shows the tab beside it. With one
                // file there's nothing else to show.
                let from = self.panes.iter().find(|p| p.doc == Some(id));
                let view = from.map(|from| {
                    let mut own = Pane::showing(Some(id));
                    own.set_view(id, from.view());
                    own.fold_as(from);
                    own
                });
                if let Some(other) = self.chrome.beside(id) {
                    for shown in (self.panes.iter_mut()).filter(|p| p.doc == Some(id)) {
                        shown.doc = Some(other);
                    }
                }
                match on {
                    OnPane::Show => self.focus = pane,
                    OnPane::Split(right) => {
                        let at = pane + usize::from(right);
                        let own = view.unwrap_or_else(|| Pane::showing(Some(id)));
                        self.panes.insert(at, own);
                        self.focus = at;
                    }
                }
                self.pick(Some(id));
            }
        }
        Vec::new()
    }

    /// Where a dragged file's tab would land, and the tab under the pointer.
    pub(super) fn draw_held_file(&self, look: Look, replica: &Replica, grid: &mut Grid) {
        let Some((id, held)) = self.tab_held.as_ref().filter(|(_, held)| held.moving) else {
            return;
        };
        let Some(tab) = replica.shell.tabs.iter().find(|tab| tab.id == *id) else {
            return;
        };
        let layout = self.layout();
        match self.file_landing(*id, held.at) {
            Some(Landing::Tabs(slot)) => {
                let area = self.chrome.strip_area();
                let button = (area.x > layout.tabs.x)
                    .then_some((layout.tabs.x, crate::program_tabs::ACTION_ICON));
                let x = (self.chrome).gap_before(replica, look.measure, (slot, area), button);
                tab_drag::draw_bar(grid, look, (x, area.y), self.size.0);
            }
            Some(Landing::Pane(pane, on)) => {
                tab_drag::draw_zone(grid, look, tab_drag::pane_zone(layout.panes[pane], on));
            }
            None => {}
        }
        let icon = crate::icons::file_icon(&tab.label);
        tab_drag::draw_held(grid, look, held, (icon, &tab.label), self.size);
    }
}
