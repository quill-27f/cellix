use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::mpsc::Receiver;

use cellix_agent::TestRun;
use cellix_lang::{Registry, Token};
use cellix_render::{
    BOTTOM_LEFT, BOTTOM_RIGHT, Bounds, Grid, Rect, Rgb, Style, TOP_LEFT, TOP_RIGHT,
};
use cellix_review::tasks::Waiting;
use cellix_review::{
    Change, Comment, FileDiff, Row, RowKind, Side, Turn, changed_between, changed_files,
    changed_since, commit, head_text, hunk_patch, index_text, numstat, numstat_between,
    rank_changes, stage_patch, staged_count, text_at, turns,
};

use crate::theme::{KindColours, Theme};

const LIST_WIDTH: u16 = 24;
/// How far in from the list's sides a picked or pointed row's band is, and how far its words
/// keep clear of the band's end, in cells: about 16 px.
const BAND_INSET: f32 = 0.4;
/// The line under the list's header row: as thick as the line under the tab in front.
const LIST_LINE: f32 = 0.06;
const BAND_CLEAR: f32 = 0.95;
/// The list's button that starts an agent reviewing what's listed.
pub const REVIEW_WITH: &str = "Review with…";
/// What a suggestion under its line answers with.
const KEEP: &str = "Keep";
const DISMISS: &str = "Dismiss";
/// A hunk's two buttons in the working tree: Keep stages it for the next commit, Discard puts
/// the file back as it was there. Accept and Reject said neither, against the last commit
/// (the person's tour of 13 December 2026), and stay for an agent's proposed edit, which is
/// accepted or rejected as a whole as well.
pub const KEEP_HUNK: &str = "Keep";
pub const DISCARD_HUNK: &str = "Discard";
const ACCEPT_HUNK: &str = "Accept";
const REJECT_HUNK: &str = "Reject";
/// What the row over the cards offers once a hunk is discarded.
pub const UNDO_DISCARD: &str = "Undo";
/// The list's heading over the turns that wait for review.
const QUEUE_HEADING: &str = "TO REVIEW";
/// The list's headings over files more than one agent changed, and over those no agent's turn
/// did, where the changes are grouped by agent.
const SHARED_HEADING: &str = "More than one agent";
const OTHER_HEADING: &str = "Not in an agent's turn";
/// The group over the project's own changes, where an agent's worktree has a group too.
const PROJECT_HEADING: &str = "In the project";
/// The button that throws an agent's worktree and branch away.
pub const DISCARD_WORK: &str = "Discard…";
/// What stands where Merge will, until every file of the agent's work has been read.
const READ_TO_MERGE: &str = "to read before merging";

/// Between who suggests and what, in cells: about 13 px.
const SUGGESTION_GAP: f32 = 1.5;
const NUMBER_WIDTH: u16 = 5;
/// How far a card's top edge reaches into the gap above it, and how far its header's
/// words and buttons are raised, in rows: air of about 11 px above and below the buttons.
const HEADER_REACH: f32 = 0.4;
const HEADER_LIFT: f32 = 0.2;
/// How far a card reaches under its last line, in rows: what's left of the gap to the next
/// card's top edge stays clear of the 8 px rule.
const CARD_FOOT: f32 = 0.3;
/// Columns from the end of Review's title to its ×: about 45 px, as a tab's.
const CLOSE_GAP: f32 = 2.6;
/// Below this, two code columns are too narrow to read, so lines stack in one.
/// Narrower than this, the list of files makes way for the cards.
pub const MIN_SIDE_BY_SIDE: u16 = 90;
/// Corners as a percentage of a row's height.
const CARD_RADIUS: u8 = 30;
const HUNK_LABEL: usize = 120;
/// Turns listed in the timeline, newest first.
const SHOWN_TURNS: usize = 6;
const SHOWN_TESTS: usize = 3;

/// Columns of a stacked line that hold its number.
const LINE_NUMBER_WIDTH: u16 = 8;

/// What a click in the review view lands on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Hit {
    File(usize),
    Accept(usize),
    Reject(usize),
    /// A line number, which starts a comment on that line of the new version, or the old
    /// one if it was deleted.
    /// A line number: the file, the line, its text, and whether the change took it out.
    Line(String, usize, String, bool),
    /// The text of a line, which a double click opens in its file.
    Text(String, usize),
    /// Compare against this turn, or HEAD for None.
    Base(Option<usize>),
    Commit,
    /// Show a test run's output.
    Test(usize),
    AcceptProposal,
    RejectProposal,
    /// Step through the files, in the stacked layout.
    PreviousFile,
    NextFile,
    /// The × at the end of the title: back to the file that was open.
    Close,
    /// Review with…, its menu dropping from the place given.
    ReviewWith((u16, u16)),
    /// Puts back the hunk discarded last.
    UndoDiscard,
    /// A turn waiting for review, by its place in the queue: opens what it changed.
    Waiting(usize),
    /// Something an agent attached as proof of its work, by its place: opens it.
    Evidence(usize),
    /// A suggestion's Keep or Dismiss, by its comment's id.
    KeepSuggestion(u32),
    DismissSuggestion(u32),
    /// A file an agent changed in its own worktree, by the agent's place in `branches` and
    /// the file's in its changes: opens that agent's work there.
    BranchFile(usize, usize),
    /// Merges the agent's work shown into the branch the project is on.
    Merge,
    /// Throws the agent's worktree and branch away, after asking.
    Discard,
}

/// A hunk as the person saw it: its file, its place in both versions (old start and length, new
/// start and length), the lines it takes out and puts in, and whether it's a proposed edit's.
/// A press or an answer acts on the hunk that still matches it, unchanged, or on none: a list
/// that changed under the pointer doesn't hand the press to another (0.39.2).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HunkSeen {
    path: PathBuf,
    proposal: bool,
    place: (usize, usize, usize, usize),
    out: String,
    put: String,
}

/// A hunk's two buttons: the one that takes it (Keep, Accept) and the one that drops it
/// (Discard, Reject).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HunkButton {
    Take,
    Drop,
}

/// A hunk's header as drawn: its row, the hunk, and the buttons drawn on it with their columns.
pub type HunkRow = (u16, HunkSeen, Vec<(HunkButton, u16, u16)>);

/// An agent's work in a worktree of its own, as Review reads it from the project: its record,
/// what its branch is read against, and the files it changed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BranchFiles {
    pub record: cellix_review::agent_branch::Record,
    pub base: String,
    pub changes: Vec<Change>,
}

/// What an agent did in its own worktree, to read and then merge back or throw away: its
/// record, the commit it's read against, the branch it merges into, and the tree as it was
/// when this was opened, so a merge takes only what was read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BranchWork {
    pub record: cellix_review::agent_branch::Record,
    pub base: String,
    pub into: String,
    pub snapshot: Option<String>,
}

/// An agent's suggested comment, as Review shows it under its line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Suggested {
    pub id: u32,
    pub file: String,
    pub line: usize,
    /// The agent that left it.
    pub by: String,
    pub kind: String,
    pub text: String,
}

/// A row of the stacked layout.
enum Stacked<'a> {
    /// Space between two cards.
    Gap,
    Header(usize),
    Line(&'a Side, RowKind),
    Note(&'a str),
    /// An agent's suggestion, by its place in `suggested`.
    Suggested(usize),
    /// After a file's last change, what's next: the next file, or that it's all been seen.
    End,
    /// Over the cards: the hunk discarded last, with Undo.
    Discarded,
    /// Over the cards: which agents changed this file, where more than one did.
    Shared,
}

/// A hunk the person discarded, kept so Undo can put it back: the file, its text before and
/// after, what the hunk's card was called, and the note it left for the agent, if any.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Discarded {
    pub path: PathBuf,
    pub before: String,
    pub after: String,
    pub label: String,
    pub note: Option<Comment>,
}

/// A row of the column beside the diff.
#[derive(Clone, Debug, PartialEq, Eq)]
enum ListRow {
    Heading(&'static str),
    /// The queue's heading, with how many turns wait.
    Queue(usize),
    /// A turn waiting for review, by its place in the queue, oldest first.
    Waiting(usize),
    /// A heading over the files one agent changed, or more than one, by its place in
    /// `groups`.
    Group(usize),
    /// What an agent attached as proof of the work shown, by its place in `evidence`.
    Evidence(usize),
    Base(Option<usize>),
    Test(usize),
    File(usize),
    /// A row of air before a button.
    Space,
    /// Review's own buttons, a row of air under the files: Commit with how many are staged,
    /// where any are, and Review with…, side by side where both fit and else one under the
    /// other, as (Commit, Review with…) on this row.
    Actions(bool, bool),
    /// The heading over what an agent changed in its own worktree, by its place in `branches`.
    BranchGroup(usize),
    /// One of those files: the agent's place, and the file's in its changes.
    BranchFile(usize, usize),
    /// What an agent's work in its worktree waits on before it can be merged.
    BranchNote,
    /// Its buttons: Merge into the project's branch, once every file has been read, and
    /// Discard…, as (Merge, Discard…) on this row.
    BranchActions(bool, bool),
}

/// Something fixed to read, rather than the working tree against HEAD or a turn: nothing in
/// it can be accepted or rejected.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Fixed {
    /// A commit against its first parent.
    Commit(cellix_review::Commit),
    /// A stash against the commit it was made on: its commit and its title.
    Stash(String, String),
    /// One file against a branch, a commit or the clipboard: what the title row says, the
    /// old text, and the file as the editor has it.
    File {
        title: String,
        old: String,
        new: String,
    },
    /// What an agent did in a worktree of its own, against where its branch left the project.
    Branch(Box<BranchWork>),
}

impl Fixed {
    /// What the title row says beside the file.
    fn describe(&self) -> String {
        match self {
            Fixed::Commit(commit) => format!("{} {}", commit.short(), commit.summary),
            Fixed::Stash(_, title) => format!("stash: {title}"),
            Fixed::File { title, .. } => title.clone(),
            Fixed::Branch(work) => {
                format!("{}'s work on {}", work.record.agent, work.record.branch)
            }
        }
    }

    fn heading(&self) -> &'static str {
        match self {
            Fixed::Commit(_) => "IN THIS COMMIT",
            Fixed::Stash(..) => "IN THIS STASH",
            Fixed::File { .. } => "COMPARED",
            Fixed::Branch(_) => "IN ITS WORKTREE",
        }
    }
}

/// Colour spans for one line: start, end and token, in chars.
type LineTokens = Vec<(usize, usize, Token)>;

/// The Changes view: files that differ from a base, and a diff of one of them. The base is
/// HEAD, or the checkpoint taken at the start of an agent's turn.
pub struct Review {
    /// The Source Control panel stands beside this, so it has no list of its own.
    pub beside_panel: bool,
    /// How wide the interface's text is drawn, so the title's parts and its × sit by what's
    /// written, not by cells. None in cells.
    pub measure: Option<std::rc::Rc<dyn cellix_render::Measure>>,
    /// The column the title's × was drawn at, for a click to find.
    close_at: Cell<u16>,
    /// Columns the title row leaves free at its end, for what stands there.
    pub title_room: Cell<u16>,
    /// The hunks the last draw put on rows with their buttons, by row: what a press on one
    /// goes by once the window shows it (`crate::rows_shown`).
    hunks_drawn: std::cell::RefCell<Vec<HunkRow>>,
    /// The list's width: the sidebar's, so every sidebar is the same.
    pub list_width: Cell<u16>,
    /// What agents have suggested, set before it's drawn or pressed.
    pub suggested: RefCell<Vec<Suggested>>,
    /// A file to show once the changes have been read.
    wanted: Option<PathBuf>,
    root: PathBuf,
    registry: Rc<Registry>,
    pub changes: Vec<Change>,
    pub selected: usize,
    pub diff: FileDiff,
    old: String,
    new: String,
    top: usize,
    pub turns: Vec<Turn>,
    /// The index into `turns` being compared against, or None for HEAD.
    pub base: Option<usize>,
    /// The checkpoint a past turn ended at, to show only what that turn changed. Nothing in
    /// it can be accepted or rejected: the tree has moved on since.
    pub until: Option<String>,
    staged: usize,
    /// Test commands agents have run, newest last.
    pub tests: Vec<TestRun>,
    /// Set when this shows a change an agent is proposing, rather than the working tree.
    /// One entry per hunk, true once it's been accepted.
    proposal: Option<Vec<bool>>,
    /// Lines added and removed, by file.
    stats: HashMap<PathBuf, (usize, usize)>,
    tokens: (Vec<LineTokens>, Vec<LineTokens>),
    /// A read of git on its way, so a click never waits for it.
    reading: Option<Receiver<Reading>>,
    /// Where the pointer is, set each time the view is drawn.
    hover: Cell<Option<(u16, u16)>>,
    /// A commit, stash or comparison to read, in place of the working tree.
    pub fixed: Option<Fixed>,
    /// The hunk discarded last, which Undo puts back.
    pub discarded: Option<Discarded>,
    /// The agents' turns whose changes wait for the person's review, oldest first.
    pub waiting: Vec<Waiting>,
    /// Which agents changed each file since the last commit, by their turns.
    pub authors: HashMap<PathBuf, Vec<String>>,
    /// The agents that prompted since the last commit, in the order they came.
    pub agent_order: Vec<String>,
    /// What agents attached as proof of the work shown: a turn's, or since the last commit.
    pub evidence: Vec<cellix_review::tasks::Evidence>,
    /// What agents working in worktrees of their own have changed there, each its own group.
    pub branches: Vec<BranchFiles>,
    /// The files shown so far, which says when an agent's work has all been read.
    seen: std::collections::HashSet<PathBuf>,
}

/// What git says about the tree, gathered off the main thread: several git commands take
/// long enough that doing them on a click makes the click feel ignored.
struct Reading {
    base: Option<usize>,
    turns: Vec<Turn>,
    changes: Vec<Change>,
    stats: HashMap<PathBuf, (usize, usize)>,
    staged: usize,
    /// The file that was selected, with its two sides.
    file: Option<(PathBuf, String, String)>,
    waiting: Vec<Waiting>,
    authors: HashMap<PathBuf, Vec<String>>,
    agent_order: Vec<String>,
    evidence: Vec<cellix_review::tasks::Evidence>,
    branches: Vec<BranchFiles>,
}

impl Reading {
    fn take(
        root: &Path,
        base: Option<usize>,
        until: Option<&str>,
        selected: Option<PathBuf>,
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
        let path = selected
            .filter(|p| changes.iter().any(|c| c.path == *p))
            .or_else(|| changes.first().map(|c| c.path.clone()));
        let file = path.map(|path| {
            let old = match &commit {
                Some(commit) => text_at(root, commit, &path),
                None => head_text(root, &path),
            };
            let new = match until {
                Some(until) => text_at(root, until, &path),
                None => std::fs::read_to_string(root.join(&path)).unwrap_or_default(),
            };
            (path, old, new)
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
fn line_tokens(registry: &Registry, path: &Path, text: &str) -> Vec<LineTokens> {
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

fn tint(style: Style, bg: Rgb) -> Style {
    Style { bg, ..style }
}

/// What decorates a side's text.
#[derive(Clone, Copy)]
struct SideStyle<'a> {
    base: Style,
    number_fg: Rgb,
    /// Background of the words that changed within the line.
    word_bg: Rgb,
    tokens: Option<&'a LineTokens>,
}

fn draw_side(
    grid: &mut Grid,
    area: Rect,
    y: u16,
    side: Option<&Side>,
    look: SideStyle,
    theme: &Theme,
) {
    let style = look.base;
    grid.fill(Rect::new(area.x, y, area.w, 1), style);
    let Some(side) = side else {
        return;
    };
    let number = format!("{:>4} ", side.number);
    let gutter = Style {
        fg: look.number_fg,
        ..style
    };
    grid.put_str(area.x, y, &number, gutter, area.right());
    let text = side.text.replace('\t', "    ");
    grid.put_str(area.x + NUMBER_WIDTH, y, &text, style, area.right());
    // Tabs widen when shown, so char positions need mapping to columns.
    let column = |at: usize| at + side.text.chars().take(at).filter(|c| *c == '\t').count() * 3;
    let start = area.x + NUMBER_WIDTH;
    let span = |from: usize, to: usize| {
        let x = start.saturating_add(column(from) as u16);
        let width = (column(to) - column(from)) as u16;
        Rect::new(x, y, width.min(area.right().saturating_sub(x)), 1)
    };
    for (from, to, token) in look.tokens.into_iter().flatten() {
        let fg = theme.token(*token);
        grid.set_style(span(*from, *to), |s| Style { fg, ..s });
    }
    for (from, to) in &side.changed {
        let bg = look.word_bg;
        grid.set_style(span(*from, *to), |s| Style { bg, ..s });
    }
}

impl Review {
    pub fn new(root: PathBuf, registry: Rc<Registry>) -> Self {
        let mut review = Self {
            root,
            registry,
            changes: Vec::new(),
            selected: 0,
            diff: FileDiff::default(),
            old: String::new(),
            new: String::new(),
            top: 0,
            turns: Vec::new(),
            base: None,
            until: None,
            staged: 0,
            tests: Vec::new(),
            proposal: None,
            stats: HashMap::new(),
            tokens: (Vec::new(), Vec::new()),
            reading: None,
            hover: Cell::new(None),
            beside_panel: false,
            title_room: Cell::new(0),
            hunks_drawn: Default::default(),
            measure: None,
            close_at: Cell::new(u16::MAX),
            list_width: Cell::new(LIST_WIDTH),
            suggested: RefCell::new(Vec::new()),
            wanted: None,
            fixed: None,
            discarded: None,
            waiting: Vec::new(),
            authors: HashMap::new(),
            agent_order: Vec::new(),
            evidence: Vec::new(),
            branches: Vec::new(),
            seen: std::collections::HashSet::new(),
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
                })
                .into_iter()
                .collect(),
            Fixed::Branch(work) => changed_since(&root, &work.base),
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
        let mut review = Self {
            root,
            registry,
            changes: vec![Change { path, status: 'M' }],
            selected: 0,
            diff: FileDiff::default(),
            old,
            new,
            top: 0,
            turns: Vec::new(),
            base: None,
            until: None,
            staged: 0,
            tests: Vec::new(),
            proposal: Some(Vec::new()),
            stats: HashMap::new(),
            reading: None,
            hover: Cell::new(None),
            tokens: (Vec::new(), Vec::new()),
            beside_panel: false,
            title_room: Cell::new(0),
            hunks_drawn: Default::default(),
            measure: None,
            close_at: Cell::new(u16::MAX),
            list_width: Cell::new(LIST_WIDTH),
            suggested: RefCell::new(Vec::new()),
            wanted: None,
            fixed: None,
            discarded: None,
            waiting: Vec::new(),
            authors: HashMap::new(),
            agent_order: Vec::new(),
            evidence: Vec::new(),
            branches: Vec::new(),
            seen: std::collections::HashSet::new(),
        };
        review.reload_proposal();
        review.proposal = Some(vec![false; review.diff.hunks.len()]);
        review
    }

    fn reload_proposal(&mut self) {
        self.diff = FileDiff::new(&self.old, &self.new);
        if let Some(path) = self.current_path().map(Path::to_path_buf) {
            self.tokens = (
                line_tokens(&self.registry, &path, &self.old),
                line_tokens(&self.registry, &path, &self.new),
            );
        }
        self.top = self.top.min(self.diff.rows.len().saturating_sub(1));
    }

    /// Where a hunk is, counting lines from one, and its first line: what was added, or what
    /// was removed when nothing was.
    pub fn hunk_place(&self, hunk: usize) -> Option<(usize, String, bool)> {
        let hunk = self.diff.hunks.get(hunk)?;
        let old: Vec<&str> = self.old.lines().collect();
        let new: Vec<&str> = self.new.lines().collect();
        // Past the context the hunk carries, to the first line that changed.
        let mut at = 0;
        while at < hunk.old_len.min(hunk.new_len)
            && old.get(hunk.old_start + at) == new.get(hunk.new_start + at)
        {
            at += 1;
        }
        let (lines, start, removed) = if at < hunk.new_len {
            (&new, hunk.new_start + at, false)
        } else {
            (&old, hunk.old_start + at, true)
        };
        let line = lines.get(start).map_or("", |l| l.trim()).to_string();
        Some((start + 1, line, removed))
    }

    pub fn is_proposal(&self) -> bool {
        self.proposal.is_some()
    }

    /// The proposed text, as the reviewer has left it.
    pub fn proposed_text(&self) -> &str {
        &self.new
    }

    pub fn proposed_unchanged(&self) -> bool {
        self.old == self.new
    }

    /// Keeps one proposed hunk. Returns whether every hunk is now decided.
    pub fn keep_proposed(&mut self, hunk: usize) -> bool {
        let Some(kept) = &mut self.proposal else {
            return false;
        };
        if let Some(entry) = kept.get_mut(hunk) {
            *entry = true;
        }
        kept.iter().all(|k| *k)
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
        let current = self.current_path().map(Path::to_path_buf);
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
        let current = self.current_path().map(Path::to_path_buf);
        let (sender, receiver) = crate::wake::channel();
        self.reading = Some(receiver);
        std::thread::spawn(move || {
            let _ = sender.send(Reading::take(&root, base, until.as_deref(), current));
        });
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
        let current = self
            .wanted
            .take()
            .or_else(|| self.current_path().map(Path::to_path_buf));
        self.base = reading.base;
        self.turns = reading.turns;
        self.changes = reading.changes;
        self.stats = reading.stats;
        self.staged = reading.staged;
        self.waiting = reading.waiting;
        self.authors = reading.authors;
        self.evidence = reading.evidence;
        self.agent_order = reading.agent_order;
        self.branches = reading.branches;
        self.selected = current
            .and_then(|p| self.changes.iter().position(|c| c.path == p))
            .unwrap_or(0);
        let Some((path, old, new)) = reading.file else {
            self.load();
            return;
        };
        if self.current_path() != Some(path.as_path()) {
            // The selection moved while this was being read.
            self.load();
        } else if old != self.old || new != self.new || self.diff.rows.is_empty() {
            self.show_file(&path, old, new);
        }
    }

    fn base_commit(&self) -> Option<String> {
        Some(self.turns.get(self.base?)?.commit.clone())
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

    /// The commit an undo goes back to: the turn in view, or the newest.
    pub fn undo_target(&self) -> Option<Turn> {
        self.base
            .and_then(|b| self.turns.get(b))
            .or(self.turns.last())
            .cloned()
    }

    pub fn current_path(&self) -> Option<&Path> {
        self.changes.get(self.selected).map(|c| c.path.as_path())
    }

    fn load(&mut self) {
        let Some(path) = self.current_path().map(Path::to_path_buf) else {
            self.diff = FileDiff::default();
            self.tokens = (Vec::new(), Vec::new());
            return;
        };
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
                let new = std::fs::read_to_string(self.root.join(&path)).unwrap_or_default();
                (old, new)
            }
        };
        self.show_file(&path, old, new);
    }

    fn show_file(&mut self, path: &Path, old: String, new: String) {
        self.seen.insert(path.to_path_buf());
        self.old = old;
        self.new = new;
        self.diff = FileDiff::new(&self.old, &self.new);
        self.tokens = (
            line_tokens(&self.registry, path, &self.old),
            line_tokens(&self.registry, path, &self.new),
        );
        self.top = self.top.min(self.diff.rows.len().saturating_sub(1));
    }

    /// Shows one file, now or when the list of changes has been read.
    pub fn show_path(&mut self, path: PathBuf) {
        match self.changes.iter().position(|c| c.path == path) {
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

    /// The part that scrolls, for Find: where it stands in `area`, how far it's scrolled
    /// and the furthest it goes.
    pub fn scrolling(&self, area: Rect) -> (Rect, usize, usize) {
        let (_, body) = self.layout(area);
        (body, self.top, self.stacked(&[]).len().saturating_sub(1))
    }

    pub fn scroll_to(&mut self, top: usize) {
        self.top = top.min(self.stacked(&[]).len().saturating_sub(1));
    }

    pub fn scroll_by(&mut self, delta: isize) {
        let last = self.stacked(&[]).len().saturating_sub(1) as isize;
        self.top = (self.top as isize + delta).clamp(0, last.max(0)) as usize;
    }

    pub fn absolute_path(&self) -> Option<PathBuf> {
        Some(self.root.join(self.current_path()?))
    }

    /// Hunk `hunk` of the file shown as the person sees it: what a press on its buttons, and
    /// an answer to what they ask, act on.
    pub fn hunk_seen(&self, hunk: usize) -> Option<HunkSeen> {
        let h = self.diff.hunks.get(hunk)?;
        let lines = |text: &str, start: usize, len: usize| -> String {
            text.split_inclusive('\n').skip(start).take(len).collect()
        };
        Some(HunkSeen {
            path: self.current_path()?.to_path_buf(),
            proposal: self.is_proposal(),
            place: (h.old_start, h.old_len, h.new_start, h.new_len),
            out: lines(&self.old, h.old_start, h.old_len),
            put: lines(&self.new, h.new_start, h.new_len),
        })
    }

    /// The hunk shown now that is still the one seen, unchanged: its number, or none.
    pub fn hunk_now(&self, seen: &HunkSeen) -> Option<usize> {
        (0..self.diff.hunks.len()).find(|&hunk| self.hunk_seen(hunk).as_ref() == Some(seen))
    }

    /// The hunks the last draw put on rows, each with the buttons it drew there.
    pub fn hunks_drawn(&self) -> Vec<HunkRow> {
        self.hunks_drawn.borrow().clone()
    }

    /// Stages one hunk in git.
    pub fn accept(&mut self, hunk: usize) -> Result<(), String> {
        let path = self.current_path().ok_or("No file selected")?.to_path_buf();
        let hunk = self.diff.hunks.get(hunk).ok_or("No such change")?;
        let patch = hunk_patch(&path, &self.old, &self.new, hunk);
        stage_patch(&self.root, &path, &patch)?;
        self.staged = staged_count(&self.root);
        Ok(())
    }

    /// Whether a hunk's new text has already reached the index.
    pub fn is_accepted(&self, hunk: usize) -> bool {
        if self.fixed.is_some() {
            return false;
        }
        if let Some(kept) = &self.proposal {
            return kept.get(hunk).copied().unwrap_or(false);
        }
        let (Some(path), Some(h)) = (self.current_path(), self.diff.hunks.get(hunk)) else {
            return false;
        };
        let index = index_text(&self.root, path);
        if index == self.new {
            return true;
        }
        let lines: Vec<&str> = self.new.split_inclusive('\n').collect();
        let block = lines[h.new_start..h.new_start + h.new_len].concat();
        let old_lines: Vec<&str> = self.old.split_inclusive('\n').collect();
        let before = old_lines[h.old_start..h.old_start + h.old_len].concat();
        !block.is_empty() && index.contains(&block) && !index.contains(&before)
    }

    pub fn commit(&mut self, message: &str) -> Result<String, String> {
        let result = commit(&self.root, message);
        self.refresh();
        result
    }

    /// The file's text with one hunk put back, to be written by the caller.
    pub fn rejected_text(&self, hunk: usize) -> Option<String> {
        let hunk = self.diff.hunks.get(hunk)?;
        Some(cellix_review::reject_hunk(&self.old, &self.new, hunk))
    }

    fn list_rows(&self) -> Vec<ListRow> {
        let mut rows = Vec::new();
        if self.is_proposal() {
            rows.extend([ListRow::Heading("PROPOSED CHANGE"), ListRow::Space]);
            rows.extend((0..self.changes.len()).map(ListRow::File));
            return rows;
        }
        if let Some(fixed) = &self.fixed {
            rows.extend([ListRow::Heading(fixed.heading()), ListRow::Space]);
            rows.extend((0..self.changes.len()).map(ListRow::File));
            // An agent's work in its worktree ends with what's done with it: merged back once
            // every file has been read, or thrown away.
            if matches!(fixed, Fixed::Branch(_)) {
                rows.push(ListRow::Space);
                let merge = self.read_through();
                if !merge {
                    rows.extend([ListRow::BranchNote, ListRow::Space]);
                }
                if merge && !self.branch_actions_fit() {
                    rows.extend([ListRow::BranchActions(true, false)]);
                    rows.extend([ListRow::BranchActions(false, true)]);
                } else {
                    rows.push(ListRow::BranchActions(merge, true));
                }
            }
            return rows;
        }
        // A row of air over every heading but the first, so each section reads as one: the
        // headings stood every row, as the rows under them do (the ui-expert, 14 December).
        let section = |rows: &mut Vec<ListRow>, heading: ListRow| {
            if !rows.is_empty() && !matches!(rows.last(), Some(ListRow::Space)) {
                rows.push(ListRow::Space);
            }
            let first = rows.is_empty();
            rows.push(heading);
            // The first heading stands in the strip's row, over a line as the editor's tab
            // strip has; a row of air under it keeps the files off that line.
            if first {
                rows.push(ListRow::Space);
            }
        };
        // What waits on the person first, oldest first: each a turn whose changes nobody has
        // read yet, which a press opens.
        if !self.waiting.is_empty() {
            section(&mut rows, ListRow::Queue(self.waiting.len()));
            rows.extend((0..self.waiting.len()).map(ListRow::Waiting));
        }
        if !self.turns.is_empty() {
            section(&mut rows, ListRow::Heading("COMPARE WITH"));
            rows.push(ListRow::Base(None));
            let newest = (0..self.turns.len()).rev().take(SHOWN_TURNS);
            rows.extend(newest.map(|i| ListRow::Base(Some(i))));
        }
        if !self.tests.is_empty() {
            section(&mut rows, ListRow::Heading("TESTS"));
            let newest = (0..self.tests.len()).rev().take(SHOWN_TESTS);
            rows.extend(newest.map(ListRow::Test));
        }
        // What the agents attached as proof, beside what it's proof of.
        if !self.evidence.is_empty() {
            section(&mut rows, ListRow::Heading("EVIDENCE"));
            rows.extend((0..self.evidence.len()).map(ListRow::Evidence));
        }
        // The changes, under the agents that made them where more than one did.
        section(&mut rows, ListRow::Heading("CHANGES"));
        let groups = self.groups();
        if groups.is_empty() {
            rows.extend((0..self.changes.len()).map(ListRow::File));
        }
        for (index, (_, files, _)) in groups.iter().enumerate() {
            // Air over each group's label but the first, so a label reads as the head of
            // the files under it, not the caption of the file above (the ui-expert).
            if index > 0 {
                rows.push(ListRow::Space);
            }
            rows.push(ListRow::Group(index));
            rows.extend(files.iter().copied().map(ListRow::File));
        }
        // Then each agent's own worktree, as a group of its own under its name and branch.
        for (index, work) in self.branches.iter().enumerate() {
            if !matches!(rows.last(), Some(ListRow::Space | ListRow::Heading(_))) {
                rows.push(ListRow::Space);
            }
            rows.push(ListRow::BranchGroup(index));
            rows.extend((0..work.changes.len()).map(|file| ListRow::BranchFile(index, file)));
        }
        let (commit, review) = (self.staged > 0, !self.changes.is_empty());
        if commit || review {
            rows.push(ListRow::Space);
            if commit && review && self.actions_fit() {
                rows.push(ListRow::Actions(true, true));
            } else {
                rows.extend(commit.then_some(ListRow::Actions(true, false)));
                rows.extend(review.then_some(ListRow::Actions(false, true)));
            }
        }
        rows
    }

    /// The changes since the last commit by who made them, where more than one agent did:
    /// first what more than one changed, to read together, then each agent's own in the order
    /// they came, then what no agent's turn changed. Each is its heading, its files by their
    /// place in `changes`, and whether it's the shared one. Empty where one agent or none
    /// made the changes, or this compares anything else.
    fn groups(&self) -> Vec<(String, Vec<usize>, bool)> {
        if self.base.is_some() || self.fixed.is_some() || self.is_proposal() {
            return Vec::new();
        }
        let of = |index: usize| {
            self.changes
                .get(index)
                .and_then(|c| self.authors.get(&c.path))
                .map_or(&[][..], Vec::as_slice)
        };
        let mut agents: Vec<&str> = Vec::new();
        for index in 0..self.changes.len() {
            for agent in of(index) {
                if !agents.contains(&agent.as_str()) {
                    agents.push(agent);
                }
            }
        }
        if agents.len() < 2 {
            // Beside an agent's worktree, what's changed here is the project's own, named so.
            if !self.branches.is_empty() && !self.changes.is_empty() {
                let all = (0..self.changes.len()).collect();
                return vec![(PROJECT_HEADING.to_string(), all, false)];
            }
            return Vec::new();
        }
        // In the order they came.
        let came = |agent: &&str| {
            self.agent_order
                .iter()
                .position(|a| a == agent)
                .unwrap_or(usize::MAX)
        };
        agents.sort_by_key(came);
        let mut groups = Vec::new();
        let shared: Vec<usize> = (0..self.changes.len())
            .filter(|i| of(*i).len() > 1)
            .collect();
        if !shared.is_empty() {
            groups.push((SHARED_HEADING.to_string(), shared, true));
        }
        for agent in &agents {
            let own: Vec<usize> = (0..self.changes.len())
                .filter(|i| of(*i) == [agent.to_string()])
                .collect();
            if !own.is_empty() {
                groups.push((agent.to_string(), own, false));
            }
        }
        let none: Vec<usize> = (0..self.changes.len())
            .filter(|i| of(*i).is_empty())
            .collect();
        if !none.is_empty() {
            groups.push((OTHER_HEADING.to_string(), none, false));
        }
        groups
    }

    /// Whether every file of what's shown has been on screen: an agent's work in its worktree
    /// can be merged once it has all been read.
    pub fn read_through(&self) -> bool {
        self.changes.iter().all(|c| self.seen.contains(&c.path))
    }

    /// What an agent's work in its worktree is merged into, as its button says it.
    fn merge_label(&self) -> String {
        match &self.fixed {
            Some(Fixed::Branch(work)) => format!("Merge into {}", work.into),
            _ => String::new(),
        }
    }

    /// Whether Merge and Discard… fit side by side in the list.
    fn branch_actions_fit(&self) -> bool {
        let wide = |label: &str| self.cells_of(label).chars().count() as u16;
        let both = wide(&self.merge_label()) + crate::measures::BUTTON_GAP + wide(DISCARD_WORK);
        both + 2 <= self.list_width.get()
    }

    /// The buttons on a row of `BranchActions`, as `action_buttons` places Review's own, each
    /// with whether it's Merge.
    fn branch_buttons(
        &self,
        list: Rect,
        (merge, discard): (bool, bool),
    ) -> Vec<(String, String, u16, bool)> {
        let mut x = list.x + 1;
        let mut placed = Vec::new();
        for (shown, label, is_merge) in [
            (merge, self.merge_label(), true),
            (discard, DISCARD_WORK.to_string(), false),
        ] {
            if shown {
                let cells = self.cells_of(&label);
                let wide = cells.chars().count() as u16;
                placed.push((cells, label, x, is_merge));
                x += wide + crate::measures::BUTTON_GAP;
            }
        }
        placed
    }

    /// The agents that changed the file in view, where more than one did and the list says so.
    fn shared_by(&self) -> Option<&[String]> {
        let path = self.current_path()?;
        let agents = self.authors.get(path)?;
        (agents.len() > 1 && !self.groups().is_empty()).then_some(agents.as_slice())
    }

    /// What Commit says in Review's list: how many files it takes.
    fn commit_label(&self) -> String {
        format!("Commit · {} staged", self.staged)
    }

    /// Whether Commit and Review with… fit side by side in the list, a column in from each
    /// of its edges.
    fn actions_fit(&self) -> bool {
        let wide = |label: &str| self.cells_of(label).chars().count() as u16;
        let both = wide(&self.commit_label()) + crate::measures::BUTTON_GAP + wide(REVIEW_WITH);
        both + 2 <= self.list_width.get()
    }

    /// The buttons on a row of `Actions` in `list`, as (cells, label, where it starts, whether
    /// it's Commit), each as wide as its words, from the list's text edge.
    fn action_buttons(
        &self,
        list: Rect,
        (commit, review): (bool, bool),
    ) -> Vec<(String, String, u16, bool)> {
        let mut x = list.x + 1;
        let mut placed = Vec::new();
        for (shown, label, is_commit) in [
            (commit, self.commit_label(), true),
            (review, REVIEW_WITH.to_string(), false),
        ] {
            if shown {
                let cells = self.cells_of(&label);
                let wide = cells.chars().count() as u16;
                placed.push((cells, label, x, is_commit));
                x += wide + crate::measures::BUTTON_GAP;
            }
        }
        placed
    }

    /// Where Review with… drops its menu from, as the list stands in `area`, under its
    /// button; None when the list isn't shown or the button isn't on it.
    pub fn review_with_at(&self, area: Rect) -> Option<(u16, u16)> {
        let (list, _) = self.layout(area);
        let list = list?;
        let rows = self.list_rows();
        let (row, shown) = rows.iter().enumerate().find_map(|(at, r)| match r {
            ListRow::Actions(commit, true) => Some((at, (*commit, true))),
            _ => None,
        })?;
        let y = list.y + row as u16;
        let buttons = self.action_buttons(list, shown);
        let (_, _, x, _) = buttons.into_iter().find(|b| !b.3)?;
        (y < list.bottom()).then_some((x, y + 1))
    }

    /// The first line of what a reviewing agent is told: which changes, and the git command
    /// that shows them, as this compares them.
    pub fn agent_range(&self) -> String {
        let turn = self.base.and_then(|b| self.turns.get(b));
        match (turn, &self.until) {
            (Some(turn), Some(until)) => format!(
                "Review the changes one agent turn made in this folder: see them with `git diff {} {until}`.",
                turn.commit
            ),
            (Some(turn), None) => format!(
                "Review the changes in this folder since an agent turn's checkpoint: see them with `git diff {}`, and `git status` for files that are new.",
                turn.commit
            ),
            _ => "Review the changes in this folder since the last commit: see them with `git diff HEAD`, and `git status` for files that are new.".to_string(),
        }
    }

    fn side_style<'a>(
        &self,
        side: &Option<Side>,
        bg: Rgb,
        tokens: Option<&'a LineTokens>,
        number_fg: Rgb,
        theme: &Theme,
    ) -> SideStyle<'a> {
        let moved = side.as_ref().is_some_and(|s| s.moved);
        SideStyle {
            base: tint(theme.text, if moved { theme.moved } else { bg }),
            number_fg,
            word_bg: if bg == theme.removed {
                theme.removed_word
            } else {
                theme.added_word
            },
            tokens,
        }
    }

    /// The diff as cards, one to a hunk: an old line, then its replacement under it, and
    /// any comment after the line it's on.
    fn stacked<'a>(&'a self, comments: &'a [Comment]) -> Vec<Stacked<'a>> {
        let file = self
            .current_path()
            .map(|p| p.to_string_lossy().into_owned());
        let mut rows = Vec::new();
        // What was discarded last stays in view over the cards until it's undone or another
        // takes its place, so putting it back is a press away, whatever file is shown.
        if self.discarded.is_some() && self.fixed.is_none() && !self.is_proposal() {
            rows.push(Stacked::Gap);
            rows.push(Stacked::Discarded);
        }
        if self.shared_by().is_some() {
            rows.push(Stacked::Gap);
            rows.push(Stacked::Shared);
        }
        let suggested = self.suggested.borrow();
        let note = |rows: &mut Vec<Stacked<'a>>, side: &Side| {
            let here = |c: &&Comment| Some(&c.file) == file.as_ref() && c.line == side.number;
            rows.extend(comments.iter().filter(here).map(|c| Stacked::Note(&c.text)));
            // What an agent suggested there, after the person's own.
            let theirs = |(_, s): &(usize, &Suggested)| {
                Some(&s.file) == file.as_ref() && s.line == side.number
            };
            let found = suggested.iter().enumerate().filter(theirs);
            rows.extend(found.map(|(i, _)| Stacked::Suggested(i)));
        };
        for row in &self.diff.rows {
            match row {
                // A gap before every card, the first too: the card's top edge reaches into it,
                // so its header has air above as well as below.
                Row::Header(hunk) => {
                    rows.push(Stacked::Gap);
                    rows.push(Stacked::Header(*hunk));
                }
                Row::Line {
                    left,
                    right,
                    kind: RowKind::Same,
                } => {
                    if let Some(side) = right.as_ref().or(left.as_ref()) {
                        rows.push(Stacked::Line(side, RowKind::Same));
                        note(&mut rows, side);
                    }
                }
                Row::Line { left, right, .. } => {
                    if let Some(side) = left {
                        rows.push(Stacked::Line(side, RowKind::Removed));
                    }
                    if let Some(side) = right {
                        rows.push(Stacked::Line(side, RowKind::Added));
                        note(&mut rows, side);
                    }
                }
            }
        }
        if !self.diff.rows.is_empty() {
            rows.push(Stacked::Gap);
            rows.push(Stacked::End);
        }
        rows
    }

    /// What the row after a file's last change says. Only the working tree's changes can be
    /// committed: a commit, a stash or a comparison just ends.
    fn end_words(&self) -> String {
        if let Some(next) = self.changes.get(self.selected + 1) {
            return format!("End of this file. Next: {}", next.path.display());
        }
        // A turn's review is a comparison of checkpoints: there's nothing on it to commit,
        // and its page has no commit control to point at. The working tree's changes do
        // commit, from the palette's own command, which the page names.
        if self.base.is_some() || self.until.is_some() {
            return "That's every change here.".to_string();
        }
        match &self.fixed {
            None => {
                "That's every change. Keep what you want, then Git: Commit Staged Changes \
                 in the palette."
            }
            Some(Fixed::Commit(_)) => "That's every change in this commit.",
            Some(Fixed::Stash(..)) => "That's every change in this stash.",
            Some(Fixed::File { .. }) => "That's every difference.",
            Some(Fixed::Branch(_)) => {
                "That's all of its work. Merge or discard it with the buttons on the left."
            }
        }
        .to_string()
    }

    /// What code surrounds a hunk: the nearest line above that sits further out.
    fn hunk_label(&self, hunk: usize) -> String {
        let fallback = format!("Change {}", hunk + 1);
        let Some(h) = self.diff.hunks.get(hunk) else {
            return fallback;
        };
        let lines: Vec<&str> = self.new.lines().collect();
        let depth = |line: &str| line.len() - line.trim_start().len();
        let start = h.new_start.min(lines.len().saturating_sub(1));
        let here = lines.get(start).map_or(0, |line| depth(line));
        let above = lines[..start]
            .iter()
            .rev()
            .find(|line| !line.trim().is_empty() && depth(line) < here.max(1));
        above.map_or(fallback, |line| {
            line.trim()
                .trim_end_matches(['{', ' '])
                .chars()
                .take(HUNK_LABEL)
                .collect()
        })
    }

    /// Where the list and the cards go. The list makes way in a narrow pane.
    fn layout(&self, area: Rect) -> (Option<Rect>, Rect) {
        if area.w < MIN_SIDE_BY_SIDE || self.beside_panel {
            return (None, area);
        }
        let list = Rect::new(area.x, area.y, self.list_width.get().min(area.w), area.h);
        let x = list.right() + 1;
        (
            Some(list),
            Rect::new(x, area.y, area.right().saturating_sub(x + 1), area.h),
        )
    }

    /// A button's cells: the room every button has, measured where text is drawn.
    fn cells_of(&self, label: &str) -> String {
        match &self.measure {
            Some(measure) => crate::measures::button_cells(label, &**measure),
            None => format!("[{label}]"),
        }
    }

    /// A hunk's two buttons, as (the one that takes it, the one that drops it): Keep and
    /// Discard in the working tree, Accept and Reject on a proposed edit.
    pub fn hunk_words(&self) -> (&'static str, &'static str) {
        if self.is_proposal() {
            (ACCEPT_HUNK, REJECT_HUNK)
        } else {
            (KEEP_HUNK, DISCARD_HUNK)
        }
    }

    /// The two buttons at the end of a row, as (accept x, reject x).
    fn button_spots(&self, body: Rect) -> (u16, u16) {
        let width = |label: &str| self.cells_of(label).chars().count() as u16;
        let (take, drop) = self.hunk_words();
        // As far in from the card's right as its name is from its left.
        let accept = body.right().saturating_sub(width(take) + 2);
        let gap = crate::measures::BUTTON_GAP;
        (accept, accept.saturating_sub(width(drop) + gap))
    }

    /// The body with its width cut to what the title row may use.
    fn title_body(&self, body: Rect) -> Rect {
        let width = body.w.saturating_sub(self.title_room.get());
        Rect::new(body.x, body.y, width, body.h)
    }

    fn title_hit(&self, body: Rect, x: u16) -> Option<Hit> {
        let body = self.title_body(body);
        if self.is_proposal() {
            let (accept, reject) = self.button_spots(body);
            return if x >= accept {
                Some(Hit::AcceptProposal)
            } else if x >= reject {
                Some(Hit::RejectProposal)
            } else {
                None
            };
        }
        if self.on_close(x) {
            return Some(Hit::Close);
        }
        Some(if x < body.x + body.w / 2 {
            Hit::PreviousFile
        } else {
            Hit::NextFile
        })
    }

    fn hit_cards(
        &self,
        list: bool,
        body: Rect,
        x: u16,
        y: u16,
        comments: &[Comment],
    ) -> Option<Hit> {
        if y == body.y {
            // With a list to pick files from, only the title's × answers.
            return if list && !self.is_proposal() {
                self.on_close(x).then_some(Hit::Close)
            } else {
                self.title_hit(body, x)
            };
        }
        let row = (y - body.y - 1) as usize;
        match self.stacked(comments).get(self.top + row)? {
            Stacked::Header(_) if self.fixed.is_some() || self.until.is_some() => None,
            Stacked::Header(hunk) => {
                let (accept, reject) = self.button_spots(body);
                let width = |label: &str| self.cells_of(label).chars().count() as u16;
                let (take, drop) = self.hunk_words();
                if x >= accept && x < accept + width(take) {
                    Some(Hit::Accept(*hunk))
                } else if x >= reject && x < reject + width(drop) {
                    Some(Hit::Reject(*hunk))
                } else {
                    None
                }
            }
            Stacked::Line(side, kind) => {
                let file = self.current_path()?.to_string_lossy().into_owned();
                // Only the numbers: a click in the code is someone reading it.
                let in_numbers = x < body.x + LINE_NUMBER_WIDTH;
                let removed = *kind == RowKind::Removed;
                Some(if in_numbers {
                    Hit::Line(file, side.number, side.text.trim().to_string(), removed)
                } else {
                    Hit::Text(file, side.number)
                })
            }
            Stacked::End => (self.selected + 1 < self.changes.len()).then_some(Hit::NextFile),
            Stacked::Suggested(index) => {
                let suggestion = self.suggested.borrow().get(*index)?.clone();
                let [(keep, at), (dismiss, after)] = self.suggestion_buttons(body);
                let on =
                    |cells: &str, from: u16| x >= from && x < from + cells.chars().count() as u16;
                if on(&keep, at) {
                    Some(Hit::KeepSuggestion(suggestion.id))
                } else if on(&dismiss, after) {
                    Some(Hit::DismissSuggestion(suggestion.id))
                } else {
                    None
                }
            }
            Stacked::Discarded => {
                let (cells, at) = self.undo_button(body);
                (x >= at && x < at + cells.chars().count() as u16).then_some(Hit::UndoDiscard)
            }
            Stacked::Gap | Stacked::Note(_) | Stacked::Shared => None,
        }
    }

    /// Undo at the end of the row over the cards, as its cells and where it starts: as far in
    /// from the card's right as a hunk's buttons are.
    fn undo_button(&self, card: Rect) -> (String, u16) {
        let cells = self.cells_of(UNDO_DISCARD);
        let at = card
            .right()
            .saturating_sub(cells.chars().count() as u16 + 2);
        (cells, at)
    }

    /// A suggestion's Keep and Dismiss, as the cells each takes and where it starts, at the
    /// end of its row, two columns apart as buttons side by side are.
    fn suggestion_buttons(&self, card: Rect) -> [(String, u16); 2] {
        let (keep, dismiss) = (self.cells_of(KEEP), self.cells_of(DISMISS));
        let end = card.right().saturating_sub(4);
        let at = end.saturating_sub(dismiss.chars().count() as u16);
        let first = at.saturating_sub(keep.chars().count() as u16 + crate::measures::BUTTON_GAP);
        [(keep, first), (dismiss, at)]
    }

    pub fn step_file(&mut self, delta: isize) {
        let count = self.changes.len() as isize;
        if count > 0 {
            self.select((self.selected as isize + delta).rem_euclid(count) as usize);
        }
    }

    fn draw_title(&self, grid: &mut Grid, body: Rect, narrow: bool, theme: &Theme) {
        // The accent line under the tab in front, as a file tab's front line is.
        const TITLE_FRONT_LINE: f32 = 0.06;
        // Its title stands in the strip's row, on the frame's colour as every strip is, with
        // the accent line under the tab in front that says which it is. The line is drawn
        // after the title, under its own width and its ×, not the whole strip.
        grid.fill(Rect::new(body.x, body.y, body.w, 1), theme.tab);
        // Match a file tab's emphasis without underlining the title's spaces.
        let in_cells = self
            .measure
            .as_ref()
            .is_none_or(|measure| measure.in_cells());
        let body = self.title_body(body);
        let y = body.y;
        let strong = Style {
            bold: true,
            fg: theme.heading,
            ..theme.tab
        };
        let dim = if in_cells {
            cellix_components::console::selected(theme.tab, theme.accent)
        } else {
            Style {
                fg: theme.status.fg,
                ..theme.tab
            }
        };
        let Some(file) = self
            .current_path()
            .map(|p| p.to_string_lossy().into_owned())
        else {
            // Nothing changed here, but an agent's worktree has work: the list has it.
            let said = if self.branches.is_empty() {
                "No changes"
            } else {
                "No changes in the project · an agent's work is in the list"
            };
            grid.label(body.x + 2, y, said, dim, body.right());
            return;
        };
        if self.is_proposal() {
            let (accept, reject) = self.button_spots(body);
            let primary = Style {
                fg: theme.button_text,
                ..theme.tab
            };
            let quiet = Style {
                fg: theme.text.fg,
                ..theme.tab
            };
            let end = grid.label(body.x + 2, y, &file, strong, reject.saturating_sub(1));
            if !in_cells {
                self.front_line(grid, body, f32::from(end), theme, TITLE_FRONT_LINE);
            }
            let reject_fill = if self.on_button(reject, y, &self.cells_of("Reject")) {
                theme.quiet_button(theme.tint)
            } else {
                theme.tint
            };
            let accept_fill = if self.on_button(accept, y, &self.cells_of("Accept")) {
                theme.quiet_button(theme.button)
            } else {
                theme.button
            };
            // On the file's name's baseline, as a hunk's are on its heading's.
            let from = grid.painted_so_far();
            grid.button(
                reject,
                y,
                &self.cells_of("Reject"),
                "Reject",
                reject_fill,
                quiet,
            );
            grid.button(
                accept,
                y,
                &self.cells_of("Accept"),
                "Accept",
                accept_fill,
                primary,
            );
            grid.beside_words(from);
            return;
        }
        if narrow {
            let title = format!("◂ {}/{}  {file}", self.selected + 1, self.changes.len());
            let room = body.right().saturating_sub(5);
            // Beside Source Control there's no list, so the title says what this is.
            let fixed = self
                .fixed
                .as_ref()
                .map(|f| f.describe())
                .unwrap_or_default();
            let end = self.title_line(
                grid,
                (body.x + 2, y),
                &[(&title, strong), (&fixed, dim)],
                room,
            );
            if !in_cells {
                self.front_line(grid, body, end, theme, TITLE_FRONT_LINE);
            }
            grid.put_str(body.right().saturating_sub(3), y, "▸", dim, body.right());
            self.draw_close(grid, end, y, theme);
            return;
        }
        let room = body.right().saturating_sub(3);
        let described = match (&self.fixed, self.base.and_then(|b| self.turns.get(b))) {
            (Some(fixed), _) => fixed.describe(),
            (None, Some(turn)) if self.until.is_some() => {
                format!("in the turn \u{201c}{}\u{201d}", turn.label)
            }
            (None, Some(turn)) => format!("since \u{201c}{}\u{201d}", turn.label),
            (None, None) => "since the last commit".to_string(),
        };
        let end = self.title_line(
            grid,
            (body.x + 2, y),
            &[(&file, strong), (&described, dim)],
            room,
        );
        if !in_cells {
            self.front_line(grid, body, end, theme, TITLE_FRONT_LINE);
        }
        self.draw_close(grid, end, y, theme);
    }

    /// The accent line under the review's title, as under a file's tab: from the strip's
    /// left to the title's end and its ×, not across the whole strip.
    fn front_line(&self, grid: &mut Grid, body: Rect, end: f32, theme: &Theme, thick: f32) {
        let right = (end + CLOSE_GAP + 2.0).min(f32::from(body.right()));
        grid.panel(
            Bounds::cells(
                f32::from(body.x),
                f32::from(body.y) + 1.0 - thick,
                (right - f32::from(body.x)).max(0.0),
                thick,
            ),
            0,
            Some(theme.accent),
            None,
        );
    }

    /// Writes the title's parts from `x`, a measured gap apart where the text is drawn in
    /// pixels and two columns apart in cells, and gives where the last one ends, in columns.
    fn title_line(
        &self,
        grid: &mut Grid,
        (x, y): (u16, u16),
        parts: &[(&str, Style)],
        room: u16,
    ) -> f32 {
        let measure = self.measure.as_ref().filter(|m| !m.in_cells());
        let mut at = f32::from(x);
        for (index, (text, style)) in parts.iter().enumerate() {
            if text.is_empty() {
                continue;
            }
            if index > 0 {
                at += if measure.is_some() { 1.0 } else { 2.0 };
            }
            let end = grid.label_at(at, at.round() as u16, y, text, *style, room, 100);
            at = match measure {
                Some(measure) => {
                    let font = cellix_render::Font {
                        bold: style.bold,
                        ..cellix_render::Font::default()
                    };
                    (at + measure.width(text, font)).min(f32::from(room))
                }
                None => f32::from(end),
            };
        }
        at
    }

    /// The × that closes the review, after its title as a tab's is after its name, with the
    /// tab's chip on hover.
    fn draw_close(&self, grid: &mut Grid, end: f32, y: u16, theme: &Theme) {
        let x = end + CLOSE_GAP;
        // The cell the glyph lands in, as `glyph` places it.
        let cell = x.floor() as u16;
        self.close_at.set(cell);
        let hovered = self.on_button(cell, y, "×");
        if hovered {
            let chip = Bounds::cells(x - 0.05, f32::from(y) + 0.12, 1.75, 0.76);
            grid.panel(chip, 16, Some(theme.row_hover), None);
        }
        let style = Style {
            fg: if hovered {
                theme.text.fg
            } else {
                theme.gutter.fg
            },
            ..theme.tab
        };
        grid.glyph(x, y, cellix_render::Icon::Close, style.fg, "×", style);
    }

    /// Whether column `x` of the title row is on its ×.
    fn on_close(&self, x: u16) -> bool {
        let at = self.close_at.get();
        x >= at && x < at.saturating_add(2)
    }

    /// A card's header: its name, and Reject and Accept. `first` is when it's the top row
    /// showing, with no gap above to reach into.
    fn draw_hunk_header(
        &self,
        grid: &mut Grid,
        card: Rect,
        (y, first): (u16, bool),
        hunk: usize,
        theme: &Theme,
    ) -> Vec<(HunkButton, u16, u16)> {
        grid.fill(Rect::new(card.x, y, card.w, 1), theme.text);
        if !first {
            // The card's top edge, in the gap above, so the header sits in air.
            let edge = Bounds::cells(
                card.x as f32,
                y as f32 - HEADER_REACH,
                card.w as f32,
                1.0 + HEADER_REACH,
            );
            grid.panel(edge, CARD_RADIUS, Some(theme.text.bg), None);
        }
        let from = grid.painted_so_far();
        let buttons = self.draw_header_parts(grid, card, y, hunk, theme);
        if !first {
            grid.lift_since(from, HEADER_LIFT);
        }
        buttons
    }

    /// Draws a hunk's header and gives the buttons it drew, each with its columns.
    fn draw_header_parts(
        &self,
        grid: &mut Grid,
        card: Rect,
        y: u16,
        hunk: usize,
        theme: &Theme,
    ) -> Vec<(HunkButton, u16, u16)> {
        let dim = Style {
            fg: theme.status.fg,
            ..theme.text
        };
        let (accept, reject) = self.button_spots(card);
        grid.label(
            card.x + 2,
            y,
            &self.hunk_label(hunk),
            dim,
            reject.saturating_sub(1),
        );
        // A fixed change, or a past turn's, is only to read.
        if self.fixed.is_some() || self.until.is_some() {
            return Vec::new();
        }
        if self.is_accepted(hunk) {
            let done = Style {
                fg: theme.git_added,
                ..theme.text
            };
            let word = if self.is_proposal() { "Kept" } else { "Staged" };
            grid.label_right(card.right().saturating_sub(2), y, word, done, 90);
            return Vec::new();
        }
        // Keep is what a hunk is there for: the primary, filled with the accent.
        let (take, drop) = self.hunk_words();
        let primary = Style {
            fg: theme.button_text,
            ..theme.text
        };
        let quiet = Style {
            fg: theme.text.fg,
            ..theme.text
        };
        let accept_fill = if self.on_button(accept, y, &self.cells_of(take)) {
            theme.quiet_button(theme.button)
        } else {
            theme.button
        };
        // The secondary button every other surface has.
        let rest = theme.quiet_button(theme.text.bg);
        let reject_fill = if self.on_button(reject, y, &self.cells_of(drop)) {
            theme.quiet_button(rest)
        } else {
            rest
        };
        // On the hunk's heading's baseline (`Grid::beside_words`): they rode 3 px over it.
        let from = grid.painted_so_far();
        grid.button(accept, y, &self.cells_of(take), take, accept_fill, primary);
        grid.button(reject, y, &self.cells_of(drop), drop, reject_fill, quiet);
        grid.beside_words(from);
        // Where `hit_cards` finds them.
        let width = |label: &str| self.cells_of(label).chars().count() as u16;
        vec![
            (HunkButton::Take, accept, accept + width(take)),
            (HunkButton::Drop, reject, reject + width(drop)),
        ]
    }

    /// The row over the cards once a hunk is discarded: a card of its own saying which, in
    /// which file, with Undo at its end where a hunk's Keep stands.
    fn draw_discarded(&self, grid: &mut Grid, card: Rect, (y, first): (u16, bool), theme: &Theme) {
        let Some(discarded) = &self.discarded else {
            return;
        };
        grid.fill(Rect::new(card.x, y, card.w, 1), theme.text);
        if !first {
            let edge = Bounds::cells(
                card.x as f32,
                y as f32 - HEADER_REACH,
                card.w as f32,
                1.0 + HEADER_REACH,
            );
            grid.panel(edge, CARD_RADIUS, Some(theme.text.bg), None);
        }
        let from = grid.painted_so_far();
        let (cells, at) = self.undo_button(card);
        let dim = Style {
            fg: theme.status.fg,
            ..theme.text
        };
        let words = format!(
            "Discarded \u{201c}{}\u{201d} in {}",
            discarded.label,
            discarded.path.display()
        );
        grid.label(card.x + 2, y, &words, dim, at.saturating_sub(2));
        let rest = theme.quiet_button(theme.text.bg);
        let fill = if self.on_button(at, y, &cells) {
            theme.quiet_button(rest)
        } else {
            rest
        };
        let quiet = Style {
            fg: theme.text.fg,
            ..theme.text
        };
        let buttons = grid.painted_so_far();
        grid.button(at, y, &cells, UNDO_DISCARD, fill, quiet);
        grid.beside_words(buttons);
        if !first {
            grid.lift_since(from, HEADER_LIFT);
        }
    }

    /// The row over the cards of a file more than one agent changed: a card of its own naming
    /// them, in what needs the person's colour, so their changes are read together.
    fn draw_shared(&self, grid: &mut Grid, card: Rect, (y, first): (u16, bool), theme: &Theme) {
        let Some(agents) = self.shared_by() else {
            return;
        };
        grid.fill(Rect::new(card.x, y, card.w, 1), theme.text);
        if !first {
            let edge = Bounds::cells(
                card.x as f32,
                y as f32 - HEADER_REACH,
                card.w as f32,
                1.0 + HEADER_REACH,
            );
            grid.panel(edge, CARD_RADIUS, Some(theme.text.bg), None);
        }
        let from = grid.painted_so_far();
        let names = match agents {
            [one, two] => format!("{one} and {two}"),
            [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
            [] => String::new(),
        };
        let words = format!("{names} both changed this file: read their changes together.");
        let words = if agents.len() > 2 {
            words.replace(" both changed", " all changed")
        } else {
            words
        };
        // A strip of the attention colour's tint the card's width, a bar of it at its left,
        // and the words in the words' colour: the whole sentence in that colour read as an
        // error (the ui-expert, 14 December).
        let (left, top, tall) = (f32::from(card.x + 1), f32::from(y) + 0.08, 0.84);
        let wide = f32::from(card.w.saturating_sub(2));
        let tint = crate::theme::mix(theme.text.bg, theme.attention, 0.12);
        grid.panel(Bounds::cells(left, top, wide, tall), 20, Some(tint), None);
        let bar = Bounds::cells(left, top, 0.12, tall);
        grid.panel(bar, 0, Some(theme.attention), None);
        let style = Style {
            bg: tint,
            ..theme.text
        };
        grid.label(card.x + 3, y, &words, style, card.right().saturating_sub(3));
        if !first {
            grid.lift_since(from, HEADER_LIFT);
        }
    }

    /// The label a hunk's card goes by, for what's said once it's discarded.
    pub fn hunk_name(&self, hunk: usize) -> String {
        self.hunk_label(hunk)
    }

    fn draw_note(&self, grid: &mut Grid, card: Rect, y: u16, text: &str, theme: &Theme) {
        grid.fill(Rect::new(card.x, y, card.w, 1), theme.text);
        let inset = Rect::new(
            card.x + NUMBER_WIDTH,
            y,
            card.w.saturating_sub(NUMBER_WIDTH + 2),
            1,
        );
        grid.fill(inset, theme.sidebar);
        grid.panel(
            Bounds::inset(inset, 0.0, 0.04),
            20,
            Some(theme.sidebar.bg),
            None,
        );
        let who = Style {
            fg: theme.attention,
            ..theme.sidebar
        };
        let end = grid.label(inset.x + 1, y, "Your comment", who, inset.right());
        grid.label(end + 2, y, text, theme.sidebar, inset.right());
    }

    /// An agent's suggestion under its line: as a comment is, who suggests it in the
    /// accent, its kind and words, and Keep and Dismiss at its end.
    fn draw_suggested(&self, grid: &mut Grid, card: Rect, y: u16, index: usize, theme: &Theme) {
        let Some(suggestion) = self.suggested.borrow().get(index).cloned() else {
            return;
        };
        grid.fill(Rect::new(card.x, y, card.w, 1), theme.text);
        let inset = Rect::new(
            card.x + NUMBER_WIDTH,
            y,
            card.w.saturating_sub(NUMBER_WIDTH + 2),
            1,
        );
        grid.fill(inset, theme.sidebar);
        grid.panel(
            Bounds::inset(inset, 0.0, 0.04),
            20,
            Some(theme.sidebar.bg),
            None,
        );
        let who = Style {
            fg: theme.accent,
            ..theme.sidebar
        };
        let buttons = self.suggestion_buttons(card);
        let stop = buttons[0].1.saturating_sub(2);
        let by = match suggestion.kind.as_str() {
            "" => format!("Suggested by {}", suggestion.by),
            kind => format!("Suggested by {} · {kind}", suggestion.by),
        };
        let end = grid.label(inset.x + 1, y, &by, who, stop);
        // Its words a gap after who, by what that measures where there are pictures, and cut
        // with an ellipsis before Keep.
        match &self.measure {
            Some(measure) => {
                let font = cellix_render::Font::default();
                let x = f32::from(inset.x + 1) + measure.width(&by, font) + SUGGESTION_GAP;
                let text = crate::context::elide(&suggestion.text, f32::from(stop) - x, &**measure);
                grid.label_at(x, x.floor() as u16, y, &text, theme.sidebar, stop, 100);
            }
            None => {
                grid.label(end + 2, y, &suggestion.text, theme.sidebar, stop);
            }
        }
        // Quiet buttons, as on the suggestion's card in the Comments list, at their height on
        // the terminal's line (`Grid::row_button`), so on a taller row they keep 9 px from the
        // note's edges.
        for ((cells, x), words) in buttons.iter().zip([KEEP, DISMISS]) {
            let wide = cells.chars().count() as u16;
            let over = self
                .hover
                .get()
                .is_some_and(|(hx, hy)| hy == y && hx >= *x && hx < x + wide);
            let fill = theme.secondary(theme.sidebar.bg, over);
            // Its cells keep the note's colour: the button is shorter than its row.
            let style = Style {
                fg: theme.text.fg,
                ..theme.sidebar
            };
            // The row is a band to its foot, with the diff's next line under it: the button
            // keeps 8 px from it or stays in the row's middle.
            let from = grid.painted_so_far();
            grid.row_button((*x, y), cells, words, fill, style);
            if let Some(measure) = &self.measure {
                grid.lift_since(from, crate::measures::row_button_foot_lift(&**measure));
            }
        }
    }

    fn draw_cards(&self, grid: &mut Grid, body: Rect, theme: &Theme, comments: &[Comment]) {
        let rows = self.stacked(comments);
        let mut hunks = Vec::new();
        let top = body.y + 1;
        let ground = theme.sidebar.bg;
        for (index, entry) in rows.iter().enumerate().skip(self.top) {
            let y = top + (index - self.top) as u16;
            if y >= body.bottom() {
                break;
            }
            let row = Rect::new(body.x, y, body.w, 1);
            match entry {
                Stacked::Gap => continue,
                Stacked::End => {
                    let quiet = Style {
                        fg: theme.gutter.fg,
                        ..theme.sidebar
                    };
                    // Level with the hunks' titles, and in the accent where a click goes on.
                    let style = if self.selected + 1 < self.changes.len() {
                        Style {
                            fg: theme.accent,
                            ..theme.sidebar
                        }
                    } else {
                        quiet
                    };
                    grid.label(body.x + 2, y, &self.end_words(), style, body.right());
                    continue;
                }
                Stacked::Header(hunk) => {
                    let buttons = self.draw_hunk_header(grid, body, (y, y == top), *hunk, theme);
                    if let Some(seen) = self.hunk_seen(*hunk) {
                        hunks.push((y, seen, buttons));
                    }
                }
                Stacked::Note(text) => self.draw_note(grid, body, y, text, theme),
                Stacked::Discarded => self.draw_discarded(grid, body, (y, y == top), theme),
                Stacked::Shared => self.draw_shared(grid, body, (y, y == top), theme),
                Stacked::Suggested(index) => self.draw_suggested(grid, body, y, *index, theme),
                Stacked::Line(side, kind) => {
                    let bg = match kind {
                        RowKind::Removed => theme.removed,
                        RowKind::Added => theme.added,
                        _ => theme.text.bg,
                    };
                    // Readable on the line's own tint: on the added green the gutter's grey
                    // was 3.6 to 1 (the ui-expert, 28 November).
                    let number_fg = crate::theme::readable(theme.gutter.fg, bg, 5.0);
                    let lines = if *kind == RowKind::Removed {
                        &self.tokens.0
                    } else {
                        &self.tokens.1
                    };
                    let tokens = lines.get(side.number - 1);
                    let wrapped = Some((*side).clone());
                    let look = self.side_style(&wrapped, bg, tokens, number_fg, theme);
                    draw_side(grid, body, y, Some(side), look, theme);
                }
            }
            let bounds = Bounds::inset(row, 0.0, 0.0);
            // Its top edge is in the gap above, unless that's out of view.
            if matches!(
                entry,
                Stacked::Header(_) | Stacked::Discarded | Stacked::Shared
            ) && y == top
            {
                grid.corners(bounds, CARD_RADIUS, ground, TOP_LEFT | TOP_RIGHT);
            }
            if matches!(rows.get(index + 1), None | Some(Stacked::Gap)) {
                // As much under its last line as above its header, where the row below shows.
                if y + 1 < body.bottom() {
                    let foot = Bounds::cells(
                        f32::from(body.x),
                        f32::from(y + 1),
                        f32::from(body.w),
                        CARD_FOOT,
                    );
                    grid.panel(foot, 0, Some(theme.text.bg), None);
                    grid.corners(foot, CARD_RADIUS, ground, BOTTOM_LEFT | BOTTOM_RIGHT);
                } else {
                    grid.corners(bounds, CARD_RADIUS, ground, BOTTOM_LEFT | BOTTOM_RIGHT);
                }
            }
        }
        self.hunks_drawn.replace(hunks);
    }

    /// The changed line at a place in the diff, as what undoing it takes, with its line number.
    pub fn changed_line_at(
        &self,
        area: Rect,
        y: u16,
        comments: &[Comment],
    ) -> Option<(cellix_review::LineUndo, usize, String)> {
        let (_, body) = self.layout(area);
        let row = y.checked_sub(body.y + 1)? as usize;
        let stacked = self.stacked(comments);
        let index = self.top + row;
        match stacked.get(index)? {
            Stacked::Line(side, RowKind::Added) => {
                let undo = cellix_review::LineUndo::Added(side.number - 1);
                Some((undo, side.number, side.text.trim().to_string()))
            }
            Stacked::Line(side, RowKind::Removed) => {
                // Back before the next line the new text has, or at its end.
                let next_new = stacked[index + 1..].iter().find_map(|s| match s {
                    Stacked::Line(side, RowKind::Added | RowKind::Same) => Some(side.number - 1),
                    Stacked::Header(_) => Some(usize::MAX),
                    _ => None,
                });
                let at = match next_new {
                    Some(usize::MAX) | None => self.new.lines().count(),
                    Some(at) => at,
                };
                let undo = cellix_review::LineUndo::Removed {
                    old: side.number - 1,
                    at,
                };
                Some((undo, side.number, side.text.trim().to_string()))
            }
            _ => None,
        }
    }

    /// The file's text with one line of the change undone, to be written by the caller.
    pub fn line_rejected_text(&self, undo: cellix_review::LineUndo) -> String {
        cellix_review::reject_line(&self.old, &self.new, undo)
    }

    pub fn hit(&self, area: Rect, x: u16, y: u16, comments: &[Comment]) -> Option<Hit> {
        let (list, body) = self.layout(area);
        if list.is_some_and(|l| x < l.right()) {
            return match self.list_rows().get((y - area.y) as usize)? {
                ListRow::Heading(_)
                | ListRow::Queue(_)
                | ListRow::Group(_)
                | ListRow::Space
                | ListRow::BranchGroup(_)
                | ListRow::BranchNote => None,
                ListRow::BranchFile(work, file) => Some(Hit::BranchFile(*work, *file)),
                ListRow::BranchActions(merge, discard) => {
                    let buttons = self.branch_buttons(list?, (*merge, *discard));
                    let (_, _, _, is_merge) = buttons.into_iter().rev().find(|(_, _, at, _)| {
                        let gap = crate::measures::BUTTON_GAP / 2;
                        x + gap >= *at
                    })?;
                    Some(if is_merge { Hit::Merge } else { Hit::Discard })
                }
                ListRow::Waiting(index) => Some(Hit::Waiting(*index)),
                ListRow::Evidence(index) => Some(Hit::Evidence(*index)),
                ListRow::Base(base) => Some(Hit::Base(*base)),
                ListRow::Test(index) => Some(Hit::Test(*index)),
                ListRow::File(index) => Some(Hit::File(*index)),
                ListRow::Actions(commit, review) => {
                    // The row is its buttons': a press anywhere on it takes the one it's
                    // nearer, as it did when the row held one button.
                    let buttons = self.action_buttons(list?, (*commit, *review));
                    let (_, _, at, is_commit) =
                        buttons.into_iter().rev().find(|(_, _, at, _)| {
                            let gap = crate::measures::BUTTON_GAP / 2;
                            x + gap >= *at
                        })?;
                    Some(if is_commit {
                        Hit::Commit
                    } else {
                        Hit::ReviewWith((at, y + 1))
                    })
                }
            };
        }
        self.hit_cards(list.is_some(), body, x, y, comments)
    }

    /// How wide `text` is at `size` percent of the interface's words, in cells.
    fn list_width(&self, text: &str, size: u8) -> f32 {
        let font = cellix_render::Font {
            size,
            ..cellix_render::Font::default()
        };
        match &self.measure {
            Some(measure) => measure.width(text, font),
            None => text.chars().count() as f32,
        }
    }

    /// A row's words in the list, from column `x` and cut with a "…" short of `end`: run up to
    /// the list's edge, they were cut through a letter 7 px past the picked row's band
    /// (0.11.0's final review, 153).
    fn list_words(&self, grid: &mut Grid, (x, y, end): (u16, u16, f32), text: &str, style: Style) {
        let room = end - f32::from(x);
        let shown = match &self.measure {
            Some(measure) => crate::context::elide(text, room, &**measure),
            None => crate::context::elide(text, room.floor(), &cellix_render::CellMeasure),
        };
        let stop = end.ceil() as u16;
        grid.label_at(f32::from(x), x, y, &shown, style, stop, 100);
    }

    fn draw_list_row(&self, grid: &mut Grid, list: Rect, y: u16, row: &ListRow, theme: &Theme) {
        let line = Rect::new(list.x, y, list.w, 1);
        let pick = |on: bool| {
            if on {
                tint(theme.sidebar, theme.row_active)
            } else {
                theme.sidebar
            }
        };
        let selected = match row {
            ListRow::Waiting(index) => self.waiting.get(*index).is_some_and(|w| {
                self.base_commit().as_deref() == Some(w.commit.as_str()) && self.until == w.until
            }),
            ListRow::Base(base) => self.base == *base,
            ListRow::File(index) => self.selected == *index,
            _ => false,
        };
        let usable = matches!(
            row,
            ListRow::Base(_)
                | ListRow::Test(_)
                | ListRow::File(_)
                | ListRow::Waiting(_)
                | ListRow::Evidence(_)
                | ListRow::BranchFile(..)
        );
        let hovered = usable && self.hover.get().is_some_and(|h| line.contains(h.0, h.1));
        if selected || hovered {
            // Pixels get a pill like every other list, over the cell tier's full row.
            let fill = if selected {
                theme.row_active
            } else {
                theme.row_hover
            };
            let whole = Bounds::inset(line, 0.0, 0.0);
            grid.panel(whole, 0, Some(theme.sidebar.bg), None);
            grid.panel(Bounds::inset(line, BAND_INSET, 0.055), 18, Some(fill), None);
        }
        match row {
            ListRow::Heading(text) => {
                // Small, bold and quiet, as a section's heading is in every panel.
                let dim = Style {
                    fg: theme.gutter.fg,
                    bold: true,
                    ..theme.sidebar
                };
                // Where every sidebar's title starts, two columns in.
                let x = list.x as f32 + 2.0;
                grid.label_at(x, list.x + 2, y, text, dim, list.right(), 80);
            }
            ListRow::Base(base) => {
                let style = pick(self.base == *base);
                grid.fill(line, style);
                let text = match base {
                    None => "Last commit".to_string(),
                    Some(index) => {
                        let turn = &self.turns[*index];
                        format!("{}  {}", turn.number, turn.label)
                    }
                };
                // Clear of the band's end as the words are of its start.
                let end = f32::from(list.right()) - BAND_INSET - BAND_CLEAR;
                self.list_words(grid, (list.x + 2, y, end), &text, style);
            }
            ListRow::Queue(count) => {
                // A heading as the others are, its count in what needs the person's colour.
                let dim = Style {
                    fg: theme.gutter.fg,
                    bold: true,
                    ..theme.sidebar
                };
                let x = list.x as f32 + 2.0;
                grid.label_at(x, list.x + 2, y, QUEUE_HEADING, dim, list.right(), 80);
                // Its count at the row's end, where a waiting turn's file count stands.
                let counted = Style {
                    fg: theme.attention,
                    ..dim
                };
                let right = list.right().saturating_sub(2);
                grid.label_right(right, y, &count.to_string(), counted, 80);
            }
            ListRow::Evidence(index) => {
                let Some(proof) = self.evidence.get(*index) else {
                    return;
                };
                grid.fill(line, theme.sidebar);
                // Who attached it, quiet at the row's end, and what it shows: its note, else the
                // file's own name without the time it was kept under.
                let quiet = Style {
                    fg: theme.gutter.fg,
                    ..theme.sidebar
                };
                let right = list.right().saturating_sub(2);
                grid.label_right(right, y, &proof.agent, quiet, 85);
                let end = f32::from(right) - self.list_width(&proof.agent, 85) - BAND_CLEAR;
                let words = if proof.note.is_empty() {
                    let name = proof
                        .file
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_default();
                    name.split_once('-')
                        .map_or(name.clone(), |(_, rest)| rest.to_string())
                } else {
                    proof.note.clone()
                };
                self.list_words(grid, (list.x + 2, y, end), &words, theme.sidebar);
            }
            ListRow::Group(index) => {
                let groups = self.groups();
                let Some((heading, _, shared)) = groups.get(*index) else {
                    return;
                };
                // A heading under CHANGES, a column in and in the quiet words; the one over what
                // more than one agent changed has a dot in what needs the person's colour.
                let dim = Style {
                    fg: theme.gutter.fg,
                    ..theme.sidebar
                };
                let mut x = list.x + 3;
                if *shared {
                    let dot = Style {
                        fg: theme.attention,
                        ..theme.sidebar
                    };
                    grid.label(x, y, "\u{25cf}", dot, list.right());
                    x += 2;
                }
                let end = f32::from(list.right()) - BAND_CLEAR;
                self.list_words(grid, (x, y, end), heading, dim);
            }
            ListRow::Waiting(index) => {
                let Some(turn) = self.waiting.get(*index) else {
                    return;
                };
                let style = pick(selected);
                grid.fill(line, style);
                // How many files, quiet at the row's end, as a test's result stands.
                let files = match turn.files {
                    1 => "1 file".to_string(),
                    n => format!("{n} files"),
                };
                let quiet = Style {
                    fg: theme.gutter.fg,
                    ..style
                };
                let right = list.right().saturating_sub(2);
                grid.label_right(right, y, &files, quiet, 85);
                let end = f32::from(right) - self.list_width(&files, 85) - BAND_CLEAR;
                // What it was asked first, which tells turns apart, and then who: a narrow list
                // cut the words and kept the agent's name.
                let words = format!(
                    "{} \u{b7} {}",
                    cellix_review::tasks::name_from(&turn.text),
                    turn.agent
                );
                self.list_words(grid, (list.x + 2, y, end), &words, style);
            }
            ListRow::Space => {}
            ListRow::BranchGroup(index) => {
                let Some(work) = self.branches.get(*index) else {
                    return;
                };
                // As an agent's group of the project's own changes is headed: a column in, in
                // the quiet words, its branch after its name.
                let dim = Style {
                    fg: theme.gutter.fg,
                    ..theme.sidebar
                };
                let heading = format!("{} \u{b7} {}", work.record.agent, work.record.branch);
                let end = f32::from(list.right()) - BAND_CLEAR;
                self.list_words(grid, (list.x + 3, y, end), &heading, dim);
            }
            ListRow::BranchFile(index, file) => {
                let Some(change) = self.branches.get(*index).and_then(|w| w.changes.get(*file))
                else {
                    return;
                };
                grid.fill(line, theme.sidebar);
                self.file_row(grid, (list, y), change, None, theme.sidebar, theme);
            }
            ListRow::BranchNote => {
                let quiet = Style {
                    fg: theme.gutter.fg,
                    ..theme.sidebar
                };
                let left = self.changes.iter().filter(|c| !self.seen.contains(&c.path));
                let words = format!("{} {READ_TO_MERGE}", left.count());
                let end = f32::from(list.right()) - BAND_CLEAR;
                self.list_words(grid, (list.x + 2, y, end), &words, quiet);
            }
            ListRow::BranchActions(merge, discard) => {
                // Merge is the one to press, filled; Discard… a quiet button.
                for (cells, label, x, is_merge) in self.branch_buttons(list, (*merge, *discard)) {
                    let wide = cells.chars().count() as u16;
                    let spot = Rect::new(x, y, wide, 1);
                    let pointed = self.hover.get().is_some_and(|h| spot.contains(h.0, h.1));
                    let (fill, fg) = if is_merge {
                        (theme.button, theme.button_text)
                    } else {
                        (theme.secondary(theme.sidebar.bg, pointed), theme.text.fg)
                    };
                    let style = Style {
                        fg,
                        ..theme.sidebar
                    };
                    grid.button(x, y, &cells, &label, fill, style);
                }
            }
            ListRow::Actions(commit, review) => {
                // Commit is the one to press, filled; Review with… a quiet button.
                for (cells, label, x, is_commit) in self.action_buttons(list, (*commit, *review)) {
                    let wide = cells.chars().count() as u16;
                    let spot = Rect::new(x, y, wide, 1);
                    let pointed = self.hover.get().is_some_and(|h| spot.contains(h.0, h.1));
                    let (fill, fg) = if is_commit {
                        (theme.button, theme.button_text)
                    } else {
                        (theme.secondary(theme.sidebar.bg, pointed), theme.text.fg)
                    };
                    let style = Style {
                        fg,
                        ..theme.sidebar
                    };
                    grid.button(x, y, &cells, &label, fill, style);
                }
            }
            ListRow::Test(index) => {
                let run = &self.tests[*index];
                let (mark, color) = if run.passed {
                    ("passed", theme.git_added)
                } else {
                    ("failed", theme.error)
                };
                let style = Style {
                    fg: color,
                    ..theme.sidebar
                };
                let right = list.right().saturating_sub(2);
                grid.label_right(right, y, mark, style, 85);
                let end = f32::from(right) - self.list_width(mark, 85) - BAND_CLEAR;
                self.list_words(grid, (list.x + 2, y, end), &run.command, theme.sidebar);
            }
            ListRow::File(index) => {
                let style = pick(*index == self.selected);
                grid.fill(line, style);
                let change = &self.changes[*index];
                let stats = self.stats.get(&change.path).copied();
                self.file_row(grid, (list, y), change, stats, style, theme);
            }
        }
    }

    /// A changed file's row in the list: its name, the lines it added and took out where
    /// they're known, and the letter Source Control shows for it.
    fn file_row(
        &self,
        grid: &mut Grid,
        (list, y): (Rect, u16),
        change: &Change,
        stats: Option<(usize, usize)>,
        style: Style,
        theme: &Theme,
    ) {
        let name = change.path.display().to_string();
        // As far in from the row's right as the name is from its left.
        let right = list.right().saturating_sub(2);
        let mut end = right.saturating_sub(2);
        if let Some((added, removed)) = stats {
            let green = Style {
                fg: theme.git_added,
                ..style
            };
            let red = Style {
                fg: theme.error,
                ..style
            };
            // A count of nothing is only noise.
            let counts = [(removed, '-', red), (added, '+', green)];
            for (count, sign, colour) in counts.into_iter().filter(|c| c.0 > 0) {
                let shown = format!("{sign}{count}");
                grid.label_right(end, y, &shown, colour, 85);
                end = end.saturating_sub(shown.len() as u16 + 1);
            }
        }
        grid.label(list.x + 2, y, &name, style, end);
        // The letter Source Control shows for it, in the same colours.
        let letter = match change.status {
            '?' => 'U',
            other => other,
        };
        let mark = Style {
            fg: match letter {
                'A' | 'U' => theme.git_added,
                'D' => theme.deleted(),
                _ => theme.git_modified,
            },
            ..style
        };
        grid.label_right(right, y, letter.encode_utf8(&mut [0; 4]), mark, 100);
    }

    /// Whether the pointer is on a button at this place.
    fn on_button(&self, x: u16, y: u16, cells: &str) -> bool {
        let spot = Rect::new(x, y, cells.chars().count().max(2) as u16, 1);
        self.hover.get().is_some_and(|h| spot.contains(h.0, h.1))
    }

    pub fn draw(
        &self,
        grid: &mut Grid,
        area: Rect,
        hover: Option<(u16, u16)>,
        theme: &Theme,
        comments: &[Comment],
    ) {
        self.hover.set(hover);
        // Only the cards draw hunks a press takes: none where they aren't drawn.
        self.hunks_drawn.borrow_mut().clear();
        grid.fill(area, theme.sidebar);
        let (list, body) = self.layout(area);
        if let Some(list) = list {
            // The strip's row over the list, with the line the editor's tab strip has under
            // it, at the same height.
            grid.fill(Rect::new(list.x, list.y, list.w, 1), theme.tab);
            grid.panel(
                Bounds::cells(
                    f32::from(list.x),
                    f32::from(list.y) + 1.0 - LIST_LINE,
                    f32::from(list.w),
                    LIST_LINE,
                ),
                0,
                Some(theme.border),
                None,
            );
            for (i, row) in self.list_rows().iter().enumerate() {
                let y = list.y + i as u16;
                if y >= list.bottom() {
                    break;
                }
                self.draw_list_row(grid, list, y, row, theme);
            }
        }
        self.draw_title(grid, body, list.is_none(), theme);
        self.draw_cards(grid, body, theme, comments);
    }
}
