//! Presses in quick succession on a pane's text, as the frame route's editor takes them
//! (`App::count_click`, `Editor::select_word_at` and `select_line_at`): a second selects the
//! word, a third the line with its end, and a fourth is a press again.

use std::time::{Duration, Instant};

use super::{Place, Window};
use crate::state::replica::Replica;

/// How close together presses must be to count as one double or triple press, as on frames.
pub const MULTI_PRESS: Duration = Duration::from_millis(400);

/// The last press on a pane's text: when, at which cell, and its count.
pub(super) type Pressed = (Instant, (u16, u16), u8);

impl Window {
    /// The count of a press at `cell`: one more than the last, round from three to one, when
    /// it came soon after it on the same row within a column; one otherwise.
    pub(super) fn count_press(&mut self, (x, y): (u16, u16)) -> u8 {
        let again = self.pressed.filter(|(at, (was_x, was_y), _)| {
            at.elapsed() < MULTI_PRESS && *was_y == y && was_x.abs_diff(x) <= 1
        });
        let count = again.map_or(1, |(.., count)| count % 3 + 1);
        self.pressed = Some((Instant::now(), (x, y), count));
        count
    }

    /// Selects the word at `at` in pane `pane`, by the editor's idea of a word: where its
    /// line isn't held yet, or nothing there is a word, the caret goes there.
    pub(super) fn select_word(&mut self, replica: &Replica, pane: usize, (line, column): Place) {
        let text = (self.panes[pane].doc)
            .and_then(|id| replica.doc(id))
            .and_then(|doc| doc.line(line));
        let Some(chars) =
            text.map(|t| t.trim_end_matches(['\n', '\r']).chars().collect::<Vec<_>>())
        else {
            self.panes[pane].place((line, column), false);
            return;
        };
        let at = column.min(chars.len());
        let start = at
            - chars[..at]
                .iter()
                .rev()
                .take_while(|c| cellix_core::is_word(**c))
                .count();
        let end = at
            + chars[at..]
                .iter()
                .take_while(|c| cellix_core::is_word(**c))
                .count();
        self.panes[pane].place((line, start), false);
        self.panes[pane].place((line, end), true);
    }

    /// Selects line `line` of pane `pane` with its end, the next line's start; the last line
    /// to its end.
    pub(super) fn select_line(&mut self, replica: &Replica, pane: usize, line: u32) {
        let total = self.total(replica, pane);
        let end = if line + 1 < total {
            (line + 1, 0)
        } else {
            let doc = (self.panes[pane].doc).and_then(|id| replica.doc(id));
            let text = doc.and_then(|doc| doc.line(line)).unwrap_or_default();
            (line, text.trim_end_matches(['\n', '\r']).chars().count())
        };
        self.panes[pane].place((line, 0), false);
        self.panes[pane].place(end, true);
    }
}
