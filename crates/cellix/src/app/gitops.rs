//! Git beyond staging and committing: conflicts, stashes, comparing with another version,
//! and history. Kept apart from `app.rs`, which reaches here through a handful of calls.

use super::*;

use cellix_review::conflict::{self, Operation, Resolution};
use cellix_review::{Keep, apply_stash, drop_stash, pop_stash, stash, stashes};

use crate::palette::GitPick;
use crate::review::Fixed;
use crate::source::{Hit as SourceHit, StashAction};

/// How many commits Compare With lists.
const COMPARE_COMMITS: usize = 20;

/// The line of the conflict after or before `line`, round the file's ends, and which it is.
fn stepped(found: &[conflict::Conflict], line: usize, forward: bool) -> Option<(usize, String)> {
    let mut starts = found.iter().map(|c| c.start);
    let next = if forward {
        starts.clone().position(|s| s > line).unwrap_or(0)
    } else {
        let before = starts.clone().filter(|s| *s < line).count();
        before
            .checked_sub(1)
            .unwrap_or(found.len().saturating_sub(1))
    };
    let start = starts.nth(next)?;
    Some((start, format!("Conflict {} of {}", next + 1, found.len())))
}

/// What a list's rows do for the window that asked: the file it was of, each row's pick, and
/// the clipboard as it was.
#[derive(Debug)]
pub(crate) struct GitOffer {
    id: u64,
    picks: Vec<GitPick>,
    text: Option<String>,
}

/// The rows of a list and what its empty field says, or why there's none.
pub(super) type GitList = Result<(Vec<Item>, &'static str), &'static str>;

fn compared(label: &str, old: String, new: String) -> Fixed {
    Fixed::File {
        title: format!("{label} \u{2194} working copy"),
        old,
        new,
    }
}

/// A question about git, answered in a Confirm.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum GitChoice {
    Abort(Operation),
    DropStash(String),
}

impl App {
    /// Runs a git command from the palette, a menu or a key. Returns false for anything else.
    pub(super) fn run_git(&mut self, command: Command) -> bool {
        match command {
            Command::Stash => self.ask(
                "Stash message (optional)",
                PromptAction::Stash(Keep::Tracked),
            ),
            Command::StashUntracked => {
                self.ask(
                    "Stash message (optional)",
                    PromptAction::Stash(Keep::Untracked),
                );
            }
            Command::StashStaged => {
                self.ask(
                    "Stash message (optional)",
                    PromptAction::Stash(Keep::Staged),
                );
            }
            Command::PopStash => match stashes(self.workspace.root()).first() {
                Some(newest) => self.stash_action(StashAction::Pop, newest.hash.clone()),
                None => self.say("There are no stashes"),
            },
            Command::ApplyStash => self.stash_picker(StashAction::Apply),
            Command::PickStashToPop => self.stash_picker(StashAction::Pop),
            Command::DropStash => self.stash_picker(StashAction::Drop),
            Command::CompareWith => self.compare_with_list(),
            Command::ShowHistory => {
                if !self.rail_on(Command::ShowSourceControl) {
                    self.run_here(Command::ShowSourceControl);
                }
                self.source.show_graph();
            }
            Command::FileHistory => self.file_history_list(),
            Command::AcceptCurrent => self.settle_conflict(Resolution::Current),
            Command::AcceptIncoming => self.settle_conflict(Resolution::Incoming),
            Command::AcceptBoth => self.settle_conflict(Resolution::Both),
            Command::CompareConflict => self.compare_conflict(),
            Command::NextConflict => self.step_conflict(true),
            Command::PreviousConflict => self.step_conflict(false),
            Command::AbortMerge => self.ask_abort(),
            _ => return false,
        }
        true
    }

    /// Puts changes aside, once the prompt for its message is answered.
    pub(super) fn finish_stash(&mut self, keep: Keep, message: &str) {
        match stash(self.workspace.root(), message, keep) {
            Ok(()) => {
                self.say("Changes stashed");
                self.after_git_moved_files();
            }
            Err(why) => self.say(format!("Git refused: {why}")),
        }
    }

    /// Files on disk changed under the editors: reread them, the tree and git.
    fn after_git_moved_files(&mut self) {
        self.tick();
        self.refresh_tree();
        self.refresh_committed();
        self.source_settled();
        let root = self.workspace.root().to_path_buf();
        self.timeline.reread(&root);
        self.git_moves += 1;
    }

    fn stash_picker(&mut self, action: StashAction) {
        let list = self.stash_items(action);
        self.show_git_list(list);
    }

    fn show_git_list(&mut self, list: GitList) {
        match list {
            Ok((items, hint)) => {
                self.view.overlay = Overlay::Palette(Palette::asking(items, hint));
            }
            Err(why) => self.say(why),
        }
    }

    fn stash_items(&self, action: StashAction) -> GitList {
        let list = stashes(self.workspace.root());
        if list.is_empty() {
            return Err("There are no stashes");
        }
        let now = now();
        let items = list
            .into_iter()
            .map(|s| {
                let title = s.title().to_string();
                Item::Git(
                    title,
                    cellix_review::age(s.time, now),
                    GitPick::Stash(action, s.hash),
                )
            })
            .collect();
        let hint = match action {
            StashAction::Apply => "Apply a stash, keeping it",
            StashAction::Pop => "Pop a stash: apply it and drop it",
            StashAction::Drop => "Drop a stash",
        };
        Ok((items, hint))
    }

    /// Applies, pops or drops a stash. Dropping asks first: nothing brings it back.
    fn stash_action(&mut self, action: StashAction, hash: String) {
        let root = self.workspace.root().to_path_buf();
        let result = match action {
            StashAction::Apply => apply_stash(&root, &hash).map(|()| "Stash applied"),
            StashAction::Pop => pop_stash(&root, &hash).map(|()| "Stash popped"),
            StashAction::Drop => {
                let title = stashes(&root)
                    .into_iter()
                    .find(|s| s.hash == hash)
                    .map_or_else(String::new, |s| s.title().to_string());
                self.put_question(Self::drop_question(hash, &title));
                return;
            }
        };
        match result {
            Ok(done) => {
                self.say(done);
                self.after_git_moved_files();
            }
            Err(why) => {
                self.say(format!("Git refused: {why}"));
                self.source_settled();
            }
        }
    }

    pub(super) fn choose_git(&mut self, choice: GitChoice) {
        let root = self.workspace.root().to_path_buf();
        let result = match choice {
            GitChoice::DropStash(hash) => drop_stash(&root, &hash).map(|()| "Stash dropped"),
            GitChoice::Abort(operation) => {
                conflict::abort(&root, operation).map(|()| match operation {
                    Operation::Merge => "Merge abandoned",
                    Operation::Rebase => "Rebase abandoned",
                    Operation::CherryPick => "Cherry-pick abandoned",
                    Operation::Revert => "Revert abandoned",
                })
            }
        };
        match result {
            Ok(done) => self.say(done),
            Err(why) => self.say(format!("Git refused: {why}")),
        }
        self.after_git_moved_files();
    }

    pub(super) fn pick_git(&mut self, pick: GitPick) {
        match pick {
            GitPick::Stash(action, hash) => self.stash_action(action, hash),
            GitPick::CompareRef(name, label) => self.compare_file(Some(name), label),
            GitPick::CompareClipboard => self.compare_file(None, "Clipboard".to_string()),
            GitPick::FileCommit(commit, path) => {
                self.show_fixed(Fixed::Commit(*commit), Some(&path))
            }
        }
    }

    /// Every commit that changed the file in view, to pick one and see what it did there.
    fn file_history_list(&mut self) {
        let list = match self.file_in_view() {
            Some((path, _)) => self.history_items(&path),
            None => Err("Open a file in the workspace to see its history"),
        };
        self.show_git_list(list);
    }

    fn history_items(&self, path: &Path) -> GitList {
        let commits =
            cellix_review::file_history(self.workspace.root(), path, crate::timeline::READ);
        if commits.is_empty() {
            return Err("This file isn't committed yet");
        }
        let now = now();
        let items = commits
            .into_iter()
            .map(|commit| {
                let label = format!("{}  {}", commit.short(), commit.summary);
                let note = format!(
                    "{}, {}",
                    commit.author,
                    cellix_review::age(commit.time, now)
                );
                let named = commit.path.clone().unwrap_or_else(|| path.to_path_buf());
                Item::Git(label, note, GitPick::FileCommit(Box::new(commit), named))
            })
            .collect();
        Ok((items, "Commits that changed this file"))
    }

    /// Keeps the timeline on the file in view, while the Explorer shows.
    pub(super) fn poll_timeline(&mut self) -> bool {
        let explorer = self.view.show_sidebar && self.view.sidebar_view == SidebarView::Explorer;
        if explorer {
            let path = self.file_in_view().map(|(p, _)| p);
            let root = self.workspace.root().to_path_buf();
            self.timeline.follow(&root, path);
        }
        self.timeline.poll()
    }

    pub(super) fn draw_timeline(&self, grid: &mut Grid, area: Rect) {
        let look = (now(), &*self.view.measure);
        // In the sidebar, so on the frame as the tree over it is.
        let theme = self.view.theme.on_frame();
        self.timeline
            .draw(grid, area, self.view.hover, look, &theme);
    }

    /// A click in the timeline. Returns true if it was in it.
    pub(super) fn click_timeline(&mut self, x: u16, y: u16) -> bool {
        let Some(area) = self.sidebar_area() else {
            return false;
        };
        let Some(below) = self.timeline.split(area).1 else {
            return false;
        };
        let Some(hit) = self.timeline.hit(below, x, y) else {
            return below.contains(x, y);
        };
        match hit {
            crate::timeline::Hit::Fold => self.timeline.folded = !self.timeline.folded,
            crate::timeline::Hit::More => self.file_history_list(),
            crate::timeline::Hit::Commit(index) => {
                let Some(commit) = self.timeline.commits.get(index).cloned() else {
                    return true;
                };
                let fallback = self.timeline.path.clone().unwrap_or_default();
                let path = commit.path.clone().unwrap_or(fallback);
                self.show_fixed(Fixed::Commit(commit), Some(&path));
            }
        }
        true
    }
    /// The file in view, relative to the workspace, with its text as the editor has it.
    fn file_in_view(&self) -> Option<(PathBuf, String)> {
        let editor = self.editors.get(self.active())?;
        let path = editor.buffer.path()?;
        let root = self.workspace.root();
        let inside = path.strip_prefix(root).ok()?.to_path_buf();
        Some((inside, editor.buffer.text()))
    }

    fn clipboard_text(&self) -> String {
        system_clipboard().unwrap_or_else(|| self.clipboard.clone())
    }

    fn compare_with_list(&mut self) {
        let list = match self.file_in_view() {
            Some(_) => Ok(self.compare_items(&self.clipboard_text())),
            None => Err("Open a file in the workspace to compare it"),
        };
        self.show_git_list(list);
    }

    fn compare_items(&self, clipboard: &str) -> (Vec<Item>, &'static str) {
        let root = self.workspace.root().to_path_buf();
        let mut items = Vec::new();
        if !clipboard.trim().is_empty() {
            let lines = clipboard.lines().count();
            let note = crate::lines_word(lines);
            items.push(Item::Git(
                "Clipboard".into(),
                note,
                GitPick::CompareClipboard,
            ));
            items.push(Item::Gap);
        }
        let current = self.branch.clone();
        for branch in branches(&root) {
            let when = if current.as_deref() == Some(branch.name.as_str()) {
                "current".to_string()
            } else {
                branch.when
            };
            let pick = GitPick::CompareRef(branch.name.clone(), branch.name.clone());
            items.push(Item::Git(branch.name, when, pick));
        }
        let now = now();
        let commits = cellix_review::log(&root, COMPARE_COMMITS, false);
        if !commits.is_empty() {
            items.push(Item::Gap);
        }
        for commit in commits {
            let label = format!("{}  {}", commit.short(), commit.summary);
            let note = format!(
                "{}, {}",
                commit.author,
                cellix_review::age(commit.time, now)
            );
            let pick = GitPick::CompareRef(commit.hash.clone(), commit.short().to_string());
            items.push(Item::Git(label, note, pick));
        }
        let hint = "Compare the file with a branch, a commit or the clipboard";
        (items, hint)
    }

    /// What a window drawn from data asked Git for: the list and what each row does.
    pub(crate) fn state_git_list(
        &self,
        id: u64,
        press: &cellix_wire::git::Press,
    ) -> Result<(String, Vec<cellix_wire::git::Row>, GitOffer), String> {
        use cellix_wire::git::{Press, StashPick};
        let file = || self.state_git_file(id);
        let mut text = None;
        let (items, hint) = match press {
            Press::Stashes(pick) => self.stash_items(match pick {
                StashPick::Apply => StashAction::Apply,
                StashPick::Pop => StashAction::Pop,
                StashPick::Drop => StashAction::Drop,
            })?,
            Press::History => {
                let (path, _) = file().ok_or("Open a file in the workspace to see its history")?;
                self.history_items(&path)?
            }
            Press::Compare { copied } => {
                file().ok_or("Open a file in the workspace to compare it")?;
                let copied = copied
                    .as_ref()
                    .filter(|t| t.len() <= cellix_wire::git::MOST_COPIED);
                let clipboard = system_clipboard().or_else(|| copied.cloned());
                let clipboard = clipboard.unwrap_or_else(|| self.clipboard.clone());
                let items = self.compare_items(&clipboard);
                text = Some(clipboard);
                items
            }
            _ => return Err("Update the server to do that with Git".into()),
        };
        let (mut rows, mut picks, mut apart) = (Vec::new(), Vec::new(), false);
        for item in items {
            match item {
                Item::Git(label, note, pick) => {
                    rows.push(cellix_wire::git::Row { label, note, apart });
                    picks.push(pick);
                    apart = false;
                }
                _ => apart = true,
            }
        }
        Ok((hint.to_string(), rows, GitOffer { id, picks, text }))
    }

    /// Keeps a window's timeline on document `id`, and reads it again once Git has moved the
    /// files under it since `moves`.
    pub(crate) fn state_timeline(
        &self,
        timeline: &mut crate::timeline::Timeline,
        id: Option<u64>,
        moves: &mut u64,
    ) {
        let root = self.workspace.root();
        let path = id.and_then(|id| {
            let path = self.state_buffer(id)?.path()?;
            Some(path.strip_prefix(root).ok()?.to_path_buf())
        });
        timeline.follow(root, path);
        if std::mem::replace(moves, self.git_moves) != self.git_moves {
            timeline.reread(root);
        }
    }

    /// Opens what the commit of this hash did to document `id`, in this window's own Review.
    pub(crate) fn state_timeline_open(
        &mut self,
        timeline: &crate::timeline::Timeline,
        (id, hash): (u64, &str),
    ) -> Result<(), String> {
        let commit = timeline.commits.iter().find(|c| c.hash == hash);
        let commit = commit.cloned().ok_or("That list is gone")?;
        let (path, _) = self.state_git_file(id).ok_or("That file was closed")?;
        let path = commit.path.clone().unwrap_or(path);
        let picks = vec![GitPick::FileCommit(Box::new(commit), path)];
        self.state_git_pick(
            GitOffer {
                id,
                picks,
                text: None,
            },
            0,
        )
    }

    /// A file in the workspace as it's open here: its path from the root, and its text.
    fn state_git_file(&self, id: u64) -> Option<(PathBuf, String)> {
        let buffer = self.state_buffer(id)?;
        let path = buffer.path()?.strip_prefix(self.workspace.root()).ok()?;
        Some((path.to_path_buf(), buffer.text()))
    }

    /// Does what a row of a list stands for. A comparison or a commit opens in this window's
    /// own Review.
    pub(crate) fn state_git_pick(&mut self, offer: GitOffer, index: usize) -> Result<(), String> {
        let GitOffer { id, picks, text } = offer;
        let pick = picks.into_iter().nth(index).ok_or("That list is gone")?;
        let gone = "That file isn't open here any more";
        let (fixed, path) = match pick {
            GitPick::Stash(action, hash) => {
                self.stash_action(action, hash);
                return Ok(());
            }
            GitPick::FileCommit(commit, path) => (Fixed::Commit(*commit), path),
            GitPick::CompareRef(name, label) => {
                let (path, new) = self.state_git_file(id).ok_or(gone)?;
                let old = cellix_review::text_at(self.workspace.root(), &name, &path);
                (compared(&label, old, new), path)
            }
            GitPick::CompareClipboard => {
                let (path, new) = self.state_git_file(id).ok_or(gone)?;
                (compared("Clipboard", text.unwrap_or_default(), new), path)
            }
        };
        let root = self.workspace.root().to_path_buf();
        let review = Review::fixed(root, self.registry.clone(), fixed, Some(&path));
        self.view.state_review = Some(review);
        Ok(())
    }

    /// What Git does for a window at once. The line to go to, counting from one, for a conflict
    /// stepped to.
    pub(crate) fn state_git(
        &mut self,
        id: u64,
        revision: u64,
        press: cellix_wire::git::Press,
    ) -> Result<Option<u32>, String> {
        use cellix_wire::git::{Conflict, Press};
        match press {
            Press::PopLatest => {
                self.run_git(Command::PopStash);
            }
            Press::Stash { keep, message } => {
                use cellix_wire::source::Keep as Kept;
                let keep = match keep {
                    Kept::Tracked => Keep::Tracked,
                    Kept::Untracked => Keep::Untracked,
                    Kept::Staged => Keep::Staged,
                };
                self.finish_stash(keep, message.trim());
            }
            Press::Conflict { line, how } => {
                let text = self.state_buffer(id).ok_or("No file is open")?.text();
                let found = conflict::conflicts(&text);
                if how == Conflict::Compare {
                    let line = line as usize;
                    let here = (found.iter()).find(|c| c.start <= line && line <= c.end);
                    let start = here
                        .or_else(|| found.iter().find(|c| c.start > line))
                        .or_else(|| found.first())
                        .ok_or("No conflict here")?
                        .start as u32;
                    let choice = cellix_wire::source::Choice::Compare;
                    return self
                        .state_conflict(id, revision, start, choice)
                        .map(|()| None);
                }
                let (start, words) = stepped(&found, line as usize, how == Conflict::Next)
                    .ok_or("No conflicts in this file")?;
                self.say(words);
                return Ok(Some(start as u32 + 1));
            }
            _ => return Err("Update the server to do that with Git".into()),
        }
        Ok(None)
    }

    /// Shows the file in view against a branch or commit, or the clipboard for None.
    fn compare_file(&mut self, against: Option<String>, label: String) {
        let Some((path, text)) = self.file_in_view() else {
            return;
        };
        let root = self.workspace.root();
        let old = match &against {
            Some(name) => cellix_review::text_at(root, name, &path),
            None => self.clipboard_text(),
        };
        let fixed = compared(&label, old, text);
        self.show_fixed(fixed, Some(&path));
    }

    /// Opens a commit, a stash or a comparison in the review view.
    pub(super) fn show_fixed(&mut self, fixed: Fixed, path: Option<&Path>) {
        let root = self.workspace.root().to_path_buf();
        let review = Review::fixed(root, self.registry.clone(), fixed, path);
        self.settings_page = None;
        self.show_review(review);
    }

    /// The conflict at the caret, or the next one after it, in the file in view.
    fn conflict_here(&self) -> Option<(String, conflict::Conflict, usize)> {
        let editor = self.editors.get(self.active())?;
        let text = editor.buffer.text();
        let rope = editor.buffer.rope();
        let line = rope.char_to_line(editor.selections.primary().head);
        let found = conflict::conflicts(&text);
        let at = found
            .iter()
            .position(|c| c.start <= line && line <= c.end)
            .or_else(|| found.iter().position(|c| c.start > line))?;
        let count = found.len();
        Some((text, found.into_iter().nth(at)?, count))
    }

    fn settle_conflict(&mut self, how: Resolution) {
        let Some((text, found, count)) = self.conflict_here() else {
            self.say("No conflict here");
            return;
        };
        self.settle(&text, &found, how);
        match count - 1 {
            0 => self.say("No conflicts left. Save, then Mark Resolved in Source Control"),
            1 => self.say("1 conflict left in this file"),
            left => self.say(format!("{left} conflicts left in this file")),
        }
    }

    /// Puts one side, or both, in place of a conflict, as one step to undo.
    pub(super) fn settle(&mut self, text: &str, found: &conflict::Conflict, how: Resolution) {
        let settled = conflict::resolve(text, found, how);
        let area = self.focused_area();
        let Some(editor) = self.editor_mut() else {
            return;
        };
        let rope = editor.buffer.rope().clone();
        let start = rope.line_to_char(found.start);
        let after = rope.len_chars()
            - if found.end + 1 < rope.len_lines() {
                rope.line_to_char(found.end + 1)
            } else {
                rope.len_chars()
            };
        let total = settled.chars().count();
        let middle: String = settled
            .chars()
            .skip(start)
            .take(total.saturating_sub(after + start))
            .collect();
        let end = rope.len_chars() - after;
        editor.prepare_edit(area);
        editor.apply_fix(start, end, &middle);
        editor.selections.set_single(Selection::cursor(start));
        editor.reveal(area);
    }

    /// A click on a conflict's choices. Returns true if it was one.
    pub(super) fn click_conflict(&mut self, area: Rect, x: u16, y: u16) -> bool {
        let Some(editor) = self.editors.get(self.active()) else {
            return false;
        };
        let hit = crate::conflicts::hit(editor, area, (x, y), &*self.view.measure);
        let Some((index, choice)) = hit else {
            return false;
        };
        let Some(found) = crate::conflicts::found(editor).get(index).cloned() else {
            return false;
        };
        let text = editor.buffer.text();
        let how = match choice {
            crate::conflicts::Choice::Current => Resolution::Current,
            crate::conflicts::Choice::Incoming => Resolution::Incoming,
            crate::conflicts::Choice::Both => Resolution::Both,
            crate::conflicts::Choice::Compare => {
                self.compare_one(&text, &found);
                return true;
            }
        };
        let left = crate::conflicts::found(editor).len() - 1;
        self.settle(&text, &found, how);
        if left == 0 {
            self.say("No conflicts left. Save, then Mark Resolved in Source Control");
        }
        true
    }

    fn compare_conflict(&mut self) {
        let Some((text, found, _)) = self.conflict_here() else {
            self.say("No conflict here");
            return;
        };
        self.compare_one(&text, &found);
    }

    /// One conflict's two sides in the diff, current on the left.
    fn compare_one(&mut self, text: &str, found: &conflict::Conflict) {
        let Some((path, _)) = self.file_in_view() else {
            return;
        };
        let (current, incoming) = conflict::sides(text, found);
        let name = |label: &str, fallback: &str| {
            if label.is_empty() {
                fallback.to_string()
            } else {
                label.to_string()
            }
        };
        let title = format!(
            "{} \u{2194} {}",
            name(&found.current, "Current"),
            name(&found.incoming, "Incoming")
        );
        let fixed = Fixed::File {
            title,
            old: current,
            new: incoming,
        };
        self.show_fixed(fixed, Some(&path));
    }

    fn step_conflict(&mut self, forward: bool) {
        let area = self.focused_area();
        let Some(editor) = self.editor_mut() else {
            return;
        };
        let found = conflict::conflicts(&editor.buffer.text());
        if found.is_empty() {
            self.say("No conflicts in this file");
            return;
        }
        let line = editor
            .buffer
            .rope()
            .char_to_line(editor.selections.primary().head);
        if let Some((start, words)) = stepped(&found, line, forward) {
            editor.go_to_line(start + 1, area);
            self.say(words);
        }
    }

    fn ask_abort(&mut self) {
        let Some(underway) = conflict::underway(self.workspace.root()) else {
            self.say("No merge or rebase is under way");
            return;
        };
        self.put_question(Self::abort_question(&underway));
    }

    pub(super) fn drop_question(hash: String, title: &str) -> Confirm {
        Confirm {
            title: format!("Drop the stash \u{201c}{title}\u{201d}?"),
            detail: "Its changes will be gone.".to_string(),
            buttons: vec![
                ("Cancel", Choice::Cancel),
                ("Drop", Choice::Git(GitChoice::DropStash(hash))),
            ],
            selected: 0,
        }
    }

    pub(super) fn abort_question(underway: &conflict::Underway) -> Confirm {
        let what = match underway.operation {
            Operation::Merge => "merge",
            Operation::Rebase => "rebase",
            Operation::CherryPick => "cherry-pick",
            Operation::Revert => "revert",
        };
        Confirm {
            title: format!("Abandon the {what} of {}?", underway.incoming),
            detail: "Files go back to how they were before it, conflicts you settled too."
                .to_string(),
            buttons: vec![
                ("Cancel", Choice::Cancel),
                ("Abandon", Choice::Git(GitChoice::Abort(underway.operation))),
            ],
            selected: 0,
        }
    }

    /// Commits a merge, or goes on with a rebase, cherry-pick or revert. Returns false when
    /// nothing is under way, for the ordinary commit to go ahead.
    pub(super) fn finish_underway(&mut self) -> bool {
        let Some(underway) = self.source.underway.clone() else {
            return false;
        };
        let left = self.source.conflicted().len();
        if left > 0 {
            let files = if left == 1 { "file" } else { "files" };
            self.say(format!(
                "{left} {files} still in conflict: settle them and Mark Resolved"
            ));
            return true;
        }
        let root = self.workspace.root().to_path_buf();
        // What's committed is what the list showed, as for any commit here (#196).
        if !self.stage_as_listed(&root) {
            return true;
        }
        self.finish_checked(underway);
        true
    }

    /// The caller has verified the operation, conflicts and index.
    pub(super) fn finish_checked(&mut self, underway: conflict::Underway) {
        let root = self.workspace.root().to_path_buf();
        let result = match underway.operation {
            Operation::Merge => {
                let mut message = self.source.message.trim().to_string();
                if message.is_empty() {
                    message = conflict::merge_message(&root)
                        .unwrap_or_else(|| format!("Merge {}", underway.incoming));
                }
                cellix_review::commit(&root, &message)
            }
            other => conflict::proceed(&root, other).map(|()| format!("{} went on", other.verb())),
        };
        match result {
            Ok(done) => {
                self.say(done);
                self.source.message.clear();
                self.source.focused = false;
            }
            Err(why) => self.say(format!("Git refused: {why}")),
        }
        self.after_git_moved_files();
    }

    /// The panel's new rows: conflicts, the merge under way, stashes and its menu.
    pub(super) fn click_source_git(&mut self, hit: SourceHit, at: (u16, u16)) {
        let root = self.workspace.root().to_path_buf();
        match hit {
            SourceHit::More => {
                let item =
                    |label: &'static str, command| MenuItem::new(label, MenuAction::Run(command));
                let mut items = vec![
                    item("Stash", Command::Stash),
                    item("Stash, Including Untracked", Command::StashUntracked),
                    item("Stash Staged", Command::StashStaged),
                    item("Pop Latest Stash", Command::PopStash),
                    item("Apply Stash…", Command::ApplyStash),
                    item("Drop Stash…", Command::DropStash),
                    item("Show Git History", Command::ShowHistory),
                    item("Compare With…", Command::CompareWith),
                ];
                items[3].rule = true;
                items[6].rule = true;
                // Dropped from the button's left edge, under its row.
                self.show_menu((at.0.saturating_sub(1), at.1 + 1), items);
            }
            SourceHit::Abort => self.ask_abort(),
            SourceHit::OpenConflict(path) => {
                if let Err(e) = self.open(&root.join(&path)) {
                    self.say(format!("Could not open: {e}"));
                    return;
                }
                let area = self.focused_area();
                if let Some(editor) = self.editor_mut() {
                    editor.rendered = false;
                    let first = conflict::conflicts(&editor.buffer.text())
                        .first()
                        .map(|c| c.start);
                    if let Some(line) = first {
                        editor.go_to_line(line + 1, area);
                    }
                }
            }
            SourceHit::Resolve(path) => {
                if let Err(why) = cellix_review::stage(&root, &[path]) {
                    self.say(format!("Git refused: {why}"));
                }
                self.source_settled();
            }
            SourceHit::ToggleStashes => self.source.stashes_folded = !self.source.stashes_folded,
            SourceHit::ShowStash(hash) => {
                let title = self
                    .source
                    .stashes
                    .iter()
                    .find(|s| s.hash == hash)
                    .map_or_else(String::new, |s| s.title().to_string());
                self.show_fixed(Fixed::Stash(hash, title), None);
                if let Some(review) = self.review.as_mut() {
                    review.beside_panel = true;
                }
            }
            SourceHit::Stash(action, hash) => self.stash_action(action, hash),
            SourceHit::ToggleGraph => self.source.graph_folded = !self.source.graph_folded,
            SourceHit::OpenCommit(index) => {
                let graph = &mut self.source.graph;
                if graph.is_open(index) {
                    graph.open = None;
                } else if let Some(commit) = graph.commits.get(index) {
                    let files = cellix_review::commit_files(&root, commit);
                    graph.open = Some((commit.hash.clone(), files));
                }
            }
            SourceHit::CommitFile(index, path) => {
                let Some(commit) = self.source.graph.commits.get(index).cloned() else {
                    return;
                };
                self.show_fixed(Fixed::Commit(commit), Some(&path));
                if let Some(review) = self.review.as_mut() {
                    review.beside_panel = true;
                }
            }
            _ => {}
        }
    }
}

fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

#[cfg(test)]
mod tests {
    use super::*;
    use cellix_input::{Key, KeyEvent, Mods};
    use std::fs;
    use tempfile::TempDir;

    fn git(dir: &Path, args: &[&str]) {
        let output = std::process::Command::new("git")
            .arg("-C")
            .arg(dir)
            .args(args)
            .output()
            .unwrap();
        assert!(output.status.success(), "git {args:?}: {output:?}");
    }

    fn git_fails(dir: &Path, args: &[&str]) {
        let status = std::process::Command::new("git")
            .arg("-C")
            .arg(dir)
            .args(args)
            .output()
            .unwrap()
            .status;
        assert!(!status.success(), "git {args:?} was expected to stop");
    }

    fn screen(app: &App) -> Grid {
        let mut grid = Grid::new(app.size().0, app.size().1, app.background());
        app.draw(&mut grid);
        grid
    }

    fn click(app: &mut App, x: u16, y: u16) {
        for kind in [MouseKind::Left, MouseKind::Up] {
            app.handle(Event::Mouse(MouseEvent {
                kind,
                x,
                y,
                fine_x: x as f32,
                fine_y: y as f32 + 0.5,
                mods: Mods::default(),
            }));
        }
    }

    fn typed(app: &mut App, text: &str) {
        for c in text.chars() {
            app.handle(Event::Key(KeyEvent::plain(Key::Char(c))));
        }
    }

    fn enter(app: &mut App) {
        app.handle(Event::Key(KeyEvent::plain(Key::Enter)));
    }

    /// Where `text` first shows on screen.
    fn find(grid: &Grid, text: &str) -> (u16, u16) {
        for y in 0..grid.height() {
            if let Some(i) = grid.row_text(y).find(text) {
                return (grid.row_text(y)[..i].chars().count() as u16, y);
            }
        }
        panic!("{text:?} not on screen:\n{}", grid.text());
    }

    fn repo() -> TempDir {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path();
        git(path, &["init", "-q", "-b", "main"]);
        git(path, &["config", "user.email", "t@example.com"]);
        git(path, &["config", "user.name", "Tester"]);
        fs::write(path.join("queue.rs"), "fn push() {\n    old();\n}\n").unwrap();
        git(path, &["add", "."]);
        git(path, &["commit", "-q", "-m", "Start the queue"]);
        dir
    }

    /// A repository stopped in a merge of `feature`, with one conflict in queue.rs.
    fn merging() -> (TempDir, App) {
        let dir = repo();
        let path = dir.path();
        git(path, &["checkout", "-q", "-b", "feature"]);
        fs::write(path.join("queue.rs"), "fn push() {\n    theirs();\n}\n").unwrap();
        git(path, &["commit", "-qam", "Theirs"]);
        git(path, &["checkout", "-q", "main"]);
        fs::write(path.join("queue.rs"), "fn push() {\n    mine();\n}\n").unwrap();
        git(path, &["commit", "-qam", "Mine"]);
        git_fails(path, &["merge", "-q", "feature"]);
        let mut app = App::new(path.to_path_buf(), (150, 40));
        app.run(Command::ShowSourceControl);
        app.source_settled();
        settle_reads(&mut app);
        (dir, app)
    }

    /// Reads the repository again and waits for what Source Control finds.
    fn settle_reads(app: &mut App) {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
        let root = app.workspace.root().to_path_buf();
        app.source.reread(&root);
        while app.source.is_reading() && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(20));
            app.source.poll();
        }
    }

    /// Where `text` first shows in the sidebar.
    fn find_in_sidebar(app: &App, text: &str) -> (u16, u16) {
        let area = app
            .route
            .window(|w| w.layout().tree.unwrap())
            .unwrap_or_else(|| app.sidebar_area().unwrap());
        let grid = screen(app);
        for y in area.y..area.bottom() {
            let row: String = (area.x..area.right())
                .map(|x| grid.cell(x, y).symbol.to_string())
                .collect();
            if let Some(i) = row.find(text) {
                return (area.x + row[..i].chars().count() as u16, y);
            }
        }
        panic!("{text:?} not in the sidebar:\n{}", grid.text());
    }

    #[test]
    fn a_conflict_is_a_card_whose_choices_settle_it_and_the_merge_commits() {
        let (dir, mut app) = merging();
        let text = screen(&app).text();
        assert!(text.contains("MERGE CHANGES"), "{text}");
        assert!(text.contains("Merging feature"), "{text}");
        assert!(text.contains("Commit Merge"), "{text}");
        // The conflicted file opens in the editor, on its conflict.
        let (x, y) = find(&screen(&app), "queue.rs");
        click(&mut app, x, y);
        let grid = screen(&app);
        let text = grid.text();
        assert!(text.contains("Current · HEAD"), "{text}");
        assert!(text.contains("Incoming · feature"), "{text}");
        assert!(text.contains("end of conflict 1"), "{text}");
        assert!(
            !text.contains("<<<<<<<"),
            "the marker line is the card's header:\n{text}"
        );
        // The current side is tinted green, the incoming side blue.
        let (_, mine) = find(&grid, "mine();");
        let (_, theirs) = find(&grid, "theirs();");
        let ground = app.view.theme.text.bg;
        let bg = |y: u16| grid.cell(app.pane_area(0).x + 8, y).style.bg;
        assert_ne!(bg(mine), ground);
        assert_ne!(bg(theirs), ground);
        assert_ne!(bg(mine), bg(theirs));
        // The header's quiet choices stand raised off its band, as quiet buttons do: toward
        // graphite's sheet they were darker than the band and looked sunk into it.
        let (x, head) = find(&grid, "Current · HEAD");
        let band = grid.cell(x, head).style.bg;
        let light = |c: Rgb| u32::from(c.0) + u32::from(c.1) + u32::from(c.2);
        let chips: Vec<Rgb> = grid
            .paint_on_row(head)
            .filter_map(|p| match p {
                cellix_render::Paint::Panel {
                    fill: Some(fill),
                    radius: 22,
                    ..
                } if *fill != app.view.theme.button && *fill != app.view.theme.text.bg => {
                    Some(*fill)
                }
                _ => None,
            })
            .collect();
        assert!(!chips.is_empty(), "the quiet choices");
        for chip in chips {
            assert!(light(chip) > light(band), "{chip:?} raised off {band:?}");
        }
        let (ix, iy) = find(&grid, "[Incoming]");
        let chip = grid.cell(ix, iy).style.bg;
        assert_ne!(chip, band, "Incoming is legible on a filled chip");
        app.handle(Event::Mouse(MouseEvent {
            kind: MouseKind::Move,
            x: ix + 2,
            y: iy,
            fine_x: f32::from(ix) + 2.5,
            fine_y: f32::from(iy) + 0.5,
            mods: Mods::default(),
        }));
        assert_ne!(
            screen(&app).cell(ix, iy).style.bg,
            chip,
            "Incoming lights on hover"
        );
        // Committing with the conflict left says why not.
        let (x, y) = find(&screen(&app), "Commit Merge");
        assert_eq!(
            screen(&app).cell(x, y).style.bg,
            app.view
                .theme
                .quiet_button(app.view.theme.on_frame().sidebar.bg)
        );
        click(&mut app, x, y);
        assert!(screen(&app).text().contains("still in conflict"));
        // Take theirs, as one step to undo.
        let (x, y) = find(&screen(&app), "[Incoming]");
        click(&mut app, x + 2, y);
        let editor = &app.editors[app.active()];
        assert_eq!(editor.buffer.text(), "fn push() {\n    theirs();\n}\n");
        app.run(Command::Undo);
        assert!(
            app.editors[app.active()]
                .buffer
                .text()
                .contains("<<<<<<< HEAD")
        );
        app.run(Command::Redo);
        app.run(Command::Save);
        // With no markers left, the row offers Mark Resolved, which stages it.
        app.source_settled();
        settle_reads(&mut app);
        assert_eq!(app.source.settled, vec![PathBuf::from("queue.rs")]);
        let area = app
            .route
            .window(|w| w.layout().tree.unwrap())
            .unwrap_or_else(|| app.sidebar_area().unwrap());
        let (_, y) = find_in_sidebar(&app, "queue.rs");
        click(&mut app, area.right() - crate::source::STAGE_FROM_RIGHT, y);
        settle_reads(&mut app);
        assert!(app.source.conflicted().is_empty());
        let (x, y) = find(&screen(&app), "Commit Merge");
        assert_eq!(screen(&app).cell(x, y).style.bg, app.view.theme.button);
        click(&mut app, x, y);
        assert!(cellix_review::conflict::underway(dir.path()).is_none());
        let log = cellix_review::log(dir.path(), 1, false);
        assert!(log[0].is_merge(), "{:?}", log[0]);
        assert_eq!(
            fs::read_to_string(dir.path().join("queue.rs")).unwrap(),
            "fn push() {\n    theirs();\n}\n"
        );
    }

    #[test]
    fn source_conflict_choices_leave_air_above_and_below_on_tall_rows() {
        let (_dir, mut app) = merging();
        app.set_measure(std::rc::Rc::new(
            cellix_render::FontMeasure::new(17, 56).with_type_row(36),
        ));
        let (x, y) = find_in_sidebar(&app, "queue.rs");
        click(&mut app, x, y);
        let grid = screen(&app);
        let (header, y) = find(&grid, "Current · HEAD");
        let choices = grid
            .paint_on_row(y)
            .filter_map(|p| match p {
                Paint::Panel {
                    bounds,
                    radius: 22,
                    fill: Some(_),
                    ..
                } if bounds.x >= i32::from(header) * cellix_render::UNIT => Some(bounds.h),
                _ => None,
            })
            .collect::<Vec<_>>();
        assert_eq!(choices.len(), 4, "{choices:?}");
        assert!(
            choices.iter().all(|h| *h < cellix_render::UNIT),
            "{choices:?}"
        );
    }

    #[test]
    fn conflicts_can_be_stepped_through_and_settled_from_the_palette() {
        let dir = repo();
        let path = dir.path();
        let text = "a\n<<<<<<< HEAD\none\n=======\nuno\n>>>>>>> b\nmid\n<<<<<<< HEAD\ntwo\n=======\ndos\n>>>>>>> b\nz\n";
        fs::write(path.join("both.txt"), text).unwrap();
        let mut app = App::new(path.to_path_buf(), (150, 40));
        app.open(&path.join("both.txt")).unwrap();
        app.run(Command::NextConflict);
        assert!(screen(&app).text().contains("Conflict 1 of 2"));
        app.run(Command::NextConflict);
        assert!(screen(&app).text().contains("Conflict 2 of 2"));
        app.run(Command::AcceptBoth);
        app.run(Command::PreviousConflict);
        app.run(Command::AcceptCurrent);
        let text = app.editors[app.active()].buffer.text();
        assert_eq!(text, "a\none\nmid\ntwo\ndos\nz\n");
        assert!(screen(&app).text().contains("No conflicts left"));
    }

    /// Abort stands on the baseline of "Merging …" beside it, its box gone down with its
    /// words, as a button in a row of words does: its words rode 3 px over the row's (0.12.0's
    /// release review, finding 5, 86 and 89). Measured in the tour's pixels: columns of 17,
    /// rows of 50, words sized for 36.
    #[test]
    fn abort_stands_on_the_baseline_of_the_words_beside_it() {
        use cellix_render::{Rasterizer, SoftwareRasterizer};
        let (_dir, mut app) = merging();
        let measure = cellix_render::FontMeasure::new(17, 50).with_type_row(36);
        app.set_measure(std::rc::Rc::new(measure));
        let grid = screen(&app);
        let (_, y) = find(&grid, "Abort");
        let (from, _) = find(&grid, "Merging");
        // The box's sides, in pixels: the panel painted just before its words.
        let label = (grid.paint.iter())
            .position(|p| matches!(p, Paint::Text { text, .. } if text == "Abort"))
            .expect("Abort's words");
        let (left, right) = (grid.paint[..label].iter().rev())
            .find_map(|p| match p {
                Paint::Panel { bounds, .. } => Some(bounds.x..bounds.x + bounds.w),
                _ => None,
            })
            .map(|r| {
                let px = |u: i32| (u as f32 * 17.0 / cellix_render::UNIT as f32) as usize;
                (px(r.start), px(r.end))
            })
            .expect("Abort's box");
        let mut raster = SoftwareRasterizer::new(17, 50)
            .expect("fonts are in the binary")
            .with_type_row(36);
        let image = raster.row(&grid, y);
        let at = |x: usize, y: usize| {
            let i = (y * image.width + x) * 3;
            Rgb(image.rgb[i], image.rgb[i + 1], image.rgb[i + 2])
        };
        let apart = |a: Rgb, b: Rgb| {
            let d = |p: u8, q: u8| p.abs_diff(q) > 40;
            d(a.0, b.0) || d(a.1, b.1) || d(a.2, b.2)
        };
        // The box, down a column inside it and clear of its corners and words, in its colour.
        let side = left + 10;
        let fill = at(side, image.height / 2);
        let chip: Vec<usize> = (0..image.height).filter(|y| at(side, *y) == fill).collect();
        let (top, foot) = (chip[0], *chip.last().expect("Abort's box"));
        // The row the most of a stretch's inked columns end on: its words' baseline.
        let baseline = |(left, right): (usize, usize), ground: Rgb| {
            let mut feet = std::collections::HashMap::new();
            for x in left..right {
                let inked = (0..image.height).rev().find(|y| apart(at(x, *y), ground));
                if let Some(foot) = inked {
                    *feet.entry(foot).or_insert(0) += 1;
                }
            }
            feet.into_iter().max_by_key(|(_, n)| *n).expect("words").0
        };
        // The row's ground, before its words.
        let ground = at(usize::from(from) * 17 - 4, image.height / 2);
        let words = baseline((usize::from(from) * 17, usize::from(from + 6) * 17), ground);
        let inside = (top + 2..foot - 1).filter(|y| at(side, *y) == fill);
        let (label_top, label_foot) = (inside.clone().min().unwrap(), inside.max().unwrap());
        let label = {
            let mut feet = std::collections::HashMap::new();
            for x in left + 12..right - 12 {
                let inked = (label_top..=label_foot)
                    .rev()
                    .find(|y| apart(at(x, *y), fill));
                if let Some(foot) = inked {
                    *feet.entry(foot).or_insert(0) += 1;
                }
            }
            feet.into_iter()
                .max_by_key(|(_, n)| *n)
                .expect("its label")
                .0
        };
        assert!(
            label.abs_diff(words) <= 1,
            "Abort's baseline at {label}, the words' at {words}"
        );
        // Its box went down with its words, from the row's middle.
        let under = image.height - 1 - foot;
        assert!(top > under, "{top} px over it, {under} under");
    }

    #[test]
    fn a_merge_can_be_abandoned_from_the_panel() {
        let (dir, mut app) = merging();
        let (x, y) = find(&screen(&app), "[Abort]");
        click(&mut app, x + 1, y);
        assert!(
            screen(&app)
                .text()
                .contains("Abandon the merge of feature?")
        );
        let (x, y) = find(&screen(&app), "Abandon");
        // The dialog's own button, not the title's word.
        let (bx, by) = {
            let grid = screen(&app);
            let rows: Vec<u16> = (0..grid.height())
                .filter(|r| grid.row_text(*r).contains("Abandon"))
                .collect();
            let last = *rows.last().unwrap();
            let at = grid.row_text(last).rfind("Abandon").unwrap();
            (grid.row_text(last)[..at].chars().count() as u16, last)
        };
        let _ = (x, y);
        app.dialog_stood();
        click(&mut app, bx + 1, by);
        assert!(
            cellix_review::conflict::underway(dir.path()).is_none(),
            "{}",
            screen(&app).text()
        );
        assert_eq!(
            fs::read_to_string(dir.path().join("queue.rs")).unwrap(),
            "fn push() {\n    mine();\n}\n"
        );
    }

    #[test]
    fn changes_are_stashed_from_the_panel_menu_and_popped_from_their_row() {
        let dir = repo();
        let path = dir.path();
        fs::write(path.join("queue.rs"), "fn push() {\n    halfway();\n}\n").unwrap();
        let mut app = App::new(path.to_path_buf(), (150, 40));
        app.run(Command::ShowSourceControl);
        app.source_settled();
        let area = app
            .route
            .window(|w| w.layout().tree.unwrap())
            .unwrap_or_else(|| app.sidebar_area().unwrap());
        let title = find(&screen(&app), "SOURCE CONTROL").1;
        click(
            &mut app,
            area.right() - crate::source::MORE_FROM_RIGHT,
            title,
        );
        let (x, y) = find(&screen(&app), "Stash, Including Untracked");
        assert!(screen(&app).text().contains("Pop Latest Stash"));
        let _ = x;
        // "Stash" itself is the row above.
        let (x, _) = find(&screen(&app), "Stash, Including");
        click(&mut app, x + 1, y - 1);
        typed(&mut app, "Halfway");
        enter(&mut app);
        assert_eq!(
            fs::read_to_string(path.join("queue.rs")).unwrap(),
            "fn push() {\n    old();\n}\n"
        );
        settle_reads(&mut app);
        let text = screen(&app).text();
        assert!(
            text.contains("STASHES") && text.contains("Halfway"),
            "{text}"
        );
        // Its row shows what it holds, and Pop brings it back.
        let (x, y) = find(&screen(&app), "Halfway");
        click(&mut app, x, y);
        assert!(screen(&app).text().contains("stash: Halfway"));
        assert!(screen(&app).text().contains("halfway();"));
        if app.route.enabled() {
            app.state_close_review();
        } else {
            app.leave_review(super::Until::Page);
        }
        let (_, y) = find_in_sidebar(&app, "Halfway");
        click(&mut app, area.right() - 9, y);
        assert!(
            cellix_review::stashes(path).is_empty(),
            "{}",
            screen(&app).text()
        );
        assert_eq!(
            fs::read_to_string(path.join("queue.rs")).unwrap(),
            "fn push() {\n    halfway();\n}\n"
        );
        assert!(cellix_review::stashes(path).is_empty());
        settle_reads(&mut app);
        assert!(!screen(&app).text().contains("STASHES"));
    }

    #[test]
    fn a_stash_is_dropped_only_once_confirmed() {
        let dir = repo();
        let path = dir.path();
        fs::write(path.join("queue.rs"), "x\n").unwrap();
        cellix_review::stash(path, "Keep me", Keep::Tracked).unwrap();
        let mut app = App::new(path.to_path_buf(), (150, 40));
        app.run(Command::DropStash);
        typed(&mut app, "Keep");
        enter(&mut app);
        assert!(screen(&app).text().contains("Drop the stash"));
        assert_eq!(cellix_review::stashes(path).len(), 1);
        typed(&mut app, "d");
        assert_eq!(cellix_review::stashes(path).len(), 1, "no letter drops it");
        app.press_button("Drop");
        assert!(app.nothing_over());
        assert!(cellix_review::stashes(path).is_empty());
    }

    #[test]
    fn the_file_compares_with_a_branch_and_with_the_clipboard() {
        let dir = repo();
        let path = dir.path();
        git(path, &["branch", "earlier"]);
        fs::write(path.join("queue.rs"), "fn push() {\n    newer();\n}\n").unwrap();
        git(path, &["commit", "-qam", "Newer"]);
        let mut app = App::new(path.to_path_buf(), (150, 40));
        app.open(&path.join("queue.rs")).unwrap();
        // Unsaved edits count: it's the file as the editor has it.
        app.run(Command::SelectAll);
        typed(&mut app, "typed\n");
        app.run(Command::CompareWith);
        let text = screen(&app).text();
        assert!(
            text.contains("earlier") && text.contains("Start the queue"),
            "{text}"
        );
        typed(&mut app, "earlier");
        enter(&mut app);
        let text = screen(&app).text();
        assert!(text.contains("earlier ↔ working copy"), "{text}");
        assert!(text.contains("old();") && text.contains("typed"), "{text}");
        app.leave_review(super::Until::Page);
        app.clipboard = "pasted words\n".to_string();
        app.run(Command::CompareWith);
        typed(&mut app, "Clipboard");
        enter(&mut app);
        let text = screen(&app).text();
        assert!(text.contains("Clipboard ↔ working copy"), "{text}");
        assert!(text.contains("pasted words"), "{text}");
    }

    /// 0.11.0's tour (84): Compare With said one time three ways, "63 seconds ago" by a
    /// branch, "tour, 1 min" by a commit and "1 min" in the graph. A branch's age is said as
    /// a commit's is.
    #[test]
    fn compare_with_says_a_branchs_age_as_a_commits() {
        let dir = repo();
        let path = dir.path();
        git(path, &["branch", "earlier"]);
        let mut app = App::new(path.to_path_buf(), (150, 40));
        app.open(&path.join("queue.rs")).unwrap();
        app.run(Command::CompareWith);
        let grid = screen(&app);
        let text = grid.text();
        assert!(!text.contains(" ago"), "{text}");
        let (_, y) = find(&grid, "earlier");
        assert!(grid.row_text(y).contains("now"), "{}", grid.row_text(y));
        let (_, y) = find(&grid, "Start the queue");
        assert!(
            grid.row_text(y).contains("Tester, now"),
            "{}",
            grid.row_text(y)
        );
    }

    /// main with a merged branch: Start, then Mine on main and Side on side, then the merge.
    fn merged() -> TempDir {
        let dir = repo();
        let path = dir.path();
        git(path, &["checkout", "-q", "-b", "side"]);
        fs::write(path.join("side.txt"), "sideways words\n").unwrap();
        git(path, &["add", "."]);
        git(path, &["commit", "-qm", "Work on the side"]);
        git(path, &["checkout", "-q", "main"]);
        fs::write(path.join("queue.rs"), "fn push() {\n    mine();\n}\n").unwrap();
        git(path, &["commit", "-qam", "Mine"]);
        git(path, &["merge", "-q", "--no-edit", "side"]);
        dir
    }

    #[test]
    fn the_graph_lists_commits_in_lanes_and_a_commit_opens_to_its_diffs() {
        let dir = merged();
        let mut app = App::new(dir.path().to_path_buf(), (150, 40));
        app.run(Command::ShowHistory);
        settle_reads(&mut app);
        app.source.show_graph();
        let grid = screen(&app);
        let text = grid.text();
        assert!(text.contains("GRAPH"), "{text}");
        // Each message after its branch's chip, which shares the narrow sidebar's row.
        assert!(
            text.contains("main  Merge br") && text.contains("side  Work on"),
            "{text}"
        );
        // The merge is a hollow dot, and the side branch has a lane of its own.
        let (_, merge) = find(&grid, "Merge br");
        assert!(
            grid.row_text(merge).contains('○'),
            "{}",
            grid.row_text(merge)
        );
        // Main's line runs past the side commit in a lane of its own.
        let (_, side) = find(&grid, "Work on");
        let lanes = grid.row_text(side);
        assert!(lanes.contains('●') && lanes.contains('│'), "{lanes}");
        assert_eq!(app.source.graph.lanes(), 2);
        // A commit opens to its files; a file shows its diff against the commit before.
        let (x, y) = find(&grid, "Work on");
        click(&mut app, x, y);
        let (x, y) = find_in_sidebar(&app, "side.txt");
        click(&mut app, x, y);
        let text = screen(&app).text();
        assert!(text.contains("sideways words"), "{text}");
        assert!(matches!(
            (if app.route.enabled(){app.view.state_review.as_ref()}else{app.review.as_ref()}).and_then(|r| r.fixed.as_ref()),
            Some(Fixed::Commit(c)) if c.summary == "Work on the side"
        ));
    }

    /// With pictures a lane takes a column, where on cells it takes two: the same two lanes
    /// put the message three columns in, not five, so a narrow sidebar keeps its words.
    #[test]
    fn lanes_stand_a_column_apart_where_there_are_pixels() {
        let dir = merged();
        let mut app = App::new(dir.path().to_path_buf(), (150, 40));
        app.run(Command::ShowHistory);
        settle_reads(&mut app);
        assert_eq!(app.source.graph.lanes(), 2);
        assert_eq!(app.source.graph.text_from(&cellix_render::CellMeasure), 5);
        let pixels = cellix_render::FontMeasure::new(17, 37).with_type_row(36);
        assert_eq!(app.source.graph.text_from(&pixels), 3);
    }

    /// 0.11.0's tour (81): git listed an agent branch's tip over main's commits, which took
    /// main's line to the second lane. Main, checked out, keeps the first, straight down.
    #[test]
    fn the_graph_keeps_the_checked_out_branch_in_the_first_lane() {
        let dir = repo();
        let path = dir.path();
        git(path, &["checkout", "-q", "-b", "agent/bound"]);
        fs::write(path.join("queue.rs"), "fn push() {\n    bounded();\n}\n").unwrap();
        // Dated after main's, so git lists it first.
        let output = std::process::Command::new("git")
            .arg("-C")
            .arg(path)
            .args(["commit", "-qam", "Bound it on the side"])
            .env("GIT_COMMITTER_DATE", "2030-01-01T00:00:00")
            .env("GIT_AUTHOR_DATE", "2030-01-01T00:00:00")
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        git(path, &["checkout", "-q", "main"]);
        fs::write(path.join("notes.md"), "notes\n").unwrap();
        git(path, &["add", "."]);
        git(path, &["commit", "-qm", "Say what it is"]);
        let mut app = App::new(path.to_path_buf(), (150, 40));
        app.run(Command::ShowHistory);
        settle_reads(&mut app);
        app.source.show_graph();
        assert_eq!(
            app.source.graph.commits[0].summary, "Bound it on the side",
            "the branch's tip is listed first"
        );
        let grid = screen(&app);
        let dot = |words: &str| {
            let (_, y) = find(&grid, words);
            let row = grid.row_text(y);
            row.chars()
                .position(|c| c == '●')
                .unwrap_or_else(|| panic!("{row}"))
        };
        assert!(
            dot("Bound") > dot("Say what"),
            "the branch stands aside:\n{}",
            grid.text()
        );
        assert_eq!(
            dot("Start the"),
            dot("Say what"),
            "main's line is straight:\n{}",
            grid.text()
        );
    }

    /// The graph the tour shows (81): main checked out, a tag on the first commit, and an
    /// agent's branch beside main.
    fn branched() -> TempDir {
        let dir = repo();
        let path = dir.path();
        git(path, &["tag", "v1"]);
        git(path, &["checkout", "-q", "-b", "agent/queue-bound"]);
        fs::write(path.join("queue.rs"), "fn push() {\n    bounded();\n}\n").unwrap();
        git(
            path,
            &["commit", "-qam", "Return the item when the queue is full"],
        );
        git(path, &["checkout", "-q", "main"]);
        fs::write(path.join("notes.md"), "notes\n").unwrap();
        git(path, &["add", "."]);
        git(path, &["commit", "-qm", "Say what it is"]);
        dir
    }

    #[test]
    fn history_gives_the_branch_a_cell_of_padding_on_each_side() {
        let dir = branched();
        let mut app = App::new(dir.path().to_path_buf(), (150, 40));
        app.run(Command::ShowHistory);
        settle_reads(&mut app);
        let (x, y) = find_in_sidebar(&app, "Say");
        let grid = screen(&app);
        let row = grid.row_text(y);
        assert!(row.contains("main  Say"), "{row}");
        let washed = grid.cell(x - 6, y).style.bg;
        assert_eq!(grid.cell(x - 7, y).style.bg, washed);
        assert_eq!(grid.cell(x - 2, y).style.bg, washed);
        assert_ne!(grid.cell(x - 1, y).style.bg, washed);
        click(&mut app, x, y);
        let grid = screen(&app);
        let (x, y) = find_in_sidebar(&app, "Say");
        assert_eq!(
            grid.cell(x, y).style.bg,
            app.view.theme.on_frame().row_active
        );
    }

    /// 0.11.0's release review (C3): a branch's name stood before its commit's message in
    /// plain blue words, and only where the message kept 14 columns, so the tour's sidebar
    /// showed none. Each branch and tag is a chip, as VS Code's graph has them, in its lane's
    /// colour on a wash of it, its words in the chip's middle; in a narrow sidebar the chips
    /// and the message share the row, a long name cut in its middle so both ends show.
    #[test]
    fn branches_and_tags_stand_as_chips_before_their_commits_messages() {
        use cellix_render::{FontMeasure, Measure, Paint, UNIT, stood};
        let dir = branched();
        let mut app = App::new(dir.path().to_path_buf(), (120, 40));
        // The tour's terminal: columns of 17 px, rows of 50 with words sized for 36.
        app.set_measure(std::rc::Rc::new(FontMeasure::new(17, 50).with_type_row(36)));
        app.run(Command::ShowHistory);
        settle_reads(&mut app);
        app.source.show_graph();
        let grid = screen(&app);
        let theme = app.view.theme;
        let px = |units: i32| units as f32 * 17.0 / UNIT as f32;
        // What's painted on the row whose message starts with `words`: its texts, by where
        // they start (or, centred, their middle), and its panels.
        let row_of = |words: &str| {
            grid.paint
                .iter()
                .find_map(|p| match p {
                    Paint::Text { y, text, .. } if text.starts_with(words) => Some(*y),
                    _ => None,
                })
                .unwrap_or_else(|| panic!("{words:?} isn't painted:\n{}", grid.text()))
        };
        let texts = |y: i32| -> Vec<(f32, String, Rgb, u8, bool)> {
            grid.paint
                .iter()
                .filter_map(|p| match p {
                    Paint::Text {
                        x,
                        y: at,
                        text,
                        color,
                        font,
                        span_centred,
                        ..
                    } if *at == y => Some((px(*x), text.clone(), *color, font.size, *span_centred)),
                    _ => None,
                })
                .collect()
        };
        let chips = |y: i32| -> Vec<(f32, f32, f32, f32, Rgb)> {
            grid.paint
                .iter()
                .filter_map(|p| match p {
                    Paint::Panel {
                        bounds,
                        fill: Some(fill),
                        border: None,
                        ..
                    } if bounds.y >= y && bounds.y < y + UNIT && bounds.h < UNIT => {
                        let (top, tall) = stood(bounds.y, bounds.h, 50.0, 36.0);
                        let row_top = y as f32 * 50.0 / UNIT as f32;
                        Some((
                            px(bounds.x),
                            px(bounds.x + bounds.w),
                            top - row_top,
                            tall,
                            *fill,
                        ))
                    }
                    _ => None,
                })
                .collect()
        };
        // The wash over the row's own ground, which in the sidebar is the frame's.
        let wash = |colour: Rgb, middle: f32, y: i32| {
            let ground = grid
                .cell((middle / 17.0) as u16, (y / UNIT) as u16)
                .style
                .bg;
            crate::theme::mix(ground, colour, 0.16)
        };
        // Each chip: its name in its lane's colour, at a chip's size, centred in it by the
        // font's span; a chip's height in the middle of the row; and the message after it.
        let check = |words: &str, name: &dyn Fn(&str) -> bool, colour: Rgb| {
            let y = row_of(words);
            let texts = texts(y);
            let (middle, shown, _, size, centred) = texts
                .iter()
                .find(|(_, t, c, _, _)| *c == colour && name(t))
                .unwrap_or_else(|| panic!("no chip's name by {words:?}: {texts:?}"))
                .clone();
            assert!(
                size == 90 && centred,
                "{shown}: size {size}, centred {centred}"
            );
            let (left, right, top, tall, _) = *chips(y)
                .iter()
                .find(|c| c.4 == wash(colour, middle, y))
                .unwrap_or_else(|| panic!("no chip by {words:?}: {:?}", chips(y)));
            // Its ink in its middle: the measure runs on past the last letter's ink.
            let ink = middle - crate::measures::WORDS_RUN_ON / 2.0;
            assert!((ink - (left + right) / 2.0).abs() < 0.5, "{shown}");
            assert!((tall - 35.7).abs() < 0.5 && (top - (50.0 - tall) / 2.0).abs() < 0.5);
            let message = texts
                .iter()
                .find(|(_, t, _, _, _)| t.starts_with(words))
                .unwrap();
            assert!(
                message.0 >= right + 8.0 && message.0 <= right + 9.0,
                "{words:?} starts {} px after its chip",
                message.0 - right
            );
            (shown, left, right)
        };
        let (main, ..) = check("Say what", &|t| t == "main", theme.accent);
        assert_eq!(main, "main");
        check("Start the", &|t| t == "v1", theme.accent);
        // The agent's branch, in its own lane's colour, is cut in its middle where the row
        // is narrow, and the message keeps at least half of what they share.
        let (agent, left, _) = check(
            "Ret",
            &|t| t.starts_with("ag") && t.ends_with("nd"),
            theme.git_modified,
        );
        assert!(agent.contains('…'), "{agent}");
        let y = row_of("Ret");
        let message = texts(y)
            .into_iter()
            .find(|t| t.1.starts_with("Ret"))
            .unwrap();
        // The age, "now", ends the row; what's shared ends a column before its words.
        let age = texts(y).into_iter().find(|t| t.1 == "now").unwrap();
        let small = cellix_render::Font {
            size: 90,
            ..cellix_render::Font::default()
        };
        let measure = FontMeasure::new(17, 50).with_type_row(36);
        let stop = age.0 - (measure.width("now", small) + 1.0) * 17.0;
        assert!(
            message.0 - left <= (stop - left) / 2.0 + 1.0,
            "{agent}: {message:?}"
        );
        // A message that fits whole beside its chip isn't cut: "Say what it is" by main's.
        let y = row_of("Say what");
        assert!(
            texts(y).iter().any(|t| t.1 == "Say what it is"),
            "{:?}",
            texts(y)
        );
        // Opened, main's row stands on the blue band, and its chip is washed over the band:
        // washed over the sidebar it was the band's own colour, and went (82).
        let (x, y) = find(&grid, "Say what");
        click(&mut app, x, y);
        assert!(
            app.route
                .window(|w| w.source_graph().is_open(0) || w.source_graph().is_open(1))
                .unwrap_or_else(|| app.source.graph.is_open(0) || app.source.graph.is_open(1))
        );
        let grid = screen(&app);
        let on_row: Vec<(f32, Rgb)> = grid
            .paint
            .iter()
            .filter_map(|p| match p {
                Paint::Panel {
                    bounds,
                    fill: Some(fill),
                    ..
                } if bounds.y >= y as i32 * UNIT && bounds.y < (y as i32 + 1) * UNIT => {
                    Some((px(bounds.w), *fill))
                }
                _ => None,
            })
            .collect();
        let band = on_row
            .iter()
            .max_by(|a, b| a.0.total_cmp(&b.0))
            .expect("the open row's band")
            .1;
        let chip = crate::theme::mix(band, theme.accent, 0.16);
        assert_ne!(chip, band);
        assert!(on_row.iter().any(|p| p.1 == chip), "{band:?}: {on_row:?}");
        // On cells each name has a washed space on both sides and
        // a clear space between the chip and its message.
        let mut cells = App::new(dir.path().to_path_buf(), (120, 40));
        cells.run(Command::ShowHistory);
        settle_reads(&mut cells);
        cells.source.show_graph();
        let grid = screen(&cells);
        let (x, y) = find(&grid, "main  Say what");
        let ground = grid.cell(x + 5, y).style.bg;
        assert_eq!(grid.cell(x + 4, y).style.bg, grid.cell(x, y).style.bg);
        assert_eq!(grid.cell(x, y).style.fg, theme.accent);
        assert_eq!(
            grid.cell(x, y).style.bg,
            crate::theme::mix(ground, theme.accent, 0.16)
        );
        find(&grid, "v1  Start the");
    }

    #[test]
    fn the_timeline_lists_the_open_files_commits_and_opens_one() {
        let dir = merged();
        let path = dir.path();
        let mut app = App::new(path.to_path_buf(), (150, 40));
        app.open(&path.join("queue.rs")).unwrap();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
        while app.timeline.commits.is_empty() && std::time::Instant::now() < deadline {
            app.poll_timeline();
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        let text = screen(&app).text();
        // Its heading names the file, which its tab and the Explorer do too.
        find_in_sidebar(&app, "TIMELINE · queue.rs");
        assert!(
            text.contains("Mine") && text.contains("Start the queue"),
            "{text}"
        );
        assert!(
            !text.contains("Work on the side"),
            "only the file's commits:\n{text}"
        );
        let (x, y) = find_in_sidebar(&app, "Mine");
        click(&mut app, x, y);
        let text = screen(&app).text();
        assert!(
            text.contains("mine();") && text.contains("old();"),
            "{text}"
        );
        // The palette's list holds every one of them.
        app.leave_review(super::Until::Page);
        app.run(Command::FileHistory);
        typed(&mut app, "Start");
        enter(&mut app);
        assert!(matches!(
            app.review.as_ref().and_then(|r| r.fixed.as_ref()),
            Some(Fixed::Commit(c)) if c.summary == "Start the queue"
        ));
    }
}
