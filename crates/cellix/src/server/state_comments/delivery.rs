//! A delivery stays with the connection that requested it, including
//! while an agent it started is still painting its first prompt.
use super::*;
use cellix_wire::comments::{Destination, SendWhat};
use cellix_wire::state::{ObjectId, Shell};
use std::time::{Duration, Instant};

#[derive(Debug)]
pub(super) struct Pending {
    pub serial: u64,
    pub what: SendWhat,
    pub thread: u32,
    target: u64,
    started: Instant,
    set: u64,
    prompt: Vec<cellix_review::Thread>,
    path: Option<String>,
}

impl CommentsLink {
    pub fn delivering(&self) -> bool {
        self.pending.is_some()
    }

    pub fn deliver(
        &mut self,
        app: &mut App,
        shell: Option<&Shell>,
        sizes: &HashMap<ObjectId, (u16, u16)>,
        (serial, revision): (u64, u64),
        thread: u32,
        request: (Destination, SendWhat),
    ) -> Result<(), String> {
        let (to, what) = request;
        let stale = "The comments changed. Check them before sending";
        if !self.sends
            || self.asking.is_some()
            || self.pending.is_some()
            || app.state_question().is_some()
        {
            return Err("Finish the current action before sending comments".into());
        }
        let shown = self.held.as_ref().ok_or(stale)?;
        let shell = shell.ok_or(stale)?;
        // One comment goes by its own words, as the window showed them when it was pressed:
        // another's change, sent since or not yet, is no reason to turn it down. What sends
        // them all goes by them all.
        let same = match what {
            SendWhat::One => shown.card(thread).is_some_and(|card| {
                revision <= shown.revision
                    && (self.since.get(&thread)).is_some_and(|since| *since <= revision)
                    && app.state_current_comment(&card.thread).is_ok()
            }),
            _ => self.mark == Some(app.state_threads_mark()) && shown.revision == revision,
        };
        if self.set != app.state_threads_set() || !same {
            return Err(stale.into());
        }
        let path = match what {
            SendWhat::One => {
                if !shown.card(thread).is_some_and(|c| !c.thread.resolved) {
                    return Err(stale.into());
                }
                None
            }
            SendWhat::Waiting => {
                if app.changed_review_notes(&self.notes).is_some() {
                    return Err(stale.into());
                }
                None
            }
            SendWhat::Review { file } => {
                let name = shell
                    .tabs
                    .iter()
                    .find(|t| t.id == file && !t.path.is_empty())
                    .ok_or("Open the document to check first")?
                    .path
                    .clone();
                if app.state_comment_file(file).as_ref() != Some(&name) {
                    return Err("The file changed. Check it again".into());
                }
                Some(name)
            }
        };
        match to {
            Destination::Program { id, serial, name } => {
                let known = shell.programs.iter().any(|p| {
                    p.id == id
                        && p.serial == serial
                        && p.name == name
                        && !p.shell
                        && !p.exited
                        && !p.browser
                        && !p.task
                });
                if !known
                    || !app
                        .state_session(id)
                        .is_some_and(|s| s.serial() == serial && s.name == name)
                {
                    return Err("That agent changed. Check the recipient".into());
                }
                if sizes.contains_key(&id) {
                    app.claim_program_sizes(sizes);
                }
                app.state_deliver_comments(id, what, thread, &self.notes)
            }
            Destination::Outside(name) if what == SendWhat::One && name == shown.agent.name => {
                app.state_outside_comment(thread, &name)
            }
            Destination::Start(agent) if what != SendWhat::Waiting => {
                let prompt = app.state_prompt_threads(what, thread);
                let target = app.start_comment_agent(agent)?;
                self.pending = Some(Pending {
                    serial,
                    what,
                    thread,
                    target,
                    started: Instant::now(),
                    set: self.set,
                    prompt,
                    path,
                });
                Ok(())
            }
            _ => Err("Choose an agent to send to".into()),
        }
    }

    pub fn poll_delivery(
        &mut self,
        app: &mut App,
        sizes: &HashMap<ObjectId, (u16, u16)>,
    ) -> Option<(u64, Result<(), String>)> {
        let pending = self.pending.as_ref()?;
        let running = app
            .state_session(pending.target)
            .filter(|s| s.agent() && !s.task());
        if let Some(s) = running
            && !s.settled(Duration::from_millis(1200))
            && pending.started.elapsed() < Duration::from_secs(30)
        {
            return None;
        }
        let pending = self.pending.take()?;
        let path = match pending.what {
            SendWhat::Review { file } => app.state_comment_file(file),
            _ => None,
        };
        let result = if running.is_none() || pending.started.elapsed() >= Duration::from_secs(30) {
            Err("The selected agent did not become ready. Nothing sent".into())
        } else if pending.set != app.state_threads_set()
            || !app.same_state_prompt(pending.what, pending.thread, &pending.prompt)
            || pending.path != path
            || app.state_question().is_some()
        {
            Err("The review changed while the agent started. Nothing sent".into())
        } else {
            if sizes.contains_key(&pending.target) {
                app.claim_program_sizes(sizes);
            }
            app.state_deliver_comments(pending.target, pending.what, pending.thread, &self.notes)
        };
        Some((pending.serial, result))
    }
}
