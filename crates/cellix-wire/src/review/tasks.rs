//! A task's values: what agents' hooks and the reviewer log, and the timeline worked out
//! from them, as the Task page shows it. cellix-review keeps the log and works the tasks out,
//! and re-exports these.

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

/// One thing that happened, as an agent's hooks or the reviewer report it. Times are
/// milliseconds since the epoch.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Event {
    /// The user prompted an agent: a turn begins.
    Prompt {
        at: u64,
        session: String,
        agent: String,
        text: String,
        /// The checkpoint taken as it began, where there's git.
        #[serde(default)]
        commit: Option<String>,
        /// The highest thread id then, so the threads made during the turn can be told.
        #[serde(default)]
        threads: u32,
        /// Which `Begins` was its own, where a hook logged one.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        attempt: Option<String>,
    },
    /// A hook is about to take the checkpoint for a prompt, which has the same `attempt`. Another
    /// prompt's line between the two went by meanwhile.
    Begins { at: u64, attempt: String },
    /// An agent sent a plan for review. `file` is where its text is.
    Plan {
        at: u64,
        session: String,
        agent: String,
        file: String,
    },
    /// The reviewer answered the plan at `file`.
    Answer {
        at: u64,
        file: String,
        approved: bool,
        /// What was said when sending it back.
        #[serde(default)]
        note: String,
        /// Where its versions went once approved.
        #[serde(default)]
        kept: Option<String>,
    },
    /// Tests ran during a turn.
    Test {
        at: u64,
        session: String,
        command: String,
        passed: bool,
        #[serde(default)]
        output: String,
    },
    /// The reviewer started a new task at the turn that began at `at`.
    Split { at: u64, session: String },
    /// The reviewer named a task.
    Rename { at: u64, task: String, name: String },
    /// The reviewer answered a rewrite an agent proposed in a comment: taken as it stood, or
    /// put in as a suggestion to accept or reject. The turn that was running when the comment
    /// was made holds it, so the task's history says what was accepted.
    Decision {
        at: u64,
        /// The comment whose reply proposed the rewrite.
        thread: u32,
        accepted: bool,
    },
    /// An agent changed files, or made a commit: who did what, for the audit trail. Files are
    /// as the project names them; `commit` is the one a `git commit` it ran made.
    Change {
        at: u64,
        session: String,
        agent: String,
        /// The name Cellix knows it by, its tab's or a helper's; empty outside Cellix.
        #[serde(default)]
        name: String,
        #[serde(default)]
        files: Vec<String>,
        #[serde(default)]
        commit: Option<String>,
    },
    /// The person read one turn's changes in Review: the turn, by the checkpoint it began at.
    /// It leaves what waits on their review.
    Reviewed { at: u64, commit: String },
    /// An agent attached proof of its work to the turn under way: a test's output, a screenshot
    /// of the browser, a recording. `file` is the copy kept under `.cellix/evidence`, from the
    /// project's folder; `note` says what it shows.
    Evidence {
        at: u64,
        agent: String,
        file: String,
        #[serde(default)]
        note: String,
    },
}

impl Event {
    pub fn at(&self) -> u64 {
        match self {
            Event::Prompt { at, .. }
            | Event::Begins { at, .. }
            | Event::Plan { at, .. }
            | Event::Answer { at, .. }
            | Event::Test { at, .. }
            | Event::Split { at, .. }
            | Event::Rename { at, .. }
            | Event::Decision { at, .. }
            | Event::Change { at, .. }
            | Event::Reviewed { at, .. }
            | Event::Evidence { at, .. } => *at,
        }
    }

    /// Splits sort before the prompt they split at, and renames after everything.
    pub fn rank(&self) -> u8 {
        match self {
            Event::Split { .. } => 0,
            Event::Rename { .. } => 2,
            _ => 1,
        }
    }
}

/// How a plan's review ended, or that it hasn't.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Outcome {
    Waiting,
    SentBack(String),
    /// With the folder its versions were put away in.
    Approved(Option<String>),
}

/// One version of a plan.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlanStep {
    pub at: u64,
    /// Counting from one, within the task.
    pub version: usize,
    pub file: String,
    pub outcome: Outcome,
    /// When it was answered.
    pub answered: Option<u64>,
}

/// A test run during a turn.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TestStep {
    pub at: u64,
    pub command: String,
    pub passed: bool,
    pub output: String,
}

/// One prompt and what the agent did with it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TurnStep {
    pub at: u64,
    /// Counting from one, within the task.
    pub number: usize,
    pub text: String,
    /// The checkpoint taken as it began.
    pub commit: Option<String>,
    /// The next checkpoint, as the next turn in the project began, or None while this is the
    /// last: then what it changed runs up to the tree as it is.
    pub until: Option<String>,
    /// When the next turn in the project began.
    pub ended: Option<u64>,
    pub tests: Vec<TestStep>,
    /// Thread ids made while it was the latest turn: above the first, up to the second.
    pub threads: (u32, Option<u32>),
    /// The reviewer's answers to rewrites proposed in it, oldest first, each under the
    /// comment whose reply proposed it.
    pub decisions: Vec<DecisionStep>,
}

/// The reviewer's answer to a rewrite an agent proposed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DecisionStep {
    pub at: u64,
    /// The comment whose reply proposed the rewrite.
    pub thread: u32,
    /// Taken as it stood, or put in as a suggestion to accept or reject.
    pub accepted: bool,
}

impl TurnStep {
    /// Whether another turn began after it and the tree as that one began wasn't saved: what
    /// this one changed can't be told from what came later.
    pub fn end_unsaved(&self) -> bool {
        self.ended.is_some() && self.until.is_none()
    }

    /// Whether what it wrote can be taken back by itself.
    pub fn can_undo(&self) -> bool {
        self.commit.is_some() && !self.end_unsaved()
    }

    /// Whether a thread was made while this turn was the latest.
    pub fn holds_thread(&self, id: u32) -> bool {
        id > self.threads.0 && self.threads.1.is_none_or(|last| id <= last)
    }

    /// Whether any test run in it failed and none passed after.
    pub fn tests_failing(&self) -> bool {
        self.tests.last().is_some_and(|t| !t.passed)
    }
}

/// Something in a task's timeline.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Step {
    Plan(PlanStep),
    Turn(TurnStep),
}

impl Step {
    pub fn at(&self) -> u64 {
        match self {
            Step::Plan(plan) => plan.at,
            Step::Turn(turn) => turn.at,
        }
    }
}

/// One piece of agent work.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Task {
    /// The session and when the task began, which no later event changes.
    pub id: String,
    pub name: String,
    /// Whether the reviewer named it.
    pub named: bool,
    pub agent: String,
    pub session: String,
    pub steps: Vec<Step>,
}

impl Task {
    pub fn started(&self) -> u64 {
        self.steps.first().map_or(0, Step::at)
    }

    /// When the last thing in it happened.
    pub fn latest(&self) -> u64 {
        self.steps
            .iter()
            .map(|s| match s {
                Step::Plan(p) => p.answered.unwrap_or(p.at),
                Step::Turn(t) => t.tests.last().map_or(t.at, |r| r.at),
            })
            .max()
            .unwrap_or(0)
    }

    pub fn turns(&self) -> impl DoubleEndedIterator<Item = &TurnStep> {
        self.steps.iter().filter_map(|s| match s {
            Step::Turn(t) => Some(t),
            Step::Plan(_) => None,
        })
    }

    pub fn plans(&self) -> impl DoubleEndedIterator<Item = &PlanStep> {
        self.steps.iter().filter_map(|s| match s {
            Step::Plan(p) => Some(p),
            Step::Turn(_) => None,
        })
    }

    /// The plan waiting for the reviewer, if one is.
    pub fn waiting_plan(&self) -> Option<&PlanStep> {
        self.plans().rev().find(|p| p.outcome == Outcome::Waiting)
    }

    pub fn approved(&self) -> bool {
        self.plans()
            .any(|p| matches!(p.outcome, Outcome::Approved(_)))
    }
}

/// A plan's versions as files, oldest first, the one at `step.file` last. While the plan is in
/// review its earlier versions sit beside it; once approved they're in the folder it was put
/// away in.
pub fn plan_versions(task: &Task, step: &PlanStep) -> Vec<PathBuf> {
    let path = PathBuf::from(&step.file);
    let folder = task
        .plans()
        .filter(|p| p.file == step.file)
        .find_map(|p| match &p.outcome {
            Outcome::Approved(Some(kept)) => Some(PathBuf::from(kept)),
            _ => None,
        })
        .or_else(|| path.parent().map(Path::to_path_buf))
        .unwrap_or_default();
    let count = task.plans().filter(|p| p.file == step.file).count();
    (1..=count)
        .map(|version| {
            if version == count {
                folder.join("Plan.md")
            } else {
                folder.join(format!("Plan v{version}.md"))
            }
        })
        .collect()
}

/// Milliseconds since the epoch, now.
pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}
