//! The Comments pane on the state route (1.64): a window that reads it is sent the project's
//! comments whole in its snapshot, and after that only what changed (`cellix_wire::comments`).
//! A window below 1.64 is never sent them.
//!
//! Each thread's revision is counted here, by this link, from 0: a thread whose body, all of it
//! but where it stands (`comments::body`), is as last sent keeps its revision, and any other is
//! given the next. A press names the revision it showed (step 3 of the plan), so it's this
//! link's count it's held to, and a window that connects again starts a link of its own.
//!
//! The threads are looked at by a mark (`App::state_threads_mark`): where it's the one last
//! sent, they aren't copied or compared at all, so a batch that changed nothing of them costs
//! one pass over them.

use std::collections::HashMap;
use std::hash::{Hash, Hasher};

use cellix_wire::comments::{self, Shown};
use cellix_wire::state::{Change, Object};

use crate::App;

/// What a state window was sent of the comments.
#[derive(Debug, Default)]
pub(crate) struct CommentsLink {
    on: bool,
    presses: bool,
    writes: bool,
    set: u64,
    /// What the window holds, as it was last sent.
    held: Option<Shown>,
    /// The mark of the threads it holds.
    mark: Option<u64>,
    /// Each thread's revision and a hash of its body, as last sent.
    bodies: HashMap<u32, (u64, u64)>,
    /// The last revision given to a thread.
    counted: u64,
    /// The object's revision: every change sent bumps it.
    revision: u64,
}

impl CommentsLink {
    /// For a window that reads the comments where `on`.
    pub fn new(minor: u16) -> Self {
        Self {
            on: minor >= comments::SINCE,
            presses: minor >= comments::PRESS_SINCE,
            writes: minor >= comments::WRITE_SINCE,
            ..Self::default()
        }
    }

    pub fn on(&self) -> bool {
        self.on
    }

    /// Each connection counts its own revisions. Check its copy and the
    /// live thread, including changes made since the last delta was sent.
    pub fn press(
        &self,
        app: &mut App,
        id: u32,
        revision: u64,
        press: comments::Press,
    ) -> Result<(), String> {
        if self.set != app.state_threads_set()
            || (!self.writes && matches!(press, comments::Press::Write { .. }))
        {
            return Err("The comments have changed. Check them again".into());
        }
        let card = self
            .held
            .as_ref()
            .and_then(|s| s.card(id))
            .filter(|card| self.presses && card.revision == revision)
            .ok_or("That comment has changed. Check it again")?;
        app.state_comment_press(&card.thread, press)
    }

    /// The comments, whole, for a snapshot.
    pub fn object(&mut self, app: &App) -> Option<Object> {
        if !self.on {
            return None;
        }
        let mut shown = app.state_comments(true);
        self.mark = Some(app.state_threads_mark());
        self.number(&mut shown, app.state_threads_set());
        self.revision += 1;
        shown.revision = self.revision;
        self.held = Some(shown.clone());
        Some(Object::Comments(Box::new(shown)))
    }

    /// What changed in the comments since they were last sent.
    pub fn change(&mut self, app: &App) -> Option<Change> {
        if !self.on {
            return None;
        }
        let mark = app.state_threads_mark();
        let threads = self.mark != Some(mark);
        let mut now = app.state_comments(threads);
        if threads {
            self.number(&mut now, app.state_threads_set());
        }
        let held = self.held.as_mut()?;
        let to = self.revision + 1;
        let change = held.diff_with(&now, to, threads);
        // Where the threads didn't change, the window still holds them as they were sent.
        if !threads {
            now.threads = std::mem::take(&mut held.threads);
        }
        now.revision = if change.is_some() { to } else { held.revision };
        self.held = Some(now);
        self.mark = Some(mark);
        let change = change?;
        self.revision = to;
        Some(Change::Comments(Box::new(change)))
    }

    /// Gives each thread its revision: the one it had where its body is as it was, else the
    /// next. Those gone are forgotten.
    fn number(&mut self, shown: &mut Shown, set: u64) {
        if self.set != set {
            self.set = set;
            self.bodies.clear();
        }
        let mut bodies = HashMap::with_capacity(shown.threads.len());
        for card in &mut shown.threads {
            let mut hasher = std::collections::hash_map::DefaultHasher::new();
            comments::body(&card.thread).hash(&mut hasher);
            // Reply identity is deliberately absent from the stored words.
            // Replacing a reply with identical text must invalidate its edit.
            for reply in &card.thread.replies {
                reply.id.hash(&mut hasher);
            }
            let hash = hasher.finish();
            let id = card.thread.id;
            card.revision = match self.bodies.get(&id) {
                Some((revision, was)) if *was == hash => *revision,
                _ => {
                    self.counted += 1;
                    self.counted
                }
            };
            bodies.insert(id, (card.revision, hash));
        }
        self.bodies = bodies;
    }
}
