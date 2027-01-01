//! Visual rows of files, plans and remote documents. Only continuation rows of lines already
//! held need entries. A missing line still has one row, so watches, edits
//! and a saved scroll position always name places in the original file.
use super::folds::Hidden;
use super::pane::{DocView, Place};
use crate::code_rows::{cells, wrap_line};
use crate::state::replica::Doc;
use cellix_wire::Key;
use cellix_wire::state::{Lines, ObjectId};
use unicode_segmentation::UnicodeSegmentation;

pub(super) const TAB: usize = 4;

#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Row {
    pub line: u32,
    pub start: usize,
    pub byte: usize,
    pub indent: u16,
    pub column: usize,
    pub end: usize,
}

impl Row {
    pub fn last(self) -> usize {
        self.end.saturating_sub(1)
    }
    fn position(self, doc: &Doc, target: usize, tab: usize) -> usize {
        let Some(text) = doc.line(self.line).and_then(|s| s.get(self.byte..)) else {
            return self.start;
        };
        let mut x = self.indent as usize;
        let mut column = self.column;
        let mut at = self.start;
        for glyph in text.graphemes(true) {
            if at >= self.end {
                break;
            }
            let width = cells(glyph, column, tab);
            if x + width > target {
                break;
            }
            column += width;
            x += width;
            at += glyph.chars().count();
        }
        at.min(self.last())
    }

    pub(super) fn x(self, doc: &Doc, at: usize, tab: usize) -> usize {
        let text = doc
            .line(self.line)
            .and_then(|s| s.get(self.byte..))
            .unwrap_or_default();
        let mut column = self.column;
        let mut pos = self.start;
        for g in text.graphemes(true) {
            pos += g.chars().count();
            if pos > at {
                break;
            }
            column += cells(g, column, tab);
        }
        self.indent as usize + column - self.column
    }
}

#[derive(Debug, Default)]
pub(super) struct Wrapped {
    // (visual row number, continuation)
    extra: Vec<(u32, Row)>,
    /// Lines folded away, which take no row.
    hidden: Hidden,
    pub reveal: bool,
    goal: Option<usize>,
    /// Predicted text can change without advancing the server revision.
    pub stable: bool,
    tab: usize,
    laid: Option<(ObjectId, u64, u16, Vec<Lines>)>,
}

impl Wrapped {
    pub fn lay_out(
        &mut self,
        (id, doc): (ObjectId, &Doc),
        width: u16,
        tab: usize,
        hidden: &Hidden,
    ) {
        let held = doc.held();
        if self.stable
            && self.tab == tab
            && self.hidden == *hidden
            && self
                .laid
                .as_ref()
                .is_some_and(|(file, revision, room, ranges)| {
                    *file == id
                        && *revision == doc.head.revision
                        && *room == width
                        && *ranges == held
                })
        {
            return;
        }
        self.tab = tab;
        self.hidden.clone_from(hidden);
        self.laid = self
            .stable
            .then(|| (id, doc.head.revision, width, held.clone()));
        self.extra.clear();
        let width = usize::from(width.saturating_sub(1).max(1));
        let mut rows = Vec::new();
        for range in held {
            for line in range.start..range.end {
                let Some(text) = doc.line(line) else { continue };
                if hidden.around(line).is_some() {
                    continue;
                }
                if text.len() <= width && !text.contains('\t') {
                    continue;
                }
                rows.clear();
                wrap_line(text, line as usize, width, tab, &mut rows);
                let mut glyphs = text.graphemes(true);
                let (mut column, mut byte, mut at) = (0, 0, 0);
                for part in rows.iter().skip(1) {
                    while at < part.start {
                        let glyph = glyphs.next().expect("a break within the line");
                        column += cells(glyph, column, tab);
                        byte += glyph.len();
                        at += glyph.chars().count();
                    }
                    self.extra.push((
                        hidden.row(line) + self.extra.len() as u32 + 1,
                        Row {
                            line,
                            byte,
                            column,
                            start: part.start,
                            end: part.end,
                            indent: part.indent,
                        },
                    ));
                }
            }
        }
    }

    pub fn total(&self, lines: u32) -> u32 {
        let rows = self.hidden.rows(lines);
        rows.saturating_add(self.extra.len() as u32)
    }
    pub fn index(&self, place: Place) -> u32 {
        let row = self.hidden.row(place.0);
        row.saturating_add(
            self.extra
                .partition_point(|(_, r)| (r.line, r.start) <= place) as u32,
        )
    }

    pub fn row(&self, visual: u32) -> Row {
        let n = self.extra.partition_point(|(i, _)| *i <= visual);
        if n > 0 && self.extra[n - 1].0 == visual {
            return self.extra[n - 1].1;
        }
        let line = self.hidden.line(visual - n as u32);
        let end = self
            .extra
            .get(n)
            .filter(|(_, r)| r.line == line)
            .map_or(usize::MAX, |(_, r)| r.start);
        Row {
            line,
            end,
            ..Row::default()
        }
    }

    pub fn first(&self, view: DocView) -> u32 {
        self.index((view.top, view.top_column))
    }
    pub fn set_top(&self, view: &mut DocView, visual: u32) {
        let row = self.row(visual);
        view.top = row.line;
        view.top_column = row.start;
    }

    pub fn align(&mut self, view: &mut DocView, lines: u32, height: u32) {
        let mut first = self.first(*view);
        if std::mem::take(&mut self.reveal) {
            let here = self.index(view.caret);
            first = first.clamp(here.saturating_sub(height - 1), here);
        }
        self.set_top(view, first.min(self.total(lines).saturating_sub(height)));
    }

    pub fn reset_goal(&mut self) {
        self.goal = None;
    }

    pub fn vertical(&self, doc: &Doc, index: u32, key: Key) -> Row {
        self.row(if key == Key::Up {
            index.saturating_sub(1)
        } else {
            (index + 1).min(self.total(doc.head.lines).saturating_sub(1))
        })
    }

    /// The column is measured on screen, including continuation indents.
    /// Keep it even when a short intermediate row cannot reach it.
    pub fn at_column(
        &self,
        doc: &Doc,
        from: Place,
        target: Row,
        goal: &mut Option<usize>,
    ) -> Place {
        let x = *goal.get_or_insert_with(|| self.row(self.index(from)).x(doc, from.1, self.tab));
        (target.line, target.position(doc, x, self.tab))
    }

    /// Where a page's key goes from `from`, `by` giving the row of all there are.
    pub fn leap(&mut self, doc: &Doc, from: Place, by: impl Fn(u32, u32) -> u32) -> Place {
        let target = self.row(by(self.index(from), self.total(doc.head.lines)));
        if doc.line(target.line).is_none() {
            return (target.line, target.start);
        }
        let mut goal = self.goal;
        let to = self.at_column(doc, from, target, &mut goal);
        self.goal = goal;
        to
    }

    pub fn step(&mut self, doc: &Doc, from: Place, key: Key) -> Option<Place> {
        let index = self.index(from);
        let row = self.row(index);
        if matches!(key, Key::Up | Key::Down) {
            let target = self.vertical(doc, index, key);
            let mut goal = self.goal;
            let to = self.at_column(doc, from, target, &mut goal);
            self.goal = goal;
            return Some(to);
        }
        self.reset_goal();
        match key {
            Key::Home if from.1 > row.start => Some((from.0, row.start)),
            Key::End if row.end != usize::MAX && from.1 < row.last() => Some((from.0, row.last())),
            _ => None,
        }
    }
}
