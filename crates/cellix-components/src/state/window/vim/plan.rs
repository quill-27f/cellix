//! Run one complete built-in command on the lines it touches. Start with just the
//! selection. At an artificial edge retry with more lines, never treating a gap as EOF.
//! The real pane, register and prediction don't change until the entire command fits.

use cellix_core::{Rope, Selection, Selections};
use cellix_input::{Command, Direction};
use cellix_wire::state::Lines;

use super::super::{Doc, DocView, Place, typing};
use crate::field::motion;

const MOST_BYTES: usize = 4 << 20;
pub(super) const MOST_LINES: usize = 65536;

pub(super) enum Need {
    Lines(Lines),
    TooLarge,
}

pub(super) struct Plan {
    pub selection: (Place, Place),
    pub goal: Option<usize>,
    pub copy: Option<String>,
    pub edit: Option<(u64, u64, String)>,
}

struct Trial {
    rope: Rope,
    selections: Selections,
    // Prefix and suffix left untouched, in bytes. In repeated text a diff of the
    // result could put an edit on the wrong side of another window's insertion.
    prefix: usize,
    suffix: usize,
    copy: Option<String>,
    unit: String,
    first: bool,
    last: bool,
}

enum Edge {
    Before,
    After(usize),
    TooLarge,
}

impl Trial {
    fn step(&mut self, direction: Direction, extend: bool) -> Result<(), Edge> {
        use Direction::*;
        let s = self.selections.primary();
        let line = self.rope.char_to_line(s.head);
        let collapse = !extend && !s.is_empty();
        if !self.first
            && match direction {
                Left if !collapse => s.head == 0,
                Up => line == 0,
                Top => true,
                _ => false,
            }
        {
            return Err(Edge::Before);
        }
        if !self.last
            && match direction {
                Right if !collapse => s.head == self.rope.len_chars(),
                Down => line + 1 == self.rope.len_lines(),
                Bottom => true,
                _ => false,
            }
        {
            return Err(Edge::After(1));
        }
        self.selections
            .apply_motion(&self.rope, motion(direction, 1), extend);
        let at = self.selections.primary().head;
        if !self.first && direction == WordLeft && at == 0 {
            return Err(Edge::Before);
        }
        if !self.last && direction == WordRight && at == self.rope.len_chars() {
            return Err(Edge::After(1));
        }
        Ok(())
    }

    fn replace(&mut self, text: &str) -> Result<(), Edge> {
        let s = self.selections.primary();
        let (start, end) = (s.start(), s.end());
        if start == end && text.is_empty() {
            return Ok(());
        }
        let prefix = self.rope.char_to_byte(start);
        let suffix = self.rope.len_bytes() - self.rope.char_to_byte(end);
        if prefix + suffix + text.len() > MOST_BYTES {
            return Err(Edge::TooLarge);
        }
        self.prefix = self.prefix.min(prefix);
        self.suffix = self.suffix.min(suffix);
        self.rope.remove(start..end);
        self.rope.insert(start, text);
        self.selections
            .set_single(Selection::cursor(start + text.chars().count()));
        Ok(())
    }

    fn run(
        &mut self,
        commands: &[Command],
        register: &str,
        eol: &str,
        pairs: bool,
    ) -> Result<(), Edge> {
        use Command::*;
        for &command in commands {
            let s = self.selections.primary();
            match command {
                Move(direction, extend) => self.step(direction, extend)?,
                Cancel => self.selections.set_single(Selection::cursor(s.head)),
                SelectLines(n) => {
                    let line = self.rope.char_to_line(s.head);
                    let end = line + n;
                    if end >= self.rope.len_lines() && !self.last {
                        return Err(Edge::After(end + 1 - self.rope.len_lines()));
                    }
                    self.selections.set_single(Selection {
                        anchor: self.rope.line_to_char(line),
                        head: self.rope.line_to_char(end.min(self.rope.len_lines())),
                        goal: None,
                    });
                }
                Copy | Cut => {
                    if !s.is_empty() {
                        self.copy = Some(self.rope.slice(s.start()..s.end()).to_string());
                    }
                    if command == Cut {
                        self.replace("")?;
                    }
                }
                DeleteForward | DeleteToLineEnd => {
                    if s.is_empty() {
                        self.step(
                            if command == DeleteForward {
                                Direction::Right
                            } else {
                                Direction::LineEnd
                            },
                            true,
                        )?;
                    }
                    self.replace("")?;
                }
                PasteLine => {
                    if register.ends_with('\n') {
                        self.step(Direction::Down, false)?;
                        self.step(Direction::LineColumnZero, false)?;
                    } else {
                        self.step(Direction::Right, false)?;
                    }
                    self.replace(register)?;
                }
                // r runs Type after deleting, with the same automatic pairs
                // and step over a closer as an ordinary keystroke.
                Type(c) if pairs => {
                    let after = self.rope.get_char(s.head);
                    let before = s.head.checked_sub(1).and_then(|i| self.rope.get_char(i));
                    if typing::CLOSING.contains(&c) && after == Some(c) {
                        self.step(Direction::Right, false)?;
                    } else if let Some(close) = typing::closing(c)
                        && !after.is_some_and(cellix_core::is_word)
                        && (c != close || !before.is_some_and(cellix_core::is_word))
                    {
                        self.replace(&format!("{c}{close}"))?;
                        self.step(Direction::Left, false)?;
                    } else {
                        self.replace(&c.to_string())?;
                    }
                }
                Type(c) => self.replace(&c.to_string())?,
                Newline => {
                    // o and O only ever split at the end or column zero.
                    let line = self.rope.line(self.rope.char_to_line(s.head));
                    let indent: String = line
                        .chars()
                        .take_while(|c| matches!(c, ' ' | '\t'))
                        .collect();
                    let opens = s.head > 0 && matches!(self.rope.char(s.head - 1), '{' | '(' | '[');
                    let extra = if opens { &*self.unit } else { "" };
                    self.replace(&format!("{eol}{indent}{extra}"))?;
                }
                _ => unreachable!("only built-in Vim editing commands"),
            }
        }
        Ok(())
    }

    fn finish(self, first: u32, start: u64, end: u64) -> Plan {
        let place = |at| {
            let line = self.rope.char_to_line(at);
            (first + line as u32, at - self.rope.line_to_char(line))
        };
        let s = self.selections.primary();
        let edit = (self.prefix != usize::MAX).then(|| {
            let insert = self
                .rope
                .byte_slice(self.prefix..self.rope.len_bytes() - self.suffix);
            (
                start + self.prefix as u64,
                end - self.suffix as u64,
                insert.to_string(),
            )
        });
        Plan {
            selection: (place(s.anchor), place(s.head)),
            goal: s.goal,
            copy: self.copy,
            edit,
        }
    }
}

fn bounds(doc: &Doc, lo: u32, hi: u32) -> Result<(u64, u64), Need> {
    let last = doc.head.lines.saturating_sub(1);
    let span = hi - lo + 1;
    if span as usize > MOST_LINES || hi > last {
        return Err(Need::TooLarge);
    }
    // A count of lines doesn't bound the amount of text between them.
    // On a large file ask for a missing endpoint first, then the interior
    // only if the byte distance really fits this command.
    if doc.head.bytes > MOST_BYTES as u64 {
        for endpoint in [lo, hi] {
            if doc.line(endpoint).is_none() {
                return Err(Need::Lines(Lines::new(
                    endpoint.saturating_sub(1),
                    endpoint + 1,
                )));
            }
        }
    }
    let missing = || Need::Lines(Lines::new(lo.saturating_sub(1), hi + 1));
    let start = doc.line_start(lo).ok_or_else(missing)?;
    let end =
        doc.line_start(hi).ok_or_else(missing)? + doc.line(hi).ok_or_else(missing)?.len() as u64;
    if end - start > MOST_BYTES as u64 {
        return Err(Need::TooLarge);
    }
    Ok((start, end))
}

/// A missing line may add rows anywhere along the way. Only commit the
/// motion after the pane knows the breaks on the entire path.
pub(super) fn vertical(
    doc: &Doc,
    rows: &super::super::wrapped::Wrapped,
    from: Place,
    by: i64,
    goal: &mut Option<usize>,
) -> Result<Place, Need> {
    let at = i64::from(rows.index(from)) + by;
    let last = rows.total(doc.head.lines).saturating_sub(1);
    let target = rows.row(at.clamp(0, i64::from(last)) as u32);
    let lo = from.0.min(target.line);
    let hi = from.0.max(target.line);
    bounds(doc, lo, hi)?;
    let span = Lines::new(lo, hi + 1);
    if !doc.missing(span).is_empty() {
        return Err(Need::Lines(span));
    }
    Ok(if at < 0 {
        (0, 0)
    } else if at > i64::from(last) {
        (
            target.line,
            doc.line(target.line)
                .ok_or(Need::Lines(span))?
                .chars()
                .count(),
        )
    } else {
        rows.at_column(doc, from, target, goal)
    })
}

pub(super) fn plan(
    doc: &Doc,
    view: DocView,
    goal: Option<usize>,
    commands: &[Command],
    register: &str,
    pairs: bool,
    level: typing::Level,
) -> Result<Plan, Need> {
    let head = view.caret;
    let anchor = view.anchor.unwrap_or(head);
    let last = doc.head.lines.saturating_sub(1);
    let mut lo = anchor.0.min(head.0);
    let mut hi = anchor.0.max(head.0);
    // An operator reaching EOF names the entire span up front. Decide
    // whether it fits before asking for any of the intervening lines.
    if commands.contains(&Command::Move(Direction::Bottom, true)) {
        hi = last;
    }
    loop {
        let (start, end) = bounds(doc, lo, hi)?;
        let span = hi - lo + 1;
        let missing = || Need::Lines(Lines::new(lo.saturating_sub(1), hi + 1));
        let text = doc.text(start, end).ok_or_else(missing)?;
        let rope = Rope::from_str(&text);
        let index = |(line, column): Place| {
            let local = (line - lo) as usize;
            let len = doc.line(line).ok_or_else(missing)?.chars().count();
            Ok(rope.line_to_char(local) + column.min(len))
        };
        let selection = Selection {
            anchor: index(anchor)?,
            head: index(head)?,
            goal,
        };
        let mut trial = Trial {
            rope,
            selections: Selections::single(selection),
            prefix: usize::MAX,
            suffix: usize::MAX,
            copy: None,
            unit: level.unit(),
            first: lo == 0,
            last: hi == last,
        };
        match trial.run(commands, register, doc.line_end(), pairs) {
            Ok(()) => return Ok(trial.finish(lo, start, end)),
            Err(Edge::Before) => lo = lo.saturating_sub(span),
            Err(Edge::After(n)) => hi = last.min(hi.saturating_add(span.max(n as u32))),
            Err(Edge::TooLarge) => return Err(Need::TooLarge),
        }
    }
}
