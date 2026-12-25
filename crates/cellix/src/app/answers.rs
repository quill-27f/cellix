//! Answering the workspace's question, from any window on either route: a key or a click in
//! a frame window, or an answer from a state window. Every answer goes through `answer`, so
//! a choice acts on what the question was about, in the window that asked it, never on what
//! happens to be in front of the window answering (#130), and a choice that throws work away
//! is made again if that work changed since it was asked.

use super::view::ViewId;
use super::*;
use cellix_wire::state::ObjectId;

/// Who asked the workspace's question: a fresh id for each question asked, the window that
/// asked it, the file in front of that window then, at its revision, and every unsaved file
/// at its revision, which Quit's Don't Save would throw away.
#[derive(Clone, Debug)]
pub(crate) struct Raised {
    pub id: ObjectId,
    pub view: ViewId,
    pub target: Option<(ObjectId, u64)>,
    pub dirty: Vec<(ObjectId, u64)>,
    /// Asked again because what it was about changed since it was first asked.
    pub reasked: bool,
    /// The button the question started at as it was asked: a window that gets it later
    /// starts there, not where another window's arrows have moved the pick since.
    pub start: usize,
    /// The set of comments it was asked over (`App::threads_set`).
    pub comments: u64,
}

/// Before the words of a question asked again.
pub(super) const AGAIN: &str = "This changed since you were asked. ";

impl App {
    /// Every unsaved file, at its revision.
    pub(super) fn unsaved_now(&self) -> Vec<(ObjectId, u64)> {
        (self.editors.iter())
            .filter(|e| e.buffer.is_dirty())
            .map(|e| (e.object, e.buffer.revision()))
            .collect()
    }

    /// Who is asking the question just put: this window, with its file in front.
    pub(super) fn raise(&mut self) {
        let target = (self.editors.get(self.active())).map(|e| (e.object, e.buffer.revision()));
        self.raised = Some(Raised {
            id: crate::editor::next_object(),
            view: self.views.current,
            target,
            dirty: self.unsaved_now(),
            reasked: false,
            start: self.asking.as_ref().map_or(0, |c| c.selected),
            comments: self.threads_set,
        });
        self.question_seen.borrow_mut().clear();
        self.question_drawn.borrow_mut().clear();
    }

    /// The draw `_record` is of has the question being asked, which the window has seen once
    /// that draw is shown: `question_drawn` and `question_shown` carry it (Codex's batch 6
    /// review, 4). A draw that only measures has no record, and shows nobody the question.
    pub(super) fn drew_question(&self, _record: &crate::rows_shown::Recording) {
        let view = self.views.current;
        let Some(id) = self.raised.as_ref().map(|r| r.id) else {
            return;
        };
        let mut drawn = self.question_drawn.borrow_mut();
        drawn.retain(|(v, _)| *v != view);
        drawn.push((view, id));
    }

    fn mark_seen(&self, view: ViewId) {
        let mut seen = self.question_seen.borrow_mut();
        if !seen.contains(&view) {
            seen.push(view);
        }
    }

    /// The question `view`'s last draw showed, by its id, if it showed one: the server keeps
    /// it with the frame that carried it.
    pub(crate) fn question_drawn(&self, view: ViewId) -> Option<ObjectId> {
        let mut drawn = self.question_drawn.borrow_mut();
        let at = drawn.iter().position(|(v, _)| *v == view)?;
        Some(drawn.remove(at).1)
    }

    /// `view`'s window has acknowledged a frame showing question `id`: it has seen it, if
    /// that question is still the one asked.
    pub(crate) fn question_shown(&self, view: ViewId, id: ObjectId) {
        if self.raised.as_ref().is_some_and(|r| r.id == id) {
            self.mark_seen(view);
        }
    }

    /// Whether `view`'s window has seen the question up, for a test.
    #[cfg(test)]
    pub(crate) fn question_seen_by(&self, view: ViewId) -> bool {
        self.question_seen.borrow().contains(&view)
    }

    /// Whether this window's key or click may answer the question: one asked again only
    /// once this window has drawn it, so a key sent before it was shown, such as the second
    /// n of one "nn", never answers a question its sender didn't see (Codex's batch 3
    /// review, 1). A state window's answer names the question it answers, so it needs none.
    pub(super) fn may_answer_here(&self) -> bool {
        (self.raised.as_ref())
            .is_none_or(|r| !r.reasked || self.question_seen.borrow().contains(&self.views.current))
    }

    /// Answers the question with its button at `index`, as the window that asked it would:
    /// under that window's view, with the file the question was about in front of it for
    /// that moment. Says why where it can't: the question asked again, or the file closed.
    /// Only ever the person's (a key or press on the question, or a row of their list): a
    /// question it asks again stands in front (`put_question`).
    pub(super) fn answer(&mut self, index: usize) -> Result<(), String> {
        self.as_person(|app| app.answer_bidden(index))
    }

    fn answer_bidden(&mut self, index: usize) -> Result<(), String> {
        let count = self.asking.as_ref().map_or(0, |c| c.buttons.len());
        if index >= count {
            return Err("That question has no such answer".into());
        }
        // A start of a marked record is answered only where the window answering shows each
        // machine it names whole, at its own size, before the answer goes to the window that
        // asked (Codex's 68a866d2 review, 1).
        if let Some(confirm) = self.asking.as_ref()
            && matches!(confirm.buttons[index].1, Choice::ReviveMarked { .. })
            && !self.marked_fits_here(confirm)
        {
            return Err(TOO_SMALL_TO_SAY.into());
        }
        // A file it opens is for whoever answers, to stay in front of them.
        if let Some(confirm) = self.asking.as_ref()
            && matches!(confirm.buttons[index].1, Choice::OpenLeftComments)
        {
            self.asking = None;
            self.raised = None;
            self.choose(Choice::OpenLeftComments);
            return Ok(());
        }
        let Some(raised) = self.raised.clone() else {
            // Asked before questions had askers (nothing does now): as it always was.
            let confirm = self.asking.take().expect("counted above");
            self.choose(confirm.buttons[index].1.clone());
            return Ok(());
        };
        self.with_view(raised.view, |app| app.answer_raised(raised, index))
    }

    fn answer_raised(&mut self, raised: Raised, index: usize) -> Result<(), String> {
        let choice = (self.asking.as_ref())
            .map(|c| c.buttons[index].1.clone())
            .ok_or("That question was answered")?;
        // Text opened from a question comes to the front and stays, so it's no answer given for a
        // moment in front of the file it was asked over.
        if matches!(choice, Choice::Cancel | Choice::ShowText(_)) {
            self.asking = None;
            self.raised = None;
            self.choose(choice);
            return Ok(());
        }
        if raised.comments != self.threads_set
            && matches!(
                choice,
                Choice::DeleteComment(_) | Choice::DeleteReply(..) | Choice::PostAll
            )
        {
            self.asking = None;
            self.raised = None;
            return Err("The comments were changed elsewhere since you were asked".into());
        }
        // Only about the comments and the file it was asked of, looked at again now.
        if let Choice::SaveMine(asked) | Choice::TakeTheirs(asked) = &choice {
            self.asking = None;
            self.raised = None;
            if !self.whose_still(asked) {
                return self.ask_whose_again();
            }
            self.choose(choice);
            return Ok(());
        }
        let target =
            (raised.target).map(|(object, _)| self.editors.iter().position(|e| e.object == object));
        if target == Some(None) {
            self.asking = None;
            self.raised = None;
            return Err("That file was closed already".into());
        }
        let target = target.flatten();
        let revision = |at: usize| self.editors[at].buffer.revision();
        // What a choice would throw away is what the question showed, and no more.
        let changed = match &choice {
            Choice::Discard(Leaving::Quit) => self.unsaved_now() != raised.dirty,
            Choice::Discard(Leaving::CloseTab) | Choice::Reload => target
                .zip(raised.target)
                .is_some_and(|(at, (_, was))| revision(at) != was),
            _ => false,
        };
        self.in_front(target, |app| {
            if changed {
                // Asked again about the files as they are now, under a new id.
                match choice {
                    Choice::Discard(leaving) => app.confirm_leaving(leaving),
                    _ => {
                        let confirm = app.asking.take().expect("asked above");
                        app.put_question(confirm);
                    }
                }
                if let Some(again) = app.raised.as_mut() {
                    again.reasked = true;
                    // Where it started when first asked, not where the pick has moved since.
                    again.start = raised.start;
                }
                app.say_asked_again();
                Err("The files changed since this was asked: asked again".into())
            } else {
                app.asking = None;
                app.raised = None;
                app.choose(choice);
                Ok(())
            }
        })
    }

    /// In words of its own, so it doesn't read as the question already answered; once, though
    /// it's asked again and again (Codex's batch 8 review, 1).
    fn say_asked_again(&mut self) {
        if let Some(confirm) = self.asking.as_mut()
            && !confirm.detail.starts_with(AGAIN)
        {
            confirm.detail = format!("{AGAIN}{}", confirm.detail);
        }
    }

    /// Whose comments are kept, asked afresh about what's there now, nothing having been moved.
    /// Where they were saved meanwhile there's nothing left to ask.
    pub(super) fn ask_whose_again(&mut self) -> Result<(), String> {
        // Asked at a quit, that quit is over: the answer is about the comments.
        self.cancel_desktop_quit();
        self.discard_agreed.clear();
        if self.threads_unsaved.borrow().is_none() {
            self.say("Your comments were saved meanwhile. Nothing was changed");
            return Ok(());
        }
        if self.ask_whose_comments() {
            if let Some(again) = self.raised.as_mut() {
                again.reasked = true;
            }
            self.say_asked_again();
        } else {
            self.say_done("");
        }
        Err("The comments changed since this was asked: asked again".into())
    }

    /// Runs `f` with editor `index` in this view's focused pane for that moment, as a window
    /// that named a file acts on it there, then shows the panes as they were, each found again
    /// by its file, since `f` may have opened or closed files. A file shown only for that
    /// moment and closed by `f` takes no pane with it: the split around it stays, and only a
    /// pane whose own file closed goes (Codex's batch 3 review, 7).
    pub(super) fn in_front<R>(&mut self, index: Option<usize>, f: impl FnOnce(&mut App) -> R) -> R {
        let focus = self.view.focus.min(self.panes.len().saturating_sub(1));
        let objects: Vec<Option<ObjectId>> = (self.panes.iter())
            .map(|i| self.editors.get(*i).map(|e| e.object))
            .collect();
        let swapped = index.is_some_and(|at| self.panes.get(focus) != Some(&at));
        if let (Some(at), Some(slot)) = (index, self.panes.get_mut(focus)) {
            *slot = at;
        }
        let out = f(self);
        let find = |app: &App, object: Option<ObjectId>| {
            object.and_then(|o| app.editors.iter().position(|e| e.object == o))
        };
        if swapped && self.panes.len() < objects.len() {
            let kept: Vec<usize> = objects.iter().filter_map(|o| find(self, *o)).collect();
            if !kept.is_empty() {
                let before = objects[..focus]
                    .iter()
                    .filter(|o| find(self, **o).is_some());
                self.view.focus = before.count().min(kept.len() - 1);
                self.panes = kept;
            }
        } else if let (Some(back), Some(slot)) = (
            find(self, objects.get(focus).copied().flatten()),
            self.panes.get_mut(focus),
        ) {
            *slot = back;
        }
        let last = self.editors.len().saturating_sub(1);
        for pane in &mut self.panes {
            *pane = (*pane).min(last);
        }
        out
    }
}
