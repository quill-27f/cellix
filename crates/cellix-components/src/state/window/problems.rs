//! F8 from the focused pane, including repeated presses between two batches.
//! The server knows all the diagnostics. Only one message crosses the wire.
use super::{Applied, Out, Place, Replica, Window};
use cellix_input::Command;
use cellix_wire::state::{Action, ObjectId};
use cellix_wire::{Input, MouseKind};

#[derive(Debug)]
pub(super) struct Walk {
    id: ObjectId,
    pane: usize,
    revision: u64,
    from: Place,
    forward: bool,
    extra: i32,
    serial: u64,
}

impl Window {
    pub(super) fn continues_walk(&self, input: &Input) -> bool {
        match input {
            Input::Key { key, mods, .. } => matches!(
                self.bindings.command(cellix_wire::key_event(*key, *mods)),
                Some(Command::NextProblem | Command::PreviousProblem)
            ),
            Input::Mouse {
                kind: MouseKind::Move | MouseKind::Up,
                ..
            } => true,
            _ => false,
        }
    }

    fn at_problem_origin(&self, replica: &Replica, w: &Walk) -> bool {
        self.file() == Some(w.id)
            && self.focus == w.pane
            && !self.side.focused
            && self.panes[w.pane].view().caret == w.from
            && self.pending() == 0
            && replica
                .doc(w.id)
                .is_some_and(|doc| doc.known && doc.head.revision == w.revision)
    }

    pub(super) fn walk_problems(&mut self, replica: &Replica, forward: bool) -> Vec<Out> {
        let Some(id) = self.file() else {
            return Vec::new();
        };
        let Some(doc) = replica.doc(id).filter(|d| d.known && self.pending() == 0) else {
            self.said = Some("Waiting for the file before checking problems".into());
            return Vec::new();
        };
        let from = self.panes[self.focus].view().caret;
        let (forward, extra) = match self.problem.take() {
            Some(w) if self.at_problem_origin(replica, &w) => (
                w.forward,
                w.extra.saturating_add(if forward { 1 } else { -1 }),
            ),
            _ => (forward, 0),
        };
        let out = self.act_on(
            replica,
            id,
            Action::StepProblem {
                line: from.0,
                forward,
                extra,
            },
        );
        self.problem = Some(Walk {
            id,
            pane: self.focus,
            revision: doc.head.revision,
            from,
            forward,
            extra,
            serial: self.serial,
        });
        out
    }

    pub(super) fn problem_arrived(&mut self, replica: &Replica, applied: &Applied) {
        let Some(w) = self.problem.take() else { return };
        if applied.snapshot || !self.at_problem_origin(replica, &w) {
            return;
        }
        if replica.through < w.serial {
            self.problem = Some(w);
            return;
        }
        let Some(reply) = applied.problem.as_ref().filter(|r| r.serial == w.serial) else {
            return;
        };
        let Some((line, message)) = &reply.found else {
            self.said = Some("No problems in this file".into());
            return;
        };
        let last = replica.doc(w.id).unwrap().head.lines.saturating_sub(1);
        let pane = &mut self.panes[w.pane];
        pane.place((last.min(*line), 0), false);
        pane.show_caret();
        self.said = Some(message.clone());
    }
}
