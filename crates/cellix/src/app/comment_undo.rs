//! Undo for the comment actions that lose something in one press: Dismiss and Keep on a
//! suggestion, Resolve and Reopen, Delete on a comment or a reply, Edit's Save, Polish's Use This
//! and Keep Mine, Validate's Dismiss, and Resolve Addressed. Each is taken as a snapshot of the
//! comments it touches, so undoing puts back their order, words, replies and anchored range
//! exactly, and leaves what was done since to other comments alone. A small stack keeps the
//! last few, undone newest first. Ctrl+Z undoes the last while the comments have the keyboard
//! (an action there since the last key or press in the document), so the document's own undo
//! is never touched; the Comments pane's top row names what happened and presses Undo.
//!
//! Nothing here reaches a remote doc's service: no comment action does but Post, which asks
//! for its own press and isn't one of these. A remote card's Resolve and Delete are the doc's
//! to do, and what these change on a remote doc is only what's kept here.

use super::*;
use cellix_review::Comment;

/// How many are kept, the newest last.
const DEPTH: usize = 20;
/// How long the Comments pane's row offers Undo, in seconds.
const FRESH: u64 = 120;

/// One action as it was before: the comments it touched, by their place in the list, and what
/// it did to the notes waiting for an agent.
pub(super) struct Undone {
    what: String,
    threads: Vec<(usize, Thread)>,
    /// Comments the action made, which undoing takes away again.
    added: Vec<u32>,
    gone: Vec<Comment>,
    made: Vec<Comment>,
    at: u64,
}

#[derive(Default)]
pub(super) struct CommentUndo {
    stack: Vec<Undone>,
    /// The comments have the keyboard: an action there, and no key or press in the document
    /// since.
    pub lit: bool,
}

/// The comments an action may touch, as they were before it.
pub(super) struct Snapshot {
    threads: Vec<(usize, Thread)>,
    known: Vec<u32>,
    comments: Vec<Comment>,
}

impl App {
    fn snapshot(&self, ids: &[u32]) -> Snapshot {
        Snapshot {
            threads: self
                .threads
                .iter()
                .enumerate()
                .filter(|(_, t)| ids.contains(&t.id))
                .map(|(at, t)| (at, t.clone()))
                .collect(),
            known: self.threads.iter().map(|t| t.id).collect(),
            comments: self.comments.lock().map(|c| c.clone()).unwrap_or_default(),
        }
    }

    /// Does `act` to the comments `ids`, and where it changed them, keeps how they were, says
    /// what happened and how to undo it.
    pub(super) fn undoable(&mut self, what: &str, ids: &[u32], act: impl FnOnce(&mut Self)) {
        let before = self.snapshot(ids);
        act(self);
        let changed = before
            .threads
            .iter()
            .any(|(_, old)| self.threads.iter().find(|t| t.id == old.id) != Some(old));
        let added: Vec<u32> = self
            .threads
            .iter()
            .map(|t| t.id)
            .filter(|id| !before.known.contains(id))
            .collect();
        let now = self.comments.lock().map(|c| c.clone()).unwrap_or_default();
        let gone: Vec<Comment> = before
            .comments
            .iter()
            .filter(|c| !now.contains(c))
            .cloned()
            .collect();
        let made: Vec<Comment> = now
            .iter()
            .filter(|c| !before.comments.contains(c))
            .cloned()
            .collect();
        if !changed && added.is_empty() && gone.is_empty() && made.is_empty() {
            return;
        }
        let stack = &mut self.comment_undo.stack;
        stack.push(Undone {
            what: what.to_string(),
            threads: before.threads,
            added,
            gone,
            made,
            at: cellix_review::threads::now(),
        });
        if stack.len() > DEPTH {
            stack.remove(0);
        }
        self.comment_undo.lit = true;
        self.say(format!("{what} \u{b7} Undo (Ctrl+Z)"));
    }

    /// Puts back how the last comment action found the comments.
    pub(super) fn undo_comment(&mut self) {
        let Some(undone) = self.comment_undo.stack.pop() else {
            return;
        };
        self.threads.retain(|t| !undone.added.contains(&t.id));
        for (at, old) in undone.threads {
            self.forget_checks(old.id);
            match self.threads.iter().position(|t| t.id == old.id) {
                Some(here) => self.threads[here] = old,
                None => {
                    let at = at.min(self.threads.len());
                    self.threads.insert(at, old);
                }
            }
        }
        if let Ok(mut comments) = self.comments.lock() {
            for made in &undone.made {
                if let Some(at) = comments.iter().position(|c| c == made) {
                    comments.remove(at);
                }
            }
            comments.extend(undone.gone);
        }
        self.comment_undo.lit = !self.comment_undo.stack.is_empty();
        self.threads_seen = None;
        self.save_threads();
        self.say(format!("Undid: {}", undone.what));
    }

    /// What the Comments pane's top row says: the last action, while it's recent.
    pub(super) fn undo_notice(&self) -> Option<&str> {
        let last = self.comment_undo.stack.last()?;
        let now = cellix_review::threads::now();
        (now.saturating_sub(last.at) < FRESH).then_some(last.what.as_str())
    }

    /// Whether Ctrl+Z is for the comments: one was done there, and nothing since went to the
    /// document.
    pub(super) fn comments_have_undo(&self) -> bool {
        self.comment_undo.lit && !self.comment_undo.stack.is_empty()
    }

    /// A key or a press that isn't in the comments gives the keyboard back to the document.
    pub(super) fn note_comment_focus(&mut self, event: &Event) {
        if !self.comment_undo.lit {
            return;
        }
        match event {
            Event::Key(key) => {
                if self.workflow.keys.command(*key) != Some(Command::Undo) {
                    self.comment_undo.lit = false;
                }
            }
            Event::Mouse(mouse) if mouse.kind == MouseKind::Left => {
                let inside = self
                    .dock_panel()
                    .is_some_and(|panel| self.dock.open && panel.contains(mouse.x, mouse.y));
                if !inside {
                    self.comment_undo.lit = false;
                }
            }
            _ => {}
        }
    }
}
