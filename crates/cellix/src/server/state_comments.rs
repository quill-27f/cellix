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
use cellix_wire::state::{Change, Object, Question};

use crate::App;
mod delivery;
mod pictures;

/// Only the anchor opened on this link can become a separate comment. A
/// card number alone could refer to a different file after Take Theirs.
#[derive(Debug)]
struct DraftAnchor {
    number: u64,
    original: Box<cellix_review::threads::Thread>,
    detached: bool,
    _hold: std::sync::Arc<()>,
}

/// What a state window was sent of the comments.
#[derive(Debug, Default)]
pub(crate) struct CommentsLink {
    on: bool,
    presses: bool,
    writes: bool,
    deletes: bool,
    sends: bool,
    checks: bool,
    pub pictures: pictures::Previews,
    pub choices: pictures::Choices,
    addressed: bool,
    suggested: bool,
    rewrites: bool,
    counts: bool,
    todos: bool,
    posting: bool,
    post_progress: bool,
    warnings: bool,
    drafts: bool,
    draft: Option<DraftAnchor>,
    pending: Option<delivery::Pending>,
    notes: Vec<cellix_review::Comment>,
    note_version: u64,
    asking: Option<Asking>,
    owner: u64,
    set: u64,
    /// What the window holds, as it was last sent.
    held: Option<Shown>,
    /// The mark of the threads it holds.
    mark: Option<u64>,
    /// Each thread's revision and a hash of its body, as last sent.
    bodies: HashMap<u32, (u64, u64)>,
    /// The revision of the whole list each thread last changed in, as this window was sent it.
    since: HashMap<u32, u64>,
    /// The last revision given to a thread.
    counted: u64,
    /// The object's revision: every change sent bumps it.
    revision: u64,
}

#[derive(Debug)]
struct Asking {
    question: Question,
    action: Confirm,
}

#[derive(Debug)]
enum Confirm {
    Delete {
        id: u32,
        revision: u64,
        reply: Option<u32>,
    },
    Review {
        document: cellix_wire::remote::Doc,
        action: comments::ReviewAction,
        mark: u64,
    },
}

impl CommentsLink {
    /// For a window that reads the comments where `on`.
    pub fn new(minor: u16, display: cellix_wire::Link) -> Self {
        Self {
            on: minor >= comments::SINCE,
            presses: minor >= comments::PRESS_SINCE,
            owner: crate::editor::next_object(),
            writes: minor >= comments::WRITE_SINCE,
            deletes: minor >= comments::DELETE_SINCE,
            sends: minor >= comments::SEND_SINCE,
            checks: minor >= comments::CHECK_SINCE,
            addressed: minor >= comments::ADDRESSED_SINCE,
            suggested: minor >= comments::SUGGESTED_SINCE,
            rewrites: minor >= comments::REWRITE_SINCE,
            counts: minor >= comments::CHANGE_COUNT_SINCE,
            todos: minor >= comments::TODO_SINCE,
            posting: minor >= comments::POST_SINCE,
            drafts: minor >= comments::DRAFT_SINCE,
            warnings: minor >= comments::UNSAVED_SINCE,
            post_progress: minor >= comments::POST_PROGRESS_SINCE,
            pictures: pictures::Previews::new(minor, display),
            choices: pictures::Choices::new(minor),
            ..Self::default()
        }
    }

    pub fn rewrite(
        &self,
        app: &mut App,
        act: &cellix_wire::state::Act,
        thread: u32,
        revision: u64,
        accept: bool,
    ) -> Result<(usize, String), String> {
        if !self.rewrites
            || self.asking.is_some()
            || app.state_question().is_some()
            || self.set != app.state_threads_set()
        {
            return Err("This rewrite is unavailable".into());
        }
        let card = self
            .held
            .as_ref()
            .and_then(|s| s.card(thread))
            .filter(|card| card.revision == revision)
            .ok_or("The rewrite changed. Check it again")?;
        app.state_rewrite(act, &card.thread, accept)
    }

    pub(super) fn todo_card(
        &self,
        id: u32,
        revision: u64,
    ) -> Option<&cellix_review::threads::Thread> {
        self.held
            .as_ref()?
            .card(id)
            .filter(|c| c.revision == revision)
            .map(|c| &c.thread)
    }

    /// Holds what a window's new draft stands on, for one that starts from no file it shows.
    pub(super) fn hold(
        &mut self,
        app: &mut App,
        number: u64,
        original: Box<cellix_review::threads::Thread>,
    ) -> Result<(), String> {
        if !self.drafts || app.state_question().is_some() || self.draft.is_some() {
            return Err("Finish the open question or comment before writing".into());
        }
        self.draft = Some(DraftAnchor {
            number,
            original,
            detached: true,
            _hold: app.hold_state_draft(),
        });
        Ok(())
    }

    pub(super) fn discuss(
        &mut self,
        app: &mut App,
        root: &std::path::Path,
        id: &str,
        number: u64,
    ) -> Result<(), String> {
        let original = Box::new(app.state_recommendation(root, id)?);
        self.hold(app, number, original)
    }

    pub fn on(&self) -> bool {
        self.on
    }

    /// Each connection counts its own revisions. Check its copy and the
    /// live thread, including changes made since the last delta was sent.
    pub fn press(
        &mut self,
        app: &mut App,
        id: u32,
        revision: u64,
        press: comments::Press,
    ) -> Result<(), String> {
        if let comments::Press::CancelDraft(number) = press {
            if self.draft.as_ref().is_some_and(|d| d.number == number) {
                self.draft = None;
            }
            return Ok(());
        }
        if let comments::Press::BrowsePictures(serial) = press {
            return self.choices.ask(app.workspace.root(), serial);
        }
        if let comments::Press::Inspect(name) = press {
            return self.pictures.watch(vec![name], true);
        }
        if let comments::Press::Pictures(names) = press {
            return self.pictures.watch(names, false);
        }
        if self.set != app.state_threads_set()
            || (!self.writes && matches!(press, comments::Press::Write { .. }))
        {
            return Err("The comments have changed. Check them again".into());
        }
        if self.asking.is_some() {
            return Err("Answer the open question first".into());
        }
        use comments::Press;
        if let Press::SaveDetached { draft, text, kind } = press {
            let anchor = self
                .draft
                .as_ref()
                .filter(|d| d.number == draft && d.detached)
                .ok_or("That draft is no longer open. Copy your words before leaving")?;
            if app.state_question().is_some()
                || id != 0
                || self.mark != Some(app.state_threads_mark())
                || !self
                    .held
                    .as_ref()
                    .is_some_and(|s| s.revision == revision && s.checks.detached == Some(draft))
            {
                return Err("The comments changed. Check the new comment again".into());
            }
            app.state_detached_comment(&anchor.original, text, kind)?;
            self.draft = None;
            return Ok(());
        }
        if press == Press::ChooseComments {
            let warning = self
                .held
                .as_ref()
                .filter(|s| s.revision == revision)
                .and_then(|s| s.checks.warning.as_ref());
            if !self.warnings
                || id != 0
                || app.state_question().is_some()
                || warning.is_none()
                || warning != app.state_comment_warning().as_ref()
                || self.mark != Some(app.state_threads_mark())
            {
                return Err("The comments changed. Check them again".into());
            }
            return app.state_choose_comments();
        }
        if let Press::AskReview { document, action } = press {
            let mark = app.state_threads_mark();
            if !self.posting
                || app.state_question().is_some()
                || self.mark != Some(mark)
                || !self.held.as_ref().is_some_and(|s| s.revision == revision)
            {
                return Err("The review changed. Check the comments again".into());
            }
            let question = app.state_review_question(&document, &action)?;
            self.asking = Some(Asking {
                question,
                action: Confirm::Review {
                    document,
                    action,
                    mark,
                },
            });
            return Ok(());
        }
        if matches!(press, Press::Post { .. }) && (!self.posting || app.state_question().is_some())
        {
            return Err("Posting is unavailable here".into());
        }
        if matches!(press, Press::MakeTodo { .. })
            && (!self.todos || app.state_question().is_some())
        {
            return Err("Cannot add a to-do from this card right now".into());
        }
        if matches!(press, Press::DeclineRewrite)
            && (!self.rewrites || app.state_question().is_some())
        {
            return Err("This rewrite is unavailable".into());
        }
        if matches!(press, Press::Suggestion { .. })
            && (!self.suggested || app.state_question().is_some())
        {
            return Err("This suggestion is unavailable".into());
        }
        if let Press::ResolveAddressed(ids) = press {
            if !self.addressed
                || app.state_question().is_some()
                || !self.held.as_ref().is_some_and(|s| s.revision == revision)
                || self.mark != Some(app.state_threads_mark())
            {
                return Err("The comments changed. Check them again".into());
            }
            let before = app.state_undo_token();
            let result = app.resolve_addressed_comments(ids);
            app.own_state_undo(before, self.owner);
            return result;
        }
        if matches!(
            press,
            Press::Check { .. } | Press::CheckAll { .. } | Press::StopChecks(_)
        ) {
            if !self.checks || app.state_question().is_some() {
                return Err("Comment checks are unavailable here".into());
            }
            let shown = self.held.as_ref().ok_or("Comments have closed")?;
            match press {
                Press::CheckAll { kind, ids } => {
                    if shown.revision != revision || self.mark != Some(app.state_threads_mark()) {
                        return Err("The comments changed. Check them again".into());
                    }
                    return app.state_check_all(kind, ids);
                }
                Press::StopChecks(serial) => {
                    if !shown
                        .checks
                        .bulk
                        .as_ref()
                        .is_some_and(|b| b.serial == serial && b.stop)
                    {
                        return Err("That check has finished".into());
                    }
                    return app.state_stop_checks(serial);
                }
                _ => {}
            }
        }
        if let comments::Press::Undo(token) = press {
            if !self.deletes
                || app.state_undo_for(self.owner) != Some(token)
                || !self
                    .held
                    .as_ref()
                    .is_some_and(|s| s.checks.undo_token == Some(token))
            {
                return Err("That comment action can no longer be undone".into());
            }
            app.state_undo_comment(token)?;
            return Ok(());
        }
        let card = self
            .held
            .as_ref()
            .and_then(|s| s.card(id))
            .filter(|card| self.presses && card.revision == revision)
            .ok_or("That comment has changed. Check it again")?;
        if let Press::BeginDraft(number) = press {
            if !self.drafts || app.state_question().is_some() {
                return Err("Finish the open question before writing".into());
            }
            let original = Box::new(app.state_current_comment(&card.thread)?.clone());
            self.draft = Some(DraftAnchor {
                number,
                original,
                detached: false,
                _hold: app.hold_state_draft(),
            });
            return Ok(());
        }
        if matches!(press, Press::Post { .. })
            && card
                .uncertain
                .as_ref()
                .is_some_and(|u| u.linked != app.state_remote_linked(&card.thread.file))
        {
            return Err("The link changed. Check the document before retrying".into());
        }
        if let comments::Press::AskDelete(reply) = press {
            if !self.deletes {
                return Err("Update Cellix to delete comments".into());
            }
            let question = app.state_ask_delete(&card.thread, reply)?;
            self.asking = Some(Asking {
                question,
                action: Confirm::Delete {
                    id,
                    revision,
                    reply,
                },
            });
            return Ok(());
        }
        let before = app.state_undo_token();
        let writing = matches!(press, Press::Write { .. });
        let needs_warning = !self.warnings && writing;
        let result = app.state_comment_press(&card.thread, press);
        app.own_state_undo(before, self.owner);
        if writing && result.is_ok() {
            self.draft = None;
        }
        // Older clients have no warning row. Keep their local text and
        // explain any conflict even when a separate file holds the reply.
        if needs_warning
            && result.is_ok()
            && let Some(warning) = app.state_comment_warning()
        {
            return Err(warning.detail);
        }
        result
    }

    pub fn asked(&self, id: u64) -> bool {
        self.asking.as_ref().is_some_and(|d| d.question.id == id)
            && self
                .held
                .as_ref()
                .and_then(|s| s.checks.deleting.as_ref())
                .is_some_and(|q| q.id == id)
    }

    pub fn answer(&mut self, app: &mut App, index: u32, ms: u32) -> Result<(), String> {
        if app.state_question().is_some() {
            return Err("Another question is open".into());
        }
        if index > 1 {
            return Err("Choose a button in the question".into());
        }
        if index == 0 && std::time::Duration::from_millis(u64::from(ms)) < crate::app::DIALOG_ARM {
            return Err("Wait for the question before confirming".into());
        }
        let ask = self.asking.take().ok_or("That question is gone")?;
        if index == 1 {
            return Ok(());
        }
        match ask.action {
            Confirm::Delete {
                id,
                revision,
                reply,
            } => {
                let card = self
                    .held
                    .as_ref()
                    .and_then(|s| s.card(id))
                    .filter(|card| self.set == app.state_threads_set() && card.revision == revision)
                    .ok_or("That comment has changed. Check it again")?;
                let before = app.state_undo_token();
                app.state_delete_comment(&card.thread, reply)?;
                app.own_state_undo(before, self.owner);
                Ok(())
            }
            Confirm::Review {
                document,
                action,
                mark,
            } => {
                if app.state_threads_mark() != mark {
                    return Err("The review changed. Check the comments again".into());
                }
                app.state_confirm_review(document, action)
            }
        }
    }

    fn controls(&mut self, shown: &mut Shown, app: &App) {
        if let Some(d) = &mut self.draft {
            d.detached |=
                self.set != app.state_threads_set() || app.state_card_missing(d.original.id);
            shown.checks.detached = d.detached.then_some(d.number);
        }
        if !self.warnings {
            shown.checks.warning = None;
        }
        if self.posting {
            for card in &mut shown.threads {
                card.note_uncertain(|file| app.state_remote_linked(file));
            }
        }
        if self.counts {
            shown.checks.suggestions = app.state_suggestion_counts();
        }
        shown.pictures = self.pictures.show(app);
        shown.inspection = self.pictures.inspection();
        if !self.checks
            && let Some(bulk) = &mut shown.checks.bulk
        {
            bulk.serial = 0;
        }
        if self.sends {
            if let Some(notes) = app.changed_review_notes(&self.notes) {
                self.notes = notes;
                self.note_version += 1;
            }
            shown.agent.review_version = self.note_version;
            if let Some(p) = &self.pending {
                shown.agent.asking = Some(p.thread);
            }
        }
        if self.deletes {
            shown.checks.deleting = self.asking.as_ref().map(|d| d.question.clone());
            shown.checks.undo_token = app
                .state_undo_for(self.owner)
                .filter(|_| shown.checks.undo.is_some());
            if shown.checks.undo_token.is_none() {
                shown.checks.undo = None;
            }
        }
    }

    /// The comments, whole, for a snapshot.
    pub fn object(&mut self, app: &App) -> Option<Object> {
        if !self.on {
            return None;
        }
        let mut shown = app.state_comments(true);
        self.controls(&mut shown, app);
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
        self.controls(&mut now, app);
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
        let previous: HashMap<_, _> = self
            .held
            .iter()
            .filter(|_| self.post_progress && self.set == set)
            .flat_map(|shown| &shown.threads)
            .filter(|c| c.thread.remote.is_some())
            .map(|c| (c.thread.id, c))
            .collect();
        if self.set != set {
            self.set = set;
            self.bodies.clear();
            self.since.clear();
        }
        let mut bodies = HashMap::with_capacity(shown.threads.len());
        for card in &mut shown.threads {
            let mut hasher = std::collections::hash_map::DefaultHasher::new();
            comments::body(&card.thread).hash(&mut hasher);
            card.uncertain.hash(&mut hasher);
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
            if let Some(old) = previous.get(&id) {
                if old.revision == card.revision {
                    card.post_from = old.post_from;
                } else if post_only(old, card) {
                    card.post_from = Some(old.post_from.unwrap_or(old.revision));
                }
            }
            if self.bodies.get(&id) != Some(&(card.revision, hash)) {
                // The list this goes in is the next one sent.
                self.since.insert(id, self.revision + 1);
            }
            bodies.insert(id, (card.revision, hash));
        }
        self.since.retain(|id, _| bodies.contains_key(id));
        self.bodies = bodies;
    }
}

/// The file format omits reply identities. Only the server can prove that
/// a post finished on the same reply, even for two identical replies.
fn post_only(old: &comments::Card, now: &comments::Card) -> bool {
    use cellix_review::threads::{Remote, Sent};
    fn follow(remote: &mut Option<Remote>, next: &Option<Remote>) {
        if let (Some(from), Some(to)) = (remote, next)
            && !from.doubted
            && !to.doubted
            && (from.unposted() || from.posting())
            && !matches!(to.state, Sent::Draft)
        {
            *from = to.clone();
        }
    }
    if old.uncertain != now.uncertain {
        return false;
    }
    let mut before = comments::body(&old.thread);
    let mut after = comments::body(&now.thread);
    // Older clients may leave Polish suggestions on already posted words.
    // They cannot be applied, so their presence needn't strand a new reply.
    fn posted(remote: &Option<Remote>) -> bool {
        remote
            .as_ref()
            .is_some_and(|r| matches!(r.state, Sent::Posted { .. }))
    }
    follow(&mut before.remote, &after.remote);
    if posted(&after.remote) {
        before.polished = None;
        after.polished = None;
    }
    for (a, b) in before.replies.iter_mut().zip(&mut after.replies) {
        if a.id != b.id {
            return false;
        }
        follow(&mut a.remote, &b.remote);
        if posted(&b.remote) {
            a.polished = None;
            b.polished = None;
        }
    }
    before == after
}
