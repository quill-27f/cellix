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
//!
//! How the rows are coloured goes after them in the same batch, for the rows the window looks
//! at and holds, each once and again only as its colours change.

use std::collections::{HashMap, HashSet};

use cellix_wire::page::{Edit, Edits, Fill, Head, RowId};
use cellix_wire::review::{DiffHead, Press, Row, Side};
use cellix_wire::state::{Change, Lines, Object, ObjectId, Outcome, Run, Watch};

use super::state::{hash_of, token};

use crate::App;

/// The most rows sent added at a page's end, past which it's sent as gone instead and the
/// window asks for what it shows.
const APPEND_MOST: usize = 256;
/// The most rows one batch carries of a page; the rest of what's owed goes in the next. So
/// does what's past the batch's bytes, which rows share with the documents' lines
/// (`BATCH_TEXT_MOST`).
const ROWS_MOST: u32 = 512;

/// What a press says on a hunk the window wasn't sent all of.
const NOT_ALL_SENT: &str = "Scroll through all of that change first: nothing done";

/// The most bytes a run of colour takes in a message, which names its fields: the names, their
/// marks, the widest offsets and the longest kind.
const RUN_BYTES: usize = 37;
/// The most a row's colours take beside their runs: its identity and the marks of its two sides.
const COLOURS_BYTES: usize = 16;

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
    made: (u64, u64),
    id: ObjectId,
    revision: u64,
    head: DiffHead,
    rows: Vec<(RowId, Row)>,
    /// The rows the window was sent and wasn't told to let go of all at once since: a press is
    /// taken only for a hunk it was sent all of.
    given: HashSet<RowId>,
    /// The next row identity.
    next: RowId,
    /// The window's newest watch: its generation, what it looks at and what's owed.
    generation: u32,
    ranges: Vec<Lines>,
    need: Vec<Lines>,
    /// The batch of the window's last snapshot, which its rows name (`Fill::reset`).
    reset: u64,
    /// The rows looked at whose colours the window has, each with a hash of them.
    coloured: HashMap<RowId, u64>,
    /// Colours are owed: a snapshot carries none, and a batch may have had no room.
    plain: bool,
    /// The window was told to let go of every row and hasn't watched again: it holds none that
    /// colours could be of.
    dropped: bool,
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

    fn gave(&mut self, fills: &[Fill<Row>]) {
        let rows = fills.iter().flat_map(|fill| &fill.rows);
        self.given.extend(rows.map(|(id, _)| *id));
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
                let bytes = cost(&self.rows[stop as usize].1);
                if bytes > *budget {
                    break;
                }
                *budget -= bytes;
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

    /// The colours the window hasn't been sent, or that changed, of the rows it looks at and
    /// has been sent, within the batch's `budget`. A row with none is said only where the
    /// window has some to let go of.
    fn colours(&mut self, app: &App, budget: &mut usize) -> Option<Change> {
        self.plain = false;
        if self.dropped {
            return None;
        }
        let owed = |row: u32| self.need.iter().any(|n| n.start <= row && row < n.end);
        let mut out = Vec::new();
        for range in &self.ranges {
            for row in range.start..range.end.min(self.rows.len() as u32) {
                let id = self.rows[row as usize].0;
                if owed(row) {
                    continue;
                }
                let [old, new] = app.state_review_runs(row as usize).map(|side| {
                    let run = |(start, end, kind)| Run {
                        start,
                        end,
                        token: token(kind),
                    };
                    side.into_iter().map(run).collect::<Vec<Run>>()
                });
                let hash = hash_of(&(&old, &new));
                let held = self.coloured.get(&id);
                if held == Some(&hash) {
                    continue;
                }
                if held.is_some() || !(old.is_empty() && new.is_empty()) {
                    let bytes = COLOURS_BYTES + RUN_BYTES * (old.len() + new.len());
                    if bytes > *budget {
                        self.plain = true;
                        break;
                    }
                    *budget -= bytes;
                    out.push((id, old, new));
                }
                self.coloured.insert(id, hash);
            }
        }
        (!out.is_empty()).then_some(Change::DiffColours {
            id: self.id,
            revision: self.revision,
            rows: out,
        })
    }

    /// Lets go of the colours of rows the window doesn't hold any more: those it no longer
    /// looks at, and those it asks for again.
    fn forget_colours(&mut self) {
        let within =
            |ranges: &[Lines], row: u32| ranges.iter().any(|r| r.start <= row && row < r.end);
        let kept: HashSet<RowId> = (self.ranges.iter())
            .flat_map(|r| r.start..r.end.min(self.rows.len() as u32))
            .filter(|row| !within(&self.need, *row))
            .map(|row| self.rows[row as usize].0)
            .collect();
        self.coloured.retain(|id, _| kept.contains(id));
    }
}

#[derive(Debug)]
struct Asking {
    number: u64,
    page: ObjectId,
    revision: u64,
    header: RowId,
    ms: u32,
    /// The whole proposal, and not the hunk under `header`.
    reject: bool,
}

/// What a state window was sent of Review.
#[derive(Debug, Default)]
pub(crate) struct ReviewLink {
    pub lists: bool,
    pub around: bool,
    pub presses: bool,
    pub discards: bool,
    pub decisions: bool,
    asking: Option<Asking>,
    undo: Option<u64>,
    list_revision: u64,
    around_revision: u64,
    // Preserve the exact names when any had to be made printable for the wire.
    originals: Option<Vec<cellix_wire::review::Change>>,
    on: bool,
    sent: Option<Sent>,
    /// Skip rebuilding the head and all rows while serving watches of the
    /// same reading. A new review or a write gives the view a fresh identity.
    reading: Option<std::rc::Rc<()>>,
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

    /// A delayed press must not select the row that replaced the one it named.
    pub fn select(
        &self,
        app: &mut App,
        id: ObjectId,
        revision: u64,
        list: u64,
        index: u32,
    ) -> Result<(), String> {
        let moved = "Review changed. Pick the file again";
        let sent = self
            .sent
            .as_ref()
            .filter(|s| s.id == id && s.revision == revision)
            .ok_or(moved)?;
        let files = sent
            .head
            .files
            .as_ref()
            .filter(|f| f.revision == list)
            .ok_or(moved)?;
        let (selected, current) = app.state_review_files().ok_or(moved)?;
        if self.originals.as_ref().unwrap_or(&files.changes) != current
            || selected != files.selected as usize
            || index as usize >= current.len()
        {
            return Err(moved.into());
        }
        if selected != index as usize {
            app.state_review_select(index as usize);
        }
        Ok(())
    }

    /// Whether the list beside page `id` is still as the window drew it, at revision `list`.
    pub fn listed(&self, app: &App, id: ObjectId, list: u64) -> Result<(), String> {
        let sent = (self.sent.as_ref().filter(|s| s.id == id))
            .and_then(|s| s.head.around.as_deref())
            .filter(|around| around.revision == list);
        let now = app.state_review_around().map(|mut now| {
            now.revision = list;
            now
        });
        match sent.is_some() && sent == now.as_ref() {
            true => Ok(()),
            false => Err("Review changed. Pick it again".into()),
        }
    }

    /// Whether `id` is a page of the Review open in this window.
    pub fn shows(&self, id: ObjectId) -> bool {
        self.sent.as_ref().is_some_and(|sent| sent.id == id) || self.before.contains(&id)
    }

    /// The window closed its Review: the page goes under the identity it had, and one opened
    /// since, before a batch was made even, is another.
    pub fn close(&mut self) {
        self.asking = None;
        self.undo = None;
        self.reading = None;
        self.gone.extend(self.sent.take().map(|sent| sent.id));
        self.before.clear();
    }

    /// Takes a press on page `id` as the window showed it at `revision`. Only what this window
    /// was sent, and only while the diff is still that: else nothing's done, and it says so.
    pub fn press(
        &mut self,
        app: &mut App,
        (id, revision): (ObjectId, u64),
        press: Press,
    ) -> Result<(), (Outcome, String)> {
        // A press can change the pending confirmation or undo without changing
        // the file. Always recheck the actual rows before acting.
        self.reading = None;
        let unsupported = || (Outcome::Rejected, "Not something this server does".into());
        let rejecting = self.asking.as_ref().is_some_and(|ask| ask.reject);
        let proposal = matches!(
            press,
            Press::DecideHunk { .. } | Press::DecideAll { .. } | Press::AskReject { .. }
        ) || rejecting && matches!(press, Press::AnswerDiscard { .. });
        if proposal && !self.decisions || !matches!(press, Press::Keep { .. }) && !self.discards {
            return Err(unsupported());
        }
        if proposal {
            app.drop_left_changes();
        }
        let changed = || (Outcome::Conflict, crate::app::HUNK_CHANGED.to_string());
        let sent = (self.sent.as_ref())
            .filter(|sent| {
                sent.id == id
                    && sent.revision == revision
                    && sent.made == app.state_review_generation()
            })
            .ok_or_else(changed)?;
        let rejected = |why| (Outcome::Rejected, why);
        let (header, ms) = match &press {
            Press::AnswerDiscard { number, reason } => {
                let ask = self
                    .asking
                    .as_ref()
                    .filter(|a| {
                        a.number == *number
                            && a.page == id
                            && a.revision == revision
                            && sent
                                .head
                                .asking
                                .as_ref()
                                .is_some_and(|q| q.number == *number)
                    })
                    .ok_or_else(changed)?;
                let target = (ask.header, ask.ms);
                self.asking = None;
                if reason.is_none() {
                    return Ok(());
                }
                target
            }
            _ if self.asking.is_some() => return Err(changed()),
            Press::UndoDiscard { number }
                if self.undo == Some(*number)
                    && sent.head.undo.as_ref().is_some_and(|u| u.number == *number) =>
            {
                app.state_restore_discard().map_err(rejected)?;
                self.undo = None;
                return Ok(());
            }
            Press::DecideHunk { header, ms, .. }
            | Press::AskDiscard { header, ms }
            | Press::Keep { header, ms } => (*header, *ms),
            // No one header: its rows are checked together, below.
            Press::DecideAll { ms, .. } | Press::AskReject { ms } => (0, *ms),
            _ => return Err(unsupported()),
        };
        // What was read of the files since, and hasn't gone to the window yet.
        let still = app.state_review().is_some_and(|(head, rows)| {
            let hunks = |head: &DiffHead| head.hunks.iter().map(|h| h.hunk).collect::<Vec<_>>();
            head.carried
                && head.carried == sent.head.carried
                && head.path == sent.head.path
                && head.basis == sent.head.basis
                && hunks(&head) == hunks(&sent.head)
                && (!proposal || head.hunks == sent.head.hunks)
                && rows.iter().eq(sent.rows.iter().map(|(_, row)| row))
        });
        if let Press::DecideAll { accept, .. } = press {
            if !still {
                return Err(changed());
            }
            if accept && !(sent.rows.iter()).all(|(row, _)| sent.given.contains(row)) {
                return Err((Outcome::Rejected, NOT_ALL_SENT.into()));
            }
            let hunks = sent.head.hunks.len();
            let stood = std::time::Duration::from_millis(u64::from(ms));
            return (app.state_decide_all(hunks, stood, accept)).map_err(rejected);
        }
        match press {
            Press::AskReject { .. } | Press::AnswerDiscard { .. } if proposal && !still => {
                return Err(changed());
            }
            // No agent hears a reason from here.
            Press::AskReject { .. } if !app.asks_discard_reason() => {
                let stood = std::time::Duration::from_millis(u64::from(ms));
                return (app.state_decide_all(0, stood, false)).map_err(rejected);
            }
            Press::AskReject { .. } => {
                self.asking = Some(Asking {
                    number: crate::editor::next_object(),
                    page: id,
                    revision,
                    header,
                    ms,
                    reject: true,
                });
                return Ok(());
            }
            Press::AnswerDiscard {
                reason: Some(reason),
                ..
            } if proposal => {
                let stood = std::time::Duration::from_millis(u64::from(ms));
                return (app.state_reject_proposal(stood, &reason)).map_err(rejected);
            }
            _ => {}
        }
        let at = (sent.rows.iter()).position(|(row, _)| *row == header);
        let (Some(at), true) = (at, still) else {
            return Err(changed());
        };
        let Row::Header(hunk) = sent.rows[at].1 else {
            return Err(changed());
        };
        let next = (sent.rows[at + 1..].iter()).position(|(_, r)| matches!(r, Row::Header(_)));
        let end = next.map_or(sent.rows.len(), |next| at + 1 + next);
        if !(sent.rows[at..end].iter()).all(|(row, _)| sent.given.contains(row)) {
            return Err((Outcome::Rejected, NOT_ALL_SENT.into()));
        }
        let stood = std::time::Duration::from_millis(u64::from(ms));
        app.check_state_hunk(hunk, stood, proposal)
            .map_err(rejected)?;
        if !matches!(press, Press::Keep { .. })
            && sent.head.hunks.get(hunk).is_none_or(|head| head.kept)
        {
            return Err(changed());
        }
        match press {
            Press::Keep { .. } => app.state_keep(hunk).map_err(rejected),
            Press::DecideHunk { accept, .. } => {
                app.state_decide_hunk(hunk, accept).map_err(rejected)
            }
            Press::AskDiscard { .. } => {
                self.asking = Some(Asking {
                    number: crate::editor::next_object(),
                    page: id,
                    revision,
                    header,
                    ms,
                    reject: false,
                });
                Ok(())
            }
            Press::AnswerDiscard {
                reason: Some(reason),
                ..
            } => {
                app.state_discard_hunk(hunk, &reason).map_err(rejected)?;
                self.undo = Some(crate::editor::next_object());
                Ok(())
            }
            _ => Err(unsupported()),
        }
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
        sent.coloured.clear();
        sent.plain = true;
        sent.dropped = false;
        sent.given.clear();
        let (fills, left) = sent.fills(&sent.ranges.clone(), budget);
        sent.gave(&fills);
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
        sent.dropped = false;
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
        sent.forget_colours();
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
            sent.gave(&fills);
            sent.need = left;
            out.extend(fills.into_iter().map(Change::DiffRows));
        }
        // After the rows, so they're of the revision the window holds by then.
        out.extend((self.sent.as_mut()).and_then(|sent| sent.colours(app, budget)));
        out
    }

    /// The page offered, its edits or head, or gone.
    fn edits(&mut self, app: &App, budget: &mut usize) -> Vec<Change> {
        let mut out: Vec<Change> = self.gone.drain(..).map(Change::Gone).collect();
        let same = |sent: &Sent, head: &DiffHead| {
            sent.head.path == head.path
                && sent.head.basis == head.basis
                && sent.head.carried == head.carried
                && (head.carried || sent.head.files == head.files)
        };
        let reading = app.state_review_reading();
        let said = app.state_review_said().filter(|_| self.around);
        if let (Some(last), Some(now), Some(sent)) = (&self.reading, &reading, &self.sent)
            && std::rc::Rc::ptr_eq(last, now)
            && sent.made == app.state_review_generation()
            && sent.head.said == said
        {
            return out;
        }
        self.reading = reading;
        let mut current = app.state_review();
        if self.lists
            && let Some((head, _)) = &mut current
            && let Some((selected, changes)) = app.state_review_files()
        {
            if self
                .sent
                .as_ref()
                .and_then(|s| s.head.files.as_ref())
                .is_none_or(|old| self.originals.as_ref().unwrap_or(&old.changes) != changes)
            {
                self.list_revision += 1;
                self.originals = changes
                    .iter()
                    .any(|change| change.path.to_str().is_none())
                    .then(|| changes.to_vec());
            }
            let mut shown = changes.to_vec();
            if self.originals.is_some() {
                for change in &mut shown {
                    if change.path.to_str().is_none() {
                        change.carried = false;
                        change.path = change.path.to_string_lossy().into_owned().into();
                    }
                }
            }
            head.files = Some(cellix_wire::review::Files {
                revision: self.list_revision,
                selected: selected as u32,
                changes: shown,
            });
        } else {
            self.originals = None;
        }
        if self.around
            && let Some((head, _)) = &mut current
            && let Some(mut around) = app.state_review_around()
        {
            around.revision = self.around_revision;
            let held = self.sent.as_ref().and_then(|s| s.head.around.as_deref());
            if held != Some(&around) {
                self.around_revision += 1;
                around.revision = self.around_revision;
            }
            head.around = Some(Box::new(around));
        }
        if let Some((head, _)) = &mut current {
            head.said = said;
            if let Some(ask) = &self.asking
                && self.sent.as_ref().is_some_and(|s| {
                    s.id == ask.page
                        && s.revision == ask.revision
                        && s.made == app.state_review_generation()
                        && same(s, head)
                })
            {
                head.asking = Some(cellix_wire::review::DiscardAsk {
                    number: ask.number,
                    with_reason: app.asks_discard_reason(),
                    reject: ask.reject,
                });
            } else {
                self.asking = None;
            }
            if let (Some(number), Some(last)) = (self.undo, app.state_discarded()) {
                head.undo = Some(cellix_wire::review::Undo {
                    number,
                    label: last.label.clone(),
                    path: last.path.to_string_lossy().into_owned(),
                });
            }
        } else {
            self.asking = None;
            self.undo = None;
        }
        match current {
            // The same file against the same: what changed in it. Another proposed change to it
            // is another page, so nothing typed about the last stays for it.
            Some((head, rows))
                if (self.sent.as_ref()).is_some_and(|s| {
                    same(s, &head) && s.made.0 == app.state_review_generation().0
                }) =>
            {
                if let Some(sent) = &mut self.sent {
                    let made = app.state_review_generation();
                    let moved = made != sent.made;
                    sent.made = made;
                    out.extend(sent.change(head, rows, budget, moved));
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
                        made: app.state_review_generation(),
                        id: crate::editor::next_object(),
                        revision: 1,
                        head,
                        given: HashSet::new(),
                        next: rows.len() as RowId + 1,
                        rows,
                        generation: 0,
                        ranges: Vec::new(),
                        need: Vec::new(),
                        reset: self.reset,
                        coloured: HashMap::new(),
                        plain: false,
                        dropped: false,
                    });
                    out.push(Change::DiffHead(Box::new(new.head())));
                }
            }
        }
        out
    }

    /// How many rows it keeps the colours' hashes of.
    #[cfg(test)]
    pub fn coloured(&self) -> usize {
        self.sent.as_ref().map_or(0, |sent| sent.coloured.len())
    }

    /// Whether rows, or their colours, are still owed past a batch's budget.
    pub fn owed(&self) -> bool {
        (self.sent.as_ref()).is_some_and(|s| !s.need.is_empty() || s.plain)
    }
}

impl Sent {
    /// The page as it is now, against what was sent: its edits and the head they make, or the
    /// head alone where only it changed.
    fn change(
        &mut self,
        head: DiffHead,
        rows: Vec<Row>,
        budget: &mut usize,
        moved: bool,
    ) -> Option<Change> {
        let same = |(held, now): (&(RowId, Row), &Row)| held.1 == *now;
        let kept = self.rows.iter().zip(&rows).take_while(|p| same(*p)).count();
        let equal = kept == self.rows.len() && kept == rows.len();
        if equal && !moved {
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
        let edits = if !equal && added <= APPEND_MOST && bytes <= *budget {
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
            for (gone, _) in self.rows.drain(kept..) {
                self.coloured.remove(&gone);
                self.given.remove(&gone);
            }
            self.given.extend(fresh.iter().map(|(id, _)| *id));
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
            self.coloured.clear();
            self.given.clear();
            self.dropped = true;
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

#[cfg(test)]
mod tests {
    use super::*;
    use cellix_wire::state::Token;

    #[test]
    fn unchanged_review_watches_share_one_reading_and_edits_replace_it() {
        use crate::app::review_state::PAGE_BUILDS;
        let (dir, mut core, new) = crate::server::state_review_tests::repo(800, 8);
        let app = core.app_mut();
        app.state_open_review();
        app.reread_state_review();
        let mut link = ReviewLink::new(true);
        let start = PAGE_BUILDS.get();
        let mut budget = usize::MAX;
        assert!(!link.changes(app, &mut budget).is_empty());
        assert_eq!(link.sent.as_ref().unwrap().head.hunks.len(), 100);
        for from in 0..10 {
            let sent = link.sent.as_mut().unwrap();
            sent.ranges = vec![Lines::new(from, from + 10)];
            sent.need = sent.ranges.clone();
            assert!(
                link.changes(app, &mut budget)
                    .iter()
                    .any(|c| matches!(c, Change::DiffRows(_)))
            );
        }
        assert_eq!(PAGE_BUILDS.get() - start, 1);
        std::fs::write(dir.path().join("long.txt"), format!("{new}extra line\n")).unwrap();
        app.reread_state_review();
        let changed = link.changes(app, &mut budget);
        assert!(changed.iter().any(|c| matches!(c, Change::DiffEdits(_))));
        assert_eq!(link.sent.as_ref().unwrap().head.new_lines, 801);
        assert_eq!(PAGE_BUILDS.get() - start, 2);
        app.state_close_review();
        assert!(
            link.changes(app, &mut budget)
                .iter()
                .any(|c| matches!(c, Change::Gone(_)))
        );
    }

    #[test]
    fn a_review_row_waits_for_a_batch_with_room_for_the_whole_row() {
        let (_dir, mut core, _) = crate::server::state_review_tests::repo(40, 10);
        let app = core.app_mut();
        app.state_open_review();
        app.reread_state_review();
        let mut link = ReviewLink::new(true);
        link.changes(app, &mut 0);
        let sent = link.sent.as_mut().unwrap();
        let first = cost(&sent.rows[0].1);
        let next = cost(&sent.rows[1].1);
        sent.ranges = vec![Lines::new(0, 2)];
        sent.need = sent.ranges.clone();
        let mut budget = first + next - 1;
        let sent_rows = |changes: Vec<Change>| {
            changes
                .into_iter()
                .filter_map(|change| match change {
                    Change::DiffRows(fill) => Some((fill.first, fill.rows.len())),
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(sent_rows(link.changes(app, &mut budget)), [(0, 1)]);
        assert_eq!(budget, next - 1);
        assert_eq!(link.sent.as_ref().unwrap().need, [Lines::new(1, 2)]);
        assert!(sent_rows(link.changes(app, &mut budget)).is_empty());
        budget += 1;
        assert_eq!(sent_rows(link.changes(app, &mut budget)), [(1, 1)]);
        assert_eq!(budget, 0);
        assert!(link.sent.as_ref().unwrap().need.is_empty());
    }

    /// The batch's budget counts colours by the most they can take on the wire.
    #[test]
    fn a_run_of_colour_never_takes_more_than_its_budget() {
        let kinds = [
            Token::Keyword,
            Token::String,
            Token::Comment,
            Token::Function,
            Token::Type,
            Token::Number,
            Token::Constant,
            Token::Attribute,
            Token::Heading,
            Token::Stray,
            Token::Unknown,
        ];
        let bytes = |runs: Vec<Run>| {
            let row: (RowId, Vec<Run>, Vec<Run>) = (RowId::MAX, runs.clone(), runs);
            cellix_wire::encode(&row).unwrap().len()
        };
        let widest = (kinds.iter())
            .map(|&token| {
                let (start, end) = (u32::MAX - 1, u32::MAX);
                cellix_wire::encode(&Run { start, end, token })
                    .unwrap()
                    .len()
            })
            .max();
        assert_eq!(widest, Some(RUN_BYTES));
        let run = Run {
            start: u32::MAX - 1,
            end: u32::MAX,
            token: Token::Attribute,
        };
        for many in [0, 1, 2048] {
            let took = bytes(vec![run; many]);
            assert!(
                took <= COLOURS_BYTES + 2 * many * RUN_BYTES,
                "{many}: {took}"
            );
        }
    }
}
