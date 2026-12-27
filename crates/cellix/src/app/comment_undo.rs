//! Undo for the comment actions that lose something in one press: Dismiss and Keep on a
//! suggestion, Resolve and Reopen, Delete on a comment or a reply, Edit's Save, Polish's Use This
//! and Keep Mine, Validate's Dismiss, and Resolve Addressed. Each is kept as the comments it
//! changed were before it and right after it, so undoing takes back what it did and nothing
//! else: an answer that came since stays, in its place, and what someone changed since of the
//! same thing isn't turned back, which the status says. A small stack keeps the last few,
//! undone newest first. Ctrl+Z undoes the last while the comments have the keyboard (an action
//! there since the last key or press in the document), so the document's own undo is never
//! touched; the Comments pane's top row names what happened and presses Undo.
//!
//! Nothing here reaches a remote doc's service: no comment action does but Post, which asks
//! for its own press and isn't one of these. A remote card's Resolve and Delete are the doc's
//! to do, and what these change on a remote doc is only what's kept here.

use super::*;
use cellix_review::Comment;
use cellix_review::threads::{Polished, Remote, ReplyId, Validation};

/// How many are kept, the newest last.
const DEPTH: usize = 20;
/// How long the Comments pane's row offers Undo, in seconds.
const FRESH: u64 = 120;

/// A comment an action changed.
struct Touched {
    /// Its place in the list before.
    at: usize,
    was: Thread,
    /// As the action left it: none where it was deleted.
    did: Option<Thread>,
    /// Whether it's resolved was said from elsewhere since: by its doc, as a Sync read it, or
    /// with the plan it's on.
    settled: bool,
}

/// What an action did to a comment's note waiting to go to an agent.
enum Note {
    /// Taken out, from this place.
    Out(usize, Comment),
    Put(u32),
    /// Its words changed, from these.
    Reworded(u32, String),
}

impl Note {
    /// The comment it's for.
    fn of(&self) -> Option<u32> {
        match self {
            Self::Out(_, note) => note.thread,
            Self::Put(id) | Self::Reworded(id, _) => Some(*id),
        }
    }
}

/// One action, by what it changed.
struct Undone {
    token: u64,
    owner: Option<u64>,
    what: String,
    threads: Vec<Touched>,
    notes: Vec<Note>,
    at: u64,
}

#[derive(Default)]
pub(super) struct CommentUndo {
    stack: Vec<Undone>,
    /// What the action under way did to the notes, as it says itself where it does it, under
    /// their lock: seen from outside, an agent taking them at that moment looks the same.
    notes: Vec<Note>,
    /// The key the pane's Undo row names.
    key: crate::threads::UndoKey,
    /// The comments have the keyboard: an action there, and no key or press in the document
    /// since.
    pub lit: bool,
    /// How many more looks find the notice still fresh, for a test of one that goes between two.
    #[cfg(test)]
    pub looks: std::cell::Cell<Option<usize>>,
}

impl CommentUndo {
    /// The comments are others now: nothing done to those before is undone on these.
    pub fn forget_all(&mut self) {
        self.stack.clear();
        self.notes.clear();
        self.lit = false;
    }

    fn touched(&mut self) -> impl Iterator<Item = &mut Touched> {
        self.stack.iter_mut().flat_map(|undone| &mut undone.threads)
    }

    /// Whether these are resolved is said from elsewhere now, so no undo here turns it back.
    pub fn settled(&mut self, ids: &[u32]) {
        for touched in self.touched().filter(|t| ids.contains(&t.was.id)) {
            touched.settled = true;
        }
    }

    /// The comments on `file` are gone with it: nothing here brings one back.
    pub fn forget(&mut self, file: &str) {
        for undone in &mut self.stack {
            undone.threads.retain(|t| t.was.file != file);
        }
        self.stack.retain(|undone| !undone.threads.is_empty());
    }
}

/// What a comment and a reply alike have that an action changes.
#[derive(Clone, PartialEq)]
struct Said {
    text: String,
    validation: Option<Validation>,
    polished: Option<Polished>,
    remote: Option<Remote>,
}

impl Said {
    fn comment(of: &Thread) -> Self {
        Self {
            text: of.text.clone(),
            validation: of.validation.clone(),
            polished: of.polished.clone(),
            remote: of.remote.clone(),
        }
    }

    fn reply(of: &Reply) -> Self {
        Self {
            text: of.text.clone(),
            validation: of.validation.clone(),
            polished: of.polished.clone(),
            remote: of.remote.clone(),
        }
    }

    /// `now` with what was done between `was` and `did` taken back, or why it can't be.
    fn back(was: &Self, did: &Self, now: Self) -> Result<Self, &'static str> {
        let draft = now.remote.as_ref().is_none_or(Remote::unposted);
        let posted = !draft && now.remote != did.remote;
        let reworded = was.text != did.text;
        // The doc has the words as they are now, and Polish's are for a draft.
        if (reworded || was.polished != did.polished) && posted {
            return Err("it was posted since");
        }
        if reworded {
            if now.text != did.text {
                return Err("its words were changed since");
            }
            // What was said of the newer words goes with them.
            return Ok(Self {
                text: was.text.clone(),
                validation: was.validation.clone(),
                polished: was.polished.clone(),
                ..now
            });
        }
        let mut back = now;
        if was.validation != did.validation {
            if back.validation != did.validation {
                return Err("it was validated again since");
            }
            back.validation = was.validation.clone();
        }
        if was.polished != did.polished {
            if back.polished != did.polished {
                return Err("it was polished again since");
            }
            back.polished = was.polished.clone();
        }
        Ok(back)
    }
}

/// `now` with what an action did between `was` and `did` taken back, and all that came since
/// left as it is; or why it can't be.
fn taken_back(
    was: &Thread,
    did: &Thread,
    now: &Thread,
    settled: bool,
) -> Result<Thread, &'static str> {
    let mut back = now.clone();
    if was.resolved != did.resolved {
        if settled || now.resolved != did.resolved {
            return Err(if now.resolved {
                "it was resolved since"
            } else {
                "it was reopened since"
            });
        }
        back.resolved = was.resolved;
    }
    let said = Said::back(&Said::comment(was), &Said::comment(did), Said::comment(now))?;
    back.text = said.text;
    back.validation = said.validation;
    back.polished = said.polished;
    // An agent's verdict may have given it a kind since, which is the newer word on it.
    if now.kind == did.kind {
        back.kind.clone_from(&was.kind);
    }
    if was.suggested_by != did.suggested_by {
        back.suggested_by.clone_from(&was.suggested_by);
    }
    // Set aside for the waiting plan by the action, unless its answer has taken it since.
    if was.for_plan != did.for_plan && now.for_plan == did.for_plan {
        back.for_plan = was.for_plan;
    }
    let at = |on: &Thread, id: ReplyId| on.replies.iter().position(|r| r.id == id);
    let Some(out) = was.replies.iter().position(|r| at(did, r.id).is_none()) else {
        if now.told == did.told {
            back.told = was.told;
        }
        for (was, did) in was.replies.iter().zip(&did.replies) {
            if was == did {
                continue;
            }
            let at = at(now, did.id).ok_or("that reply was deleted since")?;
            let reply = &mut back.replies[at];
            let said = Said::back(&Said::reply(was), &Said::reply(did), Said::reply(reply))?;
            reply.text = said.text;
            reply.validation = said.validation;
            reply.polished = said.polished;
        }
        return Ok(back);
    };
    let reply = &was.replies[out];
    let id =
        |reply: &Reply| (reply.remote.as_ref().map(|r| r.id.clone())).filter(|id| !id.is_empty());
    if id(reply).is_some() && now.replies.iter().any(|r| id(r) == id(reply)) {
        return Err("a Sync brought it back since");
    }
    // After the reply it followed, wherever that is now; what came since is after both.
    let place = match out.checked_sub(1) {
        None => 0,
        Some(before) => at(now, was.replies[before].id).map_or(out, |at| at + 1),
    };
    let place = place.min(now.replies.len());
    back.replies.insert(place, reply.clone());
    // An agent was told of the replies before this many. One it had is one more of those; one
    // it hadn't is told again with those after it, sooner than never.
    if let Some(told) = now.told {
        back.told = Some(if place > told {
            told
        } else if was.told.is_some_and(|told| out < told) {
            told + 1
        } else {
            place
        });
    }
    Ok(back)
}

impl App {
    /// The number for a new comment: never one another had, which Undo may bring back, and
    /// which a plan's answer or a note may still go by.
    pub(super) fn next_thread_id(&self) -> u32 {
        self.note_numbers();
        self.threads_top.set(self.threads_top.get() + 1);
        self.threads_top.get()
    }

    /// Notes the numbers the comments have now as given.
    pub(super) fn note_numbers(&self) {
        let most = cellix_review::threads::next_id(&self.threads) - 1;
        self.threads_top.set(self.threads_top.get().max(most));
    }

    /// Takes a comment's note out of those waiting for an agent, where it still waits.
    pub(super) fn take_note_out(&mut self, id: u32) {
        if let Ok(mut waiting) = self.comments.lock()
            && let Some(at) = waiting.iter().position(|c| c.thread == Some(id))
        {
            let note = Note::Out(at, waiting.remove(at));
            self.comment_undo.notes.push(note);
        }
    }

    /// Puts a comment's note with those waiting for an agent.
    pub(super) fn put_note(&mut self, note: Comment) {
        if let Ok(mut waiting) = self.comments.lock() {
            let put = note.thread.map(Note::Put);
            waiting.push(note);
            self.comment_undo.notes.extend(put);
        }
    }

    /// Gives a comment's note its new words, where it still waits.
    pub(super) fn reword_note(&mut self, id: u32, text: String) {
        if let Ok(mut waiting) = self.comments.lock()
            && let Some(note) = waiting.iter_mut().find(|c| c.thread == Some(id))
        {
            let was = std::mem::replace(&mut note.text, text);
            self.comment_undo.notes.push(Note::Reworded(id, was));
        }
    }

    /// Does `act` to the comments `ids`, and where it changed them, keeps what it did, says
    /// what happened and how to undo it.
    pub(super) fn undoable(&mut self, what: &str, ids: &[u32], act: impl FnOnce(&mut Self)) {
        let before: Vec<(usize, Thread)> = self
            .threads
            .iter()
            .enumerate()
            .filter(|(_, t)| ids.contains(&t.id))
            .map(|(at, t)| (at, t.clone()))
            .collect();
        self.comment_undo.notes.clear();
        act(self);
        let notes = std::mem::take(&mut self.comment_undo.notes);
        let threads: Vec<Touched> = before
            .into_iter()
            .map(|(at, was)| Touched {
                at,
                did: self.threads.iter().find(|t| t.id == was.id).cloned(),
                was,
                settled: false,
            })
            .filter(|t| t.did.as_ref() != Some(&t.was))
            .collect();
        if threads.is_empty() {
            return;
        }
        debug_assert!(
            threads.iter().all(|t| t.did.as_ref().is_none_or(|did| {
                taken_back(&t.was, did, did, false).is_ok_and(|back| back == t.was)
            })),
            "{what} changes something its undo doesn't know of"
        );
        let stack = &mut self.comment_undo.stack;
        stack.push(Undone {
            token: crate::editor::next_object(),
            owner: None,
            what: what.to_string(),
            threads,
            notes,
            at: cellix_review::threads::now(),
        });
        if stack.len() > DEPTH {
            stack.remove(0);
        }
        self.comment_undo.lit = true;
        self.say_done(format!("{what} \u{b7} {}", self.undo_hint()));
        self.ask_whose_comments();
    }

    /// Takes back what the last comment action did, and nothing that came after it. Where
    /// someone changed the same thing since, that stays, and the status says so.
    pub(super) fn undo_comment(&mut self) {
        let Some(undone) = self.comment_undo.stack.pop() else {
            return;
        };
        self.comment_undo.lit = !self.comment_undo.stack.is_empty();
        let mut left = Vec::new();
        let mut told = false;
        let mut back = Vec::new();
        let all = undone.threads.len();
        for touched in undone.threads {
            let id = touched.was.id;
            match self.take_back(touched) {
                Ok(since) => {
                    told |= since;
                    back.push(id);
                }
                Err(why) => left.push(why),
            }
        }
        let what = undone.what;
        if left.len() == all {
            let why = left.first().copied().unwrap_or_default();
            self.say(format!("{what}: not undone, as {why}"));
            return;
        }
        // A comment settled or gone since keeps what was done to its note.
        let mut notes = undone.notes;
        notes.retain(|note| note.of().is_some_and(|id| back.contains(&id)));
        told |= self.take_back_notes(notes);
        self.threads_seen = None;
        self.save_threads();
        let mut said = format!("Undid: {what}");
        if let Some(why) = left.first() {
            said += &format!(" \u{b7} {} of {all} left, as {why}", left.len());
        }
        if told {
            said += " \u{b7} an agent has it as it was before the undo";
        }
        self.say_done(said);
        self.ask_whose_comments();
    }

    /// The key that undoes the last comment action, while it would: a comment or a reply being
    /// written takes every key as typing, and another command may have it.
    fn undo_key(&self) -> Option<String> {
        if self.dock.draft.is_some() || !self.comments_have_undo() {
            return None;
        }
        let keys = &self.workflow.keys;
        keys.hint(Command::Undo, "Ctrl+Z", self.view.mac_keys)
    }

    /// How to undo the last comment action, as the status says it.
    pub(super) fn undo_hint(&self) -> String {
        match self.undo_key() {
            Some(key) => format!("Undo ({key})"),
            None => "Undo is at the top of Comments".to_string(),
        }
    }

    /// One comment as it was before an action, with what came since; or why it's left as it
    /// is. True where an agent has been told of what's taken back.
    fn take_back(&mut self, touched: Touched) -> Result<bool, &'static str> {
        let Touched {
            at,
            was,
            did,
            settled,
        } = touched;
        let id = was.id;
        let here = self.threads.iter().position(|t| t.id == id);
        let Some(did) = did else {
            if here.is_some() {
                return Err("another comment has its number now");
            }
            self.threads.insert(at.min(self.threads.len()), was);
            return Ok(false);
        };
        let here = here.ok_or("the comment is gone")?;
        let now = &self.threads[here];
        let back = taken_back(&was, &did, now, settled)?;
        let of_the_words = was.text != did.text || was.suggested_by != did.suggested_by;
        let told = of_the_words && now.told != did.told;
        // What runs on words that go, or on a reply by a place that moves, goes with them.
        if Said::comment(&was) != Said::comment(&did) {
            self.forget_comment_checks(id);
        }
        if was.replies != did.replies {
            self.forget_reply_checks(id);
        }
        self.threads[here] = back;
        Ok(told)
    }

    /// The notes waiting for an agent, with what an action did to them taken back. True where
    /// one it put there or reworded has gone to an agent since: that isn't told again.
    fn take_back_notes(&mut self, notes: Vec<Note>) -> bool {
        let Ok(mut waiting) = self.comments.lock() else {
            return false;
        };
        let find = |waiting: &[Comment], id: u32| waiting.iter().position(|c| c.thread == Some(id));
        let mut told = false;
        // The last first, so each place is as it was when its note was taken.
        for note in notes.into_iter().rev() {
            match note {
                Note::Out(at, note) => {
                    let at = at.min(waiting.len());
                    waiting.insert(at, note);
                }
                Note::Put(id) => match find(&waiting, id) {
                    Some(at) => drop(waiting.remove(at)),
                    None => told = true,
                },
                Note::Reworded(id, was) => match find(&waiting, id) {
                    Some(at) => waiting[at].text = was,
                    None => told = true,
                },
            }
        }
        told
    }

    /// What the Comments pane's top row says: the last action, while it's recent.
    pub(crate) fn state_undo_token(&self) -> Option<u64> {
        self.comment_undo.stack.last().map(|last| last.token)
    }

    /// Remember the connection that made a change on the entry itself.
    /// After Undo the previous entry may be this window's, or another's.
    pub(crate) fn own_state_undo(&mut self, before: Option<u64>, owner: u64) {
        if let Some(last) = self.comment_undo.stack.last_mut()
            && Some(last.token) != before
        {
            last.owner = Some(owner);
        }
    }

    pub(crate) fn state_undo_for(&self, owner: u64) -> Option<u64> {
        self.comment_undo
            .stack
            .last()
            .filter(|last| last.owner == Some(owner))
            .map(|last| last.token)
    }

    pub(crate) fn state_undo_comment(&mut self, token: u64) -> Result<(), String> {
        if self.state_undo_token() != Some(token) || self.undo_notice().is_none() {
            return Err("That comment action can no longer be undone".into());
        }
        self.undo_comment();
        Ok(())
    }

    pub(super) fn undo_notice(&self) -> Option<(&str, &crate::threads::UndoKey)> {
        let last = self.comment_undo.stack.last()?;
        let now = cellix_review::threads::now();
        if now.saturating_sub(last.at) >= FRESH {
            return None;
        }
        #[cfg(test)]
        if let Some(left) = self.comment_undo.looks.get() {
            self.comment_undo.looks.set(Some(left.saturating_sub(1)));
            if left == 0 {
                return None;
            }
        }
        self.comment_undo.key.set(self.undo_key());
        Some((last.what.as_str(), &self.comment_undo.key))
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
