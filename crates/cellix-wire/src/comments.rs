//! The Comments pane's values on the state route (1.64): what a state window holds of the
//! project's comments, to draw the pane as the frame route draws it.
//!
//! Comments go out a thread at a time, never whole with every key: a thread is re-anchored as
//! the person types (`Thread::follow`), and on a slow link a whole object per letter is what
//! 0.41 set out to end. So a window is sent all of it once, as `Shown` in its snapshot, and
//! after that a `Changed` naming the revision it holds and carrying only what changed:
//! - a thread's body, with its new revision, only when something a press acts on changed
//!   (its words, replies, resolved, kind, remote state, validation, polish);
//! - a thread's anchor alone (`Moved`) when the edit only moved it or reworded its words, with
//!   no revision of its own, since nothing a press acts on changed;
//! - the order, ids and revisions, only when a thread came, went or moved in it;
//! - each other part only when it changed.
//!
//! Every change bumps the object's revision, a move included, and a change whose `from` the
//! window doesn't hold is refused whole: the window watches again.
//!
//! A thread's revision is the server's, counted from 0 in each server life. It is never
//! stored with the thread, nor kept by a window across a restart.

use std::collections::{BTreeMap, HashMap, HashSet};

use serde::{Deserialize, Serialize};

use crate::review::threads::Thread;
use crate::state::ObjectId;

/// The first minor whose window reads the Comments pane's values.
pub const SINCE: u16 = 64;
pub const PRESS_SINCE: u16 = 65;
pub const WRITE_SINCE: u16 = 66;
/// Window-specific delete questions and Undo identities.
pub const DELETE_SINCE: u16 = 67;
/// A comment can go only to the agent the window named.
pub const SEND_SINCE: u16 = 68;
pub const CHECK_SINCE: u16 = 69;
pub const PICTURES_SINCE: u16 = 71;
pub const PICTURES_MOST: usize = 24;
pub const INSPECT_SINCE: u16 = 72;
pub const BROWSE_SINCE: u16 = 73;
pub const ADDRESSED_SINCE: u16 = 74;
pub const SUGGESTED_SINCE: u16 = 75;
pub const REWRITE_SINCE: u16 = 76;
pub const CHANGE_COUNT_SINCE: u16 = 77;
pub const TODO_SINCE: u16 = 78;
pub const ADD_SINCE: u16 = 79;
pub const POST_SINCE: u16 = 81;
pub const POST_PROGRESS_SINCE: u16 = 82;
pub const UNSAVED_SINCE: u16 = 83;
pub const DRAFT_SINCE: u16 = 84;

/// The byte range and words the reviewer saw in the targeted file revision.
/// The server derives the line, occurrence and remote context itself.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewComment {
    pub file: String,
    pub from: u64,
    pub to: u64,
    pub quote: String,
    pub text: String,
    pub kind: String,
}

/// Project-relative names returned only to the window opening the picker.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PictureFiles {
    pub serial: u64,
    pub files: Vec<String>,
    pub limited: bool,
}

/// A separate result from pixel data. In a text window a file still has
/// a name and a size, and a missing picture is distinct from a pending one.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Inspection {
    #[default]
    Closed,
    Missing(String),
    File {
        name: String,
        bytes: u64,
    },
}

impl Inspection {
    fn closed(&self) -> bool {
        *self == Self::Closed
    }
}

/// The bitmap precedes this batch. The dimensions are in sixty-fourths
/// of this window's cells, like the bounds on the grid.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Thumbnail {
    pub name: String,
    pub bitmap: u64,
    pub width: u32,
    pub height: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum CheckKind {
    Validate,
    Polish,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum CheckStep {
    Run(CheckKind),
    DismissValidation,
    UsePolish,
    KeepMine,
}

fn is_zero(n: &u64) -> bool {
    *n == 0
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum SendWhat {
    One,
    Waiting,
    Review { file: u64 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Starter {
    Claude,
    Codex,
    Gemini,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Destination {
    Program { id: u64, serial: u64, name: String },
    Outside(String),
    Start(Starter),
}

/// Editing a reply names its position in the exact card revision.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Write {
    Reply,
    Edit,
    EditReply(u32),
}

/// Actions that must wait for an explicit answer in this window.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ReviewAction {
    PostAll(Vec<u32>),
    End,
}

/// A press on a card. The act names the revision of the thread body.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Press {
    /// Hold just the card and its anchor for this draft. No typed words leave the window.
    BeginDraft(u64),
    CancelDraft(u64),
    /// Start a separate comment, never a reply to the replacement.
    SaveDetached {
        draft: u64,
        text: String,
        kind: String,
    },
    /// Ask about the file behind the current warning, without deciding for the person.
    ChooseComments,
    AskReview {
        document: crate::remote::Doc,
        action: ReviewAction,
    },
    /// The exact remote document and the position in this card, if a reply.
    Post {
        document: crate::remote::Doc,
        reply: Option<u32>,
    },
    /// Project-relative picture names in this pane. Empty when closed.
    Pictures(Vec<String>),
    /// Replace the pane's subscription until the window asks for Pictures again.
    Inspect(String),
    BrowsePictures(u64),
    ResolveAddressed(Vec<u32>),
    DeclineRewrite,
    /// The server supplies the link from the exact thread. An owner
    /// other than the reviewer names a live tab by serial and label.
    MakeTodo {
        title: String,
        description: String,
        priority: crate::review::todos::Priority,
        owner: Option<(u64, String)>,
    },
    Suggestion {
        keep: bool,
    },
    Check {
        reply: Option<u32>,
        step: CheckStep,
    },
    /// Listed eligible cards in the window's order, after file and category filters.
    CheckAll {
        kind: CheckKind,
        ids: Vec<u32>,
    },
    /// The batch whose progress and Stop button the window drew.
    StopChecks(u64),
    Deliver {
        to: Destination,
        what: SendWhat,
    },
    /// Ask about the whole comment, or about a reply by position on this card.
    AskDelete(Option<u32>),
    /// The notice, even after its comment was removed.
    Undo(u64),
    Web {
        index: u32,
        address: String,
    },
    Resolve(bool),
    Write {
        mode: Write,
        text: String,
        /// Only a change to the original comment's category. Empty clears it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        kind: Option<String>,
    },
}

/// A comment as a window holds it: the thread, and its revision as the server counts it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Card {
    #[serde(rename = "r")]
    pub revision: u64,
    #[serde(rename = "t")]
    pub thread: Thread,
    /// Runtime warning, never stored in the project's comment file (1.81).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub uncertain: Option<Box<Uncertain>>,
    /// First revision with the same words and reply identities before a
    /// post changed status. Only a local draft can follow this change.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub post_from: Option<u64>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Uncertain {
    pub comment: bool,
    pub replies: Vec<u32>,
    pub linked: bool,
}

impl Card {
    /// A persisted Posting can belong to another process. Keep that distinction
    /// on the connection even though the thread's file format omits it.
    pub fn note_uncertain(&mut self, linked: impl FnOnce(&str) -> bool) {
        let comment = self.thread.remote.as_ref().is_some_and(|r| r.doubted);
        let replies: Vec<_> = self
            .thread
            .replies
            .iter()
            .enumerate()
            .filter(|(_, r)| r.remote.as_ref().is_some_and(|r| r.doubted))
            .map(|(i, _)| i as u32)
            .collect();
        if comment || !replies.is_empty() {
            self.uncertain = Some(Box::new(Uncertain {
                comment,
                replies,
                linked: linked(&self.thread.file),
            }));
        }
    }

    pub fn restore_uncertain(&mut self) {
        let Some(warning) = &self.uncertain else {
            return;
        };
        if warning.comment
            && let Some(remote) = self.thread.remote.as_mut()
        {
            remote.doubted = true;
        }
        for &n in &warning.replies {
            if let Some(remote) = self
                .thread
                .replies
                .get_mut(n as usize)
                .and_then(|r| r.remote.as_mut())
            {
                remote.doubted = true;
            }
        }
    }
}

/// Where a thread stands in its file now: what following an edit changes, and nothing a
/// press acts on.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Anchor {
    /// Counting from one.
    pub line: usize,
    /// The words as they read now, where a word or two of them changed; empty where not.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub now: String,
    /// Which copy of the quote it's on, and how many there are.
    #[serde(default, skip_serializing_if = "is_none_copy")]
    pub copy: (usize, usize),
    #[serde(default, skip_serializing_if = "is_false")]
    pub gone: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub placed: bool,
}

impl Anchor {
    pub fn of(thread: &Thread) -> Self {
        Self {
            line: thread.line,
            now: thread.now.clone(),
            copy: thread.copy,
            gone: thread.gone,
            placed: thread.placed,
        }
    }

    /// Puts this anchor on `thread`.
    pub fn set(&self, thread: &mut Thread) {
        thread.line = self.line;
        thread.now.clone_from(&self.now);
        thread.copy = self.copy;
        thread.gone = self.gone;
        thread.placed = self.placed;
    }
}

/// A thread the edit moved, or whose words now read otherwise, and nothing else.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Moved {
    pub id: u32,
    #[serde(rename = "a")]
    pub anchor: Anchor,
}

/// What a file's marks were placed against: a window draws a file's marks only where it shows
/// that. One a file, never one a thread, so a letter anywhere in it sends one small item.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Placed {
    pub path: String,
    /// The open document and the revision its threads were placed against.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub document: Option<(ObjectId, u64)>,
    /// A hash of the text, while a diff page on the file is watched.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<u64>,
}

/// How what waits reaches the agent, as the pane says it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Goes {
    /// No agent is here to hear it.
    #[default]
    Nobody,
    /// The agent's hooks hand it over with its next prompt, and Ask Agent sends it now.
    Prompt,
    /// An agent outside the pane takes it with its next prompt.
    Later,
    /// The agent here has no hook that hands it comments: only Ask Agent sends it.
    Ask,
    #[serde(other)]
    Unknown,
}

/// The agent a card's Ask goes to, and what waits for one.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Agent {
    /// As a card names it.
    pub name: String,
    pub goes: Goes,
    /// How many of the review's comments on code wait for it, which Send sends with the
    /// threads waiting.
    #[serde(default, skip_serializing_if = "is_zero32")]
    pub review: u32,
    /// Replacing review notes can leave their count unchanged.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub review_version: u64,
    /// The comments on code whose words wait among the review's.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unsent: Vec<u32>,
    /// A comment whose Ask waits for an agent to be started.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asking: Option<u32>,
}

/// A Validate or Polish on a comment, or one of its replies, with nothing of its own to show
/// yet: under way, by which agent, or why it said nothing.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Check {
    pub id: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reply: Option<u32>,
    /// Still running; else it failed.
    #[serde(default, skip_serializing_if = "is_false")]
    pub running: bool,
    pub words: String,
}

/// Validate All, Polish All or Post All Drafts under way.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Bulk {
    #[serde(default, skip_serializing_if = "is_zero")]
    pub serial: u64,
    pub what: String,
    pub started: u32,
    pub of: u32,
    /// Stop is still to press.
    #[serde(default, skip_serializing_if = "is_false")]
    pub stop: bool,
}

/// Why the comments aren't in their file, which stands over the list while it's so.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Unsaved {
    /// It can't be written now, and is tried again.
    Trying,
    /// Another program wrote it since: the person says whose are kept.
    Changed,
    /// What's there can't be read: the person says whether it's put aside.
    Unread,
    /// A folder or a link is there, which only the person moves.
    InTheWay,
}

impl Unsaved {
    /// What to do first, then why: in the pane, the status line and the question alike.
    pub fn said(self) -> (&'static str, &'static str) {
        match self {
            Self::Trying => ("Your comments aren't saved yet.", "Cellix keeps trying"),
            Self::Changed => (
                "Choose whose comments to keep: yours aren't saved.",
                "Another program changed the comments file.",
            ),
            Self::Unread => (
                "Press Save Mine in Comments: yours aren't saved.",
                "The comments file can't be read.",
            ),
            Self::InTheWay => (
                "Move .cellix/threads.json away: your comments aren't saved.",
                "It isn't a file.",
            ),
        }
    }
}

/// Where the workspace kept the comments when it couldn't write their usual file.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Warning {
    pub reason: Unsaved,
    pub kept: Option<u32>,
    pub detail: String,
}

/// What runs on comments: which a card says is "Polishing…", and waits on.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Checks {
    /// Number of this window's open draft whose original thread is gone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detached: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub warning: Option<Warning>,
    /// Document and number of open suggestions. Omit documents without changes.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub suggestions: Vec<(crate::state::ObjectId, u32)>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub validate: Vec<Check>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub polish: Vec<Check>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bulk: Option<Bulk>,
    /// What the last action that can be undone did, while Undo is offered.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub undo: Option<String>,
    /// Only the window that made the change can take it back.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub undo_token: Option<u64>,
    /// A local question. AnswerSeen names this exact question.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deleting: Option<crate::state::Question>,
}

/// The order comments are listed in, which is the machine's.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Order {
    #[default]
    Document,
    Newest,
    Oldest,
    #[serde(other)]
    Unknown,
}

/// The project's comments, whole: a window's first look at them, and again after a gap.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Shown {
    pub revision: u64,
    /// Every thread, in the order the server keeps them.
    pub threads: Vec<Card>,
    #[serde(default)]
    pub agent: Agent,
    #[serde(default)]
    pub checks: Checks,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pictures: Vec<Thumbnail>,
    #[serde(default, skip_serializing_if = "Inspection::closed")]
    pub inspection: Inspection,
    #[serde(default)]
    pub order: Order,
    /// Threads the review closed: they stay out of the list of every file's comments.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub closed: Vec<u32>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub placed: Vec<Placed>,
}

/// What changed in the comments since revision `from`, making revision `to`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Changed {
    pub from: u64,
    pub to: u64,
    /// Every thread's id and revision, in order, where one came, went or moved in it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub order: Option<Vec<(u32, u64)>>,
    /// Threads whose bodies changed, or that came.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub threads: Vec<Card>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub moved: Vec<Moved>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<Agent>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checks: Option<Checks>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pictures: Option<Vec<Thumbnail>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inspection: Option<Inspection>,
    #[serde(default, skip_serializing_if = "Option::is_none", rename = "sort")]
    pub order_by: Option<Order>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub closed: Option<Vec<u32>>,
    /// The files whose stamps changed; a file whose comments all went has neither stamp.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub placed: Vec<Placed>,
}

/// Why a change couldn't be taken in: the window watches again.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// It is on a revision the window doesn't hold.
    Stale { holds: u64, from: u64 },
    /// It names a thread it doesn't carry, or moves one the window doesn't hold.
    Missing(u32),
    /// It names a thread twice.
    Twice(u32),
    /// It goes back.
    Backwards,
}

impl Shown {
    pub fn card(&self, id: u32) -> Option<&Card> {
        self.threads.iter().find(|c| c.thread.id == id)
    }

    fn by_id(&self) -> HashMap<u32, &Card> {
        self.threads
            .iter()
            .map(|card| (card.thread.id, card))
            .collect()
    }

    /// The order, as a change carries it.
    pub fn order_of(&self) -> Vec<(u32, u64)> {
        (self.threads.iter())
            .map(|c| (c.thread.id, c.revision))
            .collect()
    }

    /// Takes in `change`, whole or not at all.
    pub fn apply(&mut self, change: Changed) -> Result<(), Refusal> {
        if change.from != self.revision {
            return Err(Refusal::Stale {
                holds: self.revision,
                from: change.from,
            });
        }
        if change.to <= change.from {
            return Err(Refusal::Backwards);
        }
        let mut bodies: BTreeMap<u32, Card> = BTreeMap::new();
        for card in change.threads {
            let id = card.thread.id;
            if bodies.insert(id, card).is_some() {
                return Err(Refusal::Twice(id));
            }
        }
        let order = match change.order {
            Some(order) => order,
            None => self.order_of(),
        };
        let held = self.by_id();
        let mut moved = BTreeMap::new();
        for entry in change.moved {
            if bodies.contains_key(&entry.id) || moved.insert(entry.id, entry.anchor).is_some() {
                return Err(Refusal::Twice(entry.id));
            }
        }
        let mut seen = HashSet::with_capacity(order.len());
        let mut threads = Vec::with_capacity(order.len());
        for (id, revision) in order {
            if !seen.insert(id) {
                return Err(Refusal::Twice(id));
            }
            let mut card = match bodies.remove(&id) {
                Some(card) if card.revision == revision => card,
                Some(_) => return Err(Refusal::Missing(id)),
                None => match held.get(&id).copied() {
                    // One whose body didn't come is the one the window holds, at the revision
                    // it holds: else its body was owed.
                    Some(held) if held.revision == revision => held.clone(),
                    _ => return Err(Refusal::Missing(id)),
                },
            };
            if let Some(anchor) = moved.remove(&id) {
                anchor.set(&mut card.thread);
            }
            threads.push(card);
        }
        // A body for a thread the order doesn't list came for nothing.
        if let Some((id, _)) = bodies.into_iter().next() {
            return Err(Refusal::Missing(id));
        }
        if let Some((id, _)) = moved.into_iter().next() {
            return Err(Refusal::Missing(id));
        }
        self.threads = threads;
        self.revision = change.to;
        if let Some(agent) = change.agent {
            self.agent = agent;
        }
        if let Some(inspection) = change.inspection {
            self.inspection = inspection;
        }
        if let Some(pictures) = change.pictures {
            self.pictures = pictures;
        }
        if let Some(checks) = change.checks {
            self.checks = checks;
        }
        if let Some(order) = change.order_by {
            self.order = order;
        }
        if let Some(closed) = change.closed {
            self.closed = closed;
        }
        for placed in change.placed {
            self.placed.retain(|p| p.path != placed.path);
            if placed.document.is_some() || placed.text.is_some() {
                self.placed.push(placed);
            }
        }
        Ok(())
    }

    /// What changed from `self`, which a window holds, to `now`, of revision `to`: None where
    /// nothing did. Each thread in `now` carries the revision the server gave it.
    pub fn diff(&self, now: &Shown, to: u64) -> Option<Changed> {
        self.diff_with(now, to, true)
    }

    /// As `diff`, but where not `threads` the threads are left out of it, as unchanged: a
    /// server that knows none changed needn't copy them to say so.
    pub fn diff_with(&self, now: &Shown, to: u64, threads: bool) -> Option<Changed> {
        let mut change = Changed {
            from: self.revision,
            to,
            ..Changed::default()
        };
        if threads {
            let order = now.order_of();
            if order != self.order_of() {
                change.order = Some(order);
            }
            let held = self.by_id();
            for card in &now.threads {
                match held.get(&card.thread.id) {
                    Some(held) if held.revision == card.revision => {
                        let anchor = Anchor::of(&card.thread);
                        if Anchor::of(&held.thread) != anchor {
                            change.moved.push(Moved {
                                id: card.thread.id,
                                anchor,
                            });
                        }
                    }
                    _ => change.threads.push(card.clone()),
                }
            }
        }
        if now.agent != self.agent {
            change.agent = Some(now.agent.clone());
        }
        if now.inspection != self.inspection {
            change.inspection = Some(now.inspection.clone());
        }
        if now.pictures != self.pictures {
            change.pictures = Some(now.pictures.clone());
        }
        if now.checks != self.checks {
            change.checks = Some(now.checks.clone());
        }
        if now.order != self.order {
            change.order_by = Some(now.order);
        }
        if now.closed != self.closed {
            change.closed = Some(now.closed.clone());
        }
        for placed in &now.placed {
            if !self.placed.contains(placed) {
                change.placed.push(placed.clone());
            }
        }
        for held in &self.placed {
            if !now.placed.iter().any(|p| p.path == held.path) {
                change.placed.push(Placed {
                    path: held.path.clone(),
                    ..Placed::default()
                });
            }
        }
        let same = change.order.is_none()
            && change.threads.is_empty()
            && change.moved.is_empty()
            && change.agent.is_none()
            && change.pictures.is_none()
            && change.inspection.is_none()
            && change.checks.is_none()
            && change.order_by.is_none()
            && change.closed.is_none()
            && change.placed.is_empty();
        (!same).then_some(change)
    }
}

/// A thread with its anchor taken out: what a press acts on, so two that differ in it differ
/// in revision.
pub fn body(thread: &Thread) -> Thread {
    let mut body = thread.clone();
    Anchor::default().set(&mut body);
    body
}

fn is_false(value: &bool) -> bool {
    !*value
}

fn is_zero32(value: &u32) -> bool {
    *value == 0
}

fn is_none_copy(copy: &(usize, usize)) -> bool {
    *copy == (0, 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn thread(id: u32, line: usize, text: &str) -> Thread {
        Thread {
            id,
            file: "src/main.rs".into(),
            line,
            quote: "fn main".into(),
            text: text.into(),
            ..Thread::default()
        }
    }

    fn shown(revision: u64, threads: &[(u64, Thread)]) -> Shown {
        Shown {
            revision,
            threads: (threads.iter())
                .map(|(revision, thread)| Card {
                    revision: *revision,
                    uncertain: None,
                    post_from: None,
                    thread: thread.clone(),
                })
                .collect(),
            ..Shown::default()
        }
    }

    #[test]
    fn a_line_move_sends_the_anchor_alone_and_the_window_ends_where_the_server_is() {
        let held = shown(4, &[(1, thread(1, 3, "a")), (2, thread(2, 9, "b"))]);
        let now = shown(4, &[(1, thread(1, 4, "a")), (2, thread(2, 10, "b"))]);
        let change = held.diff(&now, 5).expect("the lines moved");
        assert!(change.order.is_none(), "{change:?}");
        assert!(
            change.threads.is_empty(),
            "no body goes for a move: {change:?}"
        );
        assert_eq!(change.moved.len(), 2);
        let mut window = held.clone();
        window.apply(change).unwrap();
        assert_eq!(window.threads, now.threads);
        assert_eq!(window.revision, 5);
    }

    #[test]
    fn nothing_changed_sends_nothing() {
        let held = shown(4, &[(1, thread(1, 3, "a"))]);
        assert_eq!(held.diff(&held.clone(), 5), None);
    }

    #[test]
    fn a_body_that_changed_comes_with_its_revision_and_the_order() {
        let held = shown(4, &[(1, thread(1, 3, "a")), (2, thread(2, 9, "b"))]);
        let now = shown(
            4,
            &[(1, thread(1, 3, "a")), (3, thread(2, 9, "b, said again"))],
        );
        let change = held.diff(&now, 5).unwrap();
        assert_eq!(change.order, Some(vec![(1, 1), (2, 3)]));
        assert_eq!(change.threads.len(), 1);
        let mut window = held.clone();
        window.apply(change).unwrap();
        assert_eq!(window.threads, now.threads);
    }

    #[test]
    fn a_thread_that_went_and_one_that_came() {
        let held = shown(4, &[(1, thread(1, 3, "a")), (2, thread(2, 9, "b"))]);
        let now = shown(4, &[(2, thread(2, 9, "b")), (5, thread(7, 1, "new"))]);
        let change = held.diff(&now, 5).unwrap();
        let mut window = held.clone();
        window.apply(change).unwrap();
        assert_eq!(window.threads, now.threads);
    }

    #[test]
    fn a_change_from_a_revision_the_window_doesnt_hold_changes_nothing() {
        let held = shown(4, &[(1, thread(1, 3, "a"))]);
        let now = shown(4, &[(1, thread(1, 4, "a"))]);
        let mut change = held.diff(&now, 5).unwrap();
        change.from = 3;
        let mut window = held.clone();
        assert_eq!(
            window.apply(change),
            Err(Refusal::Stale { holds: 4, from: 3 })
        );
        assert_eq!(window, held);
    }

    #[test]
    fn a_wrong_body_revision_or_a_second_move_never_changes_a_comment() {
        let held = shown(4, &[(1, thread(1, 3, "a"))]);
        let now = shown(4, &[(2, thread(1, 3, "b"))]);
        let mut wrong = held.diff(&now, 5).unwrap();
        wrong.threads[0].revision = 3;
        let mut window = held.clone();
        assert_eq!(window.apply(wrong), Err(Refusal::Missing(1)));
        assert_eq!(window, held);
        let moved = shown(4, &[(1, thread(1, 6, "a"))]);
        let mut twice = held.diff(&moved, 5).unwrap();
        twice.moved.push(twice.moved[0].clone());
        assert_eq!(window.apply(twice), Err(Refusal::Twice(1)));
        assert_eq!(window, held);
    }

    #[test]
    fn a_malformed_change_is_refused_whole() {
        let held = shown(4, &[(1, thread(1, 3, "a")), (2, thread(2, 9, "b"))]);
        // A revision named without its body.
        let mut window = held.clone();
        let change = Changed {
            from: 4,
            to: 5,
            order: Some(vec![(1, 1), (2, 7)]),
            moved: vec![Moved {
                id: 1,
                anchor: Anchor {
                    line: 40,
                    ..Anchor::default()
                },
            }],
            ..Changed::default()
        };
        assert_eq!(window.apply(change), Err(Refusal::Missing(2)));
        assert_eq!(window, held, "nothing of it was taken in");
        // A move of one it doesn't hold.
        let change = Changed {
            from: 4,
            to: 5,
            moved: vec![Moved {
                id: 9,
                anchor: Anchor::default(),
            }],
            ..Changed::default()
        };
        assert_eq!(window.apply(change), Err(Refusal::Missing(9)));
        // A thread twice.
        let change = Changed {
            from: 4,
            to: 5,
            order: Some(vec![(1, 1), (1, 1)]),
            ..Changed::default()
        };
        assert_eq!(window.apply(change), Err(Refusal::Twice(1)));
        // A body the order doesn't list.
        let change = Changed {
            from: 4,
            to: 5,
            threads: vec![Card {
                revision: 1,
                uncertain: None,
                post_from: None,
                thread: thread(8, 1, "stray"),
            }],
            ..Changed::default()
        };
        assert_eq!(window.apply(change), Err(Refusal::Missing(8)));
        assert_eq!(window, held);
    }

    #[test]
    fn a_files_stamp_is_replaced_and_one_with_neither_goes() {
        let mut held = shown(4, &[]);
        held.placed = vec![
            Placed {
                path: "a.rs".into(),
                document: Some((20, 3)),
                text: None,
            },
            Placed {
                path: "b.rs".into(),
                document: Some((21, 1)),
                text: None,
            },
        ];
        let mut now = held.clone();
        now.placed = vec![Placed {
            path: "a.rs".into(),
            document: Some((20, 4)),
            text: None,
        }];
        let change = held.diff(&now, 5).unwrap();
        let mut window = held.clone();
        window.apply(change).unwrap();
        assert_eq!(window.placed, now.placed);
    }

    #[test]
    fn the_body_leaves_the_anchor_out() {
        let a = thread(1, 3, "a");
        let mut b = a.clone();
        b.line = 30;
        b.now = "fn mian".into();
        assert_eq!(body(&a), body(&b));
        b.resolved = true;
        assert_ne!(body(&a), body(&b));
    }
}
