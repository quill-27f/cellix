//! What a window holds of a page on the state route (#134): rows by index at one revision,
//! with holes where none has come, and the row its scroll is anchored to. It takes a page's
//! edits and fills and nothing else; the replica keeps one for each page it watches. See
//! `cellix_wire::page`.

use std::collections::BTreeMap;

use cellix_wire::page::{Edit, Fill, RowId};
use cellix_wire::state::Lines;

/// What a fill or a batch of edits did to what's held.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Took {
    /// Rows came or changed.
    Changed,
    /// It was for an older revision, or a watch that no longer looks there: nothing changed.
    Passed,
    /// What was held went, as a gap or `Invalidate`: the window watches again.
    Dropped,
}

/// A page's rows as a window holds them.
#[derive(Clone, Debug)]
pub struct Rows<R> {
    /// The revision held; 0 before a head has come.
    revision: u64,
    len: u32,
    held: BTreeMap<u32, (RowId, R)>,
    /// The newest watch sent, and what it looks at and asked for.
    generation: u32,
    ranges: Vec<Lines>,
    coming: Vec<Lines>,
    /// The row the scroll keeps in place, and where it was last seen.
    anchor: Option<(RowId, u32)>,
}

impl<R> Default for Rows<R> {
    fn default() -> Self {
        Self {
            revision: 0,
            len: 0,
            held: BTreeMap::new(),
            generation: 0,
            ranges: Vec::new(),
            coming: Vec::new(),
            anchor: None,
        }
    }
}

impl<R: Clone> Rows<R> {
    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub fn len(&self) -> u32 {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub fn generation(&self) -> u32 {
        self.generation
    }

    /// The row at `index`, or None for a hole.
    pub fn row(&self, index: u32) -> Option<&(RowId, R)> {
        self.held.get(&index)
    }

    /// Indexes held, in order.
    pub fn held(&self) -> impl Iterator<Item = u32> + '_ {
        self.held.keys().copied()
    }

    /// Whether rows at `index` were asked for and haven't come.
    pub fn coming(&self, index: u32) -> bool {
        self.coming.iter().any(|c| c.contains(index))
    }

    /// The page's head at `revision` with `rows` rows. Another revision than the one held lets
    /// go of every row: the window watches again from it.
    pub fn head(&mut self, revision: u64, rows: u32) -> Took {
        if revision == self.revision && rows == self.len {
            return Took::Passed;
        }
        let dropped = !self.held.is_empty() || !self.coming.is_empty();
        self.revision = revision;
        self.len = rows;
        self.held.clear();
        self.coming.clear();
        if dropped {
            Took::Dropped
        } else {
            Took::Changed
        }
    }

    /// The page as a snapshot sends it: its head at `revision`, nothing held or looked at,
    /// and `generation` the newest watch sent.
    pub fn started(revision: u64, rows: u32, generation: u32) -> Self {
        Self {
            revision,
            len: rows,
            generation,
            ..Self::default()
        }
    }

    /// The rows of `ranges` not held: what a watch of them asks for. With no head, all of
    /// them.
    pub fn missing(&self, ranges: &[Lines]) -> Vec<Lines> {
        if self.revision == 0 {
            return ranges.iter().filter(|r| !r.is_empty()).copied().collect();
        }
        let mut out = Vec::new();
        for r in ranges {
            let end = r.end.min(self.len);
            let mut at = r.start;
            // Past the page's end, as after rows went from it: there's nothing there to ask for.
            if at >= end {
                continue;
            }
            for index in self.held.range(r.start..end).map(|(index, _)| *index) {
                if index > at {
                    out.push(Lines::new(at, index));
                }
                at = index + 1;
            }
            if at < end {
                out.push(Lines::new(at, end));
            }
        }
        out
    }

    /// A watch of `ranges` with `generation`: rows held outside them go, except the anchor's,
    /// and what's missing is asked for and returned.
    pub fn watch(&mut self, generation: u32, ranges: Vec<Lines>) -> Vec<Lines> {
        self.generation = generation;
        self.evict(&ranges);
        let need = self.missing(&ranges);
        self.coming = need.clone();
        self.ranges = ranges;
        need
    }

    /// Lets go of rows outside `keep`, except the anchor's.
    pub fn evict(&mut self, keep: &[Lines]) {
        let anchor = self.anchor.map(|(id, _)| id);
        self.held.retain(|index, (id, _)| {
            keep.iter().any(|k| k.contains(*index)) || Some(*id) == anchor
        });
    }

    /// Rows a watch asked for. One of the held revision fills its slots: for the newest watch
    /// all of them, for an older one only where the newest still looks, so a window scrolling
    /// faster than answers come still gets its rows (#111). One of an older revision is passed
    /// over, the edits since having come first; one of a newer revision, or past the end, or
    /// for a watch never sent, is an error, and the page is asked for again.
    pub fn fill(&mut self, fill: Fill<R>) -> Result<Took, String> {
        if fill.revision < self.revision {
            return Ok(Took::Passed);
        }
        if fill.revision > self.revision {
            return Err("rows of a revision whose head hasn't come".into());
        }
        if fill.generation > self.generation {
            return Err("rows for a watch never sent".into());
        }
        let lines = fill.lines();
        if lines.end > self.len {
            return Err("rows past the page's end".into());
        }
        let older = fill.generation < self.generation;
        let mut took = false;
        for (n, row) in fill.rows.into_iter().enumerate() {
            let index = lines.start + n as u32;
            if older && !self.ranges.iter().any(|r| r.contains(index)) {
                continue;
            }
            self.held.insert(index, row);
            took = true;
        }
        if !older {
            self.coming = cut(&self.coming, lines);
        }
        Ok(if took { Took::Changed } else { Took::Passed })
    }

    /// Edits from revision `from`, making `revision` of `rows` rows. Edits from another
    /// revision are a gap: what's held goes, as `Invalidate`.
    pub fn edits(
        &mut self,
        from: u64,
        edits: Vec<Edit<R>>,
        revision: u64,
        rows: u32,
    ) -> Result<Took, String> {
        if revision <= from {
            return Err("edits that don't move the page on".into());
        }
        if from != self.revision {
            self.head(revision, rows);
            return Ok(Took::Dropped);
        }
        let mut held = self.held.clone();
        let mut len = self.len;
        let mut dropped = false;
        for edit in edits {
            match edit {
                Edit::Replace { at, row } => {
                    if at >= len {
                        return Err("a row replaced past the page's end".into());
                    }
                    held.insert(at, row);
                }
                Edit::Append(added) => {
                    for row in added {
                        held.insert(len, row);
                        len += 1;
                    }
                }
                Edit::Truncate { rows } => {
                    if rows > len {
                        return Err("a page cut longer".into());
                    }
                    held.retain(|index, _| *index < rows);
                    len = rows;
                }
                Edit::Invalidate => {
                    // The head says how many rows there are now; none of them is held.
                    held.clear();
                    len = rows;
                    dropped = true;
                }
                Edit::Unknown(_) => return Err("an edit this window can't read".into()),
            }
        }
        if len != rows {
            return Err("edits that don't make the head's row count".into());
        }
        self.held = held;
        self.len = len;
        self.revision = revision;
        // Rows added where the window doesn't look are holes it asks for if it comes there.
        let ranges = std::mem::take(&mut self.ranges);
        self.evict(&ranges);
        self.ranges = ranges;
        // What was asked for at the older revision won't come: the window asks again.
        let asked = !self.coming.is_empty();
        self.coming.clear();
        Ok(if dropped || asked {
            Took::Dropped
        } else {
            Took::Changed
        })
    }

    /// Keeps `id`, at `index`, in place as the page changes.
    pub fn anchor(&mut self, id: RowId, index: u32) {
        self.anchor = Some((id, index));
    }

    /// Keeps no row in place: the scroll stands on one that hasn't come.
    pub fn unanchor(&mut self) {
        self.anchor = None;
    }

    pub fn anchored(&self) -> bool {
        self.anchor.is_some()
    }

    /// Where the anchor's row is now: found by its identity while it's held, else the nearest
    /// place to where it was, within the page.
    pub fn anchor_index(&self) -> Option<u32> {
        let (id, at) = self.anchor?;
        let found = (self.held.iter())
            .find(|(_, (held, _))| *held == id)
            .map(|(index, _)| *index);
        Some(found.unwrap_or(at).min(self.len.saturating_sub(1)))
    }
}

/// `ranges` without `taken`.
fn cut(ranges: &[Lines], taken: Lines) -> Vec<Lines> {
    let mut out = Vec::new();
    for r in ranges {
        if taken.end <= r.start || taken.start >= r.end {
            out.push(*r);
            continue;
        }
        if r.start < taken.start {
            out.push(Lines::new(r.start, taken.start));
        }
        if taken.end < r.end {
            out.push(Lines::new(taken.end, r.end));
        }
    }
    out
}

#[cfg(test)]
mod tests;
