//! Typed edits shown before the server has them (#111): each waits here, drawn over the
//! replica, until the batch that carries it comes back (`Splice::by`). Someone else's edit
//! that arrives first moves the waiting ones past it; one they overlap stops the prediction
//! for that document, and what the server decided is drawn when it comes.

use cellix_wire::state::{ObjectId, Outcome, Reply};

use crate::state::replica::{Applied, Doc, Replica};

/// An edit sent and not yet in the replica, in the coordinates of the replica's text with
/// the edits before it applied.
#[derive(Clone, Debug)]
pub struct Pending {
    pub serial: u64,
    pub id: ObjectId,
    pub at: u64,
    pub remove: u64,
    pub insert: String,
}

impl Pending {
    fn delta(&self) -> i64 {
        self.insert.len() as i64 - self.remove as i64
    }
}

/// A caret in predicted text. Follow remote splices in the same coordinates
/// as the pending edits, before the latter are confirmed or dropped.
#[derive(Debug)]
pub(super) struct Mark {
    pub id: ObjectId,
    pub at: u64,
    pub anchor: Option<u64>,
    pub refused: bool,
}

impl Mark {
    fn refuse(&mut self, at: u64) {
        self.refused = true;
        self.at = at;
        self.anchor = None;
    }

    fn shift(&mut self, at: u64, remove: u64, insert: u64) {
        let moved = |p: u64| {
            if p < at || (self.refused && p == at) {
                p
            } else {
                at + insert + p.saturating_sub(at + remove)
            }
        };
        self.at = moved(self.at);
        self.anchor = self.anchor.map(moved);
    }
}

/// The window's edits waiting for the server.
#[derive(Debug, Default)]
pub struct Prediction {
    pending: Vec<Pending>,
}

impl Prediction {
    pub fn len(&self) -> usize {
        self.pending.len()
    }

    pub fn is_empty(&self) -> bool {
        self.pending.is_empty()
    }

    pub fn push(&mut self, pending: Pending) {
        self.pending.push(pending);
    }

    /// Document `id` as the person sees it: the replica's, with the waiting edits on it.
    pub fn shown(&self, replica: &Replica, id: ObjectId) -> Option<Doc> {
        let mut doc = replica.doc(id)?.clone();
        for p in self.pending.iter().filter(|p| p.id == id) {
            if doc.splice_text(p.at, p.remove, &p.insert).is_err() {
                break;
            }
        }
        Some(doc)
    }

    /// Follows a batch: its own splices confirm waiting edits, anyone else's move them.
    pub(super) fn applied(
        &mut self,
        replica: &Replica,
        applied: &Applied,
        mut mark: Option<&mut Mark>,
    ) {
        for splice in &applied.splices {
            if splice.by != 0 {
                if let Some(at) = self.pending.iter().position(|p| p.serial == splice.by) {
                    self.pending.remove(at);
                }
                continue;
            }
            let here = mark.as_deref_mut().filter(|m| m.id == splice.id);
            match self.rebase(splice.id, splice.at, splice.remove, splice.insert) {
                Ok(at) => {
                    if let Some(m) = here {
                        m.shift(at, splice.remove, splice.insert);
                    }
                }
                Err(at) => {
                    if let Some(m) = here {
                        m.refuse(at);
                    }
                    self.pending.retain(|p| p.id != splice.id);
                }
            }
        }
        // The server sends the batch through a refused serial before its
        // explanation. An edit still waiting then wasn't in the batch.
        if !applied.snapshot
            && let Some(m) = mark
            && let Some(p) = self
                .pending
                .iter()
                .find(|p| p.id == m.id && p.serial <= replica.through)
        {
            m.refuse(p.at);
        }
        self.pending.retain(|p| p.serial > replica.through);
    }

    /// Moves the pending edits of `id` past someone else's splice. Return its position
    /// in predicted text, or the start of the first overlapping edit.
    fn rebase(&mut self, id: ObjectId, at: u64, remove: u64, insert: u64) -> Result<u64, u64> {
        let (mut at, remove, insert) = (at as i64, remove as i64, insert as i64);
        for p in self.pending.iter_mut().filter(|p| p.id == id) {
            let (p_at, p_end) = (p.at as i64, (p.at + p.remove) as i64);
            if at + remove <= p_at {
                // Theirs is before: ours moves. Two put in at one place: theirs first.
                p.at = (p_at + insert - remove) as u64;
            } else if at >= p_end {
                // Theirs is after: it moves past ours for the next pending edit.
                at += p.delta();
            } else {
                return Err(p.at);
            }
        }
        Ok(at as u64)
    }

    /// An answer the delta didn't carry: a refused edit stops the prediction of its document.
    /// Says whether it was refused.
    pub fn reply(&mut self, reply: &Reply) -> bool {
        if matches!(reply.outcome, Outcome::Done | Outcome::NoChange) {
            return false;
        }
        if let Some(p) = self.pending.iter().find(|p| p.serial == reply.serial) {
            let id = p.id;
            self.pending.retain(|p| p.id != id);
        }
        true
    }
}
