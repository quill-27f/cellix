//! A window's copy of the workspace data it watches, kept from the server's snapshots and
//! deltas. A batch is applied whole or not at all: it is checked against the epoch, the
//! batch it builds on, each object's revision and the bounds of what is held, and only
//! then does it replace what the window draws from.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::rc::Rc;

use cellix_wire::notebook::{Cell, Cells};
use cellix_wire::state::{
    Change, Chunk, Delta, Edited, Folder, Head, Lines, Match, Object, ObjectId, ProblemMark,
    Question, Run, Shell, Snapshot, Start, Suggestion, Token, Watch, break_ends, ends_with_break,
    without_break,
};

use crate::document::Notebook;

mod folders;
mod pages;
mod previews;
mod programs;

pub use pages::Diff;
pub use previews::Preview;
pub use programs::Prog;

/// Why a batch wasn't applied, and what the window does about it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Problem {
    /// A batch was missed: ask for a snapshot after this one.
    Gap { last_good: u64 },
    /// The batch doesn't fit what is held, or holds something this side can't read: ask for
    /// a snapshot of these objects (all, when empty).
    Resync { ids: Vec<ObjectId>, why: String },
    /// Something from another epoch: a reconnect is under way.
    Epoch,
}

/// A held run of whole lines, and where each of its lines starts within it.
#[derive(Clone, Debug)]
struct Held {
    chunk: Chunk,
    starts: Vec<usize>,
}

impl Held {
    fn new(chunk: Chunk) -> Self {
        let mut held = Self {
            chunk,
            starts: Vec::new(),
        };
        held.index();
        held
    }

    fn index(&mut self) {
        let text = &self.chunk.text;
        self.starts.clear();
        if text.is_empty() {
            return;
        }
        self.starts.push(0);
        self.starts
            .extend(break_ends(text).filter(|end| *end < text.len()));
    }

    fn lines(&self) -> u32 {
        self.starts.len() as u32
    }

    fn last(&self) -> u32 {
        self.chunk.first + self.lines()
    }

    /// Its lines within `keep`, cut at line boundaries, if any.
    fn part(&self, keep: Lines) -> Option<Held> {
        let first = self.chunk.first.max(keep.start);
        let last = self.last().min(keep.end);
        if first >= last {
            return None;
        }
        let from = self.starts[(first - self.chunk.first) as usize];
        let to = (self.starts)
            .get((last - self.chunk.first) as usize)
            .copied()
            .unwrap_or(self.chunk.text.len());
        Some(Held::new(Chunk {
            first,
            start: self.chunk.start + from as u64,
            text: self.chunk.text[from..to].to_string(),
        }))
    }

    /// Line `n` of the chunk, without its line end.
    fn line(&self, n: usize) -> &str {
        let text = &self.chunk.text;
        let start = self.starts[n];
        let end = self.starts.get(n + 1).copied().unwrap_or(text.len());
        without_break(&text[start..end])
    }
}

/// One document as held.
#[derive(Clone, Debug)]
pub struct Doc {
    pub head: Head,
    /// Whether the head came from the server, or stands in until it does.
    pub known: bool,
    /// The newest watch sent for it.
    pub generation: u32,
    held: Vec<Held>,
    /// Lines the newest watch asked for that haven't come yet.
    coming: Vec<Lines>,
    /// What the newest watch looks at: an older watch's answer is kept only inside it.
    ranges: Vec<Lines>,
    /// How held lines are coloured, by line, as the server's highlighter read them: only
    /// lines held, so the server, which knows what it sent, knows what's kept.
    colours: BTreeMap<u32, Vec<Run>>,
    diagnostics: Vec<ProblemMark>,
    /// What the first problem on a watched line says (1.107).
    problem_words: Vec<(u32, String)>,
    /// How watched lines differ from the last commit (1.107).
    edited: BTreeMap<u32, Edited>,
    /// Where its code folds, by where each region starts (1.107).
    pub folds: Rc<[cellix_wire::state::Fold]>,
    /// The notes its language server shows in its lines, by where they stand (1.107).
    pub hints: Rc<[cellix_wire::state::Hint]>,
    /// Where Find found its words, as the server last said (1.33).
    pub searched: Option<Searched>,
    /// A notebook's kernel, and what its cells printed (1.107). None for any other file.
    pub notebook: Option<Rc<Notebook>>,
    /// What a paper's page needs beside its text (1.107). None for any other file.
    pub paper: Option<Rc<cellix_wire::paper::Paper>>,
    /// What the spell check last found in it (1.107).
    pub spelling: Option<Rc<cellix_wire::state::Spelling>>,
}

/// What Find found in a document at a revision, or why a regular expression found nothing.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Searched {
    pub revision: u64,
    pub matches: Vec<Match>,
    pub invalid: Option<String>,
}

impl Doc {
    fn new(head: Head) -> Self {
        Self {
            head,
            known: true,
            generation: 0,
            held: Vec::new(),
            coming: Vec::new(),
            ranges: Vec::new(),
            colours: BTreeMap::new(),
            diagnostics: Vec::new(),
            problem_words: Vec::new(),
            folds: Rc::new([]),
            hints: Rc::new([]),
            edited: BTreeMap::new(),
            searched: None,
            notebook: None,
            paper: None,
            spelling: None,
        }
    }

    /// Takes what the server said of a notebook's cells. None where it names only what
    /// changed and nothing is held for it to change.
    fn take_cells(&mut self, told: Cells) -> Option<()> {
        let mut held = match (told.whole, &self.notebook) {
            (true, _) => Notebook::default(),
            (false, Some(held)) => (**held).clone(),
            (false, None) => return None,
        };
        for (number, cell) in told.cells {
            if cell == Cell::default() {
                held.cells.remove(&number);
            } else {
                held.cells.insert(number, cell);
            }
        }
        if let Some(kernel) = told.kernel {
            held.kernel = kernel;
        }
        self.notebook = Some(Rc::new(held));
        Some(())
    }

    /// Diagnostic positions on this logical line, sorted by character column.
    pub fn diagnostics(&self, line: u32) -> &[ProblemMark] {
        let marks = &self.diagnostics;
        let first = marks.partition_point(|m| m.line < line);
        let last = marks.partition_point(|m| m.line <= line);
        &marks[first..last]
    }

    /// What the first problem on this logical line says.
    pub fn problem_words(&self, line: u32) -> Option<&str> {
        let (_, words) = self.problem_words.iter().find(|(at, _)| *at == line)?;
        Some(words)
    }

    /// How line `line` is coloured: runs by byte within it, none until they come.
    pub fn colours(&self, line: u32) -> &[Run] {
        self.colours.get(&line).map_or(&[], Vec::as_slice)
    }

    /// The colours of a held line, or none where they haven't come: a line with nothing to
    /// colour has none to say, and is told from one not read yet.
    pub(super) fn coloured(&self, line: u32) -> Option<&[Run]> {
        self.colours.get(&line).map(Vec::as_slice)
    }

    /// How a line differs from the last commit.
    pub fn edited_lines(&self) -> impl Iterator<Item = (u32, Edited)> + '_ {
        self.edited.iter().map(|(line, how)| (*line, *how))
    }

    pub fn edited(&self, line: u32) -> Option<Edited> {
        self.edited.get(&line).copied()
    }

    /// Keeps the changed lines' marks beside their lines across a splice at byte `at`, until
    /// the server says them again: those of the line it starts on stay, those of lines it
    /// took away go, and those after it move.
    fn move_edited(&mut self, at: u64, lines: u32, insert: &str) {
        if self.edited.is_empty() {
            return;
        }
        let Some((first, _)) = self.position_of(at) else {
            self.edited.clear();
            return;
        };
        let moved = i64::from(lines.max(1)) - i64::from(self.head.lines);
        let removed = (break_ends(insert).count() as i64 - moved).max(0) as u32;
        let after = self.edited.split_off(&(first + removed + 1));
        self.edited.retain(|line, _| *line <= first);
        for (line, how) in after {
            self.edited.insert((i64::from(line) + moved) as u32, how);
        }
    }

    /// Keeps the regions that fold with their lines until the server says where they are now:
    /// those after the edit move, and one whose first line it took away goes.
    fn move_folds(&mut self, at: u64, lines: u32, insert: &str) {
        let moved = i64::from(lines.max(1)) - i64::from(self.head.lines);
        if moved == 0 || self.folds.is_empty() {
            return;
        }
        let Some((first, column)) = self.position_of(at) else {
            return;
        };
        let removed = (break_ends(insert).count() as i64 - moved).max(0) as u32;
        // Whole lines put in or taken out leave the line after them as it was.
        let whole = column == 0 && (insert.is_empty() || ends_with_break(insert));
        let after = first + removed + u32::from(!whole);
        let kept = first + u32::from(!whole);
        let moves = |line: u32| (i64::from(line) + moved).max(0) as u32;
        let folds = (self.folds.iter()).filter_map(|fold| {
            let start = match fold.start {
                start if start >= after => moves(start),
                start if start < kept => start,
                _ => return None,
            };
            let end = match fold.end {
                end if end >= after => moves(end),
                end => end.min(first),
            };
            (start < end).then_some(cellix_wire::state::Fold {
                start,
                end,
                ..*fold
            })
        });
        self.folds = folds.collect();
    }

    /// Carries the hints along with an edit until the server's new ones come, and lets go those
    /// in what it took away.
    fn move_hints(&mut self, at: u64, remove: u64, insert: u64) {
        if self.hints.last().is_none_or(|h| h.at < at) {
            return;
        }
        let end = at + remove;
        let hints = (self.hints.iter()).filter_map(|hint| {
            let place = match hint.at {
                place if place < at => place,
                place if place >= end => place - remove + insert,
                _ => return None,
            };
            Some(cellix_wire::state::Hint {
                at: place,
                label: hint.label.clone(),
            })
        });
        self.hints = hints.collect();
    }

    /// The hints on a line held here, each by its byte in the line.
    pub fn hints_on(&self, line: u32) -> impl Iterator<Item = (usize, &str)> {
        let span = (!self.hints.is_empty())
            .then(|| Some((self.byte_at(line, 0)?, self.line(line)?.len() as u64)))
            .flatten();
        let (start, length) = span.unwrap_or((0, 0));
        let from = self.hints.partition_point(|h| h.at < start);
        let rest = if span.is_some() {
            &self.hints[from..]
        } else {
            &[]
        };
        (rest.iter())
            .take_while(move |h| h.at <= start + length)
            .map(move |h| ((h.at - start) as usize, h.label.as_str()))
    }

    /// Takes the colours of lines read at `revision`; ones of another revision are of lines
    /// that may have moved since, and new ones follow.
    fn take_colours(&mut self, revision: u64, lines: Vec<(u32, Vec<Run>)>) {
        if revision != self.head.revision {
            return;
        }
        for (line, runs) in lines {
            if self.line(line).is_some() {
                self.colours.insert(line, runs);
            }
        }
    }

    /// Lets go of the colours of lines no longer held.
    fn prune_colours(&mut self) {
        let held = self.held();
        (self.colours).retain(|line, _| held.iter().any(|h| h.start <= *line && *line < h.end));
    }

    /// Keeps colours with their lines across a splice at byte `at` that makes the document
    /// `lines` lines long: those of the lines it touched go until new ones come, but of an edit
    /// within one line they move with its words (`runs_past`), and those after it move by the
    /// lines it added or took away. Where the splice's line isn't held, each held line is wholly
    /// before it or after it, by bytes, as its chunk is, and those of a chunk it partly covers
    /// go with the chunk.
    fn move_colours(&mut self, at: u64, remove: u64, lines: u32, insert: &str) {
        let moved = i64::from(lines.max(1)) - i64::from(self.head.lines);
        let Some((first, _)) = self.position_of(at) else {
            let end = at + remove;
            let mut kept = BTreeMap::new();
            for held in &self.held {
                let shift = if held.chunk.end() <= at {
                    0
                } else if held.chunk.start > end {
                    moved
                } else {
                    continue;
                };
                for line in held.chunk.first..held.last() {
                    if let Some(runs) = self.colours.remove(&line) {
                        kept.insert((i64::from(line) + shift) as u32, runs);
                    }
                }
            }
            self.colours = kept;
            return;
        };
        let added = break_ends(insert).count() as i64;
        let removed = (added - moved).max(0) as u32;
        let mut kept = std::mem::take(&mut self.colours);
        // The server's come after it has read the line again, and it blinked plain till then.
        let own = (added == 0 && removed == 0).then(|| kept.remove(&first));
        let after = kept.split_off(&(first + removed + 1));
        kept.retain(|line, _| *line < first);
        for (line, runs) in after {
            kept.insert((i64::from(line) + moved) as u32, runs);
        }
        if let Some(runs) = own.flatten()
            && let Some(start) = self.line_start(first)
        {
            let within = (at - start) as u32;
            kept.insert(first, runs_past(runs, within, remove as u32, insert));
        }
        self.colours = kept;
    }

    /// Whether `line` was asked for by the newest watch and is on its way.
    pub fn coming(&self, line: u32) -> bool {
        self.coming.iter().any(|c| c.start <= line && line < c.end)
    }

    /// Whether `line` is the empty line after a document's last line end, or the one line of
    /// an empty document: no chunk holds it, and it's known once the line before it is. Not
    /// of a document whose head hasn't come, which isn't known to be empty.
    fn trailing_empty(&self, line: u32) -> bool {
        self.known
            && line + 1 == self.head.lines
            && (self.head.bytes == 0
                || self.held.last().is_some_and(|h| {
                    h.chunk.end() == self.head.bytes && ends_with_break(&h.chunk.text)
                }))
    }

    /// Line `line` without its line end, if it is held.
    pub fn line(&self, line: u32) -> Option<&str> {
        if self.trailing_empty(line) {
            return Some("");
        }
        let held = self.holding(line)?;
        Some(held.line((line - held.chunk.first) as usize))
    }

    fn holding(&self, line: u32) -> Option<&Held> {
        let at = self.held.partition_point(|h| h.chunk.first <= line);
        let held = self.held.get(at.checked_sub(1)?)?;
        (line < held.last()).then_some(held)
    }

    /// The byte offset of `line`, if it is held.
    pub fn line_start(&self, line: u32) -> Option<u64> {
        if self.trailing_empty(line) {
            return Some(self.head.bytes);
        }
        let held = self.holding(line)?;
        Some(held.chunk.start + held.starts[(line - held.chunk.first) as usize] as u64)
    }

    /// The byte offset of a column, in chars, of a held line, clamped to the line's end.
    pub fn byte_at(&self, line: u32, column: usize) -> Option<u64> {
        let text = self.line(line)?;
        let within = text
            .char_indices()
            .nth(column)
            .map_or(text.len(), |(i, _)| i);
        Some(self.line_start(line)? + within as u64)
    }

    /// The line and column, in chars, of a byte offset, if its line is held.
    pub fn position_of(&self, at: u64) -> Option<(u32, usize)> {
        for held in &self.held {
            let (start, end) = (held.chunk.start, held.chunk.end());
            if at < start || at > end {
                continue;
            }
            if at == end && ends_with_break(&held.chunk.text) {
                // The start of the line after the chunk.
                let next = held.last();
                return (self.line_start(next) == Some(at)).then_some((next, 0));
            }
            let within = (at - start) as usize;
            let n = held.starts.partition_point(|s| *s <= within).max(1) - 1;
            let text = held.chunk.text.get(held.starts[n]..within)?;
            return Some((held.chunk.first + n as u32, text.chars().count()));
        }
        (self.known && self.head.bytes == 0 && at == 0).then_some((0, 0))
    }

    /// The text of bytes `from..to`, if the held chunks have all of it, however many it was
    /// sent in.
    pub fn text(&self, from: u64, to: u64) -> Option<String> {
        if from >= to {
            return Some(String::new());
        }
        let mut text = String::new();
        let mut at = from;
        for held in &self.held {
            let (start, end) = (held.chunk.start, held.chunk.end());
            if end <= at || start > at {
                continue;
            }
            let stop = to.min(end);
            text.push_str(
                held.chunk
                    .text
                    .get((at - start) as usize..(stop - start) as usize)?,
            );
            at = stop;
            if at == to {
                return Some(text);
            }
        }
        None
    }

    /// How the document's own lines end, by the first one held, which is its first wherever the
    /// top is held: `\r\n` or `\n`, and `\n` where none is.
    pub fn line_end(&self) -> &'static str {
        let first = (self.held.iter()).find_map(|held| {
            let text = &held.chunk.text;
            break_ends(text).next().map(|end| &text[..end])
        });
        match first {
            Some(line) if line.ends_with("\r\n") => "\r\n",
            _ => "\n",
        }
    }

    /// The parts of `want` not held.
    pub fn missing(&self, want: Lines) -> Vec<Lines> {
        let want = Lines::new(want.start, want.end.min(self.head.lines));
        let mut out = Vec::new();
        let mut at = want.start;
        for held in &self.held {
            if held.last() <= at {
                continue;
            }
            if held.chunk.first >= want.end {
                break;
            }
            if held.chunk.first > at {
                out.push(Lines::new(at, held.chunk.first));
            }
            at = at.max(held.last());
        }
        if at < want.end && !(at + 1 == want.end && self.trailing_empty(at)) {
            out.push(Lines::new(at, want.end));
        }
        out
    }

    /// The ranges held.
    pub fn held(&self) -> Vec<Lines> {
        (self.held.iter())
            .map(|h| Lines::new(h.chunk.first, h.last()))
            .collect()
    }

    /// Bytes held.
    pub fn held_bytes(&self) -> usize {
        self.held.iter().map(|h| h.chunk.text.len()).sum()
    }

    /// Lets go of everything outside the ranges `keep`, as a window does under its memory
    /// budget. A chunk is cut at line boundaries.
    pub fn evict(&mut self, keep: &[Lines]) {
        let mut keep = keep.to_vec();
        keep.sort_by_key(|k| k.start);
        let mut merged: Vec<Lines> = Vec::with_capacity(keep.len());
        for k in keep {
            match merged.last_mut() {
                Some(last) if k.start <= last.end => last.end = last.end.max(k.end),
                _ => merged.push(k),
            }
        }
        let keep = merged;
        let held = std::mem::take(&mut self.held);
        self.held = (held.iter())
            .flat_map(|h| keep.iter().filter_map(|k| h.part(*k)))
            .collect();
        self.held.sort_by_key(|h| h.chunk.first);
        self.join();
        self.prune_colours();
    }

    fn check_chunk(&self, chunk: &Chunk) -> Result<(), String> {
        let lines = chunk.lines();
        if chunk.text.is_empty() {
            return Err("an empty chunk".into());
        }
        if chunk.first + lines > self.head.lines || chunk.end() > self.head.bytes {
            return Err("a chunk past the document's end".into());
        }
        let last = chunk.first + lines == self.head.lines;
        if !last && !ends_with_break(&chunk.text) {
            return Err("a chunk that ends inside a line".into());
        }
        if last && chunk.end() != self.head.bytes {
            return Err("the last line's chunk doesn't reach the document's end".into());
        }
        Ok(())
    }

    /// Takes in a chunk at the current revision: it replaces what it overlaps, and joins a
    /// neighbour it meets.
    fn take(&mut self, chunk: Chunk) -> Result<(), String> {
        self.check_chunk(&chunk)?;
        let new = Held::new(chunk);
        let (first, last) = (new.chunk.first, new.last());
        // What came is no longer on its way.
        self.coming = without(&self.coming, &[Lines::new(first, last)]);
        // What it overlaps is replaced line for line: the lines held before and after it stay.
        let held = std::mem::take(&mut self.held);
        for h in held {
            if h.last() <= first || h.chunk.first >= last {
                self.held.push(h);
                continue;
            }
            self.held.extend(h.part(Lines::new(h.chunk.first, first)));
            self.held.extend(h.part(Lines::new(last, h.last())));
        }
        // A neighbour must agree on where the new one starts or ends.
        for h in &self.held {
            if h.last() == first && h.chunk.end() != new.chunk.start
                || last == h.chunk.first && new.chunk.end() != h.chunk.start
            {
                return Err("a chunk that doesn't meet its neighbour".into());
            }
        }
        let at = self.held.partition_point(|h| h.chunk.first < first);
        self.held.insert(at, new);
        self.join();
        Ok(())
    }

    fn join(&mut self) {
        let mut out: Vec<Held> = Vec::with_capacity(self.held.len());
        for held in self.held.drain(..) {
            if let Some(prev) = out.last_mut()
                && prev.last() == held.chunk.first
                && prev.chunk.end() == held.chunk.start
            {
                prev.chunk.text.push_str(&held.chunk.text);
                prev.index();
                continue;
            }
            out.push(held);
        }
        self.held = out;
    }

    /// Applies a splice that leaves the document `lines` lines long: chunks before it stay,
    /// after it move, and one that holds the whole of it changes in place. One it only partly
    /// covers is let go, to be asked for again.
    pub fn splice(&mut self, at: u64, remove: u64, lines: u32, insert: &str) -> Result<(), String> {
        let end = at.checked_add(remove).ok_or("a splice past any end")?;
        if end > self.head.bytes {
            return Err("a splice past the document's end".into());
        }
        let bytes = self.head.bytes - remove + insert.len() as u64;
        // An optimistic edit cannot use the previous revision's positions.
        self.diagnostics.clear();
        self.problem_words.clear();
        self.move_edited(at, lines, insert);
        self.move_folds(at, lines, insert);
        self.move_hints(at, remove, insert.len() as u64);
        self.move_colours(at, remove, lines, insert);
        if at == 0 && end == self.head.bytes {
            // The whole document replaced: all of it is known again, as what was put in.
            self.held.clear();
            self.head.bytes = bytes;
            self.head.lines = lines.max(1);
            if !insert.is_empty() {
                self.take(Chunk {
                    first: 0,
                    start: 0,
                    text: insert.to_string(),
                })?;
            }
            return Ok(());
        }
        let shift_bytes = insert.len() as i64 - remove as i64;
        let shift_lines = i64::from(lines.max(1)) - i64::from(self.head.lines);
        let total_bytes = self.head.bytes;
        let mut out = Vec::with_capacity(self.held.len());
        for mut held in self.held.drain(..) {
            let (start, stop) = (held.chunk.start, held.chunk.end());
            let to_end = stop == total_bytes;
            // Ends before it; a splice at a chunk's end belongs to the next line, unless the
            // chunk reaches the document's end. One ending in a lone CR that the splice may
            // pair with a line feed is let go.
            if stop < at || (stop == at && !to_end && !held.chunk.text.ends_with('\r')) {
                out.push(held);
                continue;
            }
            if start > end {
                held.chunk.start = (start as i64 + shift_bytes) as u64;
                held.chunk.first = (i64::from(held.chunk.first) + shift_lines) as u32;
                out.push(held);
                continue;
            }
            if start <= at && end <= stop && !(stop == at && !to_end) {
                let from = (at - start) as usize;
                let to = (end - start) as usize;
                let text = &held.chunk.text;
                if !text.is_char_boundary(from) || !text.is_char_boundary(to) {
                    return Err("a splice inside a character".into());
                }
                held.chunk.text.replace_range(from..to, insert);
                // An edit that joins the chunk's last line to the next, not held, leaves it
                // ending inside a line: keep the whole lines only.
                if !to_end && !ends_with_break(&held.chunk.text) {
                    let keep = break_ends(&held.chunk.text).last().unwrap_or(0);
                    held.chunk.text.truncate(keep);
                }
                held.index();
                if !held.chunk.text.is_empty() {
                    out.push(held);
                }
                continue;
            }
            // Partly covered: let it go.
        }
        self.held = out;
        self.head.bytes = bytes;
        self.head.lines = lines.max(1);
        self.join();
        self.prune_colours();
        // What's held must still fit the document as the server counts it.
        let fits = |h: &Held| {
            h.last() <= self.head.lines
                && (h.chunk.end() != self.head.bytes
                    || h.last() + u32::from(ends_with_break(&h.chunk.text)) == self.head.lines)
        };
        if !self.held.iter().all(fits) {
            self.held.clear();
            return Err("a splice whose line count doesn't fit what is held".into());
        }
        Ok(())
    }

    /// Applies an edit made here, counting the lines it leaves as the server would.
    pub fn splice_text(&mut self, at: u64, remove: u64, insert: &str) -> Result<(), String> {
        if at == 0 && remove == self.head.bytes {
            // The whole of it, held or not: what's left is what was put in.
            let lines = break_ends(insert).count() as u32 + 1;
            return self.splice(at, remove, lines, insert);
        }
        let removed = self.text(at, at + remove).ok_or("not held")?;
        let lines = i64::from(self.head.lines) - break_ends(&removed).count() as i64
            + break_ends(insert).count() as i64;
        self.splice(at, remove, lines.max(1) as u32, insert)
    }
}

/// What a window holds of the workspace.
#[derive(Clone, Debug, Default)]
pub struct Replica {
    pub epoch: u64,
    /// The last batch applied.
    pub seq: u64,
    /// The last `Act` serial the server has taken in.
    pub through: u64,
    pub kinds: Vec<String>,
    /// The server's minor version, from its start: 0 from one before 1.33.
    pub minor: u16,
    pub shell: Shell,
    docs: HashMap<ObjectId, Doc>,
    /// The tree's folders this window opened and has been sent (1.16).
    folders: HashMap<ObjectId, Folder>,
    /// The folders watched: one sent after it was let go is passed over.
    open_folders: HashSet<ObjectId>,
    /// Folders watched since their last whole listing: changes from a watch before are
    /// passed over until the server sends them whole again, as it does on a new watch.
    awaiting: HashSet<ObjectId>,
    /// The workspace's questions waiting for an answer, in the order asked (1.16).
    pub questions: Vec<Question>,
    /// The programs this window watches (1.30).
    programs: HashMap<ObjectId, Prog>,
    /// The diff pages this window was offered or watches (#134).
    diffs: HashMap<ObjectId, Diff>,
    previews: previews::Held,
    /// The comments' places on each PDF, as last sent (1.107).
    marks: HashMap<ObjectId, Rc<[cellix_wire::preview::Mark]>>,
    /// What the Explorer's menu offers here (1.107).
    pub explorer: cellix_wire::explorer::Facts,
    /// The other windows with the workspace open, in the foot's words, longest first (1.107).
    pub elsewhere: Vec<String>,
    /// The foot's line on the browser an agent drives (1.107).
    pub browsing: Option<cellix_wire::state::Browsing>,
    /// The batch of the last snapshot, which rows of a page name: any made before it are
    /// passed over (`Fill::reset`).
    reset: u64,
    /// The newest watch generation of each object, kept past letting it go so a late answer
    /// to an older watch is still known as one.
    generations: HashMap<ObjectId, u32>,
    /// Snapshots in a row that held something unreadable: the first is asked for again, and
    /// after a second the window goes back to frames.
    unreadable: u8,
    started: bool,
    /// What the server's Compass read and is doing (1.32).
    pub compass: Option<crate::compass::Replica>,
    pub todos_doing: Option<u32>,
    /// The Settings page open in this window, as the server sent it (1.37).
    pub settings: Option<cellix_wire::settings::Shown>,
    pub setup: Option<cellix_wire::setup::Page>,
    pub comments: Option<cellix_wire::comments::Shown>,
}

/// The picking action, its document and any one-based line and column.
pub type QuickPick = (u64, ObjectId, Option<(u32, u32)>);

/// What a batch changed, for the window to redraw and to watch again.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Applied {
    pub answers: Vec<cellix_wire::ask::Answer>,
    pub figures: Option<cellix_wire::figures::Shown>,
    pub seq: u64,
    /// It was a snapshot: every page in it starts again.
    pub snapshot: bool,
    pub shell: bool,
    pub docs: Vec<ObjectId>,
    /// Folders that came or changed (1.16).
    pub folders: Vec<ObjectId>,
    /// A question came, changed or went (1.16).
    pub questions: bool,
    /// Chunks were let go, so their lines are to be asked for again.
    pub dropped: Vec<ObjectId>,
    /// Documents sent again whole, in place of the edits that led there.
    pub afresh: Vec<ObjectId>,
    /// Programs whose head or lines came or changed (1.30).
    pub programs: Vec<ObjectId>,
    /// Text programs asked this window to copy (OSC 52), in order (1.30).
    pub copies: Vec<(ObjectId, String)>,
    pub starters: Option<cellix_wire::state::Starters>,
    pub menu: Option<cellix_wire::agents_list::Menu>,
    pub tasks: Option<cellix_wire::state::TaskList>,
    pub recent: Option<cellix_wire::state::RecentList>,
    pub todos: Option<cellix_wire::review::todos::Patch>,
    pub machine: Option<Box<cellix_wire::machine::Sample>>,
    pub machine_reply: Option<cellix_wire::machine::Notice>,
    pub source: Option<Box<cellix_wire::source::List>>,
    pub committed: Option<u64>,
    pub commit_prompt: Option<u64>,
    pub outline: Option<cellix_wire::state::OutlineList>,
    pub todo_links: Vec<(u32, cellix_wire::review::todos::CommentLink)>,
    pub todo_given: Option<(u64, String)>,
    pub todo_dialog: Option<Box<cellix_wire::review::todos::Dialog>>,
    pub todo_removal: Option<(u64, cellix_wire::review::todos::Removal)>,
    pub quick_list: Option<cellix_wire::state::QuickList>,
    pub folder_list: Option<cellix_wire::folders::List>,
    pub branches: Option<cellix_wire::branches::List>,
    pub git: Option<cellix_wire::git::List>,
    pub review_name: Option<(u64, String)>,
    pub turns: Option<cellix_wire::turns::Told>,
    pub synctex: Option<cellix_wire::synctex::Shown>,
    pub maps: Vec<cellix_wire::map::Map>,
    pub timeline: Option<cellix_wire::timeline::Told>,
    /// What there is to offer to install, for the corner's card.
    pub offers: Option<Vec<cellix_wire::offer::Offer>>,
    pub context: Option<Box<cellix_wire::context::Page>>,
    pub task: Option<Box<cellix_wire::task::Page>>,
    pub quick_picked: Option<QuickPick>,
    pub words: Option<cellix_wire::state::Words>,
    pub reviewers: Option<cellix_wire::state::Reviewers>,
    pub worktree: Option<cellix_wire::state::WorktreeInfo>,
    pub plan_machines: Option<PlanMachines>,
    pub problem: Option<ProblemStep>,
    pub carets: Option<cellix_wire::state::Carets>,
    pub project_results: Option<cellix_wire::state::ProjectResults>,
    pub picture_files: Option<cellix_wire::comments::PictureFiles>,
    pub definition: Option<(u64, Result<cellix_wire::state::Definition, String>)>,
    /// What language servers said, each to the ask with its serial.
    pub language: Vec<(u64, Result<cellix_wire::state::LanguageAnswer, String>)>,
    /// The Settings page came, changed or went (1.37).
    pub settings: bool,
    pub setup: bool,
    pub comments: bool,
    /// Compass came or changed (1.32).
    pub compass: bool,
    /// The document this window's `OpenFrom` opened, and the line to put its caret on
    /// (1.33).
    pub opened: Option<(ObjectId, Option<u32>)>,
    /// A file an agent or another program opened, to show without the keyboard (1.107).
    pub brought: Option<(ObjectId, Option<u32>)>,
    /// A launched program, only for the action whose serial is named.
    pub launched: Option<(ObjectId, u64)>,
    /// Documents whose Find matches came (1.33).
    pub searched: Vec<ObjectId>,
    /// Words that complete the one before a document's caret, best first, how many
    /// characters before it a picked one replaces, as the server said last (1.33), and
    /// whether a language server may still add some (1.39).
    pub suggested: Option<(ObjectId, Vec<Suggestion>, u32, bool)>,
    /// The batch's splices in order, for the window's own unconfirmed edits to follow.
    pub splices: Vec<Splice>,
    /// Pages whose head, rows or colours came or changed (#134).
    pub pages: Vec<ObjectId>,
}

/// A splice as applied, without its text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Splice {
    pub id: ObjectId,
    pub at: u64,
    pub remove: u64,
    pub insert: u64,
    /// The window's own `Act` serial that made it, or 0.
    pub by: u64,
}

impl Replica {
    pub fn new(start: &Start) -> Self {
        Self {
            epoch: start.epoch,
            kinds: start.kinds.clone(),
            minor: start.minor,
            started: true,
            ..Self::default()
        }
    }

    pub fn started(&self) -> bool {
        self.started
    }

    pub fn doc(&self, id: ObjectId) -> Option<&Doc> {
        self.docs.get(&id)
    }

    pub fn doc_mut(&mut self, id: ObjectId) -> Option<&mut Doc> {
        self.docs.get_mut(&id)
    }

    /// A folder of the tree, if it is open here and has been sent.
    pub fn folder(&self, id: ObjectId) -> Option<&Folder> {
        self.folders.get(&id)
    }

    /// Whether a folder is watched, sent or not.
    pub fn folder_open(&self, id: ObjectId) -> bool {
        self.open_folders.contains(&id)
    }

    /// A watch of a folder the window opened: the server sends it whole, then its changes.
    pub fn watch_folder(&mut self, id: ObjectId) -> Watch {
        self.open_folders.insert(id);
        self.awaiting.insert(id);
        let generation = self.generations.entry(id).or_default();
        *generation += 1;
        let all = vec![Lines::new(0, u32::MAX)];
        Watch {
            id,
            generation: *generation,
            ranges: all.clone(),
            need: all,
            resolution: 0,
            revision: 0,
        }
    }

    /// Lets go of a folder the window closed, and of what it held of it.
    pub fn unwatch_folder(&mut self, id: ObjectId) -> Watch {
        self.open_folders.remove(&id);
        self.awaiting.remove(&id);
        self.folders.remove(&id);
        self.unwatch(id)
    }

    /// A program this window watches, once it has been sent.
    pub fn program(&self, id: ObjectId) -> Option<&Prog> {
        self.programs.get(&id).filter(|p| p.known)
    }

    /// A watch of a program: the server sends its head and screen, and the lines of `ranges`
    /// not held (its history, as the window scrolls back). Lines held outside them and the
    /// screen are let go. Before its head comes, `ranges` may be one empty run: a program is
    /// watched while its ranges aren't an empty list.
    pub fn watch_program(&mut self, id: ObjectId, ranges: Vec<Lines>) -> Watch {
        let generation = self.generations.entry(id).or_default();
        *generation += 1;
        let generation = *generation;
        let prog = self.programs.entry(id).or_insert_with(Prog::unknown);
        prog.generation = generation;
        prog.evict(&ranges);
        let need: Vec<Lines> = if !prog.known {
            ranges.iter().filter(|r| !r.is_empty()).copied().collect()
        } else {
            let numbered = prog.numbered();
            (ranges.iter())
                .map(|r| Lines::new(r.start.max(numbered.start), r.end.min(numbered.end)))
                .flat_map(|r| prog.missing(r))
                .collect()
        };
        prog.ask(need.clone());
        let ranges = if ranges.is_empty() {
            vec![Lines::new(0, 0)]
        } else {
            ranges
        };
        Watch {
            id,
            generation,
            ranges,
            need,
            resolution: 0,
            revision: 0,
        }
    }

    /// Lets go of a program: the server stops sending it.
    pub fn unwatch_program(&mut self, id: ObjectId) -> Watch {
        self.programs.remove(&id);
        self.unwatch(id)
    }

    /// Bytes of document text held, over every document.
    pub fn held_bytes(&self) -> usize {
        self.docs.values().map(Doc::held_bytes).sum()
    }

    /// A watch of `ranges` of `id`, with the next generation: the server sends the lines of
    /// them not held. Lines held outside them are let go.
    pub fn watch(&mut self, id: ObjectId, ranges: Vec<Lines>) -> Watch {
        let doc = self.docs.entry(id).or_insert_with(|| Doc {
            known: false,
            ..Doc::new(Head {
                revision: 0,
                lines: 1,
                bytes: 0,
            })
        });
        let generation = self.generations.entry(id).or_default();
        *generation += 1;
        doc.generation = *generation;
        if !ranges.is_empty() {
            doc.evict(&ranges);
        }
        let need: Vec<Lines> = if !doc.known {
            ranges.clone()
        } else {
            ranges.iter().flat_map(|r| doc.missing(*r)).collect()
        };
        doc.coming = need.clone();
        doc.ranges = ranges.clone();
        Watch {
            id,
            generation: doc.generation,
            ranges,
            need,
            resolution: 0,
            revision: 0,
        }
    }

    /// Lets go of a document: the server stops sending its changes.
    pub fn unwatch(&mut self, id: ObjectId) -> Watch {
        self.docs.remove(&id);
        let generation = self.generations.entry(id).or_default();
        *generation += 1;
        let generation = *generation;
        Watch {
            id,
            generation,
            ranges: Vec::new(),
            need: Vec::new(),
            resolution: 0,
            revision: 0,
        }
    }

    /// Takes a snapshot: what it holds replaces what was held of its objects, and the batch
    /// count starts from it.
    pub fn snapshot(&mut self, snapshot: Snapshot) -> Result<Applied, Problem> {
        if snapshot.epoch != self.epoch {
            return Err(Problem::Epoch);
        }
        let mut shell = None;
        let mut docs = Vec::new();
        let mut folders = Vec::new();
        let mut questions = Vec::new();
        let mut programs = Vec::new();
        let mut compass = None;
        let mut todos_doing = None;
        let mut settings = None;
        let mut setup = None;
        let mut comments = None;
        let mut diffs = Vec::new();
        let mut previews = previews::Held::new();
        let mut unknown = false;
        for object in snapshot.objects {
            match object {
                Object::Shell(s) => shell = Some(*s),
                Object::Document {
                    id,
                    head,
                    generation,
                    chunks,
                } => {
                    let mut doc = Doc::new(head);
                    doc.generation = self.generations.get(&id).copied().unwrap_or(generation);
                    for chunk in chunks {
                        doc.take(chunk)
                            .map_err(|why| Problem::Resync { ids: vec![id], why })?;
                    }
                    docs.push((id, doc));
                }
                Object::Folder(folder) => {
                    folders::check(&folder).map_err(|why| Problem::Resync {
                        ids: vec![folder.id],
                        why,
                    })?;
                    folders.push(folder);
                }
                Object::Question(question) => questions.push(question),
                Object::Program {
                    id,
                    head,
                    generation,
                    lines,
                } => {
                    let mut prog = Prog::new(head);
                    prog.generation = self.generations.get(&id).copied().unwrap_or(generation);
                    prog.take(lines)
                        .map_err(|why| Problem::Resync { ids: vec![id], why })?;
                    programs.push((id, prog));
                }
                Object::TodosDoing(n) => todos_doing = Some(n),
                Object::Notebook(told) => {
                    let id = told.id;
                    let doc = docs.iter_mut().find(|(held, _)| *held == id);
                    doc.and_then(|(_, doc)| doc.take_cells(told))
                        .ok_or_else(|| Problem::Resync {
                            ids: vec![id],
                            why: "Cells of a notebook that isn't here".into(),
                        })?;
                }
                Object::Paper(told) => {
                    let id = told.id;
                    let doc = docs.iter_mut().find(|(held, _)| *held == id);
                    let (_, doc) = doc.ok_or_else(|| Problem::Resync {
                        ids: vec![id],
                        why: "A paper that isn't here".into(),
                    })?;
                    doc.paper = Some(Rc::new(*told));
                }
                Object::Compass(shown) => {
                    if self.minor >= cellix_wire::compass::SIDEBAR_SINCE
                        && (compass.is_some()
                            || shown.cost(cellix_wire::compass::MOST_BYTES).is_none())
                    {
                        return Err(Problem::Resync {
                            ids: vec![cellix_wire::state::COMPASS],
                            why: "Invalid Compass reading".into(),
                        });
                    }
                    compass = Some(*shown);
                }
                Object::Settings(shown) => settings = Some(*shown),
                Object::Setup(shown) => setup = Some(*shown),
                Object::Comments(mut shown) => {
                    for card in &mut shown.threads {
                        card.restore_uncertain();
                    }
                    comments = Some(*shown);
                }
                Object::Diff { head, fills } => {
                    diffs.push(self.snapshot_diff(*head, fills, snapshot.seq)?)
                }
                Object::Preview { head, fills } => {
                    let id = head.id;
                    self.preview_head(&mut previews, *head, true)?;
                    for fill in fills {
                        if fill.id != id {
                            return Err(Problem::Resync {
                                ids: vec![id],
                                why: "Preview fill for a different file".into(),
                            });
                        }
                        self.preview_rows(&mut previews, fill, snapshot.seq)?;
                    }
                }
                Object::Unknown(_) => unknown = true,
            }
        }
        if unknown {
            let again = self.unreadable > 0;
            self.unreadable = self.unreadable.saturating_add(1);
            return Err(Problem::Resync {
                ids: Vec::new(),
                why: if again {
                    "a snapshot still holds what this window can't read".into()
                } else {
                    "an object this window can't read".into()
                },
            });
        }
        self.check_previews(&previews, shell.is_some())?;
        self.unreadable = 0;
        let mut applied = Applied {
            seq: snapshot.seq,
            snapshot: true,
            ..Applied::default()
        };
        if shell.is_some() || todos_doing.is_some() {
            self.todos_doing = todos_doing;
        }
        if let Some(shell) = shell {
            self.shell = shell;
            applied.shell = true;
            self.docs
                .retain(|id, _| self.shell.tabs.iter().any(|t| t.id == *id));
            self.programs
                .retain(|id, _| self.shell.programs.iter().any(|p| p.id == *id));
            // A whole snapshot carries every open question and every folder watched.
            self.questions = std::mem::take(&mut questions);
            applied.questions = true;
            self.folders.clear();
            // Each open folder waits for its whole listing again: those carried here have it.
            self.awaiting.extend(self.open_folders.iter().copied());
            // And Compass, where the server sends it.
            self.compass = compass.take().map(crate::compass::Replica::new);
            applied.compass = true;
            // And the Settings page, open in this window or not.
            self.settings = settings.take();
            applied.settings = true;
            self.setup = setup.take();
            applied.setup = true;
            self.comments = comments.take();
            applied.comments = true;
            // And every diff page offered or watched.
            self.diffs.clear();
            self.previews.clear();
        }
        if let Some(shown) = settings {
            self.settings = Some(shown);
            applied.settings = true;
        }
        if let Some(shown) = setup {
            self.setup = Some(shown);
            applied.setup = true;
        }
        if let Some(shown) = comments {
            self.comments = Some(shown);
            applied.comments = true;
        }
        if let Some(shown) = compass {
            self.compass = Some(crate::compass::Replica::new(shown));
            applied.compass = true;
        }
        if !questions.is_empty() {
            for question in questions {
                upsert(&mut self.questions, question);
            }
            applied.questions = true;
        }
        for folder in folders {
            if self.open_folders.contains(&folder.id) {
                self.awaiting.remove(&folder.id);
                applied.folders.push(folder.id);
                self.folders.insert(folder.id, folder);
            }
        }
        for (id, doc) in docs {
            self.docs.insert(id, doc);
            applied.docs.push(id);
        }
        applied.pages.extend(previews.keys().copied());
        self.previews.extend(previews);
        for (id, diff) in diffs {
            self.diffs.insert(id, diff);
            applied.pages.push(id);
        }
        for (id, mut prog) in programs {
            if let Some(old) = self.programs.get(&id) {
                prog.follow(old);
                self.programs.insert(id, prog);
                applied.programs.push(id);
            }
        }
        if applied.compass
            && let Some(compass) = self.compass.as_mut()
        {
            compass.revision = snapshot.seq;
        }
        self.seq = snapshot.seq;
        self.reset = snapshot.seq;
        self.through = self.through.max(snapshot.through);
        Ok(applied)
    }

    /// Whether the replica gave up on reading this server's state: the window goes back to
    /// frames.
    pub fn unreadable(&self) -> bool {
        self.unreadable >= 2
    }

    /// Applies a delta whole, or nothing of it.
    pub fn delta(&mut self, delta: Delta) -> Result<Option<Applied>, Problem> {
        if delta.epoch != self.epoch {
            return Err(Problem::Epoch);
        }
        if delta.seq <= self.seq {
            // A batch already applied, sent again.
            return Ok(None);
        }
        if delta.base != self.seq {
            return Err(Problem::Gap {
                last_good: self.seq,
            });
        }
        let mut shell = None;
        let mut compass = None;
        let mut todos_doing = None;
        // The Settings page as this batch leaves it: sent whole, or gone.
        let mut settings: Option<Option<cellix_wire::settings::Shown>> = None;
        let mut comments: Option<cellix_wire::comments::Shown> = None;
        let mut setup: Option<Option<cellix_wire::setup::Page>> = None;
        let mut work: HashMap<ObjectId, Doc> = HashMap::new();
        let mut folder_work: HashMap<ObjectId, Folder> = HashMap::new();
        let mut program_work: HashMap<ObjectId, Prog> = HashMap::new();
        let mut diff_work: HashMap<ObjectId, Diff> = HashMap::new();
        let mut previews = previews::Held::new();
        let mut marked = Vec::new();
        let mut questions: Option<Vec<Question>> = None;
        let mut gone = Vec::new();
        let mut applied = Applied {
            seq: delta.seq,
            ..Applied::default()
        };
        let bad = |id: ObjectId, why: &str| Problem::Resync {
            ids: vec![id],
            why: why.to_string(),
        };
        for change in delta.changes {
            match change {
                Change::Shell(s) => shell = Some(s),
                Change::Splice {
                    id,
                    from,
                    to,
                    at,
                    remove,
                    lines,
                    insert,
                    by,
                } => {
                    applied.splices.push(Splice {
                        id,
                        at,
                        remove,
                        insert: insert.len() as u64,
                        by,
                    });
                    let Some(doc) = staged(&mut work, &self.docs, id) else {
                        // Not watched here: nothing to change.
                        continue;
                    };
                    if doc.head.revision != from || to < from {
                        return Err(bad(id, "a splice for another revision"));
                    }
                    let held = doc.held.len();
                    doc.splice(at, remove, lines, &insert)
                        .map_err(|why| bad(id, &why))?;
                    doc.head.revision = to;
                    if doc.held.len() < held && !applied.dropped.contains(&id) {
                        applied.dropped.push(id);
                    }
                    if !applied.docs.contains(&id) {
                        applied.docs.push(id);
                    }
                }
                Change::Chunk {
                    id,
                    generation,
                    revision,
                    chunk,
                } => {
                    let Some(doc) = staged(&mut work, &self.docs, id) else {
                        continue;
                    };
                    // An answer to an older watch is kept where the newest one looks, as the
                    // server keeps what it owed there, so a window asking again as it scrolls,
                    // sooner than an answer comes back, still gets its lines. Elsewhere, or
                    // of another revision, it's dropped, as before.
                    let older = generation < doc.generation;
                    if older {
                        let lines = Lines::new(chunk.first, chunk.first + chunk.lines());
                        if revision != doc.head.revision || within(&[lines], &doc.ranges).is_empty()
                        {
                            continue;
                        }
                    }
                    if revision != doc.head.revision {
                        return Err(bad(id, "a chunk of another revision"));
                    }
                    doc.take(chunk).map_err(|why| bad(id, &why))?;
                    if older {
                        let keep = doc.ranges.clone();
                        doc.evict(&keep);
                    }
                    if !applied.docs.contains(&id) {
                        applied.docs.push(id);
                    }
                }
                Change::Invalidate { id, head } => {
                    if !work.contains_key(&id) && !self.docs.contains_key(&id) {
                        // Let go of here since.
                        continue;
                    }
                    let mut doc = Doc::new(head);
                    doc.generation = self.generations.get(&id).copied().unwrap_or(0);
                    work.insert(id, doc);
                    applied.afresh.push(id);
                    if !applied.dropped.contains(&id) {
                        applied.dropped.push(id);
                    }
                    if !applied.docs.contains(&id) {
                        applied.docs.push(id);
                    }
                }
                Change::Gone(cellix_wire::state::SETTINGS) => settings = Some(None),
                Change::Gone(cellix_wire::state::SETUP) => setup = Some(None),
                Change::Gone(id) => {
                    work.remove(&id);
                    folder_work.remove(&id);
                    program_work.remove(&id);
                    diff_work.remove(&id);
                    let asked = questions.get_or_insert_with(|| self.questions.clone());
                    if asked.iter().any(|q| q.id == id) {
                        asked.retain(|q| q.id != id);
                        applied.questions = true;
                    }
                    gone.push(id);
                }
                Change::Folder(folder) => {
                    if !self.open_folders.contains(&folder.id) {
                        // Let go of here since.
                        continue;
                    }
                    folders::check(&folder).map_err(|why| bad(folder.id, &why))?;
                    if !applied.folders.contains(&folder.id) {
                        applied.folders.push(folder.id);
                    }
                    folder_work.insert(folder.id, folder);
                }
                Change::Entries {
                    id,
                    from,
                    to,
                    set,
                    removed,
                } => {
                    // Let go of since, or opened again and waiting to be sent whole.
                    let whole = folder_work.contains_key(&id);
                    if !self.open_folders.contains(&id) || (self.awaiting.contains(&id) && !whole) {
                        continue;
                    }
                    let folder = match folder_work.entry(id) {
                        std::collections::hash_map::Entry::Occupied(e) => e.into_mut(),
                        std::collections::hash_map::Entry::Vacant(e) => {
                            let held = (self.folders.get(&id))
                                .ok_or_else(|| bad(id, "changes to a folder never sent"))?;
                            e.insert(held.clone())
                        }
                    };
                    if folder.revision != from || to < from {
                        return Err(bad(id, "changes to a folder at another revision"));
                    }
                    folders::entries(folder, set, &removed).map_err(|why| bad(id, &why))?;
                    folder.revision = to;
                    if !applied.folders.contains(&id) {
                        applied.folders.push(id);
                    }
                }
                Change::Question(question) => {
                    let asked = questions.get_or_insert_with(|| self.questions.clone());
                    upsert(asked, question);
                    applied.questions = true;
                }
                Change::Program { id, head } => {
                    let Some(prog) = staged(&mut program_work, &self.programs, id) else {
                        continue;
                    };
                    prog.take_head(head);
                    if !applied.programs.contains(&id) {
                        applied.programs.push(id);
                    }
                }
                Change::Lines { id, lines, .. } => {
                    let Some(prog) = staged(&mut program_work, &self.programs, id) else {
                        continue;
                    };
                    if !prog.known {
                        return Err(bad(id, "lines of a program before its head"));
                    }
                    prog.take(lines).map_err(|why| bad(id, &why))?;
                    if !applied.programs.contains(&id) {
                        applied.programs.push(id);
                    }
                }
                Change::Found { id, epoch, found } => {
                    if let Some(prog) = staged(&mut program_work, &self.programs, id) {
                        prog.found = Some((epoch, found));
                        if !applied.programs.contains(&id) {
                            applied.programs.push(id);
                        }
                    }
                }
                Change::Pictures { id, placed } => {
                    if let Some(prog) = staged(&mut program_work, &self.programs, id) {
                        prog.placed = placed;
                        if !applied.programs.contains(&id) {
                            applied.programs.push(id);
                        }
                    }
                }
                Change::Copy { id, text } => applied.copies.push((id, text)),
                Change::Starters(menu) => applied.starters = Some(menu),
                Change::Menu(menu) => applied.menu = Some(menu),
                Change::ProjectTasks(list) => applied.tasks = Some(list),
                Change::Recent(list) => applied.recent = Some(list),
                Change::Todos(patch) => applied.todos = Some(patch),
                Change::Machine(sample) => {
                    if applied.machine.is_some() || sample.cost().is_none() {
                        return Err(bad(cellix_wire::state::SHELL, "Invalid Machine reading"));
                    }
                    applied.machine = Some(sample);
                }
                Change::MachineReply(reply) => {
                    if applied.machine_reply.is_some() || reply.cost().is_none() {
                        return Err(bad(cellix_wire::state::SHELL, "Invalid Machine response"));
                    }
                    applied.machine_reply = Some(reply);
                }
                Change::Source(list) => {
                    if applied.source.is_some() || list.cost().is_none() {
                        return Err(bad(
                            cellix_wire::state::SHELL,
                            "Invalid Source Control list",
                        ));
                    }
                    applied.source = Some(list);
                }
                Change::CommitPrompt(serial) => applied.commit_prompt = Some(serial),
                Change::SourceCommitted(serial) => applied.committed = Some(serial),
                Change::Outline(list) => applied.outline = Some(list),
                Change::TodoLinks(links) => applied.todo_links = links,
                Change::TodoGiven(serial, note) => applied.todo_given = Some((serial, note)),
                Change::TodoDialog(dialog) => applied.todo_dialog = Some(dialog),
                Change::TodoRemoval(serial, result) => {
                    applied.todo_removal = Some((serial, result))
                }
                Change::QuickList(list) => applied.quick_list = Some(list),
                Change::Folders(list) => applied.folder_list = Some(list),
                Change::Branches(list) => applied.branches = Some(list),
                Change::Git(list) => applied.git = Some(list),
                Change::Explorer(facts) => self.explorer = facts,
                Change::Elsewhere(words) => self.elsewhere = words,
                Change::Browsing(line) => self.browsing = line,
                Change::Timeline(told) => applied.timeline = Some(told),
                Change::Offers(offers) => applied.offers = Some(offers),
                Change::Map(map) => applied.maps.push(*map),
                Change::Synctex(shown) => applied.synctex = Some(shown),
                Change::Turns(told) => applied.turns = Some(told),
                Change::Context(page) => applied.context = Some(page),
                Change::ReviewName { serial, name } => applied.review_name = Some((serial, name)),
                Change::Task(page) => applied.task = Some(page),
                Change::QuickPicked { serial, id, place } => {
                    applied.quick_picked = Some((serial, id, place))
                }
                Change::Words(words) => applied.words = Some(words),
                Change::Reviewers(menu) => applied.reviewers = Some(menu),
                Change::Worktree(info) => applied.worktree = Some(info),
                Change::PlanMachines { serial, machines } => {
                    applied.plan_machines = Some(PlanMachines { serial, machines })
                }
                Change::Problem { serial, found } => {
                    applied.problem = Some(ProblemStep { serial, found })
                }
                Change::Carets(positions) => applied.carets = Some(positions),
                Change::ProjectResults(found) => applied.project_results = Some(found),
                Change::PictureFiles(files) => applied.picture_files = Some(files),
                Change::Definition { serial, result } => {
                    applied.definition = Some((serial, result))
                }
                Change::Language { serial, result } => applied.language.push((serial, result)),
                Change::Ask(answer) => applied.answers.push(answer),
                Change::Opened { id, line } => applied.opened = Some((id, line)),
                Change::Brought { id, line } => applied.brought = Some((id, line)),
                Change::Launched { id, serial } => {
                    applied.opened = Some((id, None));
                    applied.launched = Some((id, serial));
                }
                Change::Suggestions {
                    id,
                    typed,
                    items,
                    more,
                } => {
                    applied.suggested = Some((id, items, typed, more));
                }
                Change::Matches {
                    id,
                    revision,
                    matches,
                    invalid,
                } => {
                    if let Some(doc) = staged(&mut work, &self.docs, id) {
                        doc.searched = Some(Searched {
                            revision,
                            matches,
                            invalid,
                        });
                        applied.searched.push(id);
                        if !applied.docs.contains(&id) {
                            applied.docs.push(id);
                        }
                    }
                }
                Change::Diagnostics {
                    id,
                    revision,
                    mut marks,
                } => {
                    if let Some(doc) = staged(&mut work, &self.docs, id)
                        && doc.head.revision == revision
                    {
                        marks.sort_unstable();
                        doc.diagnostics = marks;
                        if !applied.docs.contains(&id) {
                            applied.docs.push(id);
                        }
                    }
                }
                Change::Spelling(told) => {
                    let id = told.id;
                    if let Some(doc) = staged(&mut work, &self.docs, id)
                        && doc.head.revision == told.revision
                    {
                        doc.spelling = Some(Rc::new(told));
                        if !applied.docs.contains(&id) {
                            applied.docs.push(id);
                        }
                    }
                }
                Change::ProblemWords {
                    id,
                    revision,
                    words,
                } => {
                    if let Some(doc) = staged(&mut work, &self.docs, id)
                        && doc.head.revision == revision
                    {
                        doc.problem_words = words;
                        if !applied.docs.contains(&id) {
                            applied.docs.push(id);
                        }
                    }
                }
                Change::Hints {
                    id,
                    revision,
                    mut hints,
                } => {
                    if let Some(doc) = staged(&mut work, &self.docs, id)
                        && doc.head.revision == revision
                    {
                        hints.sort_by_key(|h| h.at);
                        doc.hints = hints.into();
                        if !applied.docs.contains(&id) {
                            applied.docs.push(id);
                        }
                    }
                }
                Change::Folds {
                    id,
                    revision,
                    mut folds,
                } => {
                    if let Some(doc) = staged(&mut work, &self.docs, id)
                        && doc.head.revision == revision
                    {
                        folds.sort_by_key(|f| (f.start, std::cmp::Reverse(f.end)));
                        doc.folds = folds.into();
                        if !applied.docs.contains(&id) {
                            applied.docs.push(id);
                        }
                    }
                }
                Change::Edited {
                    id,
                    revision,
                    lines,
                } => {
                    if let Some(doc) = staged(&mut work, &self.docs, id)
                        && doc.head.revision == revision
                    {
                        let end = doc.head.lines;
                        doc.edited = (lines.iter())
                            .flat_map(|l| {
                                let last = l.first.saturating_add(l.lines).min(end);
                                (l.first..last).map(|line| (line, l.how))
                            })
                            .collect();
                        if !applied.docs.contains(&id) {
                            applied.docs.push(id);
                        }
                    }
                }
                Change::Colours {
                    id,
                    revision,
                    lines,
                } => {
                    if let Some(doc) = staged(&mut work, &self.docs, id) {
                        doc.take_colours(revision, lines);
                        if !applied.docs.contains(&id) {
                            applied.docs.push(id);
                        }
                    }
                }
                Change::TodosDoing(n) => todos_doing = Some(n),
                Change::Notebook(told) => {
                    let id = told.id;
                    // One let go since is passed over, as its lines are.
                    if let Some(doc) = staged(&mut work, &self.docs, id) {
                        doc.take_cells(told)
                            .ok_or_else(|| bad(id, "notebook cells not held"))?;
                        if !applied.docs.contains(&id) {
                            applied.docs.push(id);
                        }
                    }
                }
                Change::Paper(told) => {
                    let id = told.id;
                    if let Some(doc) = staged(&mut work, &self.docs, id) {
                        doc.paper = Some(Rc::new(*told));
                        if !applied.docs.contains(&id) {
                            applied.docs.push(id);
                        }
                    }
                }
                Change::Compass(shown) => {
                    if self.minor >= cellix_wire::compass::SIDEBAR_SINCE
                        && (compass.is_some()
                            || shown.cost(cellix_wire::compass::MOST_BYTES).is_none())
                    {
                        return Err(Problem::Resync {
                            ids: vec![cellix_wire::state::COMPASS],
                            why: "Invalid Compass reading".into(),
                        });
                    }
                    compass = Some(*shown);
                }
                Change::Settings(shown) => settings = Some(Some(*shown)),
                Change::Setup(shown) => setup = Some(Some(*shown)),
                Change::Comments(mut change) => {
                    for card in &mut change.threads {
                        card.restore_uncertain();
                    }
                    let id = cellix_wire::state::COMMENTS;
                    let held = match comments.as_mut() {
                        Some(held) => held,
                        None => comments.insert(
                            self.comments
                                .clone()
                                .ok_or_else(|| bad(id, "comments not held"))?,
                        ),
                    };
                    held.apply(*change)
                        .map_err(|why| bad(id, &format!("comments: {why:?}")))?;
                }
                change @ (Change::DiffHead(_)
                | Change::DiffRows(_)
                | Change::DiffEdits(_)
                | Change::DiffColours { .. }) => {
                    pages::change(
                        &mut diff_work,
                        &self.diffs,
                        self.reset,
                        change,
                        &mut applied,
                    )?;
                }
                Change::PreviewHead(head) => self.preview_head(&mut previews, *head, false)?,
                Change::PreviewRows(fill) => self.preview_rows(&mut previews, fill, self.reset)?,
                Change::PreviewMarks(marks) => marked.push(marks),
                Change::PreviewBitmap(bitmap) => self.preview_bitmap(&mut previews, bitmap)?,
                Change::Figures(shown) => {
                    if self.minor >= cellix_wire::figures::SINCE
                        && shown.pictures.len() <= cellix_wire::figures::MOST
                    {
                        applied.figures = Some(shown);
                    }
                }
                Change::Unknown(_) => {
                    // The snapshot asked for is the repair: unreadable too, and it gives up.
                    self.unreadable = self.unreadable.max(1);
                    return Err(Problem::Resync {
                        ids: Vec::new(),
                        why: "a change this window can't read".into(),
                    });
                }
            }
        }
        self.check_previews(&previews, false)?;
        applied.pages.extend(previews.keys().copied());
        self.previews.extend(previews);
        for marks in marked {
            self.marks.insert(marks.id, marks.marks.into());
        }
        if let Some(shell) = shell {
            self.shell = shell;
            applied.shell = true;
        }
        if let Some(page) = settings {
            self.settings = page;
            applied.settings = true;
        }
        if let Some(page) = setup {
            self.setup = page;
            applied.setup = true;
        }
        if let Some(shown) = comments {
            self.comments = Some(shown);
            applied.comments = true;
        }
        if todos_doing.is_some() {
            self.todos_doing = todos_doing;
        }
        if let Some(shown) = compass {
            match &mut self.compass {
                Some(held) => held.take(shown),
                None => self.compass = Some(crate::compass::Replica::new(shown)),
            }
            applied.compass = true;
        }
        for (id, doc) in work {
            self.docs.insert(id, doc);
        }
        for id in folder_work.keys() {
            self.awaiting.remove(id);
        }
        self.folders.extend(folder_work);
        self.programs.extend(program_work);
        self.diffs.extend(diff_work);
        if let Some(questions) = questions {
            self.questions = questions;
        }
        for id in gone {
            self.docs.remove(&id);
            applied.docs.retain(|d| *d != id);
            // Gone before its listing came as much as after: closed, never open and empty.
            self.folders.remove(&id);
            self.open_folders.remove(&id);
            self.awaiting.remove(&id);
            applied.folders.retain(|f| *f != id);
            self.programs.remove(&id);
            applied.programs.retain(|p| *p != id);
            self.diffs.remove(&id);
            self.previews.remove(&id);
            applied.pages.retain(|p| *p != id);
        }
        if applied.compass
            && let Some(compass) = self.compass.as_mut()
        {
            compass.revision = delta.seq;
        }
        self.seq = delta.seq;
        self.through = self.through.max(delta.through);
        Ok(Some(applied))
    }
}

/// Puts a question in, in place of the one of its identity or after the others.
fn upsert(questions: &mut Vec<Question>, question: Question) {
    match questions.iter_mut().find(|q| q.id == question.id) {
        Some(held) => *held = question,
        None => questions.push(question),
    }
}

/// A line's colours past an edit within it, at byte `at` of it. What's typed inside a word is
/// that word's colour, and so is what's typed on to the end of a comment or a name. On to a
/// keyword, a string or a bracket it's something new.
fn runs_past(runs: Vec<Run>, at: u32, remove: u32, insert: &str) -> Vec<Run> {
    let gone = |place: u32| match place {
        p if p <= at => p,
        p if p >= at + remove => p - remove,
        _ => at,
    };
    let typed = insert.len() as u32;
    let word = insert.chars().all(|c| c.is_alphanumeric() || c == '_');
    let past = runs.into_iter().filter_map(|run| {
        let (start, end) = (gone(run.start), gone(run.end));
        let on = match run.token {
            Token::Comment => true,
            Token::Keyword | Token::String | Token::Bracket(_) | Token::Stray => false,
            _ => word,
        };
        let grows = end > at || (end == at && start < at && on);
        let run = Run {
            start: if start >= at { start + typed } else { start },
            end: if grows { end + typed } else { end },
            ..run
        };
        (start < end).then_some(run)
    });
    past.collect()
}

/// A document's working copy within a batch: the held one, copied once.
fn staged<'a, T: Clone>(
    work: &'a mut HashMap<ObjectId, T>,
    held: &HashMap<ObjectId, T>,
    id: ObjectId,
) -> Option<&'a mut T> {
    match work.entry(id) {
        std::collections::hash_map::Entry::Occupied(entry) => Some(entry.into_mut()),
        std::collections::hash_map::Entry::Vacant(entry) => {
            Some(entry.insert(held.get(&id)?.clone()))
        }
    }
}

#[cfg(test)]
mod tests;

/// The parts of `lines` inside `ranges`, in order.
fn within(lines: &[Lines], ranges: &[Lines]) -> Vec<Lines> {
    let mut out: Vec<Lines> = (lines.iter())
        .flat_map(|l| {
            ranges.iter().filter_map(|r| {
                let (start, end) = (l.start.max(r.start), l.end.min(r.end));
                (start < end).then(|| Lines::new(start, end))
            })
        })
        .collect();
    out.sort_by_key(|l| l.start);
    out
}

/// The parts of `lines` outside `taken`.
fn without(lines: &[Lines], taken: &[Lines]) -> Vec<Lines> {
    let mut out = Vec::new();
    for l in lines {
        let mut cuts: Vec<&Lines> = (taken.iter())
            .filter(|t| t.start < l.end && l.start < t.end)
            .collect();
        cuts.sort_by_key(|t| t.start);
        let mut at = l.start;
        for t in cuts {
            if t.start > at {
                out.push(Lines::new(at, t.start));
            }
            at = at.max(t.end);
        }
        if at < l.end {
            out.push(Lines::new(at, l.end));
        }
    }
    out
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlanMachines {
    pub serial: u64,
    pub machines: Vec<(String, String)>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProblemStep {
    pub serial: u64,
    pub found: Option<(u32, String)>,
}
