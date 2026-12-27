//! What of Review's page the person has had on the screen (#134): Keep is taken only for a hunk
//! every row of which was drawn and presented, uncovered, at the revision the page is at, over
//! time where it's taller than the window, once its button has stood where it is a moment. The
//! server checks what it can of the press; this is what the window can say.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::time::{Duration, Instant};

use cellix_wire::state::ObjectId;

use super::question::WAIT;
use crate::review::{HunkButton, KeepAt, PageHead, PageLine};

/// What a press on Keep says when it's not sent.
pub const TO_THE_END: &str = "Scroll to this change's end first, then press Keep";
pub const ALL_OF_IT: &str = "Scroll through all of this change first, then press Keep";
pub const JUST_THERE: &str =
    "That change just came there: nothing done, press again once you've read it";
pub const CHANGED: &str =
    "That change moved or changed before your press: nothing done, look again";

/// A page as a draw put it on the screen, waiting to be presented.
#[derive(Clone, Debug)]
pub struct Drawn {
    /// The page, and its revision.
    pub of: (ObjectId, u64),
    pub undo: Option<u64>,
    pub width: u16,
    pub lines: Vec<PageLine>,
    pub heads: Vec<PageHead>,
    /// The headers' places among the rows held, with their hunks, on the screen or not: where a
    /// hunk ends.
    pub starts: Vec<(usize, usize)>,
    /// How many hunks and rows the page has.
    pub hunks: usize,
    pub rows: usize,
}

/// What the person has seen of one page at one revision.
#[derive(Debug, Default)]
pub struct Read {
    drawn: Option<Drawn>,
    of: Option<(ObjectId, u64)>,
    pub undo: Option<u64>,
    /// Lines of rows presented that aren't whole yet, and the rows that are.
    width: u16,
    lines: HashMap<usize, HashSet<usize>>,
    rows: BTreeSet<usize>,
    /// Each hunk's header, by its place, as far as they've come.
    starts: BTreeMap<usize, usize>,
    hunks: usize,
    len: usize,
    /// The headers on the screen, each since when it has stood there.
    heads: Vec<(PageHead, Instant)>,
    /// The Keeps the last draw showed ready, each where it stood: one that has moved since is
    /// another, and starts as not ready.
    lit: HashSet<KeepAt>,
}

impl Read {
    /// The page was drawn, or, as None, nothing of it that can be read: put away, or something
    /// stands over it.
    pub fn drew(&mut self, drawn: Option<Drawn>) {
        self.drawn = drawn;
    }

    /// What was last drawn is on the screen, at `now`.
    pub fn presented(&mut self, now: Instant) {
        let Some(drawn) = &self.drawn else {
            self.heads.clear();
            self.undo = None;
            return;
        };
        if self.of != Some(drawn.of) {
            *self = Self {
                of: Some(drawn.of),
                drawn: self.drawn.take(),
                ..Self::default()
            };
        }
        let Some(drawn) = &self.drawn else {
            return;
        };
        // Only complete rows survive a reflow. Fragment numbers from
        // different widths may overlap or skip text between them.
        if self.width != drawn.width {
            self.lines.clear();
            self.width = drawn.width;
        }
        self.undo = drawn.undo;
        for PageLine { row, line, of } in &drawn.lines {
            if self.rows.contains(row) {
                continue;
            }
            let lines = self.lines.entry(*row).or_default();
            lines.insert(*line);
            if lines.len() >= *of {
                self.lines.remove(row);
                self.rows.insert(*row);
            }
        }
        self.starts.extend(drawn.starts.iter().copied());
        (self.hunks, self.len) = (drawn.hunks, drawn.rows);
        let before = std::mem::take(&mut self.heads);
        self.heads = (drawn.heads.iter())
            .map(|head| {
                let since = (before.iter()).find(|(b, _)| b == head).map(|(_, at)| *at);
                (head.clone(), since.unwrap_or(now))
            })
            .collect();
    }

    /// The screen shows none of the window: no button's time runs till it's presented again.
    /// What was read stays read.
    pub fn unseen(&mut self) {
        self.heads.clear();
        self.undo = None;
    }

    /// The first row of hunk `hunk` from its header at `row` that hasn't been read, and whether
    /// only its end is missing. None where all of it has been.
    fn missing(&self, hunk: usize, row: usize) -> Option<&'static str> {
        let end = if hunk + 1 >= self.hunks {
            Some(self.len)
        } else {
            (self.starts.range(row + 1..).next()).map(|(at, _)| *at)
        };
        let unread = (row..end.unwrap_or(self.len)).find(|r| !self.rows.contains(r))?;
        let after = self.rows.range(unread..end.unwrap_or(self.len)).next();
        Some(if after.is_none() {
            TO_THE_END
        } else {
            ALL_OF_IT
        })
    }

    /// The Keeps that can be pressed at `now`, each where it stands, for the draw that comes to
    /// show it.
    pub fn light(&mut self, of: (ObjectId, u64), now: Instant) -> HashSet<KeepAt> {
        self.lit = if self.of == Some(of) {
            (self.heads.iter())
                .filter(|(_, since)| now.saturating_duration_since(*since) >= WAIT)
                .filter(|(head, _)| self.missing(head.hunk, head.row).is_none())
                .filter_map(|(head, _)| head.keep())
                .collect()
        } else {
            HashSet::new()
        };
        self.lit.clone()
    }

    /// When a Keep not shown ready will be, by standing there: the window is drawn again then.
    pub fn wake(&self) -> Option<Instant> {
        (self.heads.iter())
            .filter(|(head, _)| head.keep().is_some_and(|at| !self.lit.contains(&at)))
            .filter(|(head, _)| self.missing(head.hunk, head.row).is_none())
            .map(|(_, since)| *since + WAIT)
            .min()
    }

    /// The button on the screen at a cell, with the hunk it's of.
    pub fn button(&self, x: u16, y: u16) -> Option<(HunkButton, &PageHead)> {
        let (head, _) = self.heads.iter().find(|(head, _)| head.y == y)?;
        let on = |(_, from, to): &&(HunkButton, u16, u16)| (*from..*to).contains(&x);
        head.buttons.iter().find(on).map(|(b, ..)| (*b, head))
    }

    /// The page the person has in front of them, and its revision.
    pub fn of(&self) -> Option<(ObjectId, u64)> {
        self.of
    }

    /// How long Keep on `head` has stood there, or why it can't be pressed yet.
    pub fn keep(&self, head: &PageHead, now: Instant) -> Result<Duration, &'static str> {
        if let Some(why) = self.missing(head.hunk, head.row) {
            return Err(why);
        }
        (self.heads.iter())
            .find(|(h, _)| h == head)
            .map(|(_, since)| now.saturating_duration_since(*since))
            .filter(|stood| *stood >= WAIT)
            .ok_or(JUST_THERE)
    }
}
