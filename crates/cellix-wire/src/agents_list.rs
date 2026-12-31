//! What the Agents tab lists (1.107): who runs here and what each wants, what can be started,
//! the roles and the worktrees. A window is sent the words its rows say. The commands behind
//! them stay with the workspace, and a press names a row by its place and its name.

use cellix_render::Icon;
use serde::{Deserialize, Serialize};

pub const SINCE: u16 = 107;

/// How much an agent wants the person, which is the order the list keeps.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Urgency {
    NeedsYou,
    /// Finished while nobody was looking at it, until somebody does.
    Done,
    Working,
    Idle,
}

/// What a session has used of its model, as its transcript says.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Usage {
    /// Tokens the last reply took in, which is what the next one starts from.
    pub context: u64,
    pub window: u64,
    /// Every reply's input and output, added up.
    pub input: u64,
    pub output: u64,
    pub model: String,
}

impl Usage {
    /// How full the context is, in percent, once anything has been used.
    pub fn percent(&self) -> Option<u8> {
        if self.context == 0 || self.window == 0 {
            return None;
        }
        Some((self.context * 100 / self.window).min(100) as u8)
    }
}

/// One agent in the list: its program's mark, its name, how long since what it's doing
/// changed, and what that is.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Row {
    pub icon: Icon,
    pub name: String,
    pub urgency: Urgency,
    /// When what it's doing last changed, if it ever said: the workspace's own clock.
    #[serde(skip)]
    pub since: Option<std::time::Instant>,
    /// How long ago that was, as the list says it, in a row that was sent.
    pub ago: Option<String>,
    /// What it's asking, on the row under it while it needs you.
    pub detail: String,
    /// Its own session's id, which a helper names as its parent.
    pub session: String,
    /// The agent that started it, by session id: its row stands under that one's, in that
    /// one's section, however it is itself. None for one the person started.
    pub parent: Option<String>,
    /// How full its context is and what its session has used, where its transcript says.
    pub usage: Option<Usage>,
    /// What `detail` says is a warning, as where it meets another agent: said in the
    /// warning colour, not the quiet one.
    pub warn: bool,
    /// What its tab is called, its conversation's title or the name the person gave it,
    /// said quietly after `name`, which is the one other agents reach it by (#199). Empty
    /// where that's the name itself.
    pub title: String,
    pub family: Family,
}

/// How a row stands among a lead and its helpers (#250).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Family {
    /// The colour of the lead over it, on the line it hangs from: none under a heading, or
    /// under nothing.
    pub hangs: Option<u8>,
    /// Its own colour, where it's a lead with helpers and stands under none itself.
    pub leads: Option<u8>,
    /// Whether its helpers are folded away under it; none where it has none to fold.
    pub folded: Option<bool>,
    /// It's no agent but the quiet line over those whose starter isn't here.
    pub heading: bool,
    /// Folded, and speaking for a helper that needs the person: whether that one asks a
    /// question, read from its own words before its name goes before them.
    pub question: Option<bool>,
}

/// What hooks say that's no more than the state a row's mark already shows.
const PLAIN: [&str; 7] = [
    "",
    "Working",
    "Finished",
    "Ready",
    "Idle",
    "Waiting for you",
    "Ended",
];

impl Row {
    /// Whether it has something to say on the row under it: what it's asking, while it needs
    /// you, and otherwise what it says that's more than its state's own word, as a program's
    /// "Working · 40%".
    pub fn tells(&self) -> bool {
        self.urgency == Urgency::NeedsYou || !PLAIN.contains(&self.detail.as_str())
    }
}

/// Something the list offers to start.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Starter {
    pub name: String,
    /// The program whose mark it wears.
    pub like: String,
    /// What its row's end says it runs.
    pub runs: String,
    pub shell: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tree {
    pub branch: String,
    /// Its folder's own name.
    pub folder: Option<String>,
    pub changes: u32,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Role {
    pub name: String,
    /// The program of the agent that runs it, where Cellix starts it.
    pub like: Option<String>,
    pub installed: bool,
    /// What it's for, after why it can't start where it can't.
    pub note: String,
    /// Where it's kept.
    pub place: String,
}

/// The approved harness, in words.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct HarnessRow {
    pub title: String,
    pub note: String,
    pub paused: bool,
}

/// All of the list but the agents.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct List {
    pub starters: Vec<Starter>,
    pub trees: Vec<Tree>,
    pub roles: Vec<Role>,
    pub harness: Option<HarnessRow>,
    /// Whether an agent started here gets a worktree of its own; None where there's no box.
    pub own_worktree: Option<bool>,
    /// No agent Cellix knows was found: where it looked, and that whole, to copy.
    pub none_found: Option<(String, String)>,
    /// The login shell's PATH couldn't be read.
    pub shell_failed: bool,
    /// Docked beside a chat: short how-to, and one row for each agent.
    pub docked: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Panel {
    pub rows: Vec<Row>,
    pub list: List,
}

/// A press in the list. What it lands on is checked against what this window was sent.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Press {
    Start(u16, String),
    Tree(u16, String),
    Agent(String),
    Fold(String),
    Role(u16, String),
    NewRole,
    OwnWorktree,
}

/// A menu the workspace made for one press, in words: what its rows do stays with it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MenuRow {
    pub label: String,
    pub detail: Option<String>,
    /// A line above it.
    pub rule: bool,
    pub heading: bool,
    /// It can be picked.
    pub on: bool,
    /// The rows it opens beside it.
    pub sub: Vec<MenuRow>,
}

/// The answer to the act of this serial.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Menu {
    pub serial: u64,
    pub rows: Vec<MenuRow>,
}
