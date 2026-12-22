//! What Enter puts in beyond a line end, as a frame's editor's `Editor::newline` does: the
//! line's indent, a level more after an opening bracket, and between a pair the closing one on
//! a line of its own with the caret in the line between.

use super::{Out, Window};
use crate::state::replica::{Doc, Replica};

/// What Tab types, and the level Enter adds after an opening bracket.
pub(super) const INDENT: &str = "    ";

impl Window {
    pub(super) fn newline(&mut self, replica: &Replica) -> Vec<Out> {
        self.edit_placing(replica, |doc, from, to| {
            let (line, column) = doc.position_of(from)?;
            let text = doc.line(line)?;
            let indent: String = (text.chars())
                .take_while(|c| matches!(c, ' ' | '\t'))
                .collect();
            let before = column.checked_sub(1).and_then(|at| text.chars().nth(at));
            let after = char_at(doc, to);
            let opens = matches!(before, Some('{' | '(' | '['));
            let closes = matches!(
                (before, after),
                (Some('{'), Some('}')) | (Some('('), Some(')')) | (Some('['), Some(']'))
            );
            let inner = format!("{indent}{}", if opens { INDENT } else { "" });
            let insert = if closes {
                format!("\n{inner}\n{indent}")
            } else {
                format!("\n{inner}")
            };
            let caret = 1 + inner.len();
            Some((from, to, insert, caret))
        })
    }
}

/// The character at byte `at`, if its line is held; None at a line's end.
fn char_at(doc: &Doc, at: u64) -> Option<char> {
    let (line, column) = doc.position_of(at)?;
    doc.line(line)?.chars().nth(column)
}
