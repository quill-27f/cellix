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
    pub pane: usize,
    /// Whether it's where the keyboard is, so a refused edit was made there.
    pub keys: bool,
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
        // What's put in at a selection's end isn't in it, as what's put in at its start isn't.
        let end = (self.anchor.filter(|a| *a != self.at)).map(|a| a.max(self.at));
        for p in std::iter::once(&mut self.at).chain(&mut self.anchor) {
            let put_in = remove == 0 && !self.refused && end != Some(*p);
            if *p >= at + remove && (*p > at || put_in) {
                *p = *p - remove + insert;
            } else if *p > at {
                // In what was replaced, as a line or a whole file is by an editor that sends
                // it again: as far into what took its place.
                *p = at + insert.min(*p - at);
            }
        }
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

    /// Whether an edit of `id` waits.
    pub fn waits(&self, id: ObjectId) -> bool {
        self.pending.iter().any(|p| p.id == id)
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
    pub(super) fn applied(&mut self, replica: &Replica, applied: &Applied, marks: &mut [Mark]) {
        for splice in &applied.splices {
            if splice.by != 0 {
                if let Some(at) = self.pending.iter().position(|p| p.serial == splice.by) {
                    self.pending.remove(at);
                }
                continue;
            }
            let here = marks.iter_mut().filter(|m| m.id == splice.id);
            match self.rebase(splice.id, splice.at, splice.remove, splice.insert) {
                Ok(at) => {
                    for m in here {
                        m.shift(at, splice.remove, splice.insert);
                    }
                }
                Err(at) => {
                    for m in here.filter(|m| m.keys) {
                        m.refuse(at);
                    }
                    self.pending.retain(|p| p.id != splice.id);
                }
            }
        }
        // The server sends the batch through a refused serial before its
        // explanation. An edit still waiting then wasn't in the batch, unless the
        // document was sent afresh, as one still loading is: its new text has the edit.
        let whole = |id| applied.snapshot || applied.afresh.contains(&id);
        for m in marks.iter_mut().filter(|m| m.keys && !whole(m.id)) {
            let mut late = self.pending.iter().filter(|p| p.serial <= replica.through);
            if let Some(p) = late.find(|p| p.id == m.id) {
                m.refuse(p.at);
            }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_caret_moves_past_whats_put_in_before_it_and_stays_in_whats_replaced() {
        let moved = |from: u64, (at, remove, insert): (u64, u64, u64)| {
            let mut mark = Mark {
                pane: 0,
                keys: true,
                id: 1,
                at: from,
                anchor: None,
                refused: false,
            };
            mark.shift(at, remove, insert);
            mark.at
        };
        assert_eq!(moved(5, (0, 0, 3)), 8, "put in before");
        assert_eq!(moved(5, (5, 0, 3)), 8, "put in at it");
        assert_eq!(moved(5, (6, 2, 9)), 5, "after");
        assert_eq!(moved(5, (1, 4, 0)), 1, "taken out up to it");
        // An editor that sends a line or the file again.
        assert_eq!(moved(0, (0, 8, 9)), 0);
        assert_eq!(moved(5, (0, 8, 9)), 5);
        assert_eq!(moved(5, (0, 8, 2)), 2);
        for at in [(2, Some(5)), (5, Some(2))] {
            let mut mark = Mark {
                pane: 0,
                keys: true,
                id: 1,
                at: at.0,
                anchor: at.1,
                refused: false,
            };
            mark.shift(5, 0, 4);
            assert_eq!((mark.at, mark.anchor), at, "put in after a selection");
            mark.shift(2, 0, 1);
            assert_eq!((mark.at, mark.anchor), (at.0 + 1, at.1.map(|a| a + 1)));
        }
    }
}
