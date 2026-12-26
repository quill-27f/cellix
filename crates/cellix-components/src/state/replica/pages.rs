//! A window's copy of the pages it watches (#134): for now Review's diff pages, each its head's
//! facts, the rows it holds (`crate::page::Rows`) and their colours. A page's watch takes its
//! generation from the one count per object the documents and programs use.

use std::collections::HashMap;

use cellix_wire::page::RowId;
use cellix_wire::review::{DiffHead, Row};
use cellix_wire::state::{Change, DiffFill, DiffHead as Head, Lines, ObjectId, Run, Watch};

use super::{Applied, Problem, Replica, staged};
use crate::page::{Rows, Took};

/// One diff page as held.
#[derive(Clone, Debug)]
pub struct Diff {
    /// What its head says of the file and its hunks.
    pub head: DiffHead,
    pub rows: Rows<Row>,
    /// Each held row's runs, its old side's then its new side's, at the revision held.
    colours: HashMap<RowId, (Vec<Run>, Vec<Run>)>,
}

impl Diff {
    fn new(head: DiffHead) -> Self {
        Self {
            head,
            rows: Rows::default(),
            colours: HashMap::new(),
        }
    }

    /// How a row's two sides are coloured, once that has come.
    pub fn colours(&self, id: RowId) -> Option<&(Vec<Run>, Vec<Run>)> {
        self.colours.get(&id)
    }

    fn held(&self) -> std::collections::HashSet<RowId> {
        (self.rows.held())
            .filter_map(|index| self.rows.row(index).map(|(id, _)| *id))
            .collect()
    }

    /// Lets go of colours of rows no longer held.
    fn prune(&mut self) {
        let held = self.held();
        self.colours.retain(|id, _| held.contains(id));
    }

    /// Takes the colours of the rows held, old side's and new side's: one scrolled away since
    /// they were sent has none here.
    fn colour(&mut self, rows: Vec<(RowId, Vec<Run>, Vec<Run>)>) -> Took {
        let held = self.held();
        let mut took = Took::Passed;
        for (row, old, new) in rows {
            let now = (old, new);
            if held.contains(&row) && self.colours.get(&row) != Some(&now) {
                self.colours.insert(row, now);
                took = Took::Changed;
            }
        }
        took
    }
}

impl Replica {
    /// A diff page this window was offered or watches.
    pub fn diff(&self, id: ObjectId) -> Option<&Diff> {
        self.diffs.get(&id)
    }

    pub fn diff_mut(&mut self, id: ObjectId) -> Option<&mut Diff> {
        self.diffs.get_mut(&id)
    }

    /// A watch of rows `ranges` of a diff page whose head has come, at the revision held, with
    /// the next generation: the server sends the rows of them not held. Rows held outside them
    /// go, except the anchor's.
    pub fn watch_diff(&mut self, id: ObjectId, ranges: Vec<Lines>) -> Option<Watch> {
        let diff = self.diffs.get_mut(&id)?;
        let generation = self.generations.entry(id).or_default();
        *generation += 1;
        let need = diff.rows.watch(*generation, ranges.clone());
        diff.prune();
        Some(Watch {
            id,
            generation: *generation,
            ranges,
            need,
            resolution: 0,
            revision: diff.rows.revision(),
        })
    }

    /// Lets go of a diff page: the server stops sending it.
    pub fn unwatch_diff(&mut self, id: ObjectId) -> Watch {
        self.diffs.remove(&id);
        self.unwatch(id)
    }

    /// A diff page as a snapshot sends it. A snapshot is a reset: the page starts empty,
    /// with nothing of what was held under its identity, no rows, ranges or anchor, but for
    /// the count of its watches, which the server still answers. Rows in it are taken only
    /// where they name this snapshot, `seq`, as rows in a batch are only after it (`change`).
    pub(super) fn snapshot_diff(
        &self,
        head: Head,
        fills: Vec<DiffFill>,
        seq: u64,
    ) -> Result<(ObjectId, Diff), Problem> {
        let id = head.id;
        let bad = |why: String| Problem::Resync { ids: vec![id], why };
        let mut diff = Diff::new(head.of.clone());
        let sent = fills.iter().map(|f| f.generation).max().unwrap_or(0);
        let generation = self.generations.get(&id).copied().unwrap_or(sent);
        diff.rows = Rows::started(head.revision, head.rows, generation);
        for fill in fills {
            if fill.id != id {
                return Err(bad("rows of another page in its snapshot".into()));
            }
            if fill.reset != seq {
                continue;
            }
            diff.rows.fill(fill).map_err(bad)?;
        }
        Ok((id, diff))
    }
}

/// A diff page's change, taken into the batch's working copies: `work` holds each page this
/// batch changed, copied from `held` once, and `reset` the snapshot held. A head for a page not held offers it; anything else
/// for one not held is passed over, let go of since.
pub(super) fn change(
    work: &mut HashMap<ObjectId, Diff>,
    held: &HashMap<ObjectId, Diff>,
    reset: u64,
    change: Change,
    applied: &mut Applied,
) -> Result<(), Problem> {
    let id = match &change {
        Change::DiffHead(head) => head.id,
        Change::DiffRows(fill) => fill.id,
        Change::DiffEdits(edits) => edits.head.id,
        Change::DiffColours { id, .. } => *id,
        _ => return Ok(()),
    };
    let bad = |why: String| Problem::Resync { ids: vec![id], why };
    if let Change::DiffHead(head) = &change
        && !work.contains_key(&id)
        && !held.contains_key(&id)
    {
        work.insert(id, Diff::new(head.of.clone()));
    }
    let Some(diff) = staged(work, held, id) else {
        return Ok(());
    };
    let took = match change {
        Change::DiffHead(head) => {
            let same = diff.head == head.of;
            diff.head = head.of;
            match diff.rows.head(head.revision, head.rows) {
                // The rows stand, and what's said of their hunks changed.
                Took::Passed if !same => Took::Changed,
                took => took,
            }
        }
        // Made before the snapshot this replica started from: it's of another page.
        Change::DiffRows(fill) if fill.reset != reset => Took::Passed,
        Change::DiffRows(fill) => diff.rows.fill(fill).map_err(bad)?,
        Change::DiffEdits(edits) => {
            let edits = *edits;
            let took = (diff.rows)
                .edits(
                    edits.from,
                    edits.edits,
                    edits.head.revision,
                    edits.head.rows,
                )
                .map_err(bad)?;
            diff.head = edits.head.of;
            took
        }
        Change::DiffColours { revision, rows, .. } => {
            if revision == diff.rows.revision() {
                diff.colour(rows)
            } else {
                Took::Passed
            }
        }
        _ => Took::Passed,
    };
    // Of another revision or a watch before: the page is as it was.
    if took == Took::Passed {
        return Ok(());
    }
    diff.prune();
    if took == Took::Dropped && !applied.dropped.contains(&id) {
        applied.dropped.push(id);
    }
    if !applied.pages.contains(&id) {
        applied.pages.push(id);
    }
    Ok(())
}

#[cfg(test)]
mod tests;
