//! Delivery for a state window uses its named program and file. Selecting
//! a tab on another connection never changes where the prompt goes.
use super::*;
use cellix_wire::comments::{SendWhat, Starter};

impl App {
    pub(crate) fn state_comment_file(&self, id: u64) -> Option<String> {
        self.state_buffer(id)?.path().map(|p| self.relative(p))
    }
    /// Most calls are for an unrelated delta. Only copy notes when they change.
    pub(crate) fn changed_review_notes(&self, seen: &[Comment]) -> Option<Vec<Comment>> {
        let notes = self.comments.lock().ok()?;
        (notes.as_slice() != seen).then(|| notes.clone())
    }

    /// Keep the exact cards intended for an agent still starting up.
    pub(crate) fn state_prompt_threads(&self, what: SendWhat, thread: u32) -> Vec<Thread> {
        let file = match what {
            SendWhat::Review { file } => self.state_comment_file(file),
            _ => None,
        };
        self.threads
            .iter()
            .filter(|t| match what {
                SendWhat::One => t.id == thread,
                SendWhat::Review { .. } => {
                    Some(&t.file) == file.as_ref()
                        && !t.resolved
                        && t.suggested_by.is_empty()
                        && !t.for_plan
                }
                SendWhat::Waiting => t.waiting(),
            })
            .cloned()
            .collect()
    }

    pub(crate) fn same_state_prompt(&self, what: SendWhat, thread: u32, seen: &[Thread]) -> bool {
        let now = self.state_prompt_threads(what, thread);
        now.len() == seen.len()
            && now.into_iter().zip(seen).all(|(mut t, old)| {
                // The first pass over a freshly opened document can locate a
                // unique quote for the first time without changing the message.
                if !old.placed && t.placed && old.copy == (0, 0) && t.copy == (1, 1) {
                    t.copy = old.copy;
                    t.placed = old.placed;
                }
                &t == old
                    && t.replies
                        .iter()
                        .map(|r| r.id)
                        .eq(old.replies.iter().map(|r| r.id))
            })
    }

    pub(crate) fn start_comment_agent(&mut self, agent: Starter) -> Result<u64, String> {
        if self.dock.agent_session().is_some() {
            return Err("An agent started meanwhile. Check the recipient".into());
        }
        let name = match agent {
            Starter::Claude => "open_claude",
            Starter::Codex => "open_codex",
            Starter::Gemini => "open_gemini",
        };
        self.state_command(cellix_wire::state::SHELL, name, 0)?;
        self.view
            .behalf
            .and_then(|b| b.program)
            .filter(|&id| {
                self.state_session(id)
                    .is_some_and(|s| s.agent() && !s.task())
            })
            .ok_or_else(|| "No agent started. Nothing sent".into())
    }

    pub(crate) fn state_outside_comment(&mut self, id: u32, name: &str) -> Result<(), String> {
        if self.dock.agent_session().is_some()
            || self.view.in_pane
            || self.agents.outside().as_deref() != Some(name)
        {
            return Err("The agent changed. Check the recipient".into());
        }
        // Only a hook for the named outside agent will pick this up.
        self.thread_hit(ThreadHit::Ask(id));
        Ok(())
    }

    pub(crate) fn state_deliver_comments(
        &mut self,
        target: u64,
        what: SendWhat,
        thread: u32,
        notes: &[Comment],
    ) -> Result<(), String> {
        let (text, ids) = match what {
            SendWhat::One => {
                let t = self
                    .threads
                    .iter()
                    .find(|t| t.id == thread && !t.resolved)
                    .ok_or("That comment is no longer open")?;
                (t.message(), vec![thread])
            }
            SendWhat::Review { file } => {
                let path = self
                    .state_buffer(file)
                    .and_then(|b| b.path())
                    .ok_or("Open the document to check first")?;
                let (message, ids, _) = self.review_asked(&self.relative(path));
                (message, ids)
            }
            SendWhat::Waiting => {
                let (text, ids) = self.waiting_message(notes);
                if ids.is_empty() && notes.is_empty() {
                    return Err("No comments to send".into());
                }
                (text, ids)
            }
        };
        // Keep the queue unchanged on refusal. Hold its lock only for the
        // final comparison and non-blocking handoff, never while saving.
        {
            let mut queue = if matches!(what, SendWhat::Waiting) {
                let queue = self
                    .comments
                    .lock()
                    .map_err(|_| "Review notes unavailable")?;
                if queue.as_slice() != notes {
                    return Err("The review notes have changed".into());
                }
                Some(queue)
            } else {
                None
            };
            let session = self
                .dock
                .sessions
                .iter_mut()
                .find(|s| s.object == target && s.agent() && !s.task())
                .ok_or("That agent is no longer running")?;
            if session.typed.draft != 0 {
                return Err("Finish typing in the agent tab before sending comments".into());
            }
            let line = text.replace(['\n', '\r'], " ");
            session
                .send_line(&line)
                .map_err(|why| why.said(&session.name))?;
            if let Some(q) = queue.as_mut() {
                q.clear();
            }
        }
        if what == SendWhat::One {
            self.go_alone(&text.replace(['\n', '\r'], " "));
        }
        self.mark_told(&ids);
        Ok(())
    }
}
