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
    pub fn applied(&mut self, replica: &Replica, applied: &Applied) {
        for splice in &applied.splices {
            if splice.by != 0 {
                if let Some(at) = self.pending.iter().position(|p| p.serial == splice.by) {
                    self.pending.remove(at);
                }
                continue;
            }
            if !self.rebase(splice.id, splice.at, splice.remove, splice.insert) {
                self.pending.retain(|p| p.id != splice.id);
            }
        }
        self.pending.retain(|p| p.serial > replica.through);
    }

    /// Moves the pending edits of `id` past someone else's splice. False where they overlap.
    fn rebase(&mut self, id: ObjectId, at: u64, remove: u64, insert: u64) -> bool {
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
                return false;
            }
        }
        true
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
