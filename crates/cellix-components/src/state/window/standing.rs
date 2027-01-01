//! Where the person stands in the file in front, told to the server while an agent listens:
//! Claude Code is shown what's selected, as VS Code shows it. A window keeps its caret to
//! itself otherwise, and says nothing (#134).
use std::time::{Duration, Instant};

use super::{Out, Replica, Window};
use cellix_wire::state::{Action, ObjectId};

/// Between one telling and the next, so a drag or a held arrow is a few words on a slow link.
const APART: Duration = Duration::from_millis(150);

#[derive(Debug, Default)]
pub(super) struct Standing {
    told: Option<(ObjectId, u64, u64)>,
    at: Option<Instant>,
    /// When what changed since is told.
    due: Option<Instant>,
}

impl Standing {
    pub fn wake(&self) -> Option<Instant> {
        self.due
    }
}

impl Window {
    /// Tells where the selection is now, where that changed since it was told.
    pub fn tell_standing(&mut self, replica: &Replica, now: Instant) -> Vec<Out> {
        self.standing.due = None;
        if !replica.explorer.heard {
            self.standing = Standing::default();
            return Vec::new();
        }
        // The server's places are those of the text it has: an edit on its way comes first.
        if self.pending() != 0 {
            return Vec::new();
        }
        let here = self.file().and_then(|id| {
            let (from, to) = self.panes[self.focus].range(replica.doc(id)?)?;
            Some((id, from, to))
        });
        let Some((_, from, to)) = here.filter(|_| here != self.standing.told) else {
            return Vec::new();
        };
        if let Some(next) = self.standing.at.map(|at| at + APART).filter(|at| now < *at) {
            self.standing.due = Some(next);
            return Vec::new();
        }
        (self.standing.told, self.standing.at) = (here, Some(now));
        self.act(replica, Action::Standing { from, to })
    }
}
