//! One Source Control subscription per connection. Only the server keeps
//! Git's original names and the exact index and working tree it listed.
use super::*;
use crate::review::Fixed;
use crate::source::StashAction;
use cellix_wire::source::{Keep, List, MOST_MESSAGE, Press};
use cellix_wire::state::Change;

const MOVED: &str = "Source Control changed. Look again before acting.";

#[derive(Default, Debug)]
pub(crate) struct Subscription {
    generation: u64,
    revision: u64,
    sent: Option<(u64, Option<&'static str>)>,
    open: Option<(String, Vec<cellix_review::Change>)>,
    owed: bool,
    last: Option<std::time::Instant>,
    blocked: bool,
    syncing: bool,
    offer: Option<CommitOffer>,
    question: Option<(u64, Decision)>,
}

#[derive(Debug, PartialEq, Eq)]
struct CommitOffer {
    serial: u64,
    tree: String,
    head: Option<String>,
    branch: Option<String>,
    generation: u64,
}

#[derive(Debug)]
enum Decision {
    Discard(PathBuf, cellix_review::Discard),
    Abort(u64, gitops::GitChoice),
    Drop(gitops::GitChoice),
}

impl Subscription {
    fn ask(&mut self, confirm: Confirm, version: u64, file: Option<PathBuf>) -> Change {
        use cellix_wire::state::{Button, Question};
        let id = crate::editor::next_object();
        let buttons = confirm
            .buttons
            .iter()
            .map(|(label, choice)| Button {
                label: label.to_string(),
                destructive: choice.destroys(),
                waits: choice.loses_work(),
            })
            .collect();
        let decision = match confirm.buttons.into_iter().nth(1).unwrap().1 {
            Choice::DiscardFile(asked) => Decision::Discard(file.unwrap(), asked),
            Choice::Git(c @ gitops::GitChoice::Abort(_)) => Decision::Abort(version, c),
            Choice::Git(c) => Decision::Drop(c),
            _ => unreachable!("source question"),
        };
        self.question = Some((id, decision));
        Change::Question(Question {
            id,
            title: confirm.title,
            detail: confirm.detail,
            buttons,
            default: Some(0),
            cancel: Some(0),
        })
    }

    pub fn asked(&self, id: u64) -> bool {
        self.question.as_ref().is_some_and(|(q, _)| *q == id)
    }

    pub fn answer(
        &mut self,
        app: &mut App,
        index: u32,
        ms: u32,
        out: &mut Vec<Change>,
    ) -> Result<(), String> {
        if index > 1 {
            return Err(MOVED.into());
        }
        if index == 1 && u128::from(ms) < app.dialog_arm.as_millis() {
            return Err(super::state_surfaces::TOO_SOON.into());
        }
        let (id, decision) = self.question.take().ok_or(MOVED)?;
        out.push(Change::Gone(id));
        if index == 0 {
            return Ok(());
        }
        if app.state_question().is_some() || self.generation == 0 {
            return Err(MOVED.into());
        }
        let root = app.workspace.root().to_path_buf();
        match decision {
            Decision::Discard(path, asked) => {
                if app.review_file_dirty(&root.join(path)) {
                    return Err("Discarded nothing: this file has unsaved edits".into());
                }
                let result = cellix_review::discard(&root, &asked);
                app.source_settled();
                app.refresh_state_reviews();
                result.map_err(|why| why.to_string())?;
            }
            Decision::Abort(version, c) => {
                if app.source.version != version || !app.source.still_listed(&root) {
                    app.source.reread(&root);
                    return Err(MOVED.into());
                }
                app.choose_git(c);
            }
            Decision::Drop(c) => app.choose_git(c),
        }
        Ok(())
    }

    pub fn reset(&mut self) {
        *self = Self {
            revision: self.revision,
            ..Default::default()
        };
    }

    pub fn watch(&mut self, app: &mut App, generation: u64, rows: u32) -> Result<(), String> {
        if rows == 0 {
            self.open = None;
            self.generation = 0;
            self.owed = false;
            self.sent = None;
            return Ok(());
        }
        if rows as usize != cellix_wire::source::MOST_ROWS || generation == 0 {
            return Err("Invalid Source Control watch".into());
        }
        self.generation = generation;
        self.sent = None;
        self.last = None;
        self.request(app);
        Ok(())
    }

    pub fn request(&mut self, app: &mut App) {
        if self.generation != 0 && self.last.is_none_or(|t| t.elapsed().as_secs() >= 2) {
            app.source.refresh(app.workspace.root());
            self.last = Some(std::time::Instant::now());
        }
    }

    pub fn sync_result(&mut self, app: &App) -> Option<String> {
        if self.syncing && app.source.busy.is_none() {
            self.syncing = false;
            return Some(app.source.sync_status.clone());
        }
        None
    }

    pub fn owed(&self) -> bool {
        self.owed
    }

    pub fn change(&mut self, app: &App, budget: &mut usize) -> Option<Change> {
        let s = &app.source;
        let stamp = (s.version, s.busy);
        if self.generation == 0 || s.listed.is_none() || self.sent == Some(stamp) {
            return None;
        }
        self.open
            .take_if(|(hash, _)| !s.graph.commits.iter().any(|c| c.hash == *hash));
        let blank = || List {
            generation: self.generation,
            revision: self.revision + 1,
            ..List::default()
        };
        let count = s.entries.len()
            + s.stashes.len()
            + s.graph.commits.len()
            + self.open.as_ref().map_or(0, |(_, files)| files.len());
        let mut list = if count > cellix_wire::source::MOST_ROWS {
            List {
                too_large: true,
                ..blank()
            }
        } else {
            List {
                entries: s.entries.clone(),
                settled: s.settled.clone(),
                remote: s.remote,
                busy: s.busy.map(str::to_owned),
                underway: s.underway.clone(),
                stashes: s.stashes.clone(),
                commits: s.graph.commits.clone(),
                open: self.open.clone(),
                ..blank()
            }
        };
        // Non-UTF8 names keep their server identity by index. The displayed
        // spelling is never used as a path by an action.
        let display = |p: &mut PathBuf| {
            if p.to_str().is_none() {
                *p = p.to_string_lossy().into_owned().into()
            }
        };
        for e in &mut list.entries {
            display(&mut e.path);
            if let Some(old) = &mut e.old {
                display(old);
            }
        }
        for p in &mut list.settled {
            display(p);
        }
        if let Some((_, files)) = &mut list.open {
            for f in files {
                display(&mut f.path);
            }
        }
        let bytes = list.cost().unwrap_or_else(|| {
            list = List {
                too_large: true,
                ..blank()
            };
            list.cost().unwrap()
        });
        self.owed = bytes > *budget;
        if self.owed {
            return None;
        }
        *budget -= bytes;
        self.sent = Some(stamp);
        self.revision = list.revision;
        self.blocked = list.too_large;
        Some(Change::Source(Box::new(list)))
    }

    /// Palette Commit in Review, with the staged tree bound to this one question.
    pub fn review_commit(
        &mut self,
        app: &mut App,
        serial: u64,
        answer: Option<(u64, String)>,
    ) -> Result<Change, String> {
        if self.question.is_some()
            || app.state_question().is_some()
            || app.review.as_ref().is_some_and(|r| r.is_proposal())
        {
            return Err(MOVED.into());
        }
        let review = app
            .view
            .state_review
            .as_mut()
            .filter(|r| r.fixed.is_none() && r.until.is_none())
            .ok_or(MOVED)?;
        let root = &review.root;
        let tree = cellix_review::staged_tree_or_why(root)?;
        let seen = |serial| CommitOffer {
            serial,
            tree,
            head: cellix_review::head(root),
            branch: cellix_review::current_branch(root),
            generation: review.keep_generation,
        };
        let Some((id, message)) = answer else {
            self.offer = Some(seen(serial));
            return Ok(Change::CommitPrompt(serial));
        };
        if message.trim().is_empty()
            || message.len() > MOST_MESSAGE
            || self.offer.take() != Some(seen(id))
        {
            review.refresh();
            return Err(STAGED_CHANGED_KEPT.into());
        }
        let done = review.commit(&message)?;
        app.say(done);
        app.source_settled();
        app.refresh_state_reviews();
        Ok(Change::SourceCommitted(serial))
    }

    pub fn press(
        &mut self,
        app: &mut App,
        revision: u64,
        press: Press,
        serial: u64,
    ) -> Result<Option<Change>, String> {
        if self.question.is_some()
            || self.generation == 0
            || self.blocked
            || self.revision != revision
            || self.sent != Some((app.source.version, app.source.busy))
            || app.state_question().is_some()
        {
            self.sent = None;
            return Err(MOVED.into());
        }
        let result = self.perform(app, press, serial);
        if result.is_err() {
            self.sent = None;
            app.source.read_list_now(app.workspace.root());
            app.source.reread(app.workspace.root());
        }
        result
    }

    fn perform(
        &mut self,
        app: &mut App,
        press: Press,
        serial: u64,
    ) -> Result<Option<Change>, String> {
        let root = app.workspace.root().to_path_buf();
        let s = &app.source;
        let entry = |n: u32| {
            s.entries
                .get(n as usize)
                .filter(|e| e.carried)
                .cloned()
                .ok_or(MOVED)
        };

        let check = || -> Result<(), String> {
            if !s.still_listed(&root) {
                return Err(MOVED.into());
            }
            Ok(())
        };
        let git = |why: String| format!("Git refused: {why}");
        match press {
            Press::Expand(n) => {
                let c = s.graph.commits.get(n as usize).ok_or(MOVED)?;
                if self.open.as_ref().is_some_and(|(hash, _)| hash == &c.hash) {
                    self.open = None;
                } else {
                    self.open = Some((c.hash.clone(), cellix_review::commit_files(&root, c)));
                }
                self.sent = None;
            }
            Press::File(n) => {
                let (hash, files) = self.open.as_ref().ok_or(MOVED)?;
                let file = files.get(n as usize).filter(|f| f.carried).ok_or(MOVED)?;
                let commit = s
                    .graph
                    .commits
                    .iter()
                    .find(|c| &c.hash == hash)
                    .ok_or(MOVED)?;
                app.view.state_review = Some(Review::fixed(
                    root,
                    app.registry.clone(),
                    Fixed::Commit(commit.clone()),
                    Some(&file.path),
                ));
            }
            Press::Open(n) => {
                let e = entry(n)?;
                check()?;
                if e.is_conflicted() {
                    let id = app.state_open(e.path.to_str().ok_or(cellix_review::UNNAMEABLE)?)?;
                    let line = app.state_buffer(id).and_then(|b| {
                        cellix_review::conflict::conflicts(&b.text())
                            .first()
                            .map(|c| c.start as u32)
                    });
                    app.state_close_review();
                    return Ok(Some(Change::Opened { id, line }));
                }
                app.state_close_review();
                app.state_open_review();
                if let Some(r) = &mut app.view.state_review {
                    r.show_path(e.path);
                }
            }
            Press::Discard(n) => {
                let e = entry(n)?;
                if !e.is_unstaged() {
                    return Err(MOVED.into());
                }
                let asked = cellix_review::ask_discard(&root, &e)?;
                check()?;
                return Ok(Some(self.ask(
                    App::source_discard_question(&e, asked),
                    s.version,
                    Some(e.path),
                )));
            }
            Press::Commit(message) => {
                if message.len() > MOST_MESSAGE
                    || !s.same_head(&root)
                    || s.underway != cellix_review::conflict::underway(&root)
                {
                    return Err(MOVED.into());
                }
                // The normal commit path checks the listed tree and each
                // unstaged object, including Git's result after staging.
                let has_text = !message.is_empty();
                let draft = std::mem::replace(&mut app.source.message, message.into());
                let focused = app.source.focused;
                app.commit_message();
                let clear = has_text && app.source.message.is_empty();
                app.source.message = draft;
                app.source.focused = focused;
                if clear {
                    return Ok(Some(Change::SourceCommitted(serial)));
                }
            }
            Press::Review if s.reviewable() => {
                check()?;
                app.review_pass();
            }
            Press::Sync if s.busy.is_none() && s.sync_label().is_some() => {
                check()?;
                if cellix_review::ahead_behind(&root) != s.remote.counts {
                    return Err(MOVED.into());
                }
                app.sync_remote();
                self.syncing = true;
            }
            Press::Abort if s.underway.is_some() => {
                check()?;
                return Ok(Some(self.ask(
                    App::abort_question(s.underway.as_ref().unwrap()),
                    s.version,
                    None,
                )));
            }
            Press::Stash { kind, message } if message.len() <= MOST_MESSAGE => {
                check()?;
                app.finish_stash(
                    match kind {
                        Keep::Tracked => cellix_review::Keep::Tracked,
                        Keep::Untracked => cellix_review::Keep::Untracked,
                        Keep::Staged => cellix_review::Keep::Staged,
                    },
                    &message,
                );
            }
            Press::ShowStash(n) | Press::Apply(n) | Press::Pop(n) | Press::Drop(n) => {
                let stash = s.stashes.get(n as usize).ok_or(MOVED)?;
                let hash = stash.hash.clone();
                if !cellix_review::stashes(&root).contains(stash) {
                    return Err(MOVED.into());
                }
                if matches!(press, Press::ShowStash(_)) {
                    app.view.state_review = Some(Review::fixed(
                        root,
                        app.registry.clone(),
                        Fixed::Stash(hash, stash.title().into()),
                        None,
                    ));
                } else {
                    check()?;
                    if matches!(press, Press::Drop(_)) {
                        return Ok(Some(self.ask(
                            App::drop_question(hash, stash.title()),
                            s.version,
                            None,
                        )));
                    }
                    let action = match press {
                        Press::Apply(_) => StashAction::Apply,
                        Press::Pop(_) => StashAction::Pop,
                        _ => StashAction::Drop,
                    };
                    app.click_source_git(SourceHit::Stash(action, hash), (0, 0));
                }
            }
            _ => {
                let (stage, files) = match press {
                    Press::Stage(n) if entry(n)?.is_unstaged() => (true, entry(n)?.files(false)),
                    Press::Unstage(n) if entry(n)?.is_staged() => (false, entry(n)?.files(true)),
                    Press::StageAll => (true, s.unstaged()),
                    Press::UnstageAll => (false, s.unstageable()),
                    Press::Resolve(n)
                        if entry(n)?.is_conflicted() && s.settled.contains(&entry(n)?.path) =>
                    {
                        (true, vec![entry(n)?.path])
                    }
                    _ => return Err(MOVED.into()),
                };
                if files.is_empty() {
                    return Err(MOVED.into());
                }
                check()?;
                if stage {
                    cellix_review::stage(&root, &files)
                } else {
                    cellix_review::unstage(&root, &files)
                }
                .map_err(git)?;
                app.source_settled();
                app.refresh_state_reviews();
            }
        }
        Ok(None)
    }
}

impl App {
    pub(crate) fn state_conflict(
        &mut self,
        id: u64,
        revision: u64,
        start: u32,
        choice: cellix_wire::source::Choice,
    ) -> Result<(), String> {
        use cellix_review::conflict::{self, Resolution};
        use cellix_wire::source::Choice;
        let buffer = self
            .state_buffer(id)
            .filter(|b| b.revision() == revision)
            .ok_or(MOVED)?;
        let text = buffer.text();
        let card = conflict::conflicts(&text)
            .into_iter()
            .find(|c| c.start == start as usize)
            .ok_or(MOVED)?;
        let how = match choice {
            Choice::Compare => {
                let path = buffer
                    .path()
                    .and_then(|p| p.strip_prefix(self.workspace.root()).ok())
                    .ok_or(MOVED)?;
                let (old, new) = conflict::sides(&text, &card);
                let title = format!("{} ↔ {}", card.current, card.incoming);
                self.view.state_review = Some(Review::fixed(
                    self.workspace.root().to_owned(),
                    self.registry.clone(),
                    Fixed::File { title, old, new },
                    Some(path),
                ));
                return Ok(());
            }
            Choice::Current => Resolution::Current,
            Choice::Incoming => Resolution::Incoming,
            Choice::Both => Resolution::Both,
        };
        if self.state_tracks(id) {
            return Err("Turn off Track Changes to settle a conflict".into());
        }
        let rope = buffer.rope();
        let at = rope.line_to_byte(card.start);
        let end = if card.end + 1 < rope.len_lines() {
            rope.line_to_byte(card.end + 1)
        } else {
            text.len()
        };
        let result = conflict::resolve(&text, &card, how);
        self.state_edit(
            id,
            at as u64,
            (end - at) as u64,
            &result[at..result.len() - (text.len() - end)],
        )
    }
}
