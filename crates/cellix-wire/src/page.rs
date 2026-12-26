//! A page on the state route (0.41, #134): rows of one surface's own type, kept by a window
//! as a sparse cache it watches by ranges, as a document's lines are. Each surface has its own
//! `Object` and `Change` arms over these, so an older peer passes over one it doesn't know.
//! See `docs/plans/client-drawing.md` section 9.
//!
//! A page changes only by a whole row put in place of another, rows added at its end, its
//! tail cut, or everything held of it let go; a fill sends rows a window watched, at one
//! revision, for one watch. The server sends a page's edits before any fill at the revision
//! they make, so a fill never comes ahead of what makes its revision.

use serde::{Deserialize, Serialize};

use crate::state::ObjectId;

/// A row's identity: never used again in its page's life, so a scroll anchored to one finds it
/// after the rows around it changed.
pub type RowId = u64;

/// A page's head: its revision, how many rows it has at that revision, and the surface's own
/// facts about it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Head<H> {
    pub id: ObjectId,
    /// Counts up with each change; 0 is never a page's, and in a watch means it holds none.
    pub revision: u64,
    pub rows: u32,
    pub of: H,
}

/// Rows `first..` of a page at `revision`, sent for the watch `generation`: they fill only the
/// slots of that revision.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Fill<R> {
    pub id: ObjectId,
    pub revision: u64,
    pub generation: u32,
    /// The batch of the last snapshot sent before it, which started every page again: rows
    /// made before that snapshot never land on what it sent, whatever they're numbered.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub reset: u64,
    pub first: u32,
    pub rows: Vec<(RowId, R)>,
}

fn is_zero(n: &u64) -> bool {
    *n == 0
}

impl<R> Fill<R> {
    /// The rows it fills, half-open.
    pub fn lines(&self) -> crate::state::Lines {
        crate::state::Lines::new(self.first, self.first + self.rows.len() as u32)
    }
}

/// One change to a page.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Edit<R> {
    /// The row at `at` becomes this one, with its own identity.
    Replace { at: u32, row: (RowId, R) },
    /// Rows added at the end.
    Append(Vec<(RowId, R)>),
    /// Every row from `rows` on goes.
    Truncate { rows: u32 },
    /// Everything held goes, and the page has as many rows as the head the edits make says:
    /// the window watches it again.
    Invalidate,
    #[serde(untagged)]
    Unknown(rmpv::Value),
}

/// What changed between two revisions of a page, in order, and the head they leave.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Edits<R, H> {
    pub from: u64,
    pub edits: Vec<Edit<R>>,
    pub head: Head<H>,
}
