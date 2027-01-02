//! The state route (wire 1.13): a window that draws its own grid is sent the workspace's
//! data, not frames. The server says `StateStart` once both sides agreed on a version, then
//! a `Snapshot` and `Delta`s in order; the client says what it wants to see with `Watch`,
//! what the person did with `Act`, and which batch it has applied with `Applied`.
//! See `docs/plans/client-drawing.md` §3 and §7.
//!
//! Every enum here ends in an `Unknown` arm that takes whatever a newer peer sent, with its
//! data, so a batch with something new in it still reads and the replica can ask for a
//! snapshot instead of dropping the batch unseen.

use serde::{Deserialize, Serialize};

use crate::{Key, Mods, MouseKind};

pub mod program;

/// The state version this side reads and writes.
pub const VERSION: u16 = 1;

/// An object's identity for the server's lifetime. Never an index into a list.
pub type ObjectId = u64;

/// The shell's identity: there is one per workspace.
pub const SHELL: ObjectId = 1;

/// The workspace folder's identity in the tree (1.16). Its subfolders are numbered as
/// documents are, from the same count.
pub const TREE: ObjectId = 2;

/// Compass's identity (1.32): there is one per server, and its presses are acts on it.
pub const COMPASS: ObjectId = 3;

/// The Settings page's identity (1.37): one a window, while it's open there, and its presses
/// are acts on it.
pub const SETTINGS: ObjectId = 4;

/// Reserved for the review's page (0.41): nothing uses it yet.
pub const REVIEW: ObjectId = 5;

/// The project's comment threads (1.64).
pub const COMMENTS: ObjectId = 6;

/// Project setup or Manage harness in this window.
pub const SETUP: ObjectId = 7;
pub const SETUP_SINCE: u16 = 50;

/// The first a document or a tree's folder is numbered from: those below it are the fixed
/// ones above, and the room left for more.
pub const FIRST_DOCUMENT: ObjectId = 16;

/// Every fixed identity, which a test keeps distinct and below `FIRST_DOCUMENT`.
pub const FIXED: [ObjectId; 7] = [SHELL, TREE, COMPASS, SETTINGS, REVIEW, COMMENTS, SETUP];
/// The first minor whose shell carries the view's key bindings.
pub const BINDINGS_MINOR: u16 = 38;
/// The first minor whose shell counts the workspace's problems.
pub const PROBLEMS_MINOR: u16 = 42;
/// The first minor whose window is sent Review's diff pages (#134). A window before it is
/// sent none.
pub const REVIEW_SINCE: u16 = 49;
/// Review can select a file from its own list.
pub const REVIEW_FILES_SINCE: u16 = 51;
/// Keep on a diff page, naming the header actually presented.
pub const REVIEW_PRESS_SINCE: u16 = 52;
/// A window can ask to discard a hunk and answer only its own question.
pub const REVIEW_DISCARD_SINCE: u16 = 53;
/// The window can accept or reject a proposed hunk.
pub const REVIEW_DECIDE_SINCE: u16 = 54;
/// The first window that can bring a program forward on `Change::Opened`.
pub const OPEN_PROGRAM_SINCE: u16 = 49;
/// A program's ID and the exact action that opened it.
pub const LAUNCHED_SINCE: u16 = 55;
/// A window that takes `Change::Brought`.
pub const BROUGHT_SINCE: u16 = 107;
/// A window that marks lines changed since the last commit, and colours brackets by depth.
pub const MARGIN_SINCE: u16 = 107;
/// The pending plan and the window's answer to that exact request.
pub const PLAN_SINCE: u16 = 56;
/// The window can subscribe to its own Ports list.
pub const PORTS_SINCE: u16 = 57;
/// Offer destinations for a plan to this window only.
pub const PLAN_MACHINE_SINCE: u16 = 58;

/// The first minor whose commands on a document carry the window's selection (`CommandAt`).
pub const COMMAND_AT_SINCE: u16 = 107;

/// Answer F8 in the document this window is watching.
pub const STEP_PROBLEM_SINCE: u16 = 59;
/// The first minor whose server finds in a program with the file's switches (`Action::Search`),
/// and again as it prints.
pub const PROGRAM_SEARCH_SINCE: u16 = 107;
/// Tagged language-server definitions from this window's caret.
pub const DEFINITION_SINCE: u16 = 60;
/// Tagged results of a window's own workspace search.
pub const PROJECT_SEARCH_SINCE: u16 = 61;
/// Multiple selections in the requesting window only.
pub const CARETS_SINCE: u16 = 62;
/// Track Changes follows the document, not a particular tab (1.63).
pub const TRACKING_SINCE: u16 = 63;
/// Review with an installed agent in the window that asked.
pub const REVIEW_WITH_SINCE: u16 = 86;
/// New Worktree with the checkout and enabled agents held by the workspace.
pub const WORKTREE_SINCE: u16 = 87;
/// Distinguish typed letters from pastes and other edits.
pub const TYPING_SINCE: u16 = 88;
/// A tab carries the facts the status bar reads of the file.
pub const FACTS_MINOR: u16 = 89;
/// The window can draw severity and problem underlines on watched lines.
pub const DIAGNOSTICS_MINOR: u16 = 90;
/// Server-side file search and window-local Quick Open (1.91).
pub const QUICK_SINCE: u16 = 91;

/// A menu of what the side pane can start (1.92). Only the workspace
/// sees runner commands, the contents of roles and launch parameters.
pub const STARTERS_SINCE: u16 = 92;

pub const PROJECT_TASKS_SINCE: u16 = 93;

pub const RECENT_SINCE: u16 = 94;
pub const TODOS_SINCE: u16 = 95;
pub const TODO_DIALOG_SINCE: u16 = 96;
/// Discussion links and picker dialogs that outlive a list subscription.
pub const TODO_LINKS_SINCE: u16 = 97;
pub const TODO_GIVE_SINCE: u16 = 98;
pub const OUTLINE_SINCE: u16 = 99;
/// Number of active tasks for the views rail, independently of the list.
pub const TODO_BADGE_SINCE: u16 = 100;
/// A watched program can be an ACP conversation instead of a terminal.
pub const ACP_CONVERSATION_SINCE: u16 = 101;
/// Commands on an ACP tab refer to the agent instance seen in that window.
pub const ACP_CONTROLS_SINCE: u16 = 102;
pub const ACP_PERMISSION_SINCE: u16 = 103;
pub const ACP_EDITS_SINCE: u16 = 104;
pub const ACP_CHECKPOINT_SINCE: u16 = 105;
pub const DROP_FILE_SINCE: u16 = 106;

/// Lines count from zero. For included files the server retains both
/// the path and the line, so a client only chooses from offered headings.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OutlineRow {
    pub title: String,
    pub level: u8,
    pub line: Option<u32>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OutlineList {
    pub id: ObjectId,
    pub serial: u64,
    pub rows: Vec<OutlineRow>,
}

/// Choose from one window's previous offer. Paths stay with the server.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum RecentPress {
    List,
    Pick { serial: u64, index: u32 },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecentList {
    pub serial: u64,
    pub rows: Vec<RecentRow>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecentRow {
    pub label: String,
    pub folder: bool,
}

/// Launch only a workspace task, never command text supplied by a client.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum TaskPress {
    List,
    Build,
    Rerun,
    Pick { serial: u64, index: u32 },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskList {
    pub serial: u64,
    pub builds: bool,
    pub rows: Vec<TaskRow>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum TaskRow {
    Header(String),
    Command {
        label: String,
        aside: String,
        default_build: bool,
    },
}

/// The direct launch commands hidden by settings. Keep the names and
/// command lines of custom runners out of the shell snapshot.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DisabledStarters {
    pub claude: bool,
    pub codex: bool,
    pub gemini: bool,
}
impl DisabledStarters {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum StarterKind {
    Terminal,
    Agent(String),
    Role(Option<String>),
    ReviewWaiting,
    Worktree,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Starter {
    pub kind: StarterKind,
    pub name: String,
    pub detail: Option<String>,
    pub available: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Starters {
    pub serial: u64,
    pub rows: Vec<Starter>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum StartPress {
    List,
    Pick { serial: u64, index: u32 },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Quick {
    /// Start a search, or refine it while the same walk continues.
    Search {
        here: Option<ObjectId>,
        text: String,
        pasted: bool,
    },
    More {
        search: u64,
        from: u32,
    },
    Pick {
        search: u64,
        token: u32,
    },
    Close,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum QuickRow {
    Gap,
    Recent,
    Files,
    File {
        token: u32,
        label: String,
    },
    Line {
        token: u32,
        label: String,
    },
    Symbol {
        token: u32,
        name: String,
        kind: u64,
        detail: String,
        far: Option<String>,
        /// The current file's zero-based row and word, in characters, for a preview.
        preview: Option<(u32, u32, u32)>,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuickList {
    /// Serial of the search whose result is shown.
    pub search: u64,
    pub from: u32,
    pub rows: Vec<QuickRow>,
    pub more: bool,
    pub walking: bool,
    pub status: Option<String>,
    pub query: String,
    pub needle: String,
    pub place: Option<String>,
}

/// A diagnostic's position in characters, without its message. Lower severity
/// numbers take precedence in the gutter, as in the language server protocol.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct ProblemMark {
    pub line: u32,
    pub column: u32,
    pub severity: u8,
}

/// Lines `first..first + lines` that differ from the last commit in one way (1.107).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct EditedLines {
    pub first: u32,
    pub lines: u32,
    pub how: Edited,
}

/// A region of code that folds (1.107): line `start` stays, and `start + 1..=end` hide.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Fold {
    pub start: u32,
    pub end: u32,
    /// Its last line is only the bracket that closes it.
    pub closed: bool,
    /// Stands for what the first line says, so a fold is known again where that line moves.
    pub key: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Edited {
    Added,
    Modified,
    /// Lines were removed just above this one.
    DeletedAbove,
    #[serde(other)]
    Unknown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum CaretsFrom {
    /// Byte positions in the revision of the action.
    Selection { anchor: u64, head: u64 },
    /// A fast typist can continue a selection before its reply arrives.
    After(u64),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum CaretStep {
    /// Set explicitly so a late toggle cannot reverse another window (1.63).
    Track(bool),
    StepChange {
        forward: bool,
    },
    SettleChange {
        accept: bool,
        all: bool,
    },
    Next,
    All,
    Above,
    Below,
    Insert(String),
    Clipboard {
        cut: bool,
    },
    Delete {
        forward: bool,
    },
    Move {
        key: crate::Key,
        ctrl: bool,
        extend: bool,
    },
    /// Enter at each caret, which keeps its line's indent and opens a pair of brackets
    /// (1.107): `Insert` puts in the line's end alone.
    Newline,
}

/// First server that takes `Action::Marked`.
pub const MARKED_SINCE: u16 = 107;

/// First server that takes `CaretStep::Newline`.
pub const NEWLINE_SINCE: u16 = 107;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Carets {
    pub id: ObjectId,
    pub serial: u64,
    pub revision: u64,
    pub primary: u32,
    /// Anchor to head, sorted in document order. Columns count characters.
    pub spans: Vec<Match>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectQuery {
    pub text: String,
    pub case: bool,
    pub whole: bool,
    pub regex: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectMatch {
    /// Relative to the server's workspace. Columns count characters.
    pub path: String,
    pub line: u32,
    pub column: u32,
    pub len: u32,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectResults {
    pub serial: u64,
    pub hits: Vec<ProjectMatch>,
    pub limited: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Definition {
    pub path: String,
    pub line: u32,
    pub column: u32,
    /// The server's default position encoding unless it chose UTF-32.
    pub utf16: bool,
}

/// The server's choice of the state route, after Welcome. Binds what follows to its runtime
/// and view; a new epoch means everything held before is gone.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Start {
    pub version: u16,
    pub epoch: u64,
    /// The kinds of object the server can send, as `Object`'s arms are named.
    pub kinds: Vec<String>,
    /// The server's minor version (1.33), so the window sends only what it reads; 0 from a
    /// server before 1.33.
    #[serde(default, skip_serializing_if = "is_zero16")]
    pub minor: u16,
}

fn is_zero(n: &u64) -> bool {
    *n == 0
}

fn is_zero16(n: &u16) -> bool {
    *n == 0
}

fn no_problems(problems: &(u32, u32)) -> bool {
    *problems == (0, 0)
}

fn is_false(b: &bool) -> bool {
    !*b
}

/// Where each line break in `text` ends, as the server's text (ropey) counts them: `\n`,
/// `\r\n` as one, a lone `\r`, and VT, FF, NEL, LS and PS. Both sides count lines this way.
pub fn break_ends(text: &str) -> impl Iterator<Item = usize> + '_ {
    let bytes = text.as_bytes();
    text.char_indices().filter_map(move |(i, c)| match c {
        '\n' | '\u{0B}' | '\u{0C}' | '\u{85}' | '\u{2028}' | '\u{2029}' => Some(i + c.len_utf8()),
        '\r' if bytes.get(i + 1) != Some(&b'\n') => Some(i + 1),
        _ => None,
    })
}

/// Whether `text` ends in a line break, so what follows it starts a line. A `\r` at the end
/// does, though a `\n` after it would make the pair one break.
pub fn ends_with_break(text: &str) -> bool {
    text.chars().next_back().is_some_and(|c| {
        matches!(
            c,
            '\n' | '\r' | '\u{0B}' | '\u{0C}' | '\u{85}' | '\u{2028}' | '\u{2029}'
        )
    })
}

/// A line's text without the break that ends it.
pub fn without_break(line: &str) -> &str {
    line.strip_suffix("\r\n")
        .or_else(|| {
            line.strip_suffix([
                '\n', '\r', '\u{0B}', '\u{0C}', '\u{85}', '\u{2028}', '\u{2029}',
            ])
        })
        .unwrap_or(line)
}

/// Lines `start..end` of a document.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Lines {
    pub start: u32,
    pub end: u32,
}

impl Lines {
    pub fn new(start: u32, end: u32) -> Self {
        Self {
            start,
            end: end.max(start),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.end <= self.start
    }

    pub fn len(&self) -> u32 {
        self.end.saturating_sub(self.start)
    }

    pub fn contains(&self, line: u32) -> bool {
        (self.start..self.end).contains(&line)
    }
}

/// What a window wants of an object: it replaces what it wanted before, and an empty list of
/// ranges lets go of it. While an object is watched the server sends every change to it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Watch {
    pub id: ObjectId,
    /// Counts up with each watch of this object, so a late answer to an older one is known.
    pub generation: u32,
    /// The lines the window keeps: what a snapshot of it sends again.
    pub ranges: Vec<Lines>,
    /// The lines among them it doesn't hold, to send now.
    pub need: Vec<Lines>,
    /// For pictures and pages, the size bucket wanted; 0 for text.
    pub resolution: u16,
    /// For a page (0.41, #134), the revision its ranges count rows of: what the window holds
    /// of it. The server sends rows only at that revision, and to a watch of an older one only
    /// the edits since, or `Invalidate`. 0 for a page the window holds nothing of, and for
    /// documents and programs, whose ranges count lines as before.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub revision: u64,
}

/// A document tab's facts, as the shell lists it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tab {
    pub id: ObjectId,
    pub label: String,
    /// From the workspace's folder, or absolute outside it; empty for a tab with no file.
    pub path: String,
    pub dirty: bool,
    /// A remote doc's file, kept in step with a shared document: drawn with a cloud (1.16).
    #[serde(default, skip_serializing_if = "is_false")]
    pub remote: bool,
    /// The rest of the file is still being read (1.16).
    #[serde(default, skip_serializing_if = "is_false")]
    pub incomplete: bool,
    /// What the status bar says of the file past where the caret is (1.89).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub facts: Option<Facts>,
    /// A read-only preview instead of a text buffer (1.107).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preview: Option<crate::preview::Kind>,
}

/// What the frame route's status bar says of a document, besides where the caret is and its
/// encoding, which is always UTF-8 (1.89). The window counts the lines from its head.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Facts {
    /// The language as the status bar names it: "Rust", "CSV", "Notebook", "Plain Text".
    #[serde(default)]
    pub language: String,
    /// Indented with tabs rather than spaces, and how many columns a level is.
    #[serde(default)]
    pub tabs: bool,
    #[serde(default)]
    pub indent: u32,
    /// It ends with a newline, which ends its last line rather than starting another: the
    /// status bar doesn't count the empty line after it.
    #[serde(default)]
    pub final_newline: bool,
    /// Its edits are written as suggestions, which the status bar says in the indent's place.
    #[serde(default)]
    pub tracking: bool,
    /// The frame shows prose counts in place of indentation.
    #[serde(default)]
    pub writing: bool,
    /// Wrap source lines at each pane's width (1.107).
    #[serde(default, skip_serializing_if = "is_false")]
    pub wrap: bool,
    /// The most scope headers that stay over the top of its code (1.107).
    #[serde(default)]
    pub sticky: u8,
    /// A language server runs for it, and something formats it (1.107).
    #[serde(default, skip_serializing_if = "is_false")]
    pub served: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub formats: bool,
    /// Its code has a map beside it where there's room (1.107).
    #[serde(default, skip_serializing_if = "is_false")]
    pub map: bool,
    /// It's read here and never changed: an agent's transcript, a remote doc's copy (1.107).
    #[serde(default, skip_serializing_if = "is_false")]
    pub read_only: bool,
}

/// The active document's word count and this window's selection, since 1.89.
/// The serial identifies the selection, even if it moved within the same revision.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Words {
    pub serial: u64,
    pub revision: u64,
    pub total: u64,
    pub selected: Option<u64>,
    pub paper: bool,
}

/// What a program in the side pane is doing, as its tab marks it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Mark {
    Working,
    /// It's asking for leave: a ring round a dot in amber.
    NeedsYou,
    /// It's asking a question to answer: a question mark in the accent.
    Question,
    /// It finished while its tab wasn't in front.
    Done,
    /// Its last turn was cut short, until it goes on.
    Failed,
    #[serde(other)]
    Unknown,
}

/// A program's tab in the side pane (1.30): the facts its tab is drawn from, so the window
/// picks its mark and words by the same rules the pane does.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProgramTab {
    pub id: ObjectId,
    /// What its tab says, told apart from any that would read alike.
    pub label: String,
    /// All of it, as its tooltip and menu say it.
    pub whole: String,
    /// Its number here, which names its tab's places.
    pub serial: u64,
    /// The program's own name.
    pub name: String,
    /// The agent in front in a shell, whose mark the tab takes.
    pub agent: Option<String>,
    pub shell: bool,
    pub task: bool,
    pub browser: bool,
    /// A shell with a program running in it, which then has a mark.
    pub running: bool,
    pub exited: bool,
    /// How full its agent's context is, in percent.
    pub context: Option<u8>,
    pub mark: Option<Mark>,
    /// A conversation over the Agent Client Protocol, with no terminal.
    pub acp: bool,
    /// Started by another agent and never brought to a tab of its own (1.107).
    #[serde(default, skip_serializing_if = "is_false")]
    pub helper: bool,
    /// Its agent, as the list of agents names it (1.107).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
    /// The stopped program it was brought back from, whose place in the pane it takes (1.107).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub was: Option<ObjectId>,
}

/// The plan an agent is waiting on. The file travels as an ordinary document.
/// Two successive requests can name the very same document and revision.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Plan {
    pub request: ObjectId,
    pub document: ObjectId,
    pub revision: u64,
    pub author: String,
    pub comments: u32,
    pub preview: Option<(String, crate::setup::Mode)>,
}

/// The workspace keeps the checkout, full commit and commands for this offer.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorktreeInfo {
    pub serial: u64,
    pub from: (String, String),
    pub prefix: String,
    pub agents: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum WorktreePress {
    New,
    Create {
        serial: u64,
        branch: String,
        agent: Option<u32>,
    },
}

/// Only display names and the kind of agent cross the connection.
/// The workspace retains the actual commands and review range.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reviewers {
    pub serial: u64,
    pub agents: Vec<(String, String)>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ReviewWith {
    List,
    Pick { serial: u64, index: u32 },
    Settings { serial: u64 },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum PlanDecision {
    Approve(Option<crate::setup::Mode>),
    SendBack(String),
    /// Ask for the host's configured destinations (1.58).
    Machines,
    /// Index in the answer to this connection's Machines action (1.58).
    On {
        serial: u64,
        index: u32,
    },
}

/// The workspace's open documents and programs.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Shell {
    pub revision: u64,
    pub tabs: Vec<Tab>,
    /// The document the server had in front when this was sent: a hint, which a window takes
    /// once and then keeps its own choice.
    pub active: Option<ObjectId>,
    /// The workspace folder's name, for the tree's head (1.16).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub root: String,
    /// The git branch checked out, if any (1.16).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    /// The side pane's programs, in its order (1.30).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub programs: Vec<ProgramTab>,
    /// The keys the person set or imported for this window's view, each command's title with
    /// its keys as Settings writes them (`Keyboard::keybindings`), in place of the defaults
    /// (1.38). The window reads its keys through them as the frame App does.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub keybindings: std::collections::BTreeMap<String, Vec<String>>,
    /// The problems the language servers and tasks found in the workspace, as the frame
    /// route's status bar counts them: the errors, and the rest (1.42).
    #[serde(default, skip_serializing_if = "no_problems")]
    pub problems: (u32, u32),
    /// A request for review (1.56), independent of the selected tab.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plan: Option<Box<Plan>>,
    /// Present only while this window has the Ports tab (1.57).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ports: Option<Box<[crate::ports::PortRow]>>,
    /// Present only while this window has the Problems tab (1.107).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub problem_list: Option<Box<crate::problems::List>>,
    /// Present only while this window has the Agents tab (1.107).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agents: Option<Box<crate::agents_list::Panel>>,
    /// The page of a window with nothing open, while no file is (1.107).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start: Option<Box<crate::start_page::Page>>,
    /// What an agent asks to start, first of those that ask (1.107).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub consent: Option<Box<crate::consent::Consent>>,
    /// Tracked documents and their current suggestion counts (1.63).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tracked: Vec<(ObjectId, u32)>,
    /// Remote documents and this window's own read, if any (1.80).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remote: Option<Box<crate::remote::Docs>>,
    /// Disabled built-ins with direct palette actions (1.92). Never custom commands.
    #[serde(default, skip_serializing_if = "DisabledStarters::is_empty")]
    pub disabled_starters: DisabledStarters,
    /// The memory sign's tip, while this server's gauge says memory is short (1.107).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub memory_tip: Option<Box<str>>,
    /// Changed files on the Git icon, even when Source Control is closed (1.107).
    #[serde(default, skip_serializing_if = "is_zero16")]
    pub changed_files: u16,
    /// Pages show their lines' numbers, a setting of the machine's (1.107).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub page_numbers: bool,
    /// Pages run across their whole pane, its Reading width off (1.107).
    #[serde(default, skip_serializing_if = "is_false")]
    pub wide_pages: bool,
    /// The caret stays shown, a setting of the machine's (1.107).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub steady_caret: bool,
    /// The side pane stands at the window's left, from Settings (1.107).
    #[serde(default, skip_serializing_if = "is_false")]
    pub pane_left: bool,
    /// An agent waits for an answer to a change it proposed (1.107).
    #[serde(default, skip_serializing_if = "is_false")]
    pub change_waits: bool,
    /// The workspace is an exercise in reviewing a document, which a window comes to with its
    /// comments open (1.107).
    #[serde(default, skip_serializing_if = "is_false")]
    pub opens_comments: bool,
    /// A newer Cellix installed than this server runs, which the foot offers to restart it
    /// for (1.107).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub newer: Option<Box<str>>,
    /// What Cellix itself waits on, for the foot: a language server, a build, a task (1.107).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub waits: Option<Box<Waits>>,
    /// This view uses the built-in Vim engine in its file editor (1.107).
    #[serde(default, skip_serializing_if = "is_false")]
    pub vim: bool,
    /// This window's preview in the side pane (1.107).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preview: Option<Box<crate::preview::Side>>,
    /// The person's own layouts of the side pane (1.107).
    #[serde(default, skip_serializing_if = "crate::layouts::List::is_empty")]
    pub layouts: Box<crate::layouts::List>,
}

/// The words of what Cellix waits on, on the wire as those words (1.107).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Waits(pub String);

/// First window that runs the built-in Vim keymap on the replica.
pub const VIM_SINCE: u16 = 107;
/// First window that wraps ordinary files on request.
pub const WRAP_SINCE: u16 = 107;
/// A window asks a file's language server what its code is, where it's used, what would fix it
/// and for another name (`Action::Language`).
pub const LANGUAGE_SINCE: u16 = 107;

/// What a window asks about a place in code.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum LanguageAsk {
    Hover,
    References,
    Fixes,
    Rename(String),
    /// The call being typed at the caret.
    Signature,
    #[serde(untagged)]
    Unknown(rmpv::Value),
}

/// A call as it's being typed.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Signature {
    pub label: String,
    /// The parameter being typed, as a range of chars in `label`.
    pub active: Option<(u32, u32)>,
    pub parameter_doc: String,
    pub documentation: String,
    /// Which of the overloads this is, and how many there are.
    pub index: u32,
    pub count: u32,
}

/// A note a language server shows in a line, before byte `at` of the document. It's never
/// part of the text.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hint {
    pub at: u64,
    /// With the space it asks for on either side.
    pub label: String,
}

/// What came of it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum LanguageAnswer {
    /// What the symbol is, in lines; empty where there's nothing to say.
    Hover(String),
    /// Where `word` is used.
    References {
        word: String,
        hits: Vec<ProjectMatch>,
        limited: bool,
    },
    /// The titles of the fixes, for `Action::ApplyFix` to pick one by its place.
    Fixes(Vec<String>),
    /// The rename is done, in these words.
    Renamed(String),
    /// None where the caret is in no call.
    Signature(Option<Signature>),
    #[serde(untagged)]
    Unknown(rmpv::Value),
}

/// Words on a page the spell check would have changed, by where they stand in the document.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Flag {
    /// In bytes.
    pub start: u64,
    pub end: u64,
    /// A word spelled wrong, which the dictionary can take; otherwise grammar.
    pub spelling: bool,
    /// What it could be instead.
    pub fixes: Vec<String>,
}

/// What the spell check found in a document at a revision, in the place of what it found
/// before (`Change::Spelling`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Spelling {
    pub id: ObjectId,
    pub revision: u64,
    pub flags: Vec<Flag>,
}

/// Where a file's code folds (`Change::Folds`).
pub const FOLDS_SINCE: u16 = 107;

/// First window with the card that brings a stopped program back.
pub const REVIVE_SINCE: u16 = 107;
/// Machine in a terminal window.
pub const MACHINE_SINCE: u16 = 107;

/// One name in a folder of the tree (1.16).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    pub name: String,
    pub dir: bool,
    /// Named by `.gitignore`, or inside a folder that is: drawn dimmed.
    pub ignored: bool,
    /// Git's letter for it, or for what a folder holds.
    pub status: Option<char>,
    /// A folder's own identity, to watch it by; 0 for a file.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub id: ObjectId,
}

/// A folder of the workspace's tree as a window that opened it holds it: folders first,
/// then files, each by name, as the tree shows them (1.16).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Folder {
    pub id: ObjectId,
    /// From the workspace folder; empty for the workspace folder itself.
    pub path: String,
    pub revision: u64,
    pub entries: Vec<Entry>,
}

/// One answer a question offers (1.16).
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Button {
    pub label: String,
    /// It loses work, as Discard does: drawn as a warning.
    pub destructive: bool,
    /// It can't be taken back, as Don't Save can't: the server takes it only once the window
    /// has shown the question 300 ms (`Action::AnswerSeen`), so the window doesn't send it
    /// sooner but draws it dimmed until then (1.35). Absent from an older server.
    #[serde(default, skip_serializing_if = "is_false")]
    pub waits: bool,
}

/// A question the workspace asks every window until one of them answers it (1.16).
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Question {
    pub id: ObjectId,
    pub title: String,
    pub detail: String,
    pub buttons: Vec<Button>,
    /// The answer Enter gives until the pick moves: the safe one, as Cancel or Don't allow (1.30).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default: Option<u32>,
    /// The answer Esc gives, as Cancel, Keep control or Don't allow (1.30).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cancel: Option<u32>,
}

/// Whole lines of a document from `first`, with the byte offset of the first.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Chunk {
    pub first: u32,
    pub start: u64,
    /// The lines with their line ends; the last line of the document may have none.
    pub text: String,
}

impl Chunk {
    /// How many lines it holds.
    pub fn lines(&self) -> u32 {
        let ends = break_ends(&self.text).count() as u32;
        ends + u32::from(!self.text.is_empty() && !ends_with_break(&self.text))
    }

    pub fn end(&self) -> u64 {
        self.start + self.text.len() as u64
    }
}

/// A document's head: what a window needs before it has any of its lines.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Head {
    pub revision: u64,
    /// Lines in the document; an empty one has one.
    pub lines: u32,
    pub bytes: u64,
}

/// An object as a snapshot carries it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Object {
    Shell(Box<Shell>),
    Document {
        id: ObjectId,
        head: Head,
        /// The watch these chunks answer.
        generation: u32,
        chunks: Vec<Chunk>,
    },
    /// A folder the window opened (1.16).
    Folder(Folder),
    /// A question waiting for an answer (1.16).
    Question(Question),
    /// A program in a terminal (1.30): its head, and the lines the window watches, the
    /// screen's always among them.
    Program {
        id: ObjectId,
        head: program::Head,
        generation: u32,
        lines: Vec<program::Line>,
    },
    /// What Compass read and is doing, whole (1.32).
    Compass(Box<crate::compass::Shown>),
    /// The Settings page open in this window, whole (1.37).
    Settings(Box<crate::settings::Shown>),
    /// A diff page Review shows (#134): its head, and the rows the window watches, each fill
    /// for the watch it answers.
    Diff {
        head: Box<DiffHead>,
        fills: Vec<DiffFill>,
    },
    /// Project setup for this window (1.50).
    Setup(Box<crate::setup::Page>),
    /// Project comments (1.64).
    Comments(Box<crate::comments::Shown>),
    TodosDoing(u32),
    /// What the cells of a watched notebook printed (1.107).
    Notebook(crate::notebook::Cells),
    /// What a watched paper's page needs beside its text (1.107).
    Paper(Box<crate::paper::Paper>),
    Preview {
        head: Box<crate::preview::Head>,
        fills: Vec<crate::preview::Fill>,
    },
    #[serde(untagged)]
    Unknown(rmpv::Value),
}

/// A diff page's head (#134).
pub type DiffHead = crate::page::Head<crate::review::DiffHead>;
/// Rows of a diff page (#134).
pub type DiffFill = crate::page::Fill<crate::review::Row>;
/// Changes to a diff page (#134).
pub type DiffEdits = crate::page::Edits<crate::review::Row, crate::review::DiffHead>;

/// A self-contained picture of what a window watches, sent first and to repair a gap.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Snapshot {
    pub epoch: u64,
    pub seq: u64,
    pub objects: Vec<Object>,
    /// The last `Act` serial taken in.
    pub through: u64,
}

/// One change in a batch.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Change {
    /// The shell, whole: it is small.
    Shell(Shell),
    /// Bytes `at..at + remove` of revision `from` become `insert`, making revision `to`, of
    /// `lines` lines.
    Splice {
        id: ObjectId,
        from: u64,
        to: u64,
        at: u64,
        remove: u64,
        lines: u32,
        insert: String,
        /// The serial of this window's `Act` that made it; 0 for anyone else's edit.
        #[serde(default, skip_serializing_if = "is_zero")]
        by: u64,
    },
    /// Lines the window asked for, at the document's current revision.
    Chunk {
        id: ObjectId,
        generation: u32,
        revision: u64,
        chunk: Chunk,
    },
    /// The document changed in a way not sent as splices: everything held of it goes.
    Invalidate {
        id: ObjectId,
        head: Head,
    },
    /// The object is gone, as a closed document, a folder let go or a question answered.
    Gone(ObjectId),
    /// A folder, whole: its first send to a window, or one changed past listing (1.16).
    Folder(Folder),
    /// Names of a folder at revision `from` changed or came (`set`) or went (`removed`),
    /// making revision `to` (1.16).
    Entries {
        id: ObjectId,
        from: u64,
        to: u64,
        set: Vec<Entry>,
        removed: Vec<String>,
    },
    /// A question asked, or asked again in other words (1.16).
    Question(Question),
    /// A program's head, whole: lines held from another epoch, or above its history, go
    /// (1.30).
    Program {
        id: ObjectId,
        head: program::Head,
    },
    /// A program's lines that changed, or that the window asked for with `generation` (1.30).
    Lines {
        id: ObjectId,
        generation: u32,
        lines: Vec<program::Line>,
    },
    /// Where Find found the words in a program, in its epoch, for the Find asked last (1.30).
    Found {
        id: ObjectId,
        epoch: u32,
        found: Vec<program::Found>,
    },
    /// The pictures a program shows, all of them (1.30).
    Pictures {
        id: ObjectId,
        placed: Vec<program::Placed>,
    },
    /// A program asked this window to copy `text` (OSC 52), soon after it was pressed (1.30).
    /// Also used for a window's own multiple selection copy or cut (1.62).
    Copy {
        id: ObjectId,
        text: String,
    },
    /// How lines of a document are coloured at `revision`, as the server's highlighter reads
    /// the whole file: each line's runs, by byte within the line (1.31).
    Colours {
        id: ObjectId,
        revision: u64,
        lines: Vec<(u32, Vec<Run>)>,
    },
    /// Compass, whole, as it changed (1.32).
    Compass(Box<crate::compass::Shown>),
    /// Only to the window which asked (1.61).
    ProjectResults(ProjectResults),
    /// Pictures available for a comment in this window (1.73).
    PictureFiles(crate::comments::PictureFiles),
    /// Multiple selections after the last operation in the batch (1.62).
    Carets(Carets),
    /// Answer to this connection's Go to Definition request (1.60).
    Definition {
        serial: u64,
        result: Result<Definition, String>,
    },
    /// The requested diagnostic in one document, or no problems (1.59).
    Problem {
        serial: u64,
        found: Option<(u32, String)>,
    },
    /// The document this window's `OpenFrom` opened, or its client's `OpenFile` command, to
    /// put in front with its caret on `line`, counting from one, where one was named (1.33).
    /// Also the program chosen from Agents or a notification, with no line (1.49).
    Opened {
        id: ObjectId,
        line: Option<u32>,
    },
    /// A file opened from outside the window, as by an agent's `cellix open`, for the window
    /// the person used last. It comes to the front there and the keyboard stays (1.107).
    Brought {
        id: ObjectId,
        /// Counting from one, where the agent pointed at a line.
        line: Option<u32>,
    },
    /// A program opened for this window's action. Only typing held for that
    /// serial can go to the program. Since 1.55.
    Launched {
        id: ObjectId,
        serial: u64,
    },
    /// Replaces the marks for the current watch, including an empty list to clear them.
    Diagnostics {
        id: ObjectId,
        revision: u64,
        marks: Vec<ProblemMark>,
    },
    /// The watched lines that differ from the last commit, in order, in the place of those
    /// sent before; an empty list clears them (1.107).
    Edited {
        id: ObjectId,
        revision: u64,
        lines: Vec<EditedLines>,
    },
    QuickList(QuickList),
    /// What the folder finder lists, for the window that searched (1.107).
    Folders(crate::folders::List),
    /// This window's Task page (1.107).
    Task(Box<crate::task::Page>),
    Branches(crate::branches::List),
    /// A list of Git's this window asked for (1.107).
    Git(crate::git::List),
    /// The commits that changed a file (1.107).
    Timeline(crate::timeline::Told),
    /// What there is to offer to install, for the corner's card (1.107).
    Offers(Vec<crate::offer::Offer>),
    /// Bars of a file's map (1.107).
    Map(Box<crate::map::Map>),
    /// Where a line of a paper came out in its PDF (1.107).
    Synctex(crate::synctex::Shown),
    /// What came of reading or searching every turn of a chat (1.107).
    Turns(crate::turns::Told),
    /// What an agent works from here, while the window shows it (1.107).
    Context(Box<crate::context::Page>),
    /// What the Explorer's menu offers this window, as it changes (1.107).
    Explorer(crate::explorer::Facts),
    /// Which other windows have the workspace open, in the foot's words, the longest first:
    /// it shows the first with room. None while this is the only one (1.107).
    Elsewhere(Vec<String>),
    /// What the browser an agent drives says in the foot, with its own action after the last
    /// " · " (1.107). None once it says nothing.
    Browsing(Option<Browsing>),
    /// What to offer as the review's name, for the act with this serial (1.107).
    ReviewName {
        serial: u64,
        name: String,
    },
    QuickPicked {
        serial: u64,
        id: ObjectId,
        /// One-based line and column, if the person supplied a location.
        place: Option<(u32, u32)>,
    },
    Words(Words),
    Starters(Starters),
    Menu(crate::agents_list::Menu),
    ProjectTasks(TaskList),
    Recent(RecentList),
    Todos(crate::review::todos::Patch),
    TodoDialog(Box<crate::review::todos::Dialog>),
    TodoRemoval(u64, crate::review::todos::Removal),
    /// Offsets within this delta's Todos patch and the linked cards.
    TodoLinks(Vec<(u32, crate::review::todos::CommentLink)>),
    TodoGiven(u64, String),
    TodosDoing(u32),
    /// The cells of a watched notebook that changed (1.107).
    Notebook(crate::notebook::Cells),
    /// The same of a watched paper, as it is now (1.107).
    Paper(Box<crate::paper::Paper>),
    /// What the spell check found in a watched document (1.107).
    Spelling(Spelling),
    /// What the first problem on each watched line says, for the status row, in the place of
    /// those sent before (1.107).
    ProblemWords {
        id: ObjectId,
        revision: u64,
        words: Vec<(u32, String)>,
    },
    /// Where a watched file's code folds, by where each region starts, in the place of those
    /// sent before (1.107).
    Folds {
        id: ObjectId,
        revision: u64,
        folds: Vec<Fold>,
    },
    Outline(OutlineList),
    Reviewers(Reviewers),
    Worktree(WorktreeInfo),
    /// Machine names and SSH destinations for the requesting window (1.58).
    PlanMachines {
        serial: u64,
        machines: Vec<(String, String)>,
    },
    /// Where Find found the words in a document at `revision`, for the `Search` this window
    /// asked last, and again each time the document changes until it asks for another
    /// (1.33). A regular expression that doesn't parse finds nothing, and `invalid` says why.
    Matches {
        id: ObjectId,
        revision: u64,
        matches: Vec<Match>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        invalid: Option<String>,
    },
    /// What completes the word before the caret, best first, for the `Suggest` this window
    /// asked last, and how many characters before the caret a picked one takes the place of
    /// (1.33). None closes the list.
    Suggestions {
        id: ObjectId,
        typed: u32,
        items: Vec<Suggestion>,
        /// A language server was asked too and hasn't answered (1.39): the window asks again
        /// as the word grows, even with none, until an answer without it comes. Before 1.39 a
        /// window stopped asking once none came, so a word only the language server knew,
        /// typed on faster than it answered, never came.
        #[serde(default, skip_serializing_if = "is_false")]
        more: bool,
    },
    /// The Settings page, whole, as it changed (1.37); `Gone(SETTINGS)` once it's closed.
    Settings(Box<crate::settings::Shown>),
    /// A diff page's head, sent before the window watches it, or on its own where the window
    /// holds a page of another revision, which then goes (#134).
    DiffHead(Box<DiffHead>),
    /// Rows of a diff page the window watched (#134).
    DiffRows(DiffFill),
    /// A diff page changed: the edits from the window's revision, and the head they make
    /// (#134). One from another revision is a gap, and what's held of the page goes.
    DiffEdits(Box<DiffEdits>),
    /// How rows of a diff page are coloured at `revision`, each row's two sides, by byte
    /// within the side's text (#134). Dropped at another revision; rows draw plain till then.
    DiffColours {
        id: ObjectId,
        revision: u64,
        rows: Vec<(crate::page::RowId, Vec<Run>, Vec<Run>)>,
    },
    /// Project setup for this window (1.50).
    Setup(Box<crate::setup::Page>),
    /// Project comments (1.64).
    Comments(Box<crate::comments::Changed>),
    Source(Box<crate::source::List>),
    SourceCommitted(u64),
    /// The latest whole reading, and private replies to Machine presses (1.107).
    Machine(Box<crate::machine::Sample>),
    MachineReply(crate::machine::Notice),
    CommitPrompt(u64),
    PreviewHead(Box<crate::preview::Head>),
    PreviewRows(crate::preview::Fill),
    /// The comments' places on a watched PDF (1.107).
    PreviewMarks(crate::preview::Marks),
    PreviewBitmap(crate::preview::Bitmap),
    Figures(crate::figures::Shown),
    Ask(crate::ask::Answer),
    /// The hints in the code this window watches, whole (1.107).
    Hints {
        id: ObjectId,
        revision: u64,
        hints: Vec<Hint>,
    },
    /// What the language server said to the act with this serial (1.107).
    Language {
        serial: u64,
        result: Result<LanguageAnswer, String>,
    },
    #[serde(untagged)]
    Unknown(rmpv::Value),
}

/// Words Find found in a document, from a line and column to another, columns in chars and
/// the end's one past its last letter (1.33).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Match {
    pub from: (u32, u32),
    pub to: (u32, u32),
}

/// A word that completes the one being typed, and where it came from (1.33).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Suggestion {
    pub label: String,
    pub kind: SuggestionKind,
}

/// Where a suggested word came from, which the list says at its right.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SuggestionKind {
    /// The language server's.
    Symbol,
    /// The language's own words.
    Keyword,
    /// A paper's citation or label key, or an env file's.
    Key,
    /// A word of a file that's open.
    Word,
    #[serde(other)]
    Other,
}

impl SuggestionKind {
    /// What the list says it is, as the frame route's says.
    pub fn label(self) -> &'static str {
        match self {
            Self::Symbol => "symbol",
            Self::Keyword => "keyword",
            Self::Key => "key",
            Self::Word => "word",
            Self::Other => "",
        }
    }
}

/// Bytes `start..end` of a line's text, of one kind of code.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Run {
    pub start: u32,
    pub end: u32,
    pub token: Token,
}

/// A kind of code, as the server's highlighter names it; the window's theme colours it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Token {
    Keyword,
    String,
    Comment,
    Function,
    Type,
    Number,
    Constant,
    Attribute,
    Heading,
    /// A bracket with a partner, by how many pairs it's inside (1.107).
    Bracket(u16),
    /// A bracket nothing closes or opens (1.107).
    Stray,
    #[serde(other)]
    Unknown,
}

/// Changes to apply together, on top of batch `base`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Delta {
    pub epoch: u64,
    pub base: u64,
    pub seq: u64,
    /// The last `Act` serial taken in.
    pub through: u64,
    pub changes: Vec<Change>,
}

/// What the person did to an object.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Action {
    /// Bytes `at..at + remove` become `insert`.
    Edit {
        at: u64,
        remove: u64,
        insert: String,
    },
    Save,
    Close,
    /// Open this file, from the workspace's folder.
    Open(String),
    /// Run a palette command by its id in `cellix_components::commands::IDS`, on the shell
    /// (1.16).
    Command(String),
    /// Let go of a document's unsaved edits (1.16).
    Discard,
    /// Answer a question with its button at this index (1.16).
    Answer(u32),
    /// A key to a program, which the server writes as its modes ask (1.30).
    Key {
        key: Key,
        mods: Mods,
    },
    /// Text pasted into a program, bracketed if it asked (1.30).
    Paste(String),
    /// The mouse over a program that takes it, at a cell and a place within it (1.30).
    Mouse {
        kind: MouseKind,
        column: u16,
        row: u16,
        fine: (f32, f32),
        mods: Mods,
    },
    /// The size this window gives a program: the last window typed into sizes it (1.30).
    Resize {
        columns: u16,
        rows: u16,
    },
    /// The window's keys went to the program, or left it (1.30).
    Focus(bool),
    /// Find these words in a program's history and screen (1.30).
    Find(String),
    /// What the person pressed in Compass, on `COMPASS` (1.32).
    Compass(crate::compass::Press),
    /// A Ctrl or Cmd press on what a program's output names, on the program (1.33): a web
    /// address, opened as a page, or a file read from the program's folder, then the one it
    /// started in, then the workspace's, at `line` counting from one. The server says which
    /// document it opened with `Change::Opened`, to this window alone.
    OpenFrom {
        name: String,
        line: Option<u32>,
    },
    /// Find these words in a document, with Find's three switches: upper and lower case
    /// differ, only whole words, a regular expression (1.33). The server answers with
    /// `Change::Matches` to this window alone, and again as the document changes; an empty
    /// query stops it.
    Search {
        query: String,
        case: bool,
        whole: bool,
        regex: bool,
    },
    /// What completes the word before byte `at` of a document, its caret (1.33): asked as a
    /// word is typed, or with Complete (`forced`), which asks with fewer letters typed. The
    /// server answers with `Change::Suggestions` to this window alone.
    Suggest {
        at: u64,
        forced: bool,
    },
    /// Answer a question with its button at this index, and how long the window had shown
    /// it, presented, unmoved and uncovered, when it read the key or press, by the window's
    /// own clock (1.35). The server takes an answer that loses work only after 300 ms of it,
    /// as it does a frame window's (`ClientMsg::Seen`), so a key typed before the question
    /// came up never answers it. A window before 1.35 sends `Answer`, timed by the server's
    /// clock from when it sent the question.
    AnswerSeen {
        index: u32,
        ms: u32,
    },
    /// A press on the Settings page that changes something, on `SETTINGS` (1.37).
    Settings(crate::settings::Press),
    /// Find's Replace and Replace All (1.39): where `query` matches, with Find's switches, the
    /// words become `with`, a regular expression's groups put in as `$1`. `only` is the match
    /// the bar is on, bytes from and to at the act's revision, which the server moves past
    /// others' edits and replaces only where it still matches; None replaces every match, as
    /// one undo step. Where changes are tracked, each is a suggestion, as on frames.
    Replace {
        query: String,
        case: bool,
        whole: bool,
        regex: bool,
        with: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        only: Option<(u64, u64)>,
    },
    /// Project setup for this window (1.50).
    Setup(Box<crate::setup::Press>),
    /// Select a file by its position in the list shown with this page. No path is accepted from a window.
    ReviewFile {
        list: u64,
        index: u32,
    },
    /// A row of Review's list, in the `Around` of this revision, on the page (1.107).
    ReviewList {
        list: u64,
        press: crate::review::ListPress,
    },
    /// A press on Review's page that decides something, on the page (1.52).
    Review(crate::review::Press),
    /// Follow the word count of a watched document. None selects the entire file,
    /// an empty list selects nothing, and other selections are in document order.
    CountWords(Option<Vec<Match>>),
    StartProgram(StartPress),
    /// On SHELL: the person's layouts (1.107).
    Layouts(crate::layouts::Press),
    /// The pane size at launch, before even a short command can print.
    ProjectTask(TaskPress, (u16, u16)),
    OpenRecent(RecentPress),
    /// The link at this byte of the document, or else the document as a page, in the browser
    /// (1.107).
    OpenInBrowser(u64),
    Todo(crate::review::todos::Press),
    EditTodo(crate::review::todos::Edit),
    GiveTodo(Box<crate::review::todos::Give>),
    /// On the document to follow, or SHELL when closing the sidebar.
    WatchOutline,
    PickHeading {
        serial: u64,
        index: u32,
    },
    Quick(Quick),
    Folders(crate::folders::Press),
    /// A press on this window's Task page (1.107).
    Task(Box<crate::task::Press>),
    Branches(crate::branches::Press),
    /// Stashes, a file's history and comparing it, on that file or the workspace (1.107).
    Git(crate::git::Press),
    /// A file's history under the Explorer (1.107).
    Timeline(crate::timeline::Press),
    /// A file's tab was dragged before this one's, or after them all (1.107). Each window has
    /// its own order; the server keeps the last for a new window and the next run.
    MoveTab(Option<ObjectId>),
    /// A comment on output selected in a program's tab (1.107).
    CommentOutput {
        output: crate::ask::Output,
        text: String,
        kind: String,
    },
    /// The answer to the corner's offer for this file, or the workspace's (1.107).
    Offer(crate::offer::Answer),
    /// The rows this window has for the file's map; 0 for none (1.107).
    Map(u16),
    /// From a paper's line to its PDF, or from a place on the PDF to its line (1.107).
    Synctex(crate::synctex::Press),
    /// Every turn of a big chat, to its transcript's page; a stop or a pick to the shell (1.107).
    Turns(crate::turns::Press),
    /// A press in Agent Context (1.107).
    Context(crate::context::Press),
    /// A press in the Explorer's menu, to the tree (1.107).
    Explorer(crate::explorer::Press),
    /// A name typed at the window's prompt (1.107).
    Name(crate::names::Press),
    Problems(crate::problems::Press),
    ReviewWith(ReviewWith),
    Worktree(WorktreePress),
    /// As Edit, for a typed character. Only a preceding character from
    /// this connection at the same caret can continue an undo group.
    Typed {
        at: u64,
        remove: u64,
        insert: String,
        after: Option<u64>,
    },
    /// Decide the displayed plan. The target and revision are the document's.
    Plan {
        seen: Box<Plan>,
        decision: PlanDecision,
        ms: u32,
    },
    /// Begin or continue multiple selections in this connection (1.62).
    Carets {
        from: CaretsFrom,
        step: CaretStep,
    },
    /// Find in Project. Replace only on an explicit All or Enter in the
    /// replace field. An empty replacement deletes matches (1.61).
    SearchProject {
        query: ProjectQuery,
        replace: Option<String>,
    },
    /// Go to Definition at the document byte offset (1.60).
    Definition {
        at: u64,
    },
    /// Walk distinct diagnostic lines in this file. Additional key presses
    /// before the first answer count from that result (1.59).
    StepProblem {
        line: u32,
        forward: bool,
        extra: i32,
    },
    /// A button or link on the comment the person saw (1.65).
    Comment {
        thread: u32,
        press: crate::comments::Press,
    },
    /// Replace the quote in the targeted revision, only if the comment
    /// that supplied the rewrite is still the exact one shown (1.76).
    Rewrite {
        thread: u32,
        card: u64,
        accept: bool,
    },
    /// Start a new thread on the watched document (1.79).
    AddComment(crate::comments::NewComment),
    /// The same on a page of a PDF (1.107).
    CommentPage(crate::preview::Note),
    /// The same on a line of a diff page, or an answer to a suggestion there (1.107).
    CommentLine(crate::review::LineNote),
    /// Lists what the paper's bibliography has, to cite: `Change::Git` answers, each row's label
    /// a key (1.107).
    Citations,
    /// As `Edit`, from a page whose window wrote the change in as a suggestion: the one kind of
    /// edit taken while Track Changes is on (1.107).
    Marked {
        at: u64,
        remove: u64,
        insert: String,
    },
    /// Adds a word to the dictionary of the machine the workspace is on (1.107).
    Learn(String),
    /// As `Command` on a document, with the window's own selection in it, in bytes, as `Edit`
    /// counts them: the command works there (1.107).
    CommandAt {
        command: String,
        anchor: u64,
        head: u64,
    },
    /// Read or sync a remote document (1.80).
    Remote(crate::remote::Press),
    /// Add or close this window's Ports tab.
    WatchPorts(bool),
    /// Act on the row shown, including the forwarding address it had then.
    WatchAgents(bool),
    /// A press in the Agents tab, or one for the menu of what it's on.
    Agents {
        press: crate::agents_list::Press,
        menu: bool,
    },
    /// The row picked of the menu this window was last sent, by its place at each level.
    PickMenu {
        serial: u64,
        path: Vec<u16>,
    },
    /// A press on the page of a window with nothing open.
    StartPage(crate::start_page::Press),
    /// The answer to the card `card` (`Shell::consent`), which had stood whole on the
    /// person's screen for `ms`.
    Consent {
        card: String,
        choice: crate::consent::Choice,
        ms: u32,
    },
    Port {
        row: crate::ports::PortRow,
        action: crate::ports::PortAction,
    },
    Acp {
        generation: u64,
        press: program::AcpPress,
    },
    /// A workspace-relative Explorer name for the target agent's draft.
    DropFile(String),
    WatchSource {
        rows: u32,
    },
    Source(crate::source::Press),
    Machine(crate::machine::Press),
    AskCommit,
    ReviewCommit {
        offer: u64,
        message: String,
    },
    Conflict {
        start: u32,
        choice: crate::source::Choice,
    },
    /// Press this button of a stopped program's card (1.107).
    Revive(String),
    /// On a notebook's document (1.107).
    Cells(crate::notebook::Press),
    /// Follow the source under this byte, never a path sent by the client (1.107).
    PageLink {
        at: u64,
        copy: bool,
    },
    /// A press on the foot's line on the browser: its action, or the emulated page's words,
    /// which clears that (1.107).
    Browsing {
        clear: bool,
    },
    /// Where the window's selection is in the target document at this revision, or its caret,
    /// for an agent that listens (`explorer::Facts::heard`, 1.107).
    Standing {
        from: u64,
        to: u64,
    },
    /// Mention exactly these bytes of the target document at this revision (1.107).
    Mention {
        from: u64,
        to: u64,
    },
    /// Ask the document's language server about byte `at` of this revision; the answer is
    /// `Change::Language` under this act's serial (1.107).
    Language {
        at: u64,
        ask: LanguageAsk,
    },
    /// Do fix `index` of those the ask with this serial was answered with (1.107).
    ApplyFix {
        serial: u64,
        index: u32,
    },
    Ask(crate::ask::Ask),
    CancelAsk {
        turn: u64,
    },
    #[serde(untagged)]
    Unknown(rmpv::Value),
}

/// The foot's line on the browser in the side pane (1.107).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Browsing {
    pub words: String,
    /// An agent's action runs or waits for an answer: said whatever is in front, and else
    /// only with the browser's tab in front.
    pub running: bool,
    /// How many letters at its end are the emulated page's, where a press clears that.
    #[serde(default)]
    pub emulating: u16,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Act {
    pub epoch: u64,
    /// Counts up from 1 on each connection.
    pub serial: u64,
    pub target: ObjectId,
    /// The revision the action was made against, before the sender's own unconfirmed edits.
    pub revision: u64,
    pub action: Action,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Outcome {
    Done,
    /// Taken, and nothing changed.
    NoChange,
    /// Not allowed or not understood: the target is gone, read only, or the action unknown.
    Rejected,
    /// It overlapped an edit from someone else.
    Conflict,
    #[serde(other)]
    Unknown,
}

/// The answer to an `Act` that a delta doesn't answer by itself.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reply {
    /// The `Act`'s serial. 0 means nobody's request: no `Act` has it, since they count from 1,
    /// so a window shows the words and takes them for the answer to nothing it asked.
    pub serial: u64,
    pub outcome: Outcome,
    /// The target's revision after it.
    pub revision: u64,
    /// Why, for the person.
    pub correction: Option<String>,
    /// For a refusal not of an action (serial 0), the lines of one document it's about, so
    /// what waits elsewhere goes on (1.30). One without it is about anything waiting.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refused: Option<Refused>,
}

/// Lines of a document the server won't send, as asked for under a watch's generation.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Refused {
    pub id: ObjectId,
    pub generation: u32,
    pub lines: Lines,
}

/// Asks for a snapshot of these objects, or of everything watched when empty, after the
/// batch `last_good`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Resync {
    pub last_good: u64,
    pub ids: Vec<ObjectId>,
}
