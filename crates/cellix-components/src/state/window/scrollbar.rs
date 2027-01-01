//! A state window's scrollbars, pressed and dragged as the frame route's editor's: a press on
//! a pane's track brings the place of the file it stands for to the middle of the pane, and
//! a drag that started there follows the pointer up and down it. The caret stays.

use super::Window;
use crate::state::replica::Replica;

impl Window {
    /// The pane whose scrollbar is at a cell.
    pub(super) fn scrollbar_at(&self, x: u16, y: u16) -> Option<usize> {
        self.page_bar(x, y).or_else(|| {
            let track = |i: &usize| {
                let pane = &self.panes[*i];
                (pane.map_track().or_else(|| pane.track())).filter(|_| !self.on_page(*i))
            };
            (0..self.panes.len()).find(|i| track(i).is_some_and(|t| t.contains(x, y)))
        })
    }

    /// Brings the line row `y` of pane `pane`'s track stands for to the pane's middle, as
    /// far as the file goes: the thumb is drawn by line against the track's rows.
    pub(super) fn scroll_to_row(&mut self, replica: &Replica, pane: usize, y: u16) {
        if self.page_to_row(pane, y) {
            return;
        }
        if let Some(track) = self.panes[pane].map_track() {
            let lines = self.total(replica, pane);
            let row = usize::from(y.saturating_sub(track.y));
            let line = crate::minimap::line_at(track, lines as usize, row) as u32;
            let pane = &mut self.panes[pane];
            let row = pane.row_of_line(line).saturating_sub(pane.rows() / 2);
            pane.scroll_to(lines, row);
            return;
        }
        let Some(track) = self.panes[pane].track() else {
            return;
        };
        let lines = self.total(replica, pane);
        let total = self.panes[pane].visual_total(lines);
        let rows = u64::from(track.h.max(1));
        let row = u64::from(y.saturating_sub(track.y)).min(rows - 1);
        let line = (row * u64::from(total) / rows) as u32;
        let line = line.min(total.saturating_sub(1));
        let half = self.panes[pane].rows() / 2;
        self.panes[pane].scroll_to(lines, line.saturating_sub(half));
    }
}
