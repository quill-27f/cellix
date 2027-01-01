//! The file's line and word commands, as the frame editor's (`Editor::delete_line`,
//! `duplicate_line`, `move_line`, `insert_line`, `delete_to`, `outdent`). The window holds the
//! lines, so each is its own edit, shown at once however far the server is.

use std::ops::Range;

use cellix_input::{Command, Direction};

use super::{Out, Window};
use crate::state::replica::{Doc, Replica};
use cellix_wire::state::CaretStep;

/// What an edit takes, what it puts there, and where the caret goes in that.
type Made = (u64, u64, String, Range<usize>);

/// Whether `command` is one of these.
pub(super) fn edits(command: Command) -> bool {
    use Command::*;
    matches!(
        command,
        Cut | DeleteWordLeft
            | DeleteWordRight
            | DeleteToLineStart
            | DeleteToLineEnd
            | DeleteLine
            | DuplicateLine
            | InsertLineAbove
            | InsertLineBelow
            | MoveLineUp
            | MoveLineDown
            | Indent
            | Outdent
    )
}

impl Window {
    /// Does `command` on the file in front. None where it isn't one of these, or no file is.
    pub(super) fn edit_command(&mut self, replica: &Replica, command: Command) -> Option<Vec<Out>> {
        let id = self.file().filter(|_| edits(command))?;
        if self.preview_tab(id) {
            return None;
        }
        if command == Command::Cut {
            return Some(self.cut(replica));
        }
        let toward = match command {
            Command::DeleteWordLeft => Some(Direction::WordLeft),
            Command::DeleteWordRight => Some(Direction::WordRight),
            Command::DeleteToLineStart => Some(Direction::LineStart),
            Command::DeleteToLineEnd => Some(Direction::LineEnd),
            _ => None,
        };
        let on_page = self.page_in_use(replica).is_some();
        if let Some(direction) = toward
            && self.tracking(replica)
        {
            // What's deleted stays as a suggestion, which the server writes: it's chosen here
            // and deleted as Backspace deletes a selection.
            if self.panes[self.focus].selection().is_none() {
                let reach = Command::Move(direction, true);
                if on_page {
                    self.page_command(replica, reach);
                } else {
                    self.reach(replica, direction);
                }
            }
            if self.blocked || self.panes[self.focus].selection().is_none() {
                return Some(Vec::new());
            }
            return Some(self.caret_step(replica, CaretStep::Delete { forward: false }));
        }
        if on_page {
            return self.page_command(replica, command);
        }
        if command == Command::Indent {
            let unit = self.level(replica).unit();
            return Some(self.type_text(replica, &unit, false));
        }
        if let Some(direction) = toward {
            let Some(doc) = self.shown(replica, id).filter(|doc| doc.known) else {
                self.blocked = true;
                return Some(Vec::new());
            };
            let caret = self.panes[self.focus].view().caret;
            let to = super::moves::far(&doc, caret, direction);
            return Some(self.edit(replica, false, |doc, from, end| {
                if from < end {
                    return Some((from, end, String::new()));
                }
                let to = doc.byte_at(to.0, to.1)?;
                (to != from).then(|| (to.min(from), to.max(from), String::new()))
            }));
        }
        let (line, column) = self.panes[self.focus].view().caret;
        if command == Command::Outdent {
            return Some(self.outdent(replica, line));
        }
        Some(
            self.edit_placing(replica, false, |doc, from, to| match command {
                Command::DeleteLine => delete_line(doc, from, to),
                Command::DuplicateLine => duplicate_line(doc, from, to, doc.byte_at(line, column)?),
                Command::MoveLineUp => move_line(doc, from, to, doc.byte_at(line, column)?, true),
                Command::MoveLineDown => {
                    move_line(doc, from, to, doc.byte_at(line, column)?, false)
                }
                Command::InsertLineAbove => insert_line(doc, from, to, true),
                Command::InsertLineBelow => insert_line(doc, from, to, false),
                _ => None,
            }),
        )
    }

    /// What's selected goes on the clipboard and out of the file; with nothing selected, as on
    /// frames, nothing does.
    fn cut(&mut self, replica: &Replica) -> Vec<Out> {
        if self.panes[self.focus].selection().is_none() {
            return Vec::new();
        }
        let Some(copied) = self.copy(replica) else {
            // Its lines aren't all here: deleted now, what's being copied would be gone first.
            self.said = Some("Copying what isn't on screen. Press Delete once it's copied".into());
            return Vec::new();
        };
        let mut out = vec![copied];
        out.extend(if self.tracking(replica) {
            self.caret_step(replica, CaretStep::Delete { forward: false })
        } else {
            self.edit(replica, false, |_, from, to| {
                (from < to).then(|| (from, to, String::new()))
            })
        });
        out
    }

    /// The caret's line starts one indent nearer, and what's selected stays selected.
    fn outdent(&mut self, replica: &Replica, line: u32) -> Vec<Out> {
        let view = self.panes[self.focus].view();
        let (caret, anchor) = (view.caret, view.anchor);
        let mut taken = 0;
        let most = self.level(replica).size;
        let out = self.edit_placing(replica, false, |doc, _, _| {
            let text = doc.line(line)?;
            taken = if text.starts_with('\t') {
                1
            } else {
                text.bytes().take(most).take_while(|b| *b == b' ').count()
            };
            let start = doc.line_start(line)?;
            (taken > 0).then(|| (start, start + taken as u64, String::new(), 0..0))
        });
        if taken > 0 {
            let moved = |(at, column): (u32, _)| match at == line {
                true => (at, usize::saturating_sub(column, taken)),
                false => (at, column),
            };
            let pane = &mut self.panes[self.focus];
            pane.place(moved(anchor.unwrap_or(caret)), false);
            if anchor.is_some() {
                pane.place(moved(caret), true);
            }
        }
        out
    }

    /// Selects from the caret to where `direction` goes.
    fn reach(&mut self, replica: &Replica, direction: Direction) {
        let doc = self.file().and_then(|id| self.shown(replica, id));
        let Some(doc) = doc.filter(|doc| doc.known) else {
            self.blocked = true;
            return;
        };
        let pane = &mut self.panes[self.focus];
        let to = super::moves::far(&doc, pane.view().caret, direction);
        pane.place(to, true);
    }
}

/// The lines a selection is on, and the bytes from the first's start to the last's end.
fn lines(doc: &Doc, from: u64, to: u64) -> Option<(u32, u32, u64, u64)> {
    let (first, last) = (doc.position_of(from)?.0, doc.position_of(to)?.0);
    let end = doc.line_start(last)? + doc.line(last)?.len() as u64;
    Some((first, last, doc.line_start(first)?, end))
}

fn delete_line(doc: &Doc, from: u64, to: u64) -> Option<Made> {
    let (first, last, start, end) = lines(doc, from, to)?;
    if last + 1 < doc.head.lines {
        return Some((start, doc.line_start(last + 1)?, String::new(), 0..0));
    }
    // The last line, with no end of its own, takes the one before it instead.
    let Some(above) = first.checked_sub(1) else {
        return Some((start, end, String::new(), 0..0));
    };
    // The caret goes to the start of the line above, so that line is put back whole.
    let text = doc.line(above)?;
    Some((doc.line_start(above)?, end, text.to_string(), 0..0))
}

fn duplicate_line(doc: &Doc, from: u64, to: u64, head: u64) -> Option<Made> {
    let (_, _, start, end) = lines(doc, from, to)?;
    let copy = format!("{}{}", doc.line_end(), doc.text(start, end)?);
    let caret = copy.len() - (end - head.min(end)) as usize;
    Some((end, end, copy, caret..caret))
}

fn move_line(doc: &Doc, from: u64, to: u64, head: u64, up: bool) -> Option<Made> {
    let (first, last, start, end) = lines(doc, from, to)?;
    let count = doc.head.lines;
    let block = doc.text(start, end)?;
    // Where the caret is in what moves.
    let caret = (head.min(end) - start) as usize;
    if up {
        let other = first.checked_sub(1)?;
        let above = doc.line_start(other)?;
        let text = doc.line(other)?;
        let between = doc.text(above + text.len() as u64, start)?;
        return Some((above, end, format!("{block}{between}{text}"), caret..caret));
    }
    let other = last + 1;
    // The empty line after the last line's end isn't one to move past.
    let text = (other < count).then(|| doc.line(other))??;
    if other + 1 == count && text.is_empty() {
        return None;
    }
    let below = doc.line_start(other)?;
    let between = doc.text(end, below)?;
    let caret = text.len() + between.len() + caret;
    let made = format!("{text}{between}{block}");
    Some((start, below + text.len() as u64, made, caret..caret))
}

fn insert_line(doc: &Doc, from: u64, to: u64, above: bool) -> Option<Made> {
    let (first, last, start, end) = lines(doc, from, to)?;
    let line = doc.line(if above { first } else { last })?;
    let indent: String = (line.chars())
        .take_while(|c| matches!(c, ' ' | '\t'))
        .collect();
    let brk = doc.line_end();
    Some(if above {
        let caret = indent.len();
        (start, start, format!("{indent}{brk}"), caret..caret)
    } else {
        let made = format!("{brk}{indent}");
        let caret = made.len();
        (end, end, made, caret..caret)
    })
}
