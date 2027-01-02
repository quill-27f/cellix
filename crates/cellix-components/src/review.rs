//! Review: the files that differ from a base and a diff of one of them, drawn the same on
//! both routes (#115). The app's `review.rs` reads git and fills a `View`; this draws it and
//! says where a press lands.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};

use cellix_render::{
    BOTTOM_LEFT, BOTTOM_RIGHT, Bounds, Grid, Rect, Rgb, Style, TOP_LEFT, TOP_RIGHT,
};
use cellix_wire::review::{
    Change, Comment, Evidence, FileDiff, LineUndo, Record, Row, RowKind, Side, Turn, UNNAMEABLE,
    Waiting, name_from,
};

use crate::theme::Theme;
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

/// A test command an agent ran, as Review lists it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TestRun {
    pub command: String,
    pub passed: bool,
}

pub const LIST_WIDTH: u16 = 24;
/// How far in from the list's sides a picked or pointed row's band is, and how far its words
/// keep clear of the band's end, in cells: about 16 px.
pub const BAND_INSET: f32 = 0.4;
/// The line under the list's header row: as thick as the line under the tab in front.
pub const LIST_LINE: f32 = 0.06;
pub const BAND_CLEAR: f32 = 0.95;
/// The list's button that starts an agent reviewing what's listed.
pub const REVIEW_WITH: &str = "Review with…";
/// What a suggestion under its line answers with.
pub const KEEP: &str = "Keep";
pub const DISMISS: &str = "Dismiss";
/// A hunk's two buttons in the working tree: Keep stages it for the next commit, Discard puts
/// the file back as it was there. Accept and Reject said neither, against the last commit
/// (the person's tour of 13 December 2026), and stay for an agent's proposed edit, which is
/// accepted or rejected as a whole as well.
pub const KEEP_HUNK: &str = "Keep";
pub const DISCARD_HUNK: &str = "Discard";
pub const ACCEPT_HUNK: &str = "Accept";
pub const REJECT_HUNK: &str = "Reject";
/// What the row over the cards offers once a hunk is discarded.
pub const UNDO_DISCARD: &str = "Undo";
/// The list's heading over the turns that wait for review.
pub const QUEUE_HEADING: &str = "TO REVIEW";
/// The list's headings over files more than one agent changed, and over those no agent's turn
/// did, where the changes are grouped by agent.
pub const SHARED_HEADING: &str = "More than one agent";
pub const OTHER_HEADING: &str = "Not in an agent's turn";
/// The group over the project's own changes, where an agent's worktree has a group too.
pub const PROJECT_HEADING: &str = "In the project";
/// The button that throws an agent's worktree and branch away.
pub const DISCARD_WORK: &str = "Discard…";
/// What stands where Merge will, until every file of the agent's work has been read.
pub const READ_TO_MERGE: &str = "to read before merging";

/// Between who suggests and what, in cells: about 13 px.
pub const SUGGESTION_GAP: f32 = 1.5;
pub const NUMBER_WIDTH: u16 = 5;
/// How far a card's top edge reaches into the gap above it, and how far its header's
/// words and buttons are raised, in rows: air of about 11 px above and below the buttons.
pub const HEADER_REACH: f32 = 0.4;
pub const HEADER_LIFT: f32 = 0.2;
/// How far a card reaches under its last line, in rows: what's left of the gap to the next
/// card's top edge stays clear of the 8 px rule.
pub const CARD_FOOT: f32 = 0.3;
/// Columns from the end of Review's title to its ×: about 45 px, as a tab's.
pub const CLOSE_GAP: f32 = 2.6;
/// Below this, two code columns are too narrow to read, so lines stack in one.
/// Narrower than this, the list of files makes way for the cards.
pub const MIN_SIDE_BY_SIDE: u16 = 90;
/// Corners as a percentage of a row's height.
pub const CARD_RADIUS: u8 = 30;
pub const HUNK_LABEL: usize = 120;
/// Turns listed in the timeline, newest first.
pub const SHOWN_TURNS: usize = 6;
pub const SHOWN_TESTS: usize = 3;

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

/// An agent's work in a worktree of its own, as Review reads it from the project: its record,
/// what its branch is read against, and the files it changed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BranchFiles {
    pub record: Record,
    pub base: String,
    pub changes: Vec<Change>,
}

/// What an agent did in its own worktree, to read and then merge back or throw away: its
/// record, the commit it's read against, the branch it merges into, and the tree as it was
/// when this was opened, so a merge takes only what was read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BranchWork {
    pub record: Record,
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
pub enum Stacked<'a> {
    /// Space between two cards.
    Gap,
    Header(usize),
    Line(&'a Side, RowKind, Fragment<'a>),
    Note(&'a str),
    /// An agent's suggestion, by its place in `suggested`.
    Suggested(usize),
    /// After a file's last change, what's next: the next file, or that it's all been seen.
    End,
    /// Over the cards: the hunk discarded last, with Undo.
    Discarded,
    /// Over the cards: which agents changed this file, where more than one did.
    Shared,
    /// A line of a page's row that hasn't come yet (#134): an empty line of its card.
    Hole,
}

/// A hunk the person discarded, kept so Undo can put it back: the file, its text before and
/// after, what the hunk's card was called, and the note it left for the agent, if any.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Discarded {
    pub path: PathBuf,
    /// None when discarding a deletion brought the file back.
    pub before: Option<String>,
    pub after: String,
    pub label: String,
    pub note: Option<Comment>,
}

/// A row of the column beside the diff.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ListRow {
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
    Commit(cellix_wire::review::Commit),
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
    pub fn describe(&self) -> String {
        match self {
            Fixed::Commit(commit) => format!("{} {}", commit.short(), commit.summary),
            Fixed::Stash(_, title) => format!("stash: {title}"),
            Fixed::File { title, .. } => title.clone(),
            Fixed::Branch(work) => {
                format!("{}'s work on {}", work.record.agent, work.record.branch)
            }
        }
    }

    pub fn heading(&self) -> &'static str {
        match self {
            Fixed::Commit(_) => "IN THIS COMMIT",
            Fixed::Stash(..) => "IN THIS STASH",
            Fixed::File { .. } => "COMPARED",
            Fixed::Branch(_) => "IN ITS WORKTREE",
        }
    }
}

/// Colour spans for one line: start, end and kind, in chars.
pub type LineTokens<K> = Vec<(usize, usize, K)>;

/// Review's diff as a state window holds it (#134): the rows that have come, by their place,
/// with holes between, and what the page's head says of its hunks. Where it's set the view
/// draws from it in place of `diff`, `old`, `new` and `tokens`, which a state window never
/// has; the frame route leaves it unset.
pub struct Page<K> {
    /// What it compares the file with, in the title row's words.
    pub compared: String,
    /// What can be done with it.
    pub offers: Offers,
    /// What its list is headed where it's only to read.
    pub heading: &'static str,
    /// Rows the page has, come or not.
    pub len: usize,
    pub rows: BTreeMap<usize, Row>,
    pub hunks: Vec<cellix_wire::review::HunkHead>,
    /// Lines in the new side.
    pub new_lines: usize,
    /// Lines the rows draw as cards, come or not, without the gaps over them.
    pub drawn: usize,
    /// Each side's tokens by its line number: the old side's, then the new side's.
    pub tokens: (HashMap<usize, LineTokens<K>>, HashMap<usize, LineTokens<K>>),
}

/// Said after a file's last change once all of them are staged.
const STAGED_WORDS: &str = "This file is staged. Choose Git: Commit Staged Changes in the palette.";

/// What can be done with a page's changes, by what they're compared with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Offers {
    /// The working tree's: kept or discarded.
    Keep,
    /// A change an agent proposes: accepted or rejected.
    Accept,
    /// A commit, a stash, a past turn, another file, or something this side doesn't know:
    /// only read.
    Nothing,
}

/// How many columns `text` is drawn in: the grid places it letter by whole letter, so one of
/// several characters, a flag or a keycap, is measured as one.
fn columns(text: &str) -> usize {
    text.graphemes(true).map(UnicodeWidthStr::width).sum()
}

/// `text` in at most `room` columns, an ellipsis where it was cut: at its start where `tail`
/// is what tells it apart, as a path's name does, else at its end.
fn cut_to(text: &str, room: usize, tail: bool) -> String {
    if columns(text) <= room {
        return text.to_string();
    }
    let Some(room) = room.checked_sub(1) else {
        return String::new();
    };
    let mut used = 0;
    let mut fits = |letter: &&str| {
        used += letter.width();
        used <= room
    };
    if tail {
        let end: Vec<&str> = (text.graphemes(true).rev()).take_while(&mut fits).collect();
        std::iter::once("\u{2026}")
            .chain(end.into_iter().rev())
            .collect()
    } else {
        let start: String = text.graphemes(true).take_while(&mut fits).collect();
        start + "\u{2026}"
    }
}

impl<K> Page<K> {
    /// How many lines each hole draws as, in order: what the head says all the rows draw as,
    /// less those that have come, shared evenly, so the page scrolls as far before its rows
    /// come as after. A line each at the least.
    fn hole_lines(&self) -> impl Iterator<Item = usize> + use<K> {
        let holes = self.len.saturating_sub(self.rows.len());
        let come: usize = self.rows.values().map(row_lines).sum();
        let left = (self.drawn + self.hunks.len())
            .saturating_sub(come)
            .max(holes);
        (0..holes).map(move |n| left * (n + 1) / holes - left * n / holes)
    }
}

/// Lines a row draws as cards, a header's gap with it.
fn row_lines(row: &Row) -> usize {
    match row {
        Row::Header(_) => 2,
        Row::Line {
            kind: RowKind::Same,
            ..
        } => 1,
        Row::Line { left, right, .. } => usize::from(left.is_some()) + usize::from(right.is_some()),
    }
}

/// A hunk as the person saw it: its file, its place in both versions (old start and length, new
/// start and length), the lines it takes out and puts in, and whether it's a proposed edit's.
/// A press or an answer acts on the hunk that still matches it, unchanged, or on none: a list
/// that changed under the pointer doesn't hand the press to another (0.39.2).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HunkSeen {
    keep_generation: u64,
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

/// A proposed change's title as drawn: its row, and its two buttons with their columns.
pub type TitleRow = (u16, Vec<(HunkButton, u16, u16)>);
/// A line of a page's row as drawn: the row's place in the page, which of the row's lines it is,
/// and how many it has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PageLine {
    pub row: usize,
    pub line: usize,
    pub of: usize,
}

/// Which parts of one revision have actually reached a window. A line
/// number within a wrapped row is meaningful only at the same width.
#[derive(Debug, Default)]
pub struct RowsRead {
    width: u16,
    partial: HashMap<usize, HashSet<usize>>,
    complete: BTreeSet<usize>,
}

impl RowsRead {
    pub fn presented(&mut self, width: u16, lines: &[PageLine]) {
        if self.width != width {
            self.partial.clear();
            self.width = width;
        }
        for &PageLine { row, line, of } in lines {
            if self.complete.contains(&row) {
                continue;
            }
            if of > 1 {
                let parts = self.partial.entry(row).or_default();
                parts.insert(line);
                if parts.len() < of {
                    continue;
                }
                self.partial.remove(&row);
            }
            self.complete.insert(row);
        }
    }

    /// None when complete. Otherwise, whether only the end is missing.
    pub fn missing(&self, first: usize, end: usize) -> Option<bool> {
        let unread = (first..end).find(|r| !self.complete.contains(r))?;
        Some(self.complete.range(unread..end).next().is_none())
    }
}

/// A page's hunk as its header was drawn: the hunk, its header's row by its place in the page,
/// where it stood on the screen, and its buttons with their columns.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PageHead {
    pub hunk: usize,
    pub row: usize,
    pub y: u16,
    pub buttons: Vec<(HunkButton, u16, u16)>,
}

/// Where a hunk's Keep stands: the hunk, its row on the screen and its first column.
pub type KeepAt = (usize, u16, u16);

impl PageHead {
    /// Where its Keep stands, if it has one.
    pub fn keep(&self) -> Option<KeepAt> {
        (self.buttons.iter())
            .find(|(button, ..)| *button == HunkButton::Take)
            .map(|(_, x, _)| (self.hunk, self.y, *x))
    }
}

/// What Review draws and where a press lands: the files that differ from a base and a diff of
/// one of them. The app's `Review` reads git and fills it; `K` is the kind of a highlighted
/// span, which `colour` turns into its colour.
pub struct View<K> {
    /// The colour of a highlighted kind of code.
    pub colour: fn(&Theme, K) -> Rgb,
    /// What git's index holds of a file, by the project and the file: whether a hunk is
    /// staged is read from it as Review is drawn.
    pub index: fn(&Path, &Path) -> String,
    /// The Source Control panel stands beside this, so it has no list of its own.
    pub beside_panel: bool,
    /// How wide the interface's text is drawn, so the title's parts and its × sit by what's
    /// written, not by cells. None in cells.
    pub measure: Option<std::rc::Rc<dyn cellix_render::Measure>>,
    /// The column the title's × was drawn at, for a click to find.
    pub close_at: Cell<u16>,
    /// Columns the title row leaves free at its end, for what stands there.
    pub title_room: Cell<u16>,
    /// The hunks the last draw put on rows with their buttons, by row: what a press on one
    /// goes by once the window shows it (the app's `rows_shown`).
    hunks_drawn: RefCell<Vec<HunkRow>>,
    /// The rows each of those took in view, from its heading's to its last.
    hunk_spans: RefCell<Vec<(u16, u16)>>,
    /// The buttons the last draw put on a proposed change's title, by their row.
    title_drawn: RefCell<Option<TitleRow>>,
    /// The lines of a page's rows the last draw put on the screen.
    lines_drawn: RefCell<Vec<PageLine>>,
    /// The frame client checks coverage of each line against overlays after drawing.
    pub frame_lines: RefCell<Vec<(u16, PageLine)>>,
    pub frame_ready: RefCell<Option<HashSet<usize>>>,
    /// The hunks of a page whose headers it drew, each with its header's row and its buttons.
    heads_drawn: RefCell<Vec<PageHead>>,
    /// The hunks of a page whose Keep can be pressed: every row read, and the button stood a
    /// moment. Another's is drawn as one that can't be yet (#134).
    pub ready: RefCell<std::collections::HashSet<KeepAt>>,
    /// The list's width: the sidebar's, so every sidebar is the same.
    pub list_width: Cell<u16>,
    /// All card geometry, scrolling and hits use the same wrap width.
    card_width: Cell<u16>,
    /// What agents have suggested, set before it's drawn or pressed.
    pub suggested: RefCell<Vec<Suggested>>,
    pub root: PathBuf,
    pub changes: Vec<Change>,
    pub selected: usize,
    /// How many of the rows under the list's heading for files a state window has scrolled past.
    pub first_file: usize,
    /// A page whose server says what the list has beside the files (1.107).
    pub around: bool,
    /// External changes to the staged file invalidate buttons still in flight.
    pub keep_generation: u64,
    pub kept_file: Option<(PathBuf, cellix_wire::staging::Kept)>,
    pub presence: Option<(bool, bool)>,
    pub diff: FileDiff,
    pub old: String,
    pub new: String,
    /// The diff as a state window holds it, drawn in place of the four above (#134).
    pub page: Option<Page<K>>,
    pub top: usize,
    pub turns: Vec<Turn>,
    /// The index into `turns` being compared against, or None for HEAD.
    pub base: Option<usize>,
    /// The checkpoint a past turn ended at, to show only what that turn changed. Nothing in
    /// it can be accepted or rejected: the tree has moved on since.
    pub until: Option<String>,
    pub staged: usize,
    /// What's staged, by the tree git's index would commit, read with `staged`: what Commit
    /// takes, which an agent can change without changing the count.
    pub staged_tree: Option<String>,
    /// What was staged when Commit was last drawn: what a press on it commits, or nothing
    /// (#193). None where Commit wasn't drawn.
    staged_drawn: RefCell<Option<String>>,
    /// Test commands agents have run, newest last.
    pub tests: Vec<TestRun>,
    /// Set when this shows a change an agent is proposing, rather than the working tree.
    /// One entry per hunk, true once it's been accepted.
    pub proposal: Option<Vec<bool>>,
    /// Lines added and removed, by file.
    pub stats: HashMap<PathBuf, (usize, usize)>,
    pub tokens: (Vec<LineTokens<K>>, Vec<LineTokens<K>>),
    /// Where the pointer is, set each time the view is drawn.
    pub hover: Cell<Option<(u16, u16)>>,
    /// A commit, stash or comparison to read, in place of the working tree.
    pub fixed: Option<Fixed>,
    /// The hunk discarded last, which Undo puts back.
    pub discarded: Option<Discarded>,
    /// What another machine can undo for this window. The file contents stay there.
    pub state_undo: Option<cellix_wire::review::Undo>,
    /// A paged Review with a workspace that can start a reviewer.
    pub state_review_with: bool,
    /// The agents' turns whose changes wait for the person's review, oldest first.
    pub waiting: Vec<Waiting>,
    /// Which agents changed each file since the last commit, by their turns.
    pub authors: HashMap<PathBuf, Vec<String>>,
    /// The agents that prompted since the last commit, in the order they came.
    pub agent_order: Vec<String>,
    /// What agents attached as proof of the work shown: a turn's, or since the last commit.
    pub evidence: Vec<Evidence>,
    /// What agents working in worktrees of their own have changed there, each its own group.
    pub branches: Vec<BranchFiles>,
    /// The files shown so far, which says when an agent's work has all been read.
    pub seen: std::collections::HashSet<PathBuf>,
}

pub fn tint(style: Style, bg: Rgb) -> Style {
    Style { bg, ..style }
}

/// What decorates a side's text.
#[derive(Clone, Copy)]
pub struct SideStyle<'a, K> {
    pub base: Style,
    pub number_fg: Rgb,
    /// Background of the words that changed within the line.
    pub word_bg: Rgb,
    pub tokens: Option<&'a LineTokens<K>>,
    /// The colour of a highlighted kind of code.
    pub colour: fn(&Theme, K) -> Rgb,
}

/// A visual line of a diff side. Colour runs address characters of the
/// original line, while the grid uses the displayed width of each grapheme.
#[derive(Clone, Copy)]
pub struct Fragment<'a> {
    text: &'a str,
    first: usize,
}

fn code_width(letter: &str) -> usize {
    if letter == "\t" {
        4
    } else if letter.starts_with(char::is_control) {
        letter.chars().count()
    } else {
        letter.width()
    }
}

/// Keep whole graphemes and the full four spaces of a tab together. The
/// spare column keeps the last glyph away from the card's right edge.
fn add_code<'a>(rows: &mut Vec<Stacked<'a>>, side: &'a Side, kind: RowKind, width: u16) {
    let room = usize::from(width.saturating_sub(NUMBER_WIDTH + 1)).max(4);
    let mut start = 0;
    let mut first = 0;
    if side.text.len() > room || side.text.contains('\t') {
        let mut used = 0;
        for (byte, letter) in side.text.grapheme_indices(true) {
            let advance = code_width(letter);
            if used > 0 && used + advance > room {
                let text = &side.text[start..byte];
                rows.push(Stacked::Line(side, kind, Fragment { text, first }));
                first += text.chars().count();
                start = byte;
                used = 0;
            }
            used += advance;
        }
    }
    rows.push(Stacked::Line(
        side,
        kind,
        Fragment {
            text: &side.text[start..],
            first,
        },
    ));
}

fn draw_fragment<K: Copy>(
    grid: &mut Grid,
    area: Rect,
    y: u16,
    side: &Side,
    part: Fragment<'_>,
    look: SideStyle<K>,
    theme: &Theme,
) {
    let style = look.base;
    grid.fill(Rect::new(area.x, y, area.w, 1), style);
    let gutter = Style {
        fg: look.number_fg,
        ..style
    };
    let number = if part.first == 0 {
        format!("{:>4} ", side.number)
    } else {
        "   ↳ ".into()
    };
    grid.put_str(area.x, y, &number, gutter, area.right());
    let text = part.text.replace('\t', "    ");
    let start = area.x.saturating_add(NUMBER_WIDTH);
    grid.put_str(start, y, &text, style, area.right());
    if look.tokens.is_none_or(Vec::is_empty) && side.changed.is_empty() {
        return;
    }
    // For ASCII without tabs the character offset is already the cell offset.
    let mut columns = Vec::new();
    if !part.text.is_ascii() || part.text.contains('\t') {
        let mut col = 0;
        for letter in part.text.graphemes(true) {
            columns.extend(std::iter::repeat_n(col, letter.chars().count()));
            col += code_width(letter);
        }
        columns.push(col);
    }
    let column = |at: usize| {
        let i = at.saturating_sub(part.first);
        columns
            .get(i)
            .or_else(|| columns.last())
            .copied()
            .unwrap_or_else(|| i.min(part.text.len())) as u16
    };
    let span = |from: usize, to: usize| {
        let x = start.saturating_add(column(from));
        let width = column(to).saturating_sub(column(from));
        Rect::new(x, y, width.min(area.right().saturating_sub(x)), 1)
    };
    for (from, to, token) in look.tokens.into_iter().flatten() {
        let fg = (look.colour)(theme, *token);
        grid.set_style(span(*from, *to), |s| Style { fg, ..s });
    }
    for (from, to) in &side.changed {
        let bg = look.word_bg;
        grid.set_style(span(*from, *to), |s| Style { bg, ..s });
    }
}

impl<K> View<K> {
    /// An empty view of the project at `root`.
    pub fn new(
        root: PathBuf,
        colour: fn(&Theme, K) -> Rgb,
        index: fn(&Path, &Path) -> String,
    ) -> Self {
        Self {
            colour,
            index,
            root,
            changes: Vec::new(),
            selected: 0,
            first_file: 0,
            around: false,
            keep_generation: 0,
            kept_file: None,
            presence: None,
            diff: FileDiff::default(),
            old: String::new(),
            new: String::new(),
            page: None,
            top: 0,
            turns: Vec::new(),
            base: None,
            until: None,
            staged: 0,
            staged_tree: None,
            staged_drawn: RefCell::new(None),
            tests: Vec::new(),
            proposal: None,
            stats: HashMap::new(),
            tokens: (Vec::new(), Vec::new()),
            hover: Cell::new(None),
            beside_panel: false,
            title_room: Cell::new(0),
            hunks_drawn: RefCell::new(Vec::new()),
            hunk_spans: RefCell::new(Vec::new()),
            title_drawn: RefCell::new(None),
            lines_drawn: RefCell::new(Vec::new()),
            frame_lines: RefCell::default(),
            frame_ready: RefCell::default(),
            heads_drawn: RefCell::new(Vec::new()),
            ready: RefCell::new(std::collections::HashSet::new()),
            measure: None,
            close_at: Cell::new(u16::MAX),
            list_width: Cell::new(LIST_WIDTH),
            card_width: Cell::new(u16::MAX),
            suggested: RefCell::new(Vec::new()),
            fixed: None,
            discarded: None,
            state_undo: None,
            state_review_with: false,
            waiting: Vec::new(),
            authors: HashMap::new(),
            agent_order: Vec::new(),
            evidence: Vec::new(),
            branches: Vec::new(),
            seen: std::collections::HashSet::new(),
        }
    }
}

impl<K: Copy> View<K> {
    /// Hunk `hunk` of the file shown as the person sees it: what a press on its buttons, and
    /// an answer to what they ask, act on.
    pub fn hunk_seen(&self, hunk: usize) -> Option<HunkSeen> {
        // A state window has neither side's text: its presses name the page's revision
        // instead, from wire 1.49.
        if self.page.is_some() {
            return None;
        }
        let h = self.diff.hunks.get(hunk)?;
        let lines = |text: &str, start: usize, len: usize| -> String {
            text.split_inclusive('\n').skip(start).take(len).collect()
        };
        Some(HunkSeen {
            keep_generation: self.keep_generation,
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

    /// The rows each hunk in `hunks_drawn` took in view, as (its heading's, its last).
    pub fn hunk_spans(&self) -> Vec<(u16, u16)> {
        self.hunk_spans.borrow().clone()
    }

    /// The buttons the last draw put on a proposed change's title.
    pub fn title_drawn(&self) -> Option<TitleRow> {
        self.title_drawn.borrow().clone()
    }

    /// The lines of a page's rows the last draw put on the screen, and the hunks' headers.
    pub fn page_drawn(&self) -> (Vec<PageLine>, Vec<PageHead>) {
        let heads = self.heads_drawn.borrow().clone();
        (self.lines_drawn.borrow().clone(), heads)
    }

    /// Whether a hunk's Keep looks as if it can be pressed. The frame route's always does.
    fn keep_ready(&self, at: KeepAt) -> bool {
        if self.page.is_some() {
            self.ready.borrow().contains(&at)
        } else {
            self.frame_ready
                .borrow()
                .as_ref()
                .is_none_or(|ready| ready.contains(&at.0))
        }
    }

    /// What was staged when Commit was last drawn, or None where it wasn't drawn.
    pub fn staged_drawn(&self) -> Option<String> {
        self.staged_drawn.borrow().clone()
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

    /// Whether what's shown is a change an agent proposes, on the frame route or a page.
    fn proposes(&self) -> bool {
        self.is_proposal() || self.offers(Offers::Accept)
    }

    /// Whether what's shown is only to read: a fixed change, or a past turn's.
    fn only_read(&self) -> bool {
        self.fixed.is_some() || self.until.is_some() || self.offers(Offers::Nothing)
    }

    fn offers(&self, offers: Offers) -> bool {
        self.page.as_ref().is_some_and(|page| page.offers == offers)
    }

    /// What the diff is compared with, as the title row says it beside the file.
    pub fn compared(&self) -> String {
        if let Some(page) = &self.page {
            return page.compared.clone();
        }
        match (&self.fixed, self.base.and_then(|b| self.turns.get(b))) {
            (Some(fixed), _) => fixed.describe(),
            (None, Some(turn)) if self.until.is_some() => {
                format!("in the turn \u{201c}{}\u{201d}", turn.label)
            }
            (None, Some(turn)) => format!("since \u{201c}{}\u{201d}", turn.label),
            (None, None) => "since the last commit".to_string(),
        }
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

    pub fn base_commit(&self) -> Option<String> {
        Some(self.turns.get(self.base?)?.commit.clone())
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

    /// A wider frame can turn a long wrapped line into just one line.
    /// If that leaves the old top off the end, draw and hit from the start.
    fn first_line(&self, len: usize) -> usize {
        if self.top < len { self.top } else { 0 }
    }

    /// The part that scrolls, for Find: where it stands in `area`, how far it's scrolled
    /// and the furthest it goes.
    pub fn scrolling(&self, area: Rect) -> (Rect, usize, usize) {
        let (_, body) = self.layout(area);
        let len = self.stacked(&[]).len();
        (body, self.first_line(len), len.saturating_sub(1))
    }

    pub fn scroll_to(&mut self, top: usize) {
        self.top = top.min(self.stacked(&[]).len().saturating_sub(1));
    }

    pub fn scroll_by(&mut self, delta: isize) {
        let len = self.stacked(&[]).len();
        self.top = self
            .first_line(len)
            .saturating_add_signed(delta)
            .min(len.saturating_sub(1));
    }

    /// The file shown, to read or write; None for one whose name only shows it.
    pub fn absolute_path(&self) -> Option<PathBuf> {
        let change = self.changes.get(self.selected).filter(|c| c.carried)?;
        Some(self.root.join(&change.path))
    }

    /// Whether the change shown is of a file whose name this system can't have: it's listed and
    /// counted, and nothing here reads or changes it.
    pub fn is_unnameable(&self) -> bool {
        (self.changes.get(self.selected)).is_some_and(|change| !change.carried)
    }

    /// Whether a hunk's new text has already reached the index.
    pub fn is_accepted(&self, hunk: usize) -> bool {
        if self.fixed.is_some() {
            return false;
        }
        if let Some(kept) = &self.proposal {
            return kept.get(hunk).copied().unwrap_or(false);
        }
        // A state window is told, never reads the index.
        if let Some(page) = &self.page {
            return page.hunks.get(hunk).is_some_and(|h| h.kept);
        }
        let Some(path) = self.current_path() else {
            return false;
        };
        self.staged_in(hunk, &(self.index)(&self.root, path))
    }

    /// Whether a hunk's new text is in `index`, the file as staged.
    pub fn staged_in(&self, hunk: usize, index: &str) -> bool {
        use cellix_wire::staging::{Kept, Stands};
        if self.empty_presence_changed(index) {
            return false;
        }
        Kept::location(
            self.previous_keep(),
            &self.old,
            &self.new,
            &self.diff.hunks,
            hunk,
            index,
        ) == Stands::Staged
    }

    fn empty_presence_changed(&self, index: &str) -> bool {
        index.is_empty()
            && self.new.is_empty()
            && self.presence.is_some_and(|(disk, staged)| disk != staged)
    }

    /// The kept marks for a whole diff from a single reading of the index.
    pub fn staged_hunks(&self, index: &str) -> Vec<bool> {
        use cellix_wire::staging::{Kept, Stands};
        if self.empty_presence_changed(index) {
            return vec![false; self.diff.hunks.len()];
        }
        Kept::locations(
            self.previous_keep(),
            &self.old,
            &self.new,
            &self.diff.hunks,
            index,
        )
        .into_iter()
        .map(|at| at == Stands::Staged)
        .collect()
    }

    pub fn previous_keep(&self) -> Option<&cellix_wire::staging::Kept> {
        let (file, kept) = self.kept_file.as_ref()?;
        (self.current_path()? == file).then_some(kept)
    }

    /// The list's rows as they're drawn: in a state window, with the files scrolled.
    pub fn list_rows(&self) -> Vec<ListRow> {
        let mut rows = self.all_rows();
        if self.first_file > 0 {
            let files = self.files_in(&rows);
            let past = self.first_file.min(files.len().saturating_sub(1));
            rows.drain(files.start..files.start + past);
        }
        rows
    }

    /// The rows from the first file's to the last's, which scroll under what stands over them.
    fn files_in(&self, rows: &[ListRow]) -> std::ops::Range<usize> {
        let of = |row: &ListRow| {
            matches!(
                row,
                ListRow::File(_)
                    | ListRow::Group(_)
                    | ListRow::BranchGroup(_)
                    | ListRow::BranchFile(..)
            )
        };
        let start = rows.iter().position(of).unwrap_or(0);
        let end = rows.iter().rposition(of).map_or(start, |last| last + 1);
        start..end
    }

    /// For a list `height` rows tall: where the file shown is among the rows that scroll, how
    /// many those are, and how many of them it has room for.
    pub fn files_room(&self, height: u16) -> (usize, usize, usize) {
        let rows = self.all_rows();
        let files = self.files_in(&rows);
        let shown = ListRow::File(self.selected);
        let at = rows[files.clone()].iter().position(|row| *row == shown);
        let room = usize::from(height).saturating_sub(rows.len() - files.len());
        (at.unwrap_or(0), files.len(), room.max(1))
    }

    fn all_rows(&self) -> Vec<ListRow> {
        let mut rows = Vec::new();
        if self.page.is_some() && !self.proposes() && !self.around {
            let heading = match &self.page {
                Some(page) if page.offers == Offers::Nothing => page.heading,
                _ => "CHANGES",
            };
            rows.extend([ListRow::Heading(heading), ListRow::Space]);
            rows.extend((0..self.changes.len()).map(ListRow::File));
            if self.state_review_with {
                rows.extend([ListRow::Space, ListRow::Actions(false, true)]);
            }
            return rows;
        }
        if self.proposes() {
            rows.extend([ListRow::Heading("PROPOSED CHANGE"), ListRow::Space]);
            rows.extend((0..self.changes.len()).map(ListRow::File));
            return rows;
        }
        if self.offers(Offers::Nothing) && !self.around {
            rows.extend([ListRow::Heading("COMPARED"), ListRow::Space]);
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
        let with = self.page.is_none() || self.state_review_with;
        let (commit, review) = (self.staged > 0, !self.changes.is_empty() && with);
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
    pub fn groups(&self) -> Vec<(String, Vec<usize>, bool)> {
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
    pub fn merge_label(&self) -> String {
        match &self.fixed {
            Some(Fixed::Branch(work)) => format!("Merge into {}", work.into),
            _ => String::new(),
        }
    }

    /// Whether Merge and Discard… fit side by side in the list.
    pub fn branch_actions_fit(&self) -> bool {
        let wide = |label: &str| self.cells_of(label).chars().count() as u16;
        let both = wide(&self.merge_label()) + crate::measures::BUTTON_GAP + wide(DISCARD_WORK);
        both + 2 <= self.list_width.get()
    }

    /// The buttons on a row of `BranchActions`, as `action_buttons` places Review's own, each
    /// with whether it's Merge.
    pub fn branch_buttons(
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
    pub fn shared_by(&self) -> Option<&[String]> {
        let path = self.current_path()?;
        let agents = self.authors.get(path)?;
        (agents.len() > 1 && !self.groups().is_empty()).then_some(agents.as_slice())
    }

    /// What Commit says in Review's list: how many files it takes.
    pub fn commit_label(&self) -> String {
        format!("Commit · {} staged", self.staged)
    }

    /// Whether Commit and Review with… fit side by side in the list, a column in from each
    /// of its edges.
    pub fn actions_fit(&self) -> bool {
        let wide = |label: &str| self.cells_of(label).chars().count() as u16;
        let both = wide(&self.commit_label()) + crate::measures::BUTTON_GAP + wide(REVIEW_WITH);
        both + 2 <= self.list_width.get()
    }

    /// The buttons on a row of `Actions` in `list`, as (cells, label, where it starts, whether
    /// it's Commit), each as wide as its words, from the list's text edge.
    pub fn action_buttons(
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

    pub fn side_style<'a>(
        &self,
        side: &Side,
        bg: Rgb,
        tokens: Option<&'a LineTokens<K>>,
        number_fg: Rgb,
        theme: &Theme,
    ) -> SideStyle<'a, K> {
        let moved = side.moved;
        SideStyle {
            colour: self.colour,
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
    pub fn stacked<'a>(&'a self, comments: &'a [Comment]) -> Vec<Stacked<'a>> {
        self.stack(comments, None)
    }

    /// Which of the diff's rows each line of `stacked` comes from, by its place; None for a
    /// line that isn't one of them, as the gap and the end words after the last card.
    pub fn rows_at(&self, comments: &[Comment]) -> Vec<Option<usize>> {
        let mut from = Vec::new();
        self.stack(comments, Some(&mut from));
        from
    }

    fn stack<'a>(
        &'a self,
        comments: &'a [Comment],
        mut from: Option<&mut Vec<Option<usize>>>,
    ) -> Vec<Stacked<'a>> {
        let file = self
            .current_path()
            .map(|p| p.to_string_lossy().into_owned());
        let mut rows = Vec::new();
        // What was discarded last stays in view over the cards until it's undone or another
        // takes its place, so putting it back is a press away, whatever file is shown.
        if (self.discarded.is_some() || self.state_undo.is_some())
            && self.fixed.is_none()
            && !self.is_proposal()
        {
            rows.push(Stacked::Gap);
            rows.push(Stacked::Discarded);
        }
        if self.shared_by().is_some() {
            rows.push(Stacked::Gap);
            rows.push(Stacked::Shared);
        }
        let suggested = self.suggested.borrow();
        // The person's own: one on a line taken out stands under that line, by its old number.
        let said = |rows: &mut Vec<Stacked<'a>>, side: &Side, removed: bool| {
            let here = |c: &&Comment| {
                Some(&c.file) == file.as_ref() && c.line == side.number && c.removed == removed
            };
            rows.extend(comments.iter().filter(here).map(|c| Stacked::Note(&c.text)));
        };
        let note = |rows: &mut Vec<Stacked<'a>>, side: &Side| {
            said(rows, side, false);
            // What an agent suggested there, after the person's own.
            let theirs = |(_, s): &(usize, &Suggested)| {
                Some(&s.file) == file.as_ref() && s.line == side.number
            };
            let found = suggested.iter().enumerate().filter(theirs);
            rows.extend(found.map(|(i, _)| Stacked::Suggested(i)));
        };
        // A state page with no file is explicitly empty, even if its
        // previous row count is still present. A frame can supply rows
        // directly, without a file list.
        let len = match &self.page {
            Some(_) if file.is_none() => 0,
            Some(page) => page.len,
            None => self.diff.rows.len(),
        };
        let mut holes = self.page.as_ref().map(Page::hole_lines);
        for index in 0..len {
            let row = match &self.page {
                Some(page) => page.rows.get(&index),
                None => self.diff.rows.get(index),
            };
            if let Some(from) = from.as_deref_mut() {
                from.resize(rows.len(), None);
            }
            let Some(row) = row else {
                let lines = holes.as_mut().and_then(Iterator::next).unwrap_or(1);
                rows.extend((0..lines).map(|_| Stacked::Hole));
                if let Some(from) = from.as_deref_mut() {
                    from.resize(rows.len(), Some(index));
                }
                continue;
            };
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
                        add_code(&mut rows, side, RowKind::Same, self.card_width.get());
                        note(&mut rows, side);
                    }
                }
                Row::Line { left, right, .. } => {
                    if let Some(side) = left {
                        add_code(&mut rows, side, RowKind::Removed, self.card_width.get());
                        said(&mut rows, side, true);
                    }
                    if let Some(side) = right {
                        add_code(&mut rows, side, RowKind::Added, self.card_width.get());
                        note(&mut rows, side);
                    }
                }
            }
            // Its lines, the notes under it too, are the row's.
            if let Some(from) = from.as_deref_mut() {
                from.resize(rows.len(), Some(index));
            }
        }
        if len > 0 {
            rows.push(Stacked::Gap);
            rows.push(Stacked::End);
        }
        if let Some(from) = from {
            from.resize(rows.len(), None);
        }
        rows
    }

    /// What the row after a file's last change says. Only the working tree's changes can be
    /// committed: a commit, a stash or a comparison just ends.
    pub fn end_words(&self) -> String {
        if self.proposes() {
            return "End of proposed changes.".to_string();
        }
        if let Some(next) = self.changes.get(self.selected + 1) {
            return format!("End of this file. Next: {}", next.path.display());
        }
        // A state window holds this file's page alone: others may have changed.
        if let Some(page) = self.page.as_ref().filter(|_| !self.around) {
            let listed = self.changes.len() > 1;
            return match page.heading {
                "IN THIS COMMIT" if listed => "That's every change in this commit.",
                "IN THIS STASH" if listed => "That's every change in this stash.",
                // What's only to read has all its files here.
                "COMPARED" if page.offers == Offers::Nothing => "That's every difference.",
                _ => "End of this file's changes.",
            }
            .to_string();
        }
        // A turn's review is a comparison of checkpoints: there's nothing on it to commit,
        // and its page has no commit control to point at. The working tree's changes do
        // commit, from the palette's own command, which the page names.
        if self.base.is_some() || self.until.is_some() {
            return "That's every change here.".to_string();
        }
        if self.fixed.is_none()
            && self.staged > 0
            && self.presence.is_some_and(|(disk, staged)| disk == staged)
            && let Some(path) = self.current_path()
            && (self.index)(&self.root, path) == self.new
        {
            return STAGED_WORDS.into();
        }
        // A state window hasn't the files' texts: its page says which changes are kept.
        if let Some(page) = &self.page
            && page.offers == Offers::Keep
            && !page.hunks.is_empty()
            && page.hunks.iter().all(|hunk| hunk.kept)
        {
            return STAGED_WORDS.into();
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
    pub fn hunk_label(&self, hunk: usize) -> String {
        let fallback = format!("Change {}", hunk + 1);
        if let Some(page) = &self.page {
            return page.hunks.get(hunk).map_or(fallback, |h| h.label.clone());
        }
        let Some(h) = self.diff.hunks.get(hunk) else {
            return fallback;
        };
        let lines: Vec<&str> = self.new.lines().collect();
        Self::label_above(h, &lines, fallback)
    }

    /// The labels for a whole reading share one set of line starts.
    pub fn hunk_labels(&self, lines: &[&str]) -> Vec<String> {
        self.diff
            .hunks
            .iter()
            .enumerate()
            .map(|(i, h)| Self::label_above(h, lines, format!("Change {}", i + 1)))
            .collect()
    }

    fn label_above(h: &cellix_wire::review::Hunk, lines: &[&str], fallback: String) -> String {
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

    /// On wide frames, spend spare columns on the directory rather than
    /// hiding it. Preserve at least the diff width at the side-by-side threshold.
    pub fn fit_list(&self, area: Rect, sidebar: u16) {
        let extra = area.w.saturating_sub(MIN_SIDE_BY_SIDE);
        let limit = sidebar.saturating_add(extra).min(40);
        let mut width = sidebar;
        if !self.beside_panel && limit > sidebar {
            for change in self.changes.iter().take(usize::from(area.h)) {
                let name = change.path.to_string_lossy();
                // Two columns on each side, the status letter and its gap.
                let mut need = name.width() + 6;
                if let Some(&(added, removed)) = self.stats.get(&change.path) {
                    for count in [added, removed] {
                        if count > 0 {
                            need += count.ilog10() as usize + 3;
                        }
                    }
                }
                width = width.max(need.min(usize::from(limit)) as u16);
                if width == limit {
                    break;
                }
            }
        }
        self.list_width.set(width);
    }

    /// Where the list and the cards go. The list makes way in a narrow pane, and in a state
    /// window's page with no files to list.
    pub fn layout(&self, area: Rect) -> (Option<Rect>, Rect) {
        let no_files = self.page.is_some() && self.changes.is_empty() && !self.around;
        if area.w < MIN_SIDE_BY_SIDE || self.beside_panel || no_files {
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
    pub fn cells_of(&self, label: &str) -> String {
        match &self.measure {
            Some(measure) => crate::measures::button_cells(label, &**measure),
            None => format!("[{label}]"),
        }
    }

    /// A hunk's two buttons, as (the one that takes it, the one that drops it): Keep and
    /// Discard in the working tree, Accept and Reject on a proposed edit.
    pub fn hunk_words(&self) -> (&'static str, &'static str) {
        if self.proposes() {
            (ACCEPT_HUNK, REJECT_HUNK)
        } else {
            (KEEP_HUNK, DISCARD_HUNK)
        }
    }

    /// The two buttons at the end of a row, as (accept x, reject x).
    pub fn button_spots(&self, body: Rect) -> (u16, u16) {
        let width = |label: &str| self.cells_of(label).chars().count() as u16;
        let (take, drop) = self.hunk_words();
        // As far in from the card's right as its name is from its left.
        let accept = body.right().saturating_sub(width(take) + 2);
        let gap = crate::measures::BUTTON_GAP;
        (accept, accept.saturating_sub(width(drop) + gap))
    }

    /// The body with its width cut to what the title row may use.
    pub fn title_body(&self, body: Rect) -> Rect {
        let width = body.w.saturating_sub(self.title_room.get());
        Rect::new(body.x, body.y, width, body.h)
    }

    pub fn title_hit(&self, body: Rect, x: u16) -> Option<Hit> {
        let body = self.title_body(body);
        if self.proposes() {
            let (accept, reject) = self.button_spots(body);
            let inside = |start, label| {
                (start..start + self.cells_of(label).chars().count() as u16).contains(&x)
            };
            return if inside(accept, ACCEPT_HUNK) {
                Some(Hit::AcceptProposal)
            } else if inside(reject, REJECT_HUNK) {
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

    pub fn hit_cards(
        &self,
        list: bool,
        body: Rect,
        x: u16,
        y: u16,
        comments: &[Comment],
    ) -> Option<Hit> {
        if y == body.y {
            // With a list to pick files from, only the title's × answers.
            return if list && !self.proposes() {
                self.on_close(x).then_some(Hit::Close)
            } else {
                self.title_hit(body, x)
            };
        }
        let row = (y - body.y - 1) as usize;
        let stacked = self.stacked(comments);
        match stacked.get(self.first_line(stacked.len()) + row)? {
            Stacked::Header(_) if self.only_read() => None,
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
            Stacked::Line(side, kind, _) => {
                let file = self.current_path()?.to_string_lossy().into_owned();
                // Only the numbers: a click in the code is someone reading it.
                let in_numbers = x < body.x + NUMBER_WIDTH;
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
            Stacked::Gap | Stacked::Note(_) | Stacked::Shared | Stacked::Hole => None,
        }
    }

    /// Undo at the end of the row over the cards, as its cells and where it starts: as far in
    /// from the card's right as a hunk's buttons are.
    pub fn undo_button(&self, card: Rect) -> (String, u16) {
        let cells = self.cells_of(UNDO_DISCARD);
        let at = card
            .right()
            .saturating_sub(cells.chars().count() as u16 + 2);
        (cells, at)
    }

    /// A suggestion's Keep and Dismiss, as the cells each takes and where it starts, at the
    /// end of its row, two columns apart as buttons side by side are.
    pub fn suggestion_buttons(&self, card: Rect) -> [(String, u16); 2] {
        let (keep, dismiss) = (self.cells_of(KEEP), self.cells_of(DISMISS));
        let end = card.right().saturating_sub(4);
        let at = end.saturating_sub(dismiss.chars().count() as u16);
        let first = at.saturating_sub(keep.chars().count() as u16 + crate::measures::BUTTON_GAP);
        [(keep, first), (dismiss, at)]
    }

    pub fn draw_title(&self, grid: &mut Grid, body: Rect, narrow: bool, theme: &Theme) {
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
        // On a page it's a row under the window's own tab, and no tab itself.
        let dim = if in_cells && self.page.is_none() {
            crate::console::selected(theme.tab, theme.accent)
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
            // Said under this row, where the cards would be (`draw_nothing`).
            return;
        };
        if self.page.is_some() && !self.proposes() {
            // Keep the page position and the comparison visible when the path is long.
            let mut start = body.x + 2;
            let mut room = body.right().saturating_sub(2);
            if self.changes.len() > 1 && body.w >= 18 && (narrow || !self.around) {
                let count = format!("◂ {}/{}", self.selected + 1, self.changes.len());
                start = grid.label(start, y, &count, dim, room).saturating_add(2);
                // Where the strip's own stands, clear of the edge the card's buttons end at; a
                // narrow row keeps the column for its words.
                if body.w >= 48 {
                    room = room.saturating_sub(1);
                }
                grid.label(room, y, "▸", dim, body.right());
                room = room.saturating_sub(1);
            }
            let all = usize::from(room.saturating_sub(start + 2));
            let compared = self.compared();
            let least = columns(&file).min(all / 3);
            let available = all.saturating_sub(least);
            let comparison = if self.changes.len() > 1
                && compared == "since the last commit"
                && available < columns(&compared)
            {
                "since last commit"
            } else {
                &compared
            };
            let compared = cut_to(comparison, available, false);
            let file = cut_to(&file, all.saturating_sub(columns(&compared)), true);
            let parts = [(file.as_str(), strong), (compared.as_str(), dim)];
            self.title_line(grid, (start, y), &parts, room);
            return;
        }
        if self.proposes() {
            let (accept, reject) = self.button_spots(body);
            let primary = Style {
                fg: theme.button_text,
                ..theme.tab
            };
            let quiet = Style {
                fg: theme.text.fg,
                ..theme.tab
            };
            // The title answers the proposal as a whole. Each card answers
            // just its own change. Keep the scope beside the pair even when
            // a long path has to give way.
            let compact = reject.saturating_sub(body.x) < 25;
            let gap = if compact { 1 } else { 2 };
            let start = body.x + gap;
            let right = reject.saturating_sub(gap);
            let room = right.saturating_sub(start);
            let scope = if compact { "File" } else { "Whole file" };
            let scope_width = scope.len() as u16;
            let file_end = if room >= scope_width {
                grid.label_right(right, y, scope, dim, 100);
                right.saturating_sub(scope_width + gap)
            } else {
                right
            };
            let file = cut_to(&file, usize::from(file_end.saturating_sub(start)), true);
            let end = grid.label(start, y, &file, strong, file_end);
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
            let columns =
                |x: u16, label: &str| (x, x + self.cells_of(label).chars().count() as u16);
            let (take, drop) = (columns(accept, "Accept"), columns(reject, "Reject"));
            self.title_drawn.replace(Some((
                y,
                vec![
                    (HunkButton::Take, take.0, take.1),
                    (HunkButton::Drop, drop.0, drop.1),
                ],
            )));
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
        let described = self.compared();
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
    pub fn front_line(&self, grid: &mut Grid, body: Rect, end: f32, theme: &Theme, thick: f32) {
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
    pub fn title_line(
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
    pub fn draw_close(&self, grid: &mut Grid, end: f32, y: u16, theme: &Theme) {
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
    pub fn on_close(&self, x: u16) -> bool {
        let at = self.close_at.get();
        x >= at && x < at.saturating_add(2)
    }

    /// A card's header: its name, and Reject and Accept. `first` is when it's the top row
    /// showing, with no gap above to reach into.
    pub fn draw_hunk_header(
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
    pub fn draw_header_parts(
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
        let end = reject.saturating_sub(1);
        let room = end.saturating_sub(card.x + 2);
        let label = self.hunk_label(hunk);
        let label = match &self.measure {
            Some(measure) => crate::measures::elide(&label, f32::from(room), &**measure),
            None => cut_to(&label, usize::from(room), false),
        };
        grid.label(card.x + 2, y, &label, dim, end);
        // A fixed change, or a past turn's, is only to read.
        if self.only_read() {
            return Vec::new();
        }
        if self.is_accepted(hunk) {
            let done = Style {
                fg: theme.git_added,
                ..theme.text
            };
            let word = if self.proposes() {
                "Accepted"
            } else {
                "Staged"
            };
            grid.label_right(card.right().saturating_sub(2), y, word, done, 90);
            return Vec::new();
        }
        // Keep is what a hunk is there for: the primary, filled with the accent.
        let (take, drop) = self.hunk_words();
        let primary = Style {
            fg: theme.button_text,
            ..theme.text
        };
        let ready = self.keep_ready((hunk, y, accept));
        // A state page checks both actions against the lines read. On
        // frames only Keep and Accept wait for the end of the hunk.
        let quiet = Style {
            fg: if ready || self.page.is_none() {
                theme.text.fg
            } else {
                theme.status.fg
            },
            ..theme.text
        };
        let primary = Style {
            fg: if ready { primary.fg } else { theme.status.fg },
            ..primary
        };
        let accept_fill = if !ready {
            theme.quiet_button(theme.text.bg)
        } else if self.on_button(accept, y, &self.cells_of(take)) {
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
    pub fn draw_discarded(
        &self,
        grid: &mut Grid,
        card: Rect,
        (y, first): (u16, bool),
        theme: &Theme,
    ) {
        let (label, path) = if let Some(last) = &self.state_undo {
            (&last.label, std::borrow::Cow::Borrowed(last.path.as_str()))
        } else if let Some(last) = &self.discarded {
            (&last.label, last.path.to_string_lossy())
        } else {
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
        let words = format!("Discarded \u{201c}{}\u{201d} in {}", label, path);
        self.list_words(
            grid,
            (card.x + 2, y, f32::from(at.saturating_sub(2))),
            &words,
            dim,
        );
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
    pub fn draw_shared(&self, grid: &mut Grid, card: Rect, (y, first): (u16, bool), theme: &Theme) {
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

    pub fn draw_note(&self, grid: &mut Grid, card: Rect, y: u16, text: &str, theme: &Theme) {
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
    pub fn draw_suggested(&self, grid: &mut Grid, card: Rect, y: u16, index: usize, theme: &Theme) {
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
                let text =
                    crate::measures::elide(&suggestion.text, f32::from(stop) - x, &**measure);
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

    /// Why there's nothing to show, and when there will be, by what Review compares with.
    fn nothing(&self) -> (&'static str, String) {
        // Nothing changed here, but an agent's worktree has work: the list has it.
        if (self.page.is_none() || self.around) && !self.branches.is_empty() {
            let work = "An agent's work is in the list";
            return ("No changes in the project", work.into());
        }
        let compared = self.compared();
        let line = if compared.starts_with("since ") {
            format!("Edits {compared} show up here")
        } else if compared.starts_with("in ") {
            format!("Nothing changed {compared}")
        } else {
            compared
        };
        ("No changes to review", line)
    }

    /// Says there's nothing to show where the cards would be: a clear row, a bold line, and a
    /// quiet one that wraps, under the `above` rows that stay whatever file is shown, such as
    /// what was discarded last. A state window's own title row, which says nothing here, is
    /// the clear row.
    fn draw_nothing(&self, grid: &mut Grid, body: Rect, above: usize, theme: &Theme) {
        let (heading, line) = self.nothing();
        let strong = Style {
            bold: true,
            fg: theme.heading,
            ..theme.sidebar
        };
        let quiet = Style {
            fg: theme.status.fg,
            ..theme.sidebar
        };
        let (left, right) = (body.x + 2, body.right().saturating_sub(2));
        let room = f32::from(right.saturating_sub(left));
        let clear = usize::from(above > 0 || self.page.is_none());
        let mut y = usize::from(body.y) + 1 + above + clear;
        for (text, style) in [(heading, strong), (line.as_str(), quiet)] {
            let font = cellix_render::Font {
                bold: style.bold,
                ..cellix_render::Font::default()
            };
            let measure: &dyn cellix_render::Measure = match &self.measure {
                Some(measure) => &**measure,
                None => &cellix_render::CellMeasure,
            };
            for row in crate::wrap::wrap_in(text, room, font, measure) {
                if y >= usize::from(body.bottom()) {
                    return;
                }
                grid.label(left, y as u16, &row, style, right);
                y += 1;
            }
        }
    }

    /// Update the width before finding the scroll anchor and asking for rows.
    pub(crate) fn set_card_width(&self, width: u16) -> bool {
        self.card_width.replace(width) != width
    }

    pub fn draw_cards(&self, grid: &mut Grid, body: Rect, theme: &Theme, comments: &[Comment]) {
        self.set_card_width(body.w);
        let mut from = Vec::new();
        let rows = self.stack(comments, Some(&mut from));
        let mut frame_lines = self.frame_lines.borrow_mut();
        frame_lines.clear();
        let mut hunks = Vec::new();
        let mut spans: Vec<(u16, u16)> = Vec::new();
        // Which row of a page each line is, and which of its lines, the gap over a card aside.
        let mut current: Option<PageLine> = None;
        let mut place = |index: usize| -> Option<PageLine> {
            let row = (*from.get(index)?)?;
            let whole = |i: &usize| {
                // Suggestions and comments can change independently of the file. Only code
                // and headings count towards Keep.
                matches!(rows[*i], Stacked::Header(_) | Stacked::Line(..))
            };
            if body.w < NUMBER_WIDTH + 5 || !whole(&index) {
                return None;
            }
            // Scan a long wrapped row only once per draw. The first visible
            // line can fall anywhere in the row.
            if let Some(part) = &mut current
                && part.row == row
            {
                part.line += 1;
            } else {
                let line = (0..index)
                    .rev()
                    .take_while(|i| from[*i] == Some(row))
                    .filter(whole)
                    .count();
                let rest = (index..rows.len())
                    .take_while(|i| from[*i] == Some(row))
                    .filter(whole)
                    .count();
                current = Some(PageLine {
                    row,
                    line,
                    of: line + rest,
                });
            }
            current
        };
        let (mut lines, mut heads) = (Vec::new(), Vec::new());
        let top = body.y + 1;
        let ground = theme.sidebar.bg;
        let first = self.first_line(rows.len());
        let visible = usize::from(body.bottom().saturating_sub(top));
        for (index, entry) in rows.iter().enumerate().skip(first).take(visible) {
            let y = top + (index - first) as u16;
            let row = Rect::new(body.x, y, body.w, 1);
            let line = place(index);
            if self.page.is_some() {
                lines.extend(line);
            } else if let Some(part) = line {
                frame_lines.push((y, part));
            }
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
                    // As far from the edge as from the start, and with a "…" where it's cut.
                    let end = f32::from(body.right().saturating_sub(2));
                    self.list_words(grid, (body.x + 2, y, end), &self.end_words(), style);
                    continue;
                }
                Stacked::Header(hunk) => {
                    // When a whole card fits, this very frame can show Keep
                    // lit. This is paint only. A press still needs the window's
                    // acknowledgement of all its unobscured lines.
                    if self.page.is_none()
                        && line.is_some()
                        && let Some(ready) = self.frame_ready.borrow_mut().as_mut()
                        && rows[index + 1..(first + visible + 1).min(rows.len())]
                            .iter()
                            .any(|r| matches!(r, Stacked::Gap))
                    {
                        ready.insert(*hunk);
                    }
                    let buttons = self.draw_hunk_header(grid, body, (y, y == top), *hunk, theme);
                    if self.page.is_some()
                        && let Some(PageLine { row, .. }) = line
                    {
                        heads.push(PageHead {
                            hunk: *hunk,
                            row,
                            y,
                            buttons,
                        });
                    } else if let Some(seen) = self.hunk_seen(*hunk) {
                        hunks.push((y, seen, buttons));
                        spans.push((y, y));
                    }
                }
                Stacked::Note(text) => self.draw_note(grid, body, y, text, theme),
                Stacked::Discarded => self.draw_discarded(grid, body, (y, y == top), theme),
                Stacked::Shared => self.draw_shared(grid, body, (y, y == top), theme),
                Stacked::Suggested(index) => self.draw_suggested(grid, body, y, *index, theme),
                Stacked::Hole => grid.fill(row, theme.text),
                Stacked::Line(side, kind, part) => {
                    if let Some((_, last)) = spans.last_mut() {
                        *last = y;
                    }
                    let bg = match kind {
                        RowKind::Removed => theme.removed,
                        RowKind::Added => theme.added,
                        _ => theme.text.bg,
                    };
                    // Readable on the line's own tint: on the added green the gutter's grey
                    // was 3.6 to 1 (the ui-expert, 28 November).
                    let number_fg = crate::theme::readable(theme.gutter.fg, bg, 5.0);
                    let removed = *kind == RowKind::Removed;
                    let tokens = match &self.page {
                        Some(page) if removed => page.tokens.0.get(&side.number),
                        Some(page) => page.tokens.1.get(&side.number),
                        None if removed => self.tokens.0.get(side.number - 1),
                        None => self.tokens.1.get(side.number - 1),
                    };
                    let look = self.side_style(side, bg, tokens, number_fg, theme);
                    draw_fragment(grid, body, y, side, *part, look, theme);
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
        // A missing path alone doesn't mean the cards are empty. Never
        // paint the empty message over a diff or its last line.
        if self.current_path().is_none()
            && rows
                .iter()
                .all(|row| matches!(row, Stacked::Gap | Stacked::Discarded | Stacked::Shared))
        {
            self.draw_nothing(grid, body, rows.len().saturating_sub(first), theme);
        }
        self.hunks_drawn.replace(hunks);
        self.hunk_spans.replace(spans);
        self.lines_drawn.replace(lines);
        self.heads_drawn.replace(heads);
    }

    /// The changed line at a place in the diff, as what undoing it takes, with its line number.
    pub fn changed_line_at(
        &self,
        area: Rect,
        y: u16,
        comments: &[Comment],
    ) -> Option<(LineUndo, usize, String)> {
        let (_, body) = self.layout(area);
        let row = y.checked_sub(body.y + 1)? as usize;
        let stacked = self.stacked(comments);
        let index = self.first_line(stacked.len()) + row;
        match stacked.get(index)? {
            Stacked::Line(side, RowKind::Added, _) => {
                let undo = LineUndo::Added(side.number - 1);
                Some((undo, side.number, side.text.trim().to_string()))
            }
            Stacked::Line(side, RowKind::Removed, _) => {
                // Back before the next line the new text has, or at its end.
                let next_new = stacked[index + 1..].iter().find_map(|s| match s {
                    Stacked::Line(side, RowKind::Added | RowKind::Same, _) => Some(side.number - 1),
                    Stacked::Header(_) => Some(usize::MAX),
                    _ => None,
                });
                let at = match next_new {
                    Some(usize::MAX) | None => match &self.page {
                        Some(page) => page.new_lines,
                        None => self.new.lines().count(),
                    },
                    Some(at) => at,
                };
                let undo = LineUndo::Removed {
                    old: side.number - 1,
                    at,
                };
                Some((undo, side.number, side.text.trim().to_string()))
            }
            _ => None,
        }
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
    pub fn list_width(&self, text: &str, size: u8) -> f32 {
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
    pub fn list_words(
        &self,
        grid: &mut Grid,
        (x, y, end): (u16, u16, f32),
        text: &str,
        style: Style,
    ) {
        let room = end - f32::from(x);
        let shown = match &self.measure {
            Some(measure) => crate::measures::elide(text, room, &**measure),
            None => crate::measures::elide(text, room.floor(), &cellix_render::CellMeasure),
        };
        let stop = end.ceil() as u16;
        grid.label_at(f32::from(x), x, y, &shown, style, stop, 100);
    }

    pub fn draw_list_row(&self, grid: &mut Grid, list: Rect, y: u16, row: &ListRow, theme: &Theme) {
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
                let words = format!("{} \u{b7} {}", name_from(&turn.text), turn.agent);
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
                    if is_commit {
                        self.staged_drawn.replace(self.staged_tree.clone());
                    }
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
                // The counts are by path, and a file that is called this has its own.
                let stats = self.stats.get(&change.path).copied();
                let stats = stats.filter(|_| change.carried);
                self.file_row(grid, (list, y), change, stats, style, theme);
            }
        }
    }

    /// A changed file's row in the list: its name, the lines it added and took out where
    /// they're known, and the letter Source Control shows for it.
    pub fn file_row(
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
        if !change.carried {
            // Greyed, with why beside it, as Source Control has it.
            let quiet = Style {
                fg: theme.gutter.fg,
                ..style
            };
            let named = format!("{name}  {UNNAMEABLE}");
            // This row has no status letter. Give its space to the explanation.
            self.list_words(grid, (list.x + 2, y, f32::from(right)), &named, quiet);
            return;
        }
        // Long paths give way from the left so the filename stays readable.
        // Measure the suffix with the ellipsis, including any kerning.
        let room = end.saturating_sub(list.x + 2);
        let shown = match self.measure.as_ref().filter(|m| !m.in_cells()) {
            None => cut_to(&name, usize::from(room), true),
            Some(measure) => {
                let font = cellix_render::Font {
                    bold: style.bold,
                    ..Default::default()
                };
                crate::measures::clip_path(&name, f32::from(room), font, &**measure)
            }
        };
        grid.label(list.x + 2, y, &shown, style, end);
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
    pub fn on_button(&self, x: u16, y: u16, cells: &str) -> bool {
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
        self.hunk_spans.borrow_mut().clear();
        self.title_drawn.replace(None);
        self.lines_drawn.borrow_mut().clear();
        self.frame_lines.borrow_mut().clear();
        self.heads_drawn.borrow_mut().clear();
        self.staged_drawn.replace(None);
        grid.fill(area, theme.sidebar);
        let (list, body) = self.layout(area);
        if let Some(list) = list {
            // The strip's row over the list, with the line the editor's tab strip has under
            // it, at the same height.
            grid.fill(Rect::new(list.x, list.y, list.w, 1), theme.tab);
            // A state window's page has its tab row's line just above.
            if self.page.is_none() {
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
            }
            for (i, row) in self.list_rows().iter().enumerate() {
                let y = list.y + i as u16;
                if y >= list.bottom() {
                    break;
                }
                self.draw_list_row(grid, list, y, row, theme);
            }
        }
        self.draw_title(grid, body, list.is_none(), theme);
        if self.is_unnameable() {
            let quiet = Style {
                fg: theme.gutter.fg,
                ..theme.sidebar
            };
            grid.label(body.x + 2, body.y + 2, UNNAMEABLE, quiet, body.right());
            return;
        }
        self.draw_cards(grid, body, theme, comments);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn review_keeps_the_filename_and_status_on_a_long_row() {
        let theme = Theme::default();
        let view = View::new(
            PathBuf::from("/nowhere"),
            |theme: &Theme, _: u8| theme.accent,
            |_, _| String::new(),
        );
        let mut grid = Grid::new(23, 1, theme.sidebar);
        let change = Change {
            path: "samples/paper/figures/loss.png".into(),
            status: '?',
            carried: true,
        };
        view.file_row(
            &mut grid,
            (Rect::new(0, 0, 23, 1), 0),
            &change,
            None,
            theme.sidebar,
            &theme,
        );
        let row = grid.row_text(0);
        assert!(
            row.trim_start().starts_with('…')
                && row.contains("loss.png")
                && row.trim_end().ends_with('U'),
            "{row}"
        );
    }

    /// A comment on a line taken out is under that line, one on the line that took its place
    /// under that, and a press on a line's first letter is on its code, not its number.
    #[test]
    fn a_note_on_a_line_taken_out_stands_under_it_and_only_numbers_take_one() {
        let colour = |theme: &Theme, _: u8| theme.accent;
        let mut view = View::new(PathBuf::from("/nowhere"), colour, |_, _| String::new());
        view.changes = vec![Change {
            path: "a.rs".into(),
            status: 'M',
            carried: false,
        }];
        let side = |text: &str| {
            Some(Side {
                number: 1,
                text: text.to_string(),
                changed: Vec::new(),
                moved: false,
            })
        };
        view.diff.rows = vec![
            Row::Header(0),
            Row::Line {
                left: side("was so"),
                right: side("is so"),
                kind: RowKind::Changed,
            },
        ];
        let note = |removed, text: &str| Comment {
            file: "a.rs".into(),
            line: 1,
            removed,
            text: text.into(),
            ..Comment::default()
        };
        let notes = [note(true, "Why go?"), note(false, "Why come?")];
        let theme = Theme::default();
        let body = Rect::new(0, 0, 60, 12);
        let mut grid = Grid::new(60, 12, theme.sidebar);
        view.draw_cards(&mut grid, body, &theme, &notes);
        let at = |words: &str| {
            let row = (0..12).find(|y| grid.row_text(*y).contains(words));
            row.unwrap_or_else(|| panic!("no {words}:\n{}", grid.text()))
        };
        assert_eq!(at("Why go?"), at("was so") + 1, "{}", grid.text());
        assert_eq!(at("Why come?"), at("is so") + 1, "{}", grid.text());
        let y = at("is so");
        let row = grid.row_text(y);
        let x = row[..row.find("is so").unwrap()].chars().count() as u16;
        let hit = |x| view.hit_cards(false, body, x, y, &notes);
        assert!(matches!(hit(x), Some(Hit::Text(_, 1))), "{:?}", hit(x));
        assert!(matches!(hit(x - 1), Some(Hit::Line(_, 1, _, false))));
    }

    /// What the row after the last change says ends with a "…" where the pane is too narrow for
    /// it, clear of the edge: it was cut through a word (#333).
    #[test]
    fn reviews_last_words_end_with_an_ellipsis_where_theyre_cut() {
        let colour = |theme: &Theme, _: u8| theme.accent;
        let mut view = View::new(PathBuf::from("/nowhere"), colour, |_, _| String::new());
        let side = Side {
            number: 1,
            text: "one".to_string(),
            changed: Vec::new(),
            moved: false,
        };
        view.diff.rows = vec![Row::Line {
            left: Some(side.clone()),
            right: Some(side),
            kind: RowKind::Same,
        }];
        let theme = Theme::default();
        let shown = |w: u16| {
            let mut grid = Grid::new(w, 6, theme.sidebar);
            view.draw_cards(&mut grid, Rect::new(0, 0, w, 6), &theme, &[]);
            let rows: Vec<String> = (0..6).map(|y| grid.row_text(y)).collect();
            let row = rows.iter().find(|row| row.contains("That's every"));
            row.unwrap_or_else(|| panic!("{rows:?}")).clone()
        };
        let whole = view.end_words();
        assert!(shown(120).contains(&whole));
        let cut = shown(50);
        assert!(cut.trim_end().ends_with('…'), "{cut}");
        assert!(cut.trim_end().chars().count() <= 48, "{cut}");
    }

    /// A cut is never wider than its room, as the grid measures it, whatever letters it's of,
    /// and cuts no letter in two (codex-review on f0a1f1907, 22).
    #[test]
    fn a_cut_fits_its_room_in_whole_letters() {
        let family = "\u{1f468}\u{200d}\u{1f469}\u{200d}\u{1f467}";
        for letter in [
            "a",
            "#\u{fe0f}",
            "\u{1f1eb}\u{1f1f7}",
            family,
            "e\u{301}",
            "\u{6f22}",
        ] {
            let text = letter.repeat(40);
            for (room, tail) in (0..50).flat_map(|room| [(room, false), (room, true)]) {
                let cut = cut_to(&text, room, tail);
                assert!(columns(&cut) <= room, "{letter:?} in {room}: {cut:?}");
                let kept = cut.replace('\u{2026}', "");
                assert_eq!(
                    kept.replace(letter, ""),
                    "",
                    "{letter:?} in {room}: {cut:?}"
                );
                let least = room.saturating_sub(1).min(columns(&text)) / 2 * 2;
                assert!(room < 3 || columns(&cut) >= least, "{room}: {cut:?}");
            }
        }
    }

    /// A client draws Review from what it was given, with no repository: an agent's proposed
    /// change to a file shows the file, its lines and the buttons that answer it, and a press
    /// on Accept lands on it.
    #[test]
    fn review_draws_a_proposed_change_without_a_repository() {
        let colour = |theme: &Theme, _: u8| theme.accent;
        let mut view = View::new(PathBuf::from("/nowhere"), colour, |_, _| String::new());
        let (old, new) = ("let a = 1;\nlet b = 2;\n", "let a = 1;\nlet b = 3;\n");
        view.changes = vec![Change {
            path: PathBuf::from("src/a.rs"),
            status: 'M',
            carried: true,
        }];
        view.old = old.to_string();
        view.new = new.to_string();
        view.diff = FileDiff {
            rows: vec![
                Row::Header(0),
                Row::Line {
                    left: Some(Side {
                        number: 2,
                        text: "let b = 2;".to_string(),
                        changed: vec![(8, 9)],
                        moved: false,
                    }),
                    right: Some(Side {
                        number: 2,
                        text: "let b = 3;".to_string(),
                        changed: vec![(8, 9)],
                        moved: false,
                    }),
                    kind: RowKind::Changed,
                },
            ],
            hunks: vec![cellix_wire::review::Hunk {
                old_start: 0,
                old_len: 2,
                new_start: 0,
                new_len: 2,
            }],
        };
        view.proposal = Some(vec![false; view.diff.hunks.len()]);
        let area = Rect::new(0, 0, 100, 20);
        let mut grid = Grid::new(100, 20, Style::default());
        view.draw(&mut grid, area, None, &Theme::default(), &[]);
        let text = grid.text();
        for words in ["a.rs", "let b = 3;", "let b = 2;", ACCEPT_HUNK, REJECT_HUNK] {
            assert!(text.contains(words), "{words:?} not on screen:\n{text}");
        }
        let (y, row) = (text.lines().enumerate())
            .find(|(_, row)| row.contains(ACCEPT_HUNK))
            .unwrap();
        let x = row[..row.find(ACCEPT_HUNK).unwrap()].chars().count() as u16;
        let pressed = view.hit(area, x + 1, y as u16, &[]);
        assert_eq!(pressed, Some(Hit::AcceptProposal), "{text}");
    }

    fn side(number: usize, text: &str) -> Side {
        Side {
            number,
            text: text.to_string(),
            changed: Vec::new(),
            moved: false,
        }
    }

    /// A file with two changes, shown against the tree as the frame route has it: both texts,
    /// the diff and each side's tokens.
    fn framed() -> View<u8> {
        let colour = |theme: &Theme, kind: u8| {
            if kind == 1 {
                theme.accent
            } else {
                theme.text.fg
            }
        };
        let mut view = View::new(PathBuf::from("/nowhere"), colour, |_, _| String::new());
        view.changes = vec![Change {
            path: PathBuf::from("src/a.rs"),
            status: 'M',
            carried: true,
        }];
        view.old = "fn a() {\n    one();\n}\nfn b() {\n    two();\n}\n".to_string();
        view.new = "fn a() {\n    uno();\n}\nfn b() {\n    two();\n    three();\n}\n".to_string();
        view.diff = FileDiff {
            rows: vec![
                Row::Header(0),
                Row::Line {
                    left: Some(side(2, "    one();")),
                    right: Some(side(2, "    uno();")),
                    kind: RowKind::Changed,
                },
                Row::Header(1),
                Row::Line {
                    left: Some(side(5, "    two();")),
                    right: Some(side(5, "    two();")),
                    kind: RowKind::Same,
                },
                Row::Line {
                    left: None,
                    right: Some(side(6, "    three();")),
                    kind: RowKind::Added,
                },
            ],
            hunks: vec![
                cellix_wire::review::Hunk {
                    old_start: 1,
                    old_len: 1,
                    new_start: 1,
                    new_len: 1,
                },
                cellix_wire::review::Hunk {
                    old_start: 4,
                    old_len: 1,
                    new_start: 4,
                    new_len: 2,
                },
            ],
        };
        let lines = |text: &str| -> Vec<LineTokens<u8>> {
            text.lines().map(|l| vec![(0, l.len().min(6), 1)]).collect()
        };
        view.tokens = (lines(&view.old), lines(&view.new));
        view
    }

    /// The same diff as a state window holds it: rows by place, the hunks' labels and kept
    /// flags from the page's head, tokens by line number, and no text.
    fn paged(framed: &View<u8>, missing: &[usize]) -> View<u8> {
        let mut view = View::new(PathBuf::from("/nowhere"), framed.colour, |_, _| {
            panic!("a state window never reads git's index")
        });
        view.changes = framed.changes.clone();
        let by_number = |tokens: &[LineTokens<u8>]| -> HashMap<usize, LineTokens<u8>> {
            (tokens.iter().enumerate())
                .map(|(i, t)| (i + 1, t.clone()))
                .collect()
        };
        view.page = Some(Page {
            heading: "COMPARED",
            compared: framed.compared(),
            offers: Offers::Keep,
            len: framed.diff.rows.len(),
            rows: (framed.diff.rows.iter().cloned().enumerate())
                .filter(|(i, _)| !missing.contains(i))
                .collect(),
            hunks: (0..framed.diff.hunks.len())
                .map(|h| cellix_wire::review::HunkHead {
                    hunk: framed.diff.hunks[h],
                    label: framed.hunk_label(h),
                    kept: false,
                })
                .collect(),
            new_lines: framed.new.lines().count(),
            // Without the gap over each hunk's header.
            drawn: (framed.diff.rows.iter().map(row_lines).sum::<usize>())
                - framed.diff.hunks.len(),
            tokens: (by_number(&framed.tokens.0), by_number(&framed.tokens.1)),
        });
        view
    }

    #[test]
    fn both_reviews_wrap_tabs_and_graphemes_and_keep_the_original_line_and_colours() {
        let mut frame = framed();
        // 34 columns for code in a 40 column card. A tab is four cells
        // and the double-width character won't fit in the one left.
        let code = format!("{}\t界e\u{301} end", "x".repeat(29));
        let Row::Line {
            right: Some(side), ..
        } = &mut frame.diff.rows[1]
        else {
            panic!()
        };
        side.text = code.clone();
        side.changed = vec![(30, 33)];
        frame.tokens.1[1] = vec![(30, 33, 1)];
        let page = paged(&frame, &[]);
        for view in [&frame, &page] {
            let grid = drawn(view, 40);
            let text = grid.text();
            let y = text
                .lines()
                .position(|l| l.contains("界e\u{301} end"))
                .unwrap_or_else(|| panic!("{text}")) as u16;
            let x = NUMBER_WIDTH;
            assert_eq!(grid.cell(x, y).symbol.as_str(), "界");
            assert_eq!(grid.cell(x + 2, y).symbol.as_str(), "e\u{301}");
            for col in x..x + 3 {
                let style = grid.cell(col, y).style;
                assert_eq!(style.fg, Theme::default().accent);
                assert_eq!(style.bg, Theme::default().added_word);
            }
            assert_eq!(grid.cell(x + 3, y).style.bg, Theme::default().added);
            assert!(
                matches!(view.hit(Rect::new(0,0,40,16),1,y,&[]),Some(Hit::Line(_,2,line,false)) if line==code)
            );
            let wider = drawn(view, 80).text();
            assert!(
                wider.lines().any(|l| l.contains("xxxx    界e\u{301} end")),
                "{wider}"
            );
        }
    }

    #[test]
    fn widening_a_scrolled_review_keeps_the_cards_and_hits_together() {
        let mut frame = framed();
        let Row::Line {
            right: Some(side), ..
        } = &mut frame.diff.rows[1]
        else {
            panic!()
        };
        side.text = "long ".repeat(200);
        drawn(&frame, 40);
        frame.scroll_to(26);
        assert_eq!(frame.top, 26);
        let grid = drawn(&frame, 180);
        let y = grid
            .text()
            .lines()
            .position(|l| l.contains("long long"))
            .unwrap() as u16;
        let area = Rect::new(0, 0, 180, 16);
        let left = frame.layout(area).1.x;
        assert!(matches!(
            frame.hit(area, left + 1, y, &[]),
            Some(Hit::Line(_, 2, _, false))
        ));
        assert_eq!(frame.scrolling(area).1, 0);
        frame.scroll_by(1);
        assert_eq!(frame.top, 1);
    }

    fn drawn(view: &View<u8>, width: u16) -> Grid {
        drawn_to(view, width, 16)
    }

    fn drawn_to(view: &View<u8>, width: u16, rows: u16) -> Grid {
        let area = Rect::new(0, 0, width, rows);
        let mut grid = Grid::new(width, rows, Style::default());
        view.draw(&mut grid, area, None, &Theme::default(), &[]);
        grid
    }

    /// #134: rows arrive unwrapped, and a window draws them as the frame route does, at both
    /// widths; a row that hasn't come is an empty line of its card, not a row of another.
    #[test]
    fn a_page_of_rows_draws_as_the_frame_routes_diff_and_a_hole_as_an_empty_line() {
        let framed = framed();
        for width in [40, 88] {
            let page = paged(&framed, &[]);
            // As once the person has read it: its Keep can be pressed, as a frame's always can.
            drawn(&page, width);
            let heads = page.page_drawn().1;
            page.ready
                .replace(heads.iter().filter_map(PageHead::keep).collect());
            let whole = drawn(&framed, width).text();
            let at = |text: &str, words: &str| text.lines().position(|l| l.contains(words));
            // Up to the end words, which a window says of its one file alone.
            let end = at(&whole, "every change").expect("the end words") as u16;
            // Under the title row, which in a window always says what it's compared with.
            let cards = |view: &View<u8>| {
                let grid = drawn_to(view, width, end);
                let cell = |x, y| grid.cell(x, y).clone();
                (1..end)
                    .map(|y| (0..width).map(|x| cell(x, y)).collect::<Vec<_>>())
                    .collect::<Vec<_>>()
            };
            assert_eq!(cards(&page), cards(&framed), "at {width} columns");
            let title = drawn(&page, width).text();
            let title = title.lines().next().unwrap_or_default();
            assert!(title.contains("src/a.rs"), "{title}");
            assert!(title.contains("since the last commit"), "{title}");
            let holed = paged(&framed, &[4]);
            let text = drawn(&holed, width).text();
            assert!(!text.contains("three();"), "{text}");
            assert_eq!(at(&text, "two();"), at(&whole, "two();"), "{text}");
            // It holds one file of what may be many: it speaks for that one only, and gives
            // no advice on committing (codex-review on #134's first slice, 2).
            assert!(!text.contains("every change"), "{text}");
            assert!(!text.contains("Commit"), "{text}");
            assert_eq!(
                at(&text, "End of this file's changes."),
                Some(usize::from(end)),
                "the card keeps its height"
            );
            let hole = at(&whole, "three();").unwrap();
            let line = text.lines().nth(hole).unwrap();
            assert!(
                line.trim().is_empty(),
                "an empty line where the row goes: {line:?}"
            );
        }
    }
}
