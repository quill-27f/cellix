//! What a typed key puts in beyond itself, as a frame's editor types (`Editor::newline`,
//! `type_char` and `backspace`): Enter keeps the line's indent, a level more after an opening
//! bracket, and between a pair puts the closing one on a line of its own with the caret in the
//! line between; a bracket or quote is closed as it's typed, wraps a selection, steps over a
//! closing one already there, and Backspace takes an empty pair together.

use std::path::Path;

use super::{Out, Window};
use crate::state::replica::{Doc, Replica};
use cellix_wire::state::Facts;

/// A level of a file's indentation, as its `.editorconfig` or the default has it: what Tab
/// types, what Enter adds after an opening bracket and the most Outdent takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Level {
    pub tabs: bool,
    pub size: usize,
}

impl Level {
    /// Four spaces where the server doesn't say. No file means more than `MOST`.
    pub(super) fn of(facts: Option<&Facts>) -> Self {
        const MOST: u32 = 64;
        let facts = facts.filter(|f| f.indent > 0);
        Self {
            tabs: facts.is_some_and(|f| f.tabs),
            size: facts.map_or(4, |f| f.indent.min(MOST) as usize),
        }
    }

    pub(super) fn unit(self) -> String {
        if self.tabs {
            "\t".into()
        } else {
            " ".repeat(self.size)
        }
    }
}

impl Window {
    /// How the file in front is indented.
    pub(super) fn level(&self, replica: &Replica) -> Level {
        let tab = (self.file()).and_then(|id| replica.shell.tabs.iter().find(|t| t.id == id));
        Level::of(tab.and_then(|t| t.facts.as_ref()))
    }

    pub(super) fn newline(&mut self, replica: &Replica) -> Vec<Out> {
        let unit = self.level(replica).unit();
        self.edit_placing(replica, false, |doc, from, to| {
            let (line, _) = doc.position_of(from)?;
            let indent: String = (doc.line(line)?.chars())
                .take_while(|c| matches!(c, ' ' | '\t'))
                .collect();
            let before = char_before(doc, from);
            let after = char_at(doc, to);
            let opens = matches!(before, Some('{' | '(' | '['));
            let closes = matches!(
                (before, after),
                (Some('{'), Some('}')) | (Some('('), Some(')')) | (Some('['), Some(']'))
            );
            let inner = format!("{indent}{}", if opens { &*unit } else { "" });
            let end = doc.line_end();
            let insert = if closes {
                format!("{end}{inner}{end}{indent}")
            } else {
                format!("{end}{inner}")
            };
            let caret = end.len() + inner.len();
            Some((from, to, insert, caret..caret))
        })
    }

    /// Types `c`: a closing bracket or quote where the same one stands steps over it; an
    /// opening one wraps a selection, which stays selected inside, and is otherwise closed
    /// unless a word is beside it, where it's an apostrophe or wraps the word later. In a
    /// file a frame opens as a page, prose or a paper, each is typed as itself, as there.
    pub(super) fn type_char(&mut self, replica: &Replica, c: char) -> Vec<Out> {
        let page = (self.active())
            .and_then(|id| replica.shell.tabs.iter().find(|t| t.id == id))
            .is_some_and(|tab| cellix_core::opens_as_page(Path::new(&tab.path)));
        if page {
            return self.type_text(replica, &c.to_string(), true);
        }
        if CLOSING.contains(&c)
            && let Some(id) = self.file()
            && let Some(doc) = self.shown(replica, id)
            && let Some((from, to)) = self.panes[self.focus].range(&doc)
            && from == to
            && char_at(&doc, from) == Some(c)
            && let Some(next) = doc.position_of(from + c.len_utf8() as u64)
        {
            self.last_typed = None;
            self.panes[self.focus].place(next, false);
            return Vec::new();
        }
        let Some(close) = closing(c) else {
            return self.type_text(replica, &c.to_string(), true);
        };
        self.edit_placing(replica, true, |doc, from, to| {
            let one = c.len_utf8();
            if from < to {
                // A selection whose middle isn't held is typed over, as before pairs.
                let Some(inner) = doc.text(from, to) else {
                    return Some((from, to, c.to_string(), one..one));
                };
                let end = one + inner.len();
                return Some((from, to, format!("{c}{inner}{close}"), one..end));
            }
            let by_word = |c: Option<char>| c.is_some_and(cellix_core::is_word);
            if by_word(char_at(doc, to)) || (c == close && by_word(char_before(doc, from))) {
                return Some((from, to, c.to_string(), one..one));
            }
            Some((from, to, format!("{c}{close}"), one..one))
        })
    }
}

/// Where Backspace at `at` takes an empty pair together, the bytes it takes.
pub(super) fn empty_pair(doc: &Doc, at: u64) -> Option<(u64, u64)> {
    let open = char_before(doc, at)?;
    let close = char_at(doc, at)?;
    let (before, after) = (open.len_utf8() as u64, close.len_utf8() as u64);
    (closing(open) == Some(close)).then(|| (at - before, at + after))
}

/// The closing ones a press steps over where they already stand.
pub(super) const CLOSING: [char; 6] = [')', ']', '}', '"', '`', '\''];

/// What closes `c`, where `c` opens a pair.
pub(super) fn closing(c: char) -> Option<char> {
    match c {
        '(' => Some(')'),
        '[' => Some(']'),
        '{' => Some('}'),
        '"' | '`' | '\'' => Some(c),
        _ => None,
    }
}

/// The character at byte `at`, if its line is held; None at a line's end.
fn char_at(doc: &Doc, at: u64) -> Option<char> {
    let (line, column) = doc.position_of(at)?;
    doc.line(line)?.chars().nth(column)
}

/// The character before byte `at` on its line, if its line is held; None at a line's start.
fn char_before(doc: &Doc, at: u64) -> Option<char> {
    let (line, column) = doc.position_of(at)?;
    doc.line(line)?.chars().nth(column.checked_sub(1)?)
}
