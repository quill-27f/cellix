//! The window's chrome: the row of the workspace's open documents, in this window's own
//! order, and the status row. The parts around the panes go here (#115 step 4's tabs,
//! status and their kin).

use cellix_render::{Bounds, Grid, Rect, RegionKind, region};
use cellix_wire::state::ObjectId;

use super::Hit;
use crate::look::Look;
use crate::state::replica::Replica;

#[derive(Debug, Default)]
pub struct Chrome {
    /// The tabs in this window's order, which it keeps when the shell changes.
    pub order: Vec<ObjectId>,
    /// The shell's hint of the document in front has been taken.
    hinted: bool,
}

impl Chrome {
    /// Takes in a new shell. Says which document to show where the one shown has gone, and
    /// the hint of the first shell.
    pub fn take_shell(&mut self, replica: &Replica, shown: Option<ObjectId>) -> Option<ObjectId> {
        let tabs: Vec<ObjectId> = replica.shell.tabs.iter().map(|t| t.id).collect();
        self.order.retain(|id| tabs.contains(id));
        for id in &tabs {
            if !self.order.contains(id) {
                self.order.push(*id);
            }
        }
        if !self.hinted {
            self.hinted = true;
            return replica.shell.active.or(tabs.first().copied());
        }
        if shown.is_none_or(|id| !tabs.contains(&id)) {
            return replica.shell.active.or(self.order.last().copied());
        }
        shown
    }

    /// The tab `by` steps from `from`, round again. From none of them, as where a file is
    /// gone, forward is the first and back the last.
    pub fn step(&self, from: Option<ObjectId>, by: i64) -> Option<ObjectId> {
        let Some(at) = from.and_then(|a| self.order.iter().position(|id| *id == a)) else {
            let end = if by > 0 {
                self.order.first()
            } else {
                self.order.last()
            };
            return end.copied();
        };
        let n = self.order.len() as i64;
        Some(self.order[(at as i64 + by).rem_euclid(n) as usize])
    }

    /// Draws the tab row in `area`, `active` in front, and says where presses land.
    pub fn draw_tabs(
        &self,
        look: Look,
        replica: &Replica,
        active: Option<ObjectId>,
        area: Rect,
        grid: &mut Grid,
        hits: &mut Vec<(Rect, Hit)>,
    ) {
        let (w, y) = (area.x + area.w, area.y);
        let mut x = area.x;
        for id in &self.order {
            let Some(tab) = replica.shell.tabs.iter().find(|t| t.id == *id) else {
                continue;
            };
            let s = if Some(*id) == active {
                look.theme.tab_active
            } else {
                look.theme.tab
            };
            let from = grid.paint.len();
            let start = x;
            x = grid.put_str(x, y, " ", s, w);
            x = grid.put_str(x, y, &tab.label, s, w);
            x = grid.put_str(x, y, " ", s, w);
            let label_end = x;
            x = grid.put_str(x, y, if tab.dirty { "●" } else { "×" }, s, w);
            let close = Rect::new(label_end, y, x - label_end, 1);
            x = grid.put_str(x, y, " ", s, w);
            hits.push((Rect::new(start, y, label_end - start, 1), Hit::Tab(*id)));
            hits.push((close, Hit::Close(*id)));
            let mut state = 0;
            if Some(*id) == active {
                state |= region::SELECTED;
            }
            if tab.dirty {
                state |= region::DIRTY;
            }
            grid.tag(
                from,
                RegionKind::Tab { closable: true },
                Bounds::cells(f32::from(start), f32::from(y), f32::from(x - start), 1.0),
                *id,
                state,
                Some(&tab.label),
            );
            if x >= w {
                break;
            }
        }
        for gap in x..w {
            grid.put_str(gap, y, " ", look.theme.tab, w);
        }
    }

    /// Draws the status row in `area`: `text` from its left.
    pub fn draw_status(&self, look: Look, text: &str, area: Rect, grid: &mut Grid) {
        let (w, status) = (area.x + area.w, look.theme.status);
        for x in area.x..w {
            grid.put_str(x, area.y, " ", status, w);
        }
        grid.put_str(area.x, area.y, text, status, w);
    }
}
