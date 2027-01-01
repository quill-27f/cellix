//! The Task page of a window drawn from data (1.107): one piece of agent work, sent while a
//! window has its page open. The window steps through it by itself; a press names the task and
//! the step it was drawn with, so what has moved since is never what's undone or answered.

use serde::{Deserialize, Serialize};

use crate::agent::AgentState;
use crate::review::tasks::{Step, Task};

/// First window with the page.
pub const SINCE: u16 = 107;

/// The most bytes sent of a prompt or a note, and of a plan's version.
pub const WORDS: usize = 4096;
pub const PLAN: usize = 256 * 1024;
/// The most files listed of one turn.
pub const FILES: usize = 1000;

/// A step of a task, by what it is and when: the log only grows, so no later one takes its
/// place.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct At {
    pub plan: bool,
    pub at: u64,
}

impl At {
    pub fn of(step: &Step) -> Self {
        Self {
            plan: matches!(step, Step::Plan(_)),
            at: step.at(),
        }
    }
}

/// A task to switch to.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Listed {
    pub id: String,
    pub name: String,
    pub agent: String,
    pub turns: u32,
    /// Its plan waits for the person.
    pub waiting: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct File {
    pub path: String,
    pub status: char,
    pub added: u32,
    pub removed: u32,
}

/// What the turn that began at `turn` changed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Changes {
    pub turn: u64,
    pub files: Vec<File>,
    /// Of all of them, where `files` holds the first `FILES`.
    pub count: u32,
    pub added: u32,
    pub removed: u32,
}

/// A comment made during one of the task's turns.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Comment {
    pub id: u32,
    pub file: String,
    pub line: u32,
    pub text: String,
    pub replies: u32,
    pub resolved: bool,
}

/// The text of a version of the plan, or None where it's no longer on disk.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Plan {
    pub at: u64,
    pub text: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Page {
    /// The tasks here, the one worked on last first.
    pub list: Vec<Listed>,
    /// The one in view, its prompts and notes cut to `WORDS` and its tests without output.
    pub task: Option<Task>,
    pub changes: Vec<Changes>,
    /// How full the agent's context was as a turn began and ended, by when the turn began.
    pub contexts: Vec<(u64, (u64, u64))>,
    pub comments: Vec<Comment>,
    /// What its agent is doing, where this is the task it's on.
    pub state: Option<AgentState>,
    /// The plan that waits for an answer here.
    pub pending: Option<String>,
    /// The chosen step's text, where that's a plan's version.
    pub plan: Option<Plan>,
    /// When another session's last turn in the project began.
    pub others: Option<u64>,
    pub in_git: bool,
    pub log_behind: bool,
}

/// What a button or a row of the chosen step does.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Do {
    ReviewAll,
    ReviewTurn,
    UndoTurn,
    UndoFromHere,
    /// Reviews the turn at one file it changed.
    File(String),
    /// Opens what a test run printed.
    Test(u32),
    /// Goes to a comment's place.
    Thread(u32),
    Approve,
    SendBack,
    OpenPlan,
    ComparePlan,
    Transcript,
    /// A new task starts at this turn.
    Split,
    #[serde(other)]
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Press {
    /// Send the page and keep it as it is: of this task, or of the one worked on last.
    Open(Option<String>),
    Close,
    /// The step in view, whose plan's text is wanted.
    Look {
        task: String,
        step: At,
    },
    Do {
        task: String,
        step: At,
        what: Do,
    },
    Rename {
        task: String,
        name: String,
    },
    #[serde(other)]
    Unknown,
}
