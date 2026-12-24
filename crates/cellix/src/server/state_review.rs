//! Review on the state route (#134): a window that reads diff pages is sent the file its view's
//! own Review shows as a page, its head first, then the rows it watches by ranges at the head's
//! revision. Each window has its own page, numbered as documents are, whose rows keep their
//! identities while they're unchanged and never reuse one.
//!
//! A change to the rows goes as edits from the revision the window holds, before any rows at
//! the revision they make: the rows before the first that changed stay, and the rest are cut
//! and added again, or, where that's more than a window would watch, everything held goes and
//! the window watches again. Every edit since the window's head went to it, in order, so a
//! watch naming an older revision is one sent before those edits came: it's answered by
//! nothing, and the window watches again once it has them. A change only to what the head
//! says of the hunks goes as the head, at the same revision.

use cellix_wire::page::{Edit, Edits, Fill, Head, RowId};
use cellix_wire::review::{DiffHead, Row, Side};
use cellix_wire::state::{Change, Lines, Object, ObjectId, Watch};

use crate::App;

/// The most rows sent added at a page's end, past which it's sent as gone instead and the
/// window asks for what it shows.
const APPEND_MOST: usize = 256;
/// The most rows one batch carries of a page; the rest of what's owed goes in the next. So
/// does what's past the batch's bytes, which rows share with the documents' lines
/// (`BATCH_TEXT_MOST`).
const ROWS_MOST: u32 = 512;

/// About the bytes a row takes in a message: its text and its marks.
fn cost(row: &Row) -> usize {
    match row {
        Row::Header(_) => 16,
        Row::Line { left, right, .. } => {
            let side = |s: &Side| 48 + s.text.len() + 12 * s.changed.len();
            48 + left.as_ref().map_or(0, side) + right.as_ref().map_or(0, side)
        }
    }
}

/// The parts of `need` within `ranges`.
fn within(need: &[Lines], ranges: &[Lines]) -> Vec<Lines> {
    (need.iter())
        .flat_map(|n| {
            (ranges.iter()).filter_map(|r| {
                let (start, end) = (n.start.max(r.start), n.end.min(r.end));
                (start < end).then(|| Lines::new(start, end))
            })
        })
        .collect()
}

/// What one window was sent of the diff page its view's Review shows.
#[derive(Debug)]
struct Sent {
    id: ObjectId,
    revision: u64,
    head: DiffHead,
    rows: Vec<(RowId, Row)>,
    /// The next row identity.
    next: RowId,
    /// The window's newest watch: its generation, what it looks at and what's owed.
    generation: u32,
    ranges: Vec<Lines>,
    need: Vec<Lines>,
    /// The batch of the window's last snapshot, which its rows name (`Fill::reset`).
    reset: u64,
}

impl Sent {
    fn head(&self) -> Head<DiffHead> {
        Head {
            id: self.id,
            revision: self.revision,
            rows: self.rows.len() as u32,
            of: self.head.clone(),
        }
    }

    /// The rows of `ranges` at the revision held, as fills for the newest watch: each range
    /// its own, while the batch's `budget` of bytes and its rows last; what they don't reach
    /// stays owed.
    fn fills(&self, ranges: &[Lines], budget: &mut usize) -> (Vec<Fill<Row>>, Vec<Lines>) {
        let len = self.rows.len() as u32;
        let mut most = ROWS_MOST;
        let mut fills = Vec::new();
        let mut left = Vec::new();
        for r in ranges {
            let (start, end) = (r.start.min(len), r.end.min(len));
            if start >= end {
                continue;
            }
            let mut stop = start;
            while stop < end && most > 0 && *budget > 0 {
                *budget = budget.saturating_sub(cost(&self.rows[stop as usize].1));
                most -= 1;
                stop += 1;
            }
            if stop > start {
                fills.push(Fill {
                    id: self.id,
                    revision: self.revision,
                    generation: self.generation,
                    reset: self.reset,
                    first: start,
                    rows: self.rows[start as usize..stop as usize].to_vec(),
                });
            }
            if stop < end {
                left.push(Lines::new(stop, end));
            }
        }
        (fills, left)
    }
}

/// What a state window was sent of Review.
#[derive(Debug, Default)]
pub(crate) struct ReviewLink {
    on: bool,
    sent: Option<Sent>,
    /// Pages the window closed, whose going it hasn't been sent.
    gone: Vec<ObjectId>,
    /// Pages this Review had before the one it has, another file's: a window that closes one
    /// hadn't heard of the next.
    before: Vec<ObjectId>,
    /// The batch of the window's last snapshot: a page starts again with each.
    reset: u64,
}

impl ReviewLink {
    pub fn new(on: bool) -> Self {
        Self {
            on,
            ..Self::default()
        }
    }

    pub fn on(&self) -> bool {
        self.on
    }

    /// The page the window has been sent that's still there.
    pub fn shown(&self) -> Option<ObjectId> {
        self.sent.as_ref().map(|sent| sent.id)
    }

    /// Whether `id` is a page of the Review open in this window.
    pub fn shows(&self, id: ObjectId) -> bool {
        self.sent.as_ref().is_some_and(|sent| sent.id == id) || self.before.contains(&id)
    }

    /// The window closed its Review: the page goes under the identity it had, and one opened
    /// since, before a batch was made even, is another.
    pub fn close(&mut self) {
        self.gone.extend(self.sent.take().map(|sent| sent.id));
        self.before.clear();
    }

    /// The page and the rows the window watches, for a snapshot, which starts the window again
    /// at its head: the page as it stands now, the window's watch kept. `batch` is the
    /// snapshot's, which rows sent from here on name.
    pub fn object(&mut self, app: &App, batch: u64, budget: &mut usize) -> Option<Object> {
        self.reset = batch;
        if !self.on {
            return None;
        }
        // Whatever changed is in the head and rows the snapshot sends.
        let _ = self.edits(app, &mut 0);
        let sent = self.sent.as_mut()?;
        sent.reset = batch;
        sent.need.clear();
        let (fills, left) = sent.fills(&sent.ranges.clone(), budget);
        sent.need = left;
        Some(Object::Diff {
            head: Box::new(sent.head()),
            fills,
        })
    }

    /// A window's watch of its page: false when it isn't one, for the caller to take. One at
    /// the revision held asks for rows; one at another was sent before edits it hasn't applied
    /// yet, and gets none.
    pub fn watch(&mut self, watch: &Watch) -> bool {
        let Some(sent) = self.sent.as_mut().filter(|s| s.id == watch.id) else {
            return false;
        };
        if watch.generation < sent.generation {
            return true;
        }
        sent.generation = watch.generation;
        sent.ranges = watch.ranges.clone();
        if watch.revision != sent.revision {
            sent.need.clear();
            return true;
        }
        // Rows still owed go only where this watch still looks, with what it asks for.
        // Nothing it asks for outside what it looks at is sent.
        let mut need = within(&sent.need, &watch.ranges);
        need.extend(within(&watch.need, &watch.ranges));
        need.sort_by_key(|n| n.start);
        let mut merged: Vec<Lines> = Vec::with_capacity(need.len());
        for n in need {
            match merged.last_mut() {
                Some(last) if n.start <= last.end => last.end = last.end.max(n.end),
                _ => merged.push(n),
            }
        }
        sent.need = merged;
        true
    }

    /// What changed since the last batch: the page offered, its edits or head, gone, and the
    /// rows owed after them, within the batch's `budget` of bytes.
    pub fn changes(&mut self, app: &App, budget: &mut usize) -> Vec<Change> {
        if !self.on {
            return Vec::new();
        }
        let mut out = self.edits(app, budget);
        if let Some(sent) = &mut self.sent
            && !sent.need.is_empty()
        {
            let (fills, left) = sent.fills(&sent.need.clone(), budget);
            sent.need = left;
            out.extend(fills.into_iter().map(Change::DiffRows));
        }
        out
    }

    /// The page offered, its edits or head, or gone.
    fn edits(&mut self, app: &App, budget: &mut usize) -> Vec<Change> {
        let mut out: Vec<Change> = self.gone.drain(..).map(Change::Gone).collect();
        let same = |sent: &Sent, head: &DiffHead| {
            sent.head.path == head.path && sent.head.basis == head.basis
        };
        match app.state_review() {
            // The same file against the same: what changed in it.
            Some((head, rows)) if self.sent.as_ref().is_some_and(|s| same(s, &head)) => {
                if let Some(sent) = &mut self.sent {
                    out.extend(sent.change(head, rows, budget));
                }
            }
            // Another file, or none: the page before goes, and another is offered.
            now => {
                if let Some(old) = self.sent.take() {
                    out.push(Change::Gone(old.id));
                    // As many as can be on their way to the window.
                    self.before.truncate(super::state::IN_FLIGHT as usize);
                    self.before.insert(0, old.id);
                }
                if let Some((head, rows)) = now {
                    let rows: Vec<(RowId, Row)> = (1..).zip(rows).collect();
                    let new = self.sent.insert(Sent {
                        id: crate::editor::next_object(),
                        revision: 1,
                        head,
                        next: rows.len() as RowId + 1,
                        rows,
                        generation: 0,
                        ranges: Vec::new(),
                        need: Vec::new(),
                        reset: self.reset,
                    });
                    out.push(Change::DiffHead(Box::new(new.head())));
                }
            }
        }
        out
    }

    /// Whether rows are still owed past a batch's budget.
    pub fn owed(&self) -> bool {
        self.sent.as_ref().is_some_and(|s| !s.need.is_empty())
    }
}

impl Sent {
    /// The page as it is now, against what was sent: its edits and the head they make, or the
    /// head alone where only it changed.
    fn change(&mut self, head: DiffHead, rows: Vec<Row>, budget: &mut usize) -> Option<Change> {
        let same = |(held, now): (&(RowId, Row), &Row)| held.1 == *now;
        let kept = self.rows.iter().zip(&rows).take_while(|p| same(*p)).count();
        if kept == self.rows.len() && kept == rows.len() {
            if head == self.head {
                return None;
            }
            self.head = head;
            return Some(Change::DiffHead(Box::new(self.head())));
        }
        let from = self.revision;
        let added = rows.len() - kept;
        // Rows that don't fit the batch are left for the window to ask for.
        let bytes: usize = rows[kept..].iter().take(APPEND_MOST).map(cost).sum();
        let edits = if added <= APPEND_MOST && bytes <= *budget {
            *budget -= bytes;
            let mut fresh = Vec::with_capacity(added);
            for row in rows.into_iter().skip(kept) {
                fresh.push((self.next, row));
                self.next += 1;
            }
            let mut edits = Vec::new();
            if kept < self.rows.len() {
                edits.push(Edit::Truncate { rows: kept as u32 });
            }
            self.rows.truncate(kept);
            self.rows.extend(fresh.iter().cloned());
            if !fresh.is_empty() {
                edits.push(Edit::Append(fresh));
            }
            edits
        } else {
            // Rows at the end that didn't change keep who they are, as those before do, so a
            // window's anchor finds its row once it has watched again.
            let old = std::mem::take(&mut self.rows);
            let tail = (old.iter().rev())
                .zip(rows.iter().rev())
                .take(old.len().min(rows.len()) - kept)
                .take_while(|(held, now)| held.1 == **now)
                .count();
            let total = rows.len();
            for (i, row) in rows.into_iter().enumerate() {
                let id = if i < kept {
                    old[i].0
                } else if i >= total - tail {
                    old[old.len() - (total - i)].0
                } else {
                    self.next += 1;
                    self.next - 1
                };
                self.rows.push((id, row));
            }
            vec![Edit::Invalidate]
        };
        self.revision += 1;
        self.head = head;
        // What was owed was of the revision before: the window asks again.
        self.need.clear();
        Some(Change::DiffEdits(Box::new(Edits {
            from,
            edits,
            head: self.head(),
        })))
    }
}
