//! What a pane has folded away. The server says where code folds (`Change::Folds`); which of it
//! is folded is each pane's own, since folding changes nothing of the file.

use std::rc::Rc;

use cellix_input::Command;
use cellix_wire::state::{Fold, Lines};

use super::Window;
use crate::state::replica::{Doc, Replica};

/// Lines folded away, by the rows they leave: one for each line not in a fold, before any
/// wraps.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Hidden(Vec<Region>);

/// Lines `start + 1..=end` are hidden, with `before` hidden above them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Region {
    start: u32,
    end: u32,
    before: u32,
}

impl Hidden {
    pub const NONE: Self = Self(Vec::new());

    /// `regions` by where they start, the longest first. One that starts inside another is
    /// hidden with it.
    fn new(regions: impl Iterator<Item = (u32, u32)>) -> Self {
        let mut out: Vec<Region> = Vec::new();
        for (start, end) in regions {
            let before = match out.last() {
                Some(last) if start <= last.end => continue,
                Some(last) => last.before + last.end - last.start,
                None => 0,
            };
            out.push(Region { start, end, before });
        }
        Self(out)
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The row of `line`: its fold's, where it's hidden.
    pub fn row(&self, line: u32) -> u32 {
        let n = self.0.partition_point(|r| r.start < line);
        match n.checked_sub(1).map(|n| self.0[n]) {
            Some(r) if line <= r.end => r.start - r.before,
            Some(r) => line - r.before - (r.end - r.start),
            None => line,
        }
    }

    /// The line row `row` shows.
    pub fn line(&self, row: u32) -> u32 {
        let n = self.0.partition_point(|r| r.start - r.before < row);
        n.checked_sub(1).map_or(row, |n| {
            let r = self.0[n];
            row.saturating_add(r.before + r.end - r.start)
        })
    }

    /// The rows `lines` lines take.
    pub fn rows(&self, lines: u32) -> u32 {
        let hidden = self.0.last().map_or(0, |r| r.before + r.end - r.start);
        lines.saturating_sub(hidden)
    }

    /// The fold `line` is hidden in, by its header and last line.
    pub fn around(&self, line: u32) -> Option<(u32, u32)> {
        let n = self.0.partition_point(|r| r.start < line);
        let r = self.0[n.checked_sub(1)?];
        (line <= r.end).then_some((r.start, r.end))
    }

    /// The last line of the fold headed by `line`.
    pub fn end(&self, line: u32) -> Option<u32> {
        let n = self.0.binary_search_by_key(&line, |r| r.start).ok()?;
        Some(self.0[n].end)
    }

    /// The lines that `rows` show, with the last of each fold among them, whose closing bracket
    /// shows after its header.
    pub fn lines(&self, rows: Lines) -> Vec<Lines> {
        let (mut out, mut at) = (Vec::new(), self.line(rows.start));
        // The line after the last row's own.
        let end = match rows.end.checked_sub(1) {
            Some(last) if rows.start < rows.end => self.line(last) + 1,
            _ => at,
        };
        let from = self.0.partition_point(|r| r.start < at);
        for r in self.0[from..].iter().take_while(|r| r.start < end) {
            out.push(Lines::new(at, r.start + 1));
            out.push(Lines::new(r.end, r.end + 1));
            at = r.end + 1;
        }
        if at < end || out.is_empty() {
            out.push(Lines::new(at, end));
        }
        out
    }
}

/// What a pane has folded in one document: each fold by its header's line and what that says
/// (`Fold::key`), so it follows its line through edits.
#[derive(Clone, Debug, Default)]
pub(super) struct Folded {
    headers: Vec<(u32, u32)>,
    /// The document's length and regions when `headers` last followed them.
    lines: u32,
    seen: Option<Rc<[Fold]>>,
    pub hidden: Hidden,
}

impl Folded {
    /// Keeps each fold on its header after an edit: where it was, else where the change in
    /// length puts it, else near there. One whose region is gone hides nothing until it's back,
    /// as while a bracket is typed again.
    pub fn follow(&mut self, doc: &Doc) {
        if self.headers.is_empty() {
            self.hidden = Hidden::default();
            return;
        }
        if (self.seen.as_ref()).is_some_and(|seen| Rc::ptr_eq(seen, &doc.folds)) {
            return;
        }
        // Its regions haven't come yet.
        if doc.folds.is_empty() {
            self.hidden = Hidden::default();
            self.seen = None;
            return;
        }
        let moved = i64::from(doc.head.lines) - i64::from(self.lines);
        let reach = moved.unsigned_abs() + 2;
        for (line, key) in &mut self.headers {
            let shifted = (i64::from(*line) + moved).max(0) as u32;
            let near = (doc.folds.iter())
                .filter(|f| f.key == *key)
                .map(|f| {
                    (
                        f.start != *line,
                        u64::from(f.start.abs_diff(shifted)),
                        f.start,
                    )
                })
                .filter(|(other, far, _)| !other || *far <= reach)
                .min();
            *line = near.map_or(shifted, |(.., start)| start);
        }
        self.settle(doc);
    }

    /// Works out what's hidden from the headers.
    fn settle(&mut self, doc: &Doc) {
        self.headers.sort_unstable();
        self.headers.dedup();
        self.lines = doc.head.lines;
        self.seen = Some(doc.folds.clone());
        let folds = (self.headers.iter()).filter_map(|(line, key)| {
            let fold = region(doc, *line).filter(|f| f.key == *key)?;
            Some((fold.start, fold.end.min(doc.head.lines.saturating_sub(1))))
        });
        self.hidden = Hidden::new(folds.filter(|(start, end)| start < end));
    }

    /// Whether the region `line` heads is folded.
    pub fn holds(&self, line: u32) -> bool {
        self.headers.iter().any(|(l, _)| *l == line)
    }

    pub fn fold(&mut self, doc: &Doc, lines: impl Iterator<Item = u32>) {
        for line in lines {
            if let Some(fold) = region(doc, line).filter(|_| !self.holds(line)) {
                self.headers.push((line, fold.key));
            }
        }
        self.settle(doc);
    }

    /// Opens every fold that hides something and whose header and last line pass `which`.
    pub fn open(&mut self, doc: &Doc, which: impl Fn(u32, u32) -> bool) {
        self.headers
            .retain(|(line, _)| region(doc, *line).is_none_or(|f| !which(f.start, f.end)));
        self.settle(doc);
    }
}

/// The region `line` heads, the longest where there are several.
pub(super) fn region(doc: &Doc, line: u32) -> Option<&Fold> {
    let at = doc.folds.partition_point(|f| f.start < line);
    (doc.folds[at..].iter())
        .take_while(|f| f.start == line)
        .max_by_key(|f| f.end)
}

pub(super) fn command(command: Command) -> bool {
    use Command::*;
    matches!(command, Fold | Unfold | FoldAll | UnfoldAll)
}

impl Window {
    /// The code in front, as the person sees it: none of a page, which folds nothing.
    fn code(&self, replica: &Replica) -> Option<Doc> {
        let id = self.file().filter(|_| !self.on_page(self.focus))?;
        self.shown(replica, id).filter(|doc| doc.known)
    }

    /// Whether the code in front folds anywhere, and whether any of it is folded.
    pub(super) fn can_fold(&self, replica: &Replica) -> (bool, bool) {
        self.code(replica).map_or((false, false), |doc| {
            let folded = !self.panes[self.focus].hidden().is_empty();
            (!doc.folds.is_empty(), folded)
        })
    }

    /// Folds or opens the region `line` heads in a pane, where a press on it landed.
    pub(super) fn toggle_fold(&mut self, replica: &Replica, pane: usize, line: u32) {
        let id = self.panes[pane].doc;
        if let Some(doc) = id.and_then(|id| self.shown(replica, id)) {
            self.panes[pane].toggle_fold(&doc, line);
        }
    }

    /// The fold commands: the region at the caret, or all of them.
    pub(super) fn run_fold(&mut self, replica: &Replica, command: Command) {
        let doc = self.code(replica).filter(|doc| !doc.folds.is_empty());
        let Some(doc) = doc else {
            self.said = Some("Nothing folds here".into());
            return;
        };
        let pane = &mut self.panes[self.focus];
        let line = pane.view().caret.0;
        match command {
            Command::Fold => {
                // The region this line heads, or else the innermost one around it.
                let open = |f: &&Fold| !pane.folds_at(f.start);
                let mut heads = doc.folds.iter().filter(|f| f.start == line);
                let around = (doc.folds.iter())
                    .filter(|f| f.start < line && line <= f.end)
                    .filter(open)
                    .max_by_key(|f| f.start);
                if let Some(fold) = heads.find(open).or(around) {
                    pane.fold(&doc, std::iter::once(fold.start));
                }
            }
            Command::Unfold if pane.hidden().end(line).is_some() => {
                pane.unfold(&doc, |start, _| start == line);
            }
            Command::Unfold => pane.unfold(&doc, |start, end| start < line && line <= end),
            Command::FoldAll => pane.fold(&doc, doc.folds.iter().map(|f| f.start)),
            _ => pane.unfold(&doc, |_, _| true),
        }
        pane.show_caret();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_and_lines_agree_around_folds() {
        // Lines 2 to 4 and 7 to 8 of ten are hidden; 3 to 4 inside the first.
        let hidden = Hidden::new([(1, 4), (2, 4), (6, 8)].into_iter());
        let shown = [0, 1, 5, 6, 9];
        assert_eq!(hidden.rows(10), shown.len() as u32);
        for (row, line) in shown.into_iter().enumerate() {
            assert_eq!(hidden.line(row as u32), line);
            assert_eq!(hidden.row(line), row as u32);
        }
        assert_eq!((hidden.row(3), hidden.row(8)), (1, 3), "its header's");
        assert_eq!(hidden.around(4), Some((1, 4)));
        assert_eq!((hidden.around(1), hidden.around(5)), (None, None));
        let lines = |a, b| hidden.lines(Lines::new(a, b));
        let of = |ranges: &[(u32, u32)]| {
            (ranges.iter())
                .map(|(a, b)| Lines::new(*a, *b))
                .collect::<Vec<_>>()
        };
        assert_eq!(lines(0, 5), of(&[(0, 2), (4, 5), (5, 7), (8, 9), (9, 10)]));
        assert_eq!(
            lines(0, 2),
            of(&[(0, 2), (4, 5)]),
            "the closing bracket too"
        );
        assert_eq!(lines(2, 3), of(&[(5, 6)]));
        assert_eq!(
            Hidden::default().lines(Lines::new(3, 9)),
            of(&[(3, 9)]),
            "with nothing folded, as they are"
        );
    }
}
