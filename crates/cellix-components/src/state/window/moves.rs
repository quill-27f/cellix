//! Moves by word and to a document's ends, as the frame editor's (`cellix_core::Motion`
//! `WordLeft`, `WordRight`, `Top` and `Bottom`): a word is what `cellix_core::is_word` takes,
//! and a line's end is a character that isn't one, so a move goes on across it.

use cellix_input::Direction;

use super::{Place, Window};
use crate::state::replica::{Doc, Replica};

impl Window {
    /// Moves the caret of the pane with the keys by `direction`, a word or to an end, with
    /// `extend` the selection reaching it, and scrolls to it. A word move stops at a line's
    /// edge where the line past it isn't held yet, rather than wait for a line nobody asked
    /// for; the next press goes on once it's here.
    pub(super) fn move_far(&mut self, replica: &Replica, direction: Direction, extend: bool) {
        let Some(id) = self.file() else {
            return;
        };
        let Some(doc) = self.shown(replica, id) else {
            return;
        };
        if !doc.known {
            self.blocked = true;
            return;
        }
        let pane = self.focus;
        let from = self.panes[pane].view().caret;
        let to = far(&doc, from, direction);
        self.panes[pane].place(to, extend);
        self.panes[pane].show_caret();
    }
}

/// Where `direction` goes from `from`; nowhere for a step of one.
pub(super) fn far(doc: &Doc, from: Place, direction: Direction) -> Place {
    let last = doc.head.lines.saturating_sub(1);
    let end = |line| doc.line(line).map_or(usize::MAX, |t| chars(t).len());
    match direction {
        Direction::Top => (0, 0),
        // A last line not held yet ends where it ends once it comes, as Select All's: the pane
        // keeps the caret inside the line then (`Pane::clamp`).
        Direction::Bottom => (last, end(last)),
        Direction::WordLeft => word_left(doc, from),
        Direction::WordRight => word_right(doc, from, last),
        Direction::LineStart | Direction::LineColumnZero => (from.0, 0),
        Direction::LineEnd => (from.0, end(from.0)),
        _ => from,
    }
}

fn chars(line: &str) -> Vec<char> {
    line.trim_end_matches(['\n', '\r']).chars().collect()
}

/// Back over what isn't a word, then over the word before it.
fn word_left(doc: &Doc, (mut line, column): Place) -> Place {
    let Some(mut text) = doc.line(line).map(chars) else {
        return (line, column);
    };
    let mut at = column.min(text.len());
    let mut in_word = false;
    loop {
        if at == 0 {
            // The line's end before this one isn't a word: it ends a word walked back over.
            let Some(before) = line
                .checked_sub(1)
                .and_then(|l| doc.line(l))
                .filter(|_| !in_word)
            else {
                return (line, 0);
            };
            line -= 1;
            text = chars(before);
            at = text.len();
            continue;
        }
        let word = cellix_core::is_word(text[at - 1]);
        if in_word && !word {
            return (line, at);
        }
        in_word |= word;
        at -= 1;
    }
}

/// On over what isn't a word, then over the next word.
fn word_right(doc: &Doc, (mut line, column): Place, last: u32) -> Place {
    let Some(mut text) = doc.line(line).map(chars) else {
        return (line, column);
    };
    let mut at = column.min(text.len());
    let mut in_word = false;
    loop {
        if at == text.len() {
            let after = (line < last).then(|| doc.line(line + 1)).flatten();
            let Some(after) = after.filter(|_| !in_word) else {
                return (line, at);
            };
            line += 1;
            text = chars(after);
            at = 0;
            continue;
        }
        let word = cellix_core::is_word(text[at]);
        if in_word && !word {
            return (line, at);
        }
        in_word |= word;
        at += 1;
    }
}
