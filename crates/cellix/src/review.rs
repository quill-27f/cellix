use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::mpsc::Receiver;

use cellix_agent::TestRun;
use cellix_lang::{Registry, Token};
use cellix_render::Rgb;
use cellix_review::tasks::Waiting;
use cellix_review::{
    Change, FileDiff, ForKeep, Turn, changed_between, changed_files, changed_from, changed_since,
    commit, head_text, numstat, numstat_between, rank_changes, staged_count, staged_tree, text_at,
    turns,
};

#[cfg(test)]
pub use cellix_components::review::DISCARD_WORK;
use cellix_components::review::*;
pub use cellix_components::review::{
    BranchFiles, BranchWork, Discarded, Fixed, Hit, HunkButton, HunkSeen, MIN_SIDE_BY_SIDE,
    Suggested, View,
};

use crate::theme::{KindColours, Theme};

/// The Changes view: files that differ from a base, and a diff of one of them. The base is
/// HEAD, or the checkpoint taken at the start of an agent's turn. What it draws is a
/// `cellix_components::review::View`; this reads git into it.
pub struct Review {
    view: View<Token>,
    /// A reopened review starts a fresh reading even on the same path.
    pub(crate) instance: Rc<()>,
    /// Held by each state connection while it has this reading's rows and head.
    pub(crate) reading_id: Rc<()>,
    keep: Option<ForKeep>,
    /// A file to show once the changes have been read.
    wanted: Option<PathBuf>,
    registry: Rc<Registry>,
    /// A read of git on its way, so a click never waits for it.
    reading: Option<Receiver<Reading>>,
    /// A commit message typed and not committed, as what was staged changed meanwhile: the
    /// next Commit starts with it (#193).
    pub commit_draft: Option<String>,
    /// Counts a proposal's text as it changes (`proposed_revision`).
    revision: u64,
    /// How many readings it has taken in.
    reads: u64,
}

impl std::ops::Deref for Review {
    type Target = View<Token>;
    fn deref(&self) -> &View<Token> {
        &self.view
    }
}

impl std::ops::DerefMut for Review {
    fn deref_mut(&mut self) -> &mut View<Token> {
        // Change identity on the first write since the page was sent. This also
        // covers a selection or a proposal answer between readings of git.
        Rc::make_mut(&mut self.reading_id);
        &mut self.view
    }
}

fn token_colour(theme: &Theme, token: Token) -> Rgb {
    theme.token(token)
}

/// The test runs Review lists, from what agents ran.
pub fn test_runs(runs: &[TestRun]) -> Vec<cellix_components::review::TestRun> {
    runs.iter()
        .map(|run| cellix_components::review::TestRun {
            command: run.command.clone(),
            passed: run.passed,
        })
        .collect()
}

/// What git says about the tree, gathered off the main thread: several git commands take
/// long enough that doing them on a click makes the click feel ignored.
struct Reading {
    base: Option<usize>,
    turns: Vec<Turn>,
    changes: Vec<Change>,
    stats: HashMap<PathBuf, (usize, usize)>,
    staged: usize,
    staged_tree: Option<String>,
    /// The file that was selected, with its two sides.
    file: Option<(PathBuf, String, String, Option<ForKeep>)>,
    waiting: Vec<Waiting>,
    authors: HashMap<PathBuf, Vec<String>>,
    agent_order: Vec<String>,
    evidence: Vec<cellix_review::tasks::Evidence>,
    branches: Vec<BranchFiles>,
}

/// A change in the list: its path, and whether that's the file or only shows it.
type Picked = (PathBuf, bool);

fn picked(change: &Change) -> Picked {
    (change.path.clone(), change.carried)
}

impl Reading {
    fn take(
        root: &Path,
        base: Option<usize>,
        until: Option<&str>,
        selected: Option<Picked>,
    ) -> Self {
        let turns = turns(root);
        let base = base.filter(|b| *b < turns.len());
        let commit = base.map(|b| turns[b].commit.clone());
        let until = until.filter(|_| commit.is_some());
        let mut changes = match (&commit, until) {
            (Some(commit), Some(until)) => changed_between(root, commit, until),
            (Some(commit), None) => changed_since(root, commit),
            (None, _) => changed_files(root),
        };
        let stats = match (&commit, until) {
            (Some(commit), Some(until)) => numstat_between(root, commit, until),
            _ => numstat(root, commit.as_deref()),
        };
        let staged = staged_count(root);
        let staged_tree = staged_tree(root);
        let events = cellix_review::tasks::load(root);
        let head = cellix_review::tasks::head_time(root);
        let waiting = cellix_review::tasks::waiting(root, &events, head);
        // Who changed what is asked only against the last commit, where several agents'
        // work meets.
        let authors = if commit.is_none() {
            cellix_review::tasks::authors(root, &events, head)
        } else {
            HashMap::new()
        };
        // The proof agents attached to what's shown: a turn's own, from its prompt to the
        // next, or to now from where the comparison starts.
        let span = match &commit {
            Some(commit) => cellix_review::tasks::turn_span(&events, commit)
                .map(|(from, to)| (from, if until.is_some() { to } else { None })),
            None => Some((head.unwrap_or(0), None)),
        };
        let evidence = span.map_or_else(Vec::new, |(from, to)| {
            cellix_review::tasks::evidence(&events, from, to)
        });
        let agent_order = cellix_review::tasks::agents_since(&events, head);
        // Against the last commit with one agent or none, the files stand as Source Control
        // lists them; the riskiest first is for where several agents' work meets and for
        // comparisons with a turn.
        let agents = authors
            .values()
            .flatten()
            .collect::<std::collections::HashSet<_>>();
        if commit.is_some() || agents.len() > 1 {
            rank_changes(&mut changes);
        }
        let shown = selected
            .filter(|p| changes.iter().any(|c| picked(c) == *p))
            .or_else(|| changes.first().map(picked));
        // One whose name only shows it isn't read: a file by that name would be another.
        let file = shown.filter(|(_, carried)| *carried).map(|(path, _)| {
            let old = match &commit {
                Some(commit) => text_at(root, commit, &path),
                None => head_text(root, &path),
            };
            let (new, keep) = match until {
                Some(until) => (text_at(root, until, &path), None),
                None => ForKeep::read(root, &path),
            };
            (path, old, new, keep)
        });
        // What agents in worktrees of their own changed there, read beside the project's
        // own changes: only against the last commit, as who changed what is.
        let branches = if commit.is_none() {
            branch_files(root)
        } else {
            Vec::new()
        };
        Self {
            base,
            turns,
            changes,
            stats,
            staged,
            staged_tree,
            file,
            waiting,
            authors,
            agent_order,
            evidence,
            branches,
        }
    }
}

/// What each agent started here in a worktree of its own has changed there since its branch
/// left the project's, for those that changed anything.
fn branch_files(root: &Path) -> Vec<BranchFiles> {
    let store = cellix_review::agent_branch::load(root);
    (store.agents.into_iter())
        .filter_map(|record| {
            let (base, changes) = cellix_review::agent_branch::work(root, &record)?;
            (!changes.is_empty()).then_some(BranchFiles {
                record,
                base,
                changes,
            })
        })
        .collect()
}

/// Splits a file's highlight spans into per-line columns.
fn line_tokens(registry: &Registry, path: &Path, text: &str) -> Vec<LineTokens<Token>> {
    let spans = registry.highlight(path, text);
    let mut lines = Vec::new();
    let mut byte = 0;
    let mut spans = spans.iter().peekable();
    for line in text.split_inclusive('\n') {
        let end = byte + line.len();
        let mut tokens = Vec::new();
        while let Some(span) = spans.peek() {
            if span.start >= end {
                break;
            }
            let from = span.start.max(byte) - byte;
            let to = span.end.min(end) - byte;
            if from < to && line.is_char_boundary(from) && line.is_char_boundary(to) {
                let start = line[..from].chars().count();
                tokens.push((start, start + line[from..to].chars().count(), span.token));
            }
            if span.end > end {
                break;
            }
            spans.next();
        }
        lines.push(tokens);
        byte = end;
    }
    lines
}

impl Review {
    pub fn new(root: PathBuf, registry: Rc<Registry>) -> Self {
        let mut review = Self {
            view: View::new(root, token_colour, cellix_review::index_text),
            registry,
            reading: None,
            wanted: None,
            commit_draft: None,
            revision: 0,
            instance: Rc::new(()),
            reading_id: Rc::new(()),
            reads: 0,
            keep: None,
        };
        review.refresh();
        review
    }

    /// A commit, a stash, or one file against something else, to read. `path` is the file to
    /// show first.
    pub fn fixed(root: PathBuf, registry: Rc<Registry>, fixed: Fixed, path: Option<&Path>) -> Self {
        let changes = match &fixed {
            Fixed::Commit(commit) => cellix_review::commit_files(&root, commit),
            Fixed::Stash(hash, _) => cellix_review::stash_files(&root, hash),
            Fixed::File { .. } => path
                .map(|p| Change {
                    path: p.to_path_buf(),
                    status: 'M',
                    carried: true,
                })
                .into_iter()
                .collect(),
            Fixed::Branch(work) => changed_from(&root, &work.base),
        };
        let mut review =
            Self::proposing(root, registry, PathBuf::new(), String::new(), String::new());
        review.proposal = None;
        review.changes = changes;
        review.fixed = Some(fixed);
        review.selected = path
            .and_then(|p| review.changes.iter().position(|c| c.path == p))
            .unwrap_or(0);
        review.load();
        review
    }

    /// A change an agent wants to make to a file. Nothing is on disk yet.
    pub fn proposing(
        root: PathBuf,
        registry: Rc<Registry>,
        path: PathBuf,
        old: String,
        new: String,
    ) -> Self {
        let mut view = View::new(root, token_colour, cellix_review::index_text);
        view.changes = vec![Change {
            path,
            status: 'M',
            carried: true,
        }];
        view.old = old;
        view.new = new;
        view.proposal = Some(Vec::new());
        let mut review = Self {
            view,
            registry,
            reading: None,
            wanted: None,
            commit_draft: None,
            revision: 0,
            instance: Rc::new(()),
            reading_id: Rc::new(()),
            reads: 0,
            keep: None,
        };
        review.reload_proposal();
        review.proposal = Some(vec![false; review.diff.hunks.len()]);
        review
    }

    /// Which text a proposal would answer with: another number once that has changed.
    pub fn proposed_revision(&self) -> u64 {
        self.revision
    }

    fn reload_proposal(&mut self) {
        self.revision += 1;
        self.diff = cellix_review::file_diff(&self.old, &self.new);
        if let Some(path) = self.current_path().map(Path::to_path_buf) {
            self.tokens = (
                line_tokens(&self.registry, &path, &self.old),
                line_tokens(&self.registry, &path, &self.new),
            );
        }
        self.top = self.top.min(self.diff.rows.len().saturating_sub(1));
    }

    /// Drops one proposed hunk. Returns whether every hunk is now decided.
    pub fn drop_proposed(&mut self, hunk: usize) -> bool {
        let Some(text) = self.rejected_text(hunk) else {
            return false;
        };
        self.new = text;
        self.reload_proposal();
        let Some(kept) = &mut self.proposal else {
            return false;
        };
        if hunk < kept.len() {
            kept.remove(hunk);
        }
        kept.iter().all(|k| *k)
    }

    /// Rereads git and the selected file now, for when what follows depends on it. Keeps
    /// the selection where it can.
    pub fn refresh(&mut self) {
        if self.is_proposal() || self.fixed.is_some() {
            return;
        }
        self.reading = None;
        let current = self.changes.get(self.selected).map(picked);
        let until = self.until.clone();
        self.apply(Reading::take(
            &self.root,
            self.base,
            until.as_deref(),
            current,
        ));
    }

    /// Rereads in the background. `poll` picks up the result.
    pub fn refresh_later(&mut self) {
        if self.is_proposal() || self.fixed.is_some() {
            return;
        }
        let (root, base, until) = (self.root.clone(), self.base, self.until.clone());
        let current = self.changes.get(self.selected).map(picked);
        let (sender, receiver) = crate::wake::channel();
        self.reading = Some(receiver);
        std::thread::spawn(move || {
            let _ = sender.send(Reading::take(&root, base, until.as_deref(), current));
        });
    }

    /// How many readings it has taken in: what it knows of git is as of the last.
    pub fn reads(&self) -> u64 {
        self.reads
    }

    /// Whether a background read is still out.
    pub fn is_reading(&self) -> bool {
        self.reading.is_some()
    }

    /// Takes in a finished read, and says whether anything arrived.
    pub fn poll(&mut self) -> bool {
        let Some(reading) = self.reading.as_ref().and_then(|r| r.try_recv().ok()) else {
            return false;
        };
        self.reading = None;
        self.apply(reading);
        true
    }

    fn apply(&mut self, reading: Reading) {
        self.reads += 1;
        let current = self
            .wanted
            .take()
            .map(|path| (path, true))
            .or_else(|| self.changes.get(self.selected).map(picked));
        self.base = reading.base;
        self.turns = reading.turns;
        self.changes = reading.changes;
        self.stats = reading.stats;
        self.staged = reading.staged;
        self.staged_tree = reading.staged_tree;
        self.waiting = reading.waiting;
        self.authors = reading.authors;
        self.evidence = reading.evidence;
        self.agent_order = reading.agent_order;
        self.branches = reading.branches;
        self.selected = current
            .and_then(|p| self.changes.iter().position(|c| picked(c) == p))
            .unwrap_or(0);
        let Some((path, old, new, keep)) = reading.file else {
            self.load();
            return;
        };
        if self.is_unnameable() || self.current_path() != Some(path.as_path()) {
            // The selection moved while this was being read.
            self.load();
        } else {
            self.note_keep(keep);
            if old != self.old || new != self.new || self.diff.rows.is_empty() {
                self.show_file(&path, old, new);
            }
        }
    }

    fn note_keep(&mut self, keep: Option<ForKeep>) {
        if self.keep != keep {
            self.keep_generation += 1;
            self.presence = keep.as_ref().map(ForKeep::presence);
            self.keep = keep;
        }
    }

    /// Compares against a turn, or HEAD for None.
    pub fn set_base(&mut self, base: Option<usize>) {
        self.base = base;
        self.until = None;
        self.top = 0;
        self.refresh_later();
    }

    /// Shows what one turn changed: from the checkpoint at `commit` to the one at `until`, or
    /// up to the tree now for the latest turn. Says whether that checkpoint is known.
    pub fn show_turn(&mut self, commit: &str, until: Option<String>) -> bool {
        let Some(base) = self.turns.iter().position(|t| t.commit == commit) else {
            return false;
        };
        self.base = Some(base);
        self.until = until;
        self.top = 0;
        self.refresh();
        true
    }

    /// Shows what a waiting turn changed, as `show_turn` does. None where its checkpoint is
    /// gone.
    pub fn show_waiting_turn(&mut self, turn: &Waiting) -> Option<()> {
        self.show_turn(&turn.commit, turn.until.clone())
            .then_some(())
    }

    /// Steps the base one turn back, from HEAD to the newest turn and on.
    pub fn previous_turn(&mut self) {
        let base = match self.base {
            None => self.turns.len().checked_sub(1),
            Some(index) => index.checked_sub(1),
        };
        self.set_base(base);
    }

    fn load(&mut self) {
        let Some(path) = self.current_path().map(Path::to_path_buf) else {
            self.diff = FileDiff::default();
            self.tokens = (Vec::new(), Vec::new());
            return;
        };
        if self.is_unnameable() {
            // Counted as looked at, or the files left to look at would never run out.
            self.seen.insert(path);
            (self.old, self.new) = (String::new(), String::new());
            self.diff = FileDiff::default();
            self.tokens = (Vec::new(), Vec::new());
            return;
        }
        let (old, new) = match &self.fixed {
            Some(Fixed::Commit(commit)) => cellix_review::commit_sides(&self.root, commit, &path),
            Some(Fixed::Stash(hash, _)) => cellix_review::stash_sides(&self.root, hash, &path),
            Some(Fixed::File { old, new, .. }) => (old.clone(), new.clone()),
            Some(Fixed::Branch(work)) => {
                let old = text_at(&self.root, &work.base, &path);
                let new = std::fs::read_to_string(self.root.join(&path)).unwrap_or_default();
                (old, new)
            }
            None => {
                let old = match self.base_commit() {
                    Some(commit) => text_at(&self.root, &commit, &path),
                    None => head_text(&self.root, &path),
                };
                let (new, keep) = match self.until.as_deref() {
                    Some(until) => (text_at(&self.root, until, &path), None),
                    None => ForKeep::read(&self.root, &path),
                };
                self.note_keep(keep);
                (old, new)
            }
        };
        self.show_file(&path, old, new);
    }

    fn show_file(&mut self, path: &Path, old: String, new: String) {
        self.seen.insert(path.to_path_buf());
        if self.old != old || self.new != new {
            self.keep_generation += 1;
        }
        self.old = old;
        self.new = new;
        self.diff = cellix_review::file_diff(&self.old, &self.new);
        self.tokens = (
            line_tokens(&self.registry, path, &self.old),
            line_tokens(&self.registry, path, &self.new),
        );
        self.top = self.top.min(self.diff.rows.len().saturating_sub(1));
    }

    /// Shows one file, now or when the list of changes has been read.
    pub fn show_path(&mut self, path: PathBuf) {
        match (self.changes.iter()).position(|c| c.carried && c.path == path) {
            Some(index) => self.select(index),
            None => self.wanted = Some(path),
        }
    }

    pub fn select(&mut self, index: usize) {
        if self.is_proposal() {
            return;
        }
        self.selected = index;
        self.top = 0;
        self.load();
    }

    /// Stages one hunk in git.
    pub fn accept(&mut self, hunk: usize) -> Result<(), String> {
        if self.is_unnameable() {
            return Err(cellix_review::UNNAMEABLE.into());
        }
        let path = self.current_path().ok_or("No file selected")?.to_path_buf();
        let view = &self.view;
        let mut kept = None;
        let shown = self.keep.as_mut().ok_or(cellix_review::FILE_CHANGED)?;
        shown.stage(&view.root, &path, &view.new, |held| {
            let (text, next) = cellix_wire::staging::Kept::prepare(
                view.previous_keep(),
                &view.old,
                &view.new,
                &view.diff.hunks,
                hunk,
                held,
            )?;
            kept = next;
            Some(text)
        })?;
        self.presence = Some(shown.presence());
        self.kept_file = kept.map(|k| (path, k));
        self.staged = staged_count(&self.root);
        self.staged_tree = staged_tree(&self.root);
        Ok(())
    }

    /// Whether what's staged isn't what `seen` says it was, or can't be told: then a commit
    /// would take something the person wasn't shown (#193).
    pub fn staged_moved(&self, seen: Option<&str>) -> bool {
        seen.is_none() || staged_tree(&self.root).as_deref() != seen
    }

    pub fn commit(&mut self, message: &str) -> Result<String, String> {
        let result = commit(&self.root, message);
        self.refresh();
        result
    }

    pub fn step_file(&mut self, delta: isize) {
        let count = self.changes.len() as isize;
        if count > 0 {
            self.select((self.selected as isize + delta).rem_euclid(count) as usize);
        }
    }

    /// The file's text with one hunk put back, to be written by the caller.
    pub fn rejected_text(&self, hunk: usize) -> Option<String> {
        let hunk = self.diff.hunks.get(hunk)?;
        Some(cellix_review::reject_hunk(&self.old, &self.new, hunk))
    }

    /// The file's text with one line of the change undone, to be written by the caller.
    pub fn line_rejected_text(&self, undo: cellix_review::LineUndo) -> String {
        cellix_review::reject_line(&self.old, &self.new, undo)
    }
}
