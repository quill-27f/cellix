//! A state window's scrollbars, pressed and dragged as the frame route's editor's: a press on
//! a pane's track brings the place of the file it stands for to the middle of the pane, and
//! a drag that started there follows the pointer up and down it. The caret stays.

use super::Window;
use crate::state::replica::Replica;

impl Window {
    /// The pane whose scrollbar is at a cell.
    pub(super) fn scrollbar_at(&self, x: u16, y: u16) -> Option<usize> {
        (self.panes.iter()).position(|p| p.track().is_some_and(|t| t.contains(x, y)))
    }

    /// Brings the line row `y` of pane `pane`'s track stands for to the pane's middle, as
    /// far as the file goes: the thumb is drawn by line against the track's rows.
    pub(super) fn scroll_to_row(&mut self, replica: &Replica, pane: usize, y: u16) {
        let Some(track) = self.panes[pane].track() else {
            return;
        };
        let total = self.total(replica, pane);
        let rows = u64::from(track.h.max(1));
        let row = u64::from(y.saturating_sub(track.y)).min(rows - 1);
        let line = (row * u64::from(total) / rows) as u32;
        let line = line.min(total.saturating_sub(1));
        let half = self.panes[pane].rows() / 2;
        if let Some(view) = self.panes[pane].view_mut() {
            view.top = line.saturating_sub(half);
        }
        // Kept to the file, as the wheel keeps it.
        self.panes[pane].scroll(total, 0);
    }
}
