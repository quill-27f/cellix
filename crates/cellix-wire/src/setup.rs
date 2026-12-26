//! The content a Project setup window can show and the controls on it.
//! Draft files, launch requests and approval records stay on the server.

use serde::{Deserialize, Serialize};

/// How a piece of work's roles work together.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    /// Each role reports only to the lead, and doesn't message the others.
    #[default]
    Subagents,
    /// The roles message each other directly, and tell the lead when they're done.
    Team,
}

impl Mode {
    /// Its name on a choice.
    pub fn label(self) -> &'static str {
        match self {
            Mode::Subagents => "Subagents",
            Mode::Team => "Team",
        }
    }

    /// What choosing it changes, in a line.
    pub fn line(self) -> &'static str {
        match self {
            Mode::Subagents => "Each role reports only to the lead.",
            Mode::Team => "Roles message each other directly.",
        }
    }
}

/// Where the person can resolve a blocked start on this machine.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Eq, PartialEq)]
pub enum LeadHelp {
    Terminal,
    Agents,
    Settings,
}

impl LeadHelp {
    pub fn label(self) -> &'static str {
        match self {
            Self::Terminal => "Open terminal",
            Self::Agents => "Open Agents",
            Self::Settings => "Open Settings",
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct LeadIssue {
    pub why: String,
    pub help: Option<LeadHelp>,
    /// It can't be told whether a lead runs: it's not said to have failed.
    pub unsure: bool,
}

/// What a person picks among, in the order shown.
pub const WORKFLOWS: [(&str, &str); 3] = [
    ("single-lead", "Single lead"),
    ("independent-review", "Lead + reviewer"),
    ("native-design", "Lead + designer"),
];
/// Where the page is.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// An existing project's first screen: scan with an agent, or answer the questions.
    Choose,
    Outcome,
    Team,
    Review,
    /// Manage harness: the approved harness as it runs, and what changes it.
    Manage,
}

/// The kinds of work, as the toggles name them.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Engineering,
    Ui,
    Science,
}

pub const KINDS: [(Kind, &str, &str); 3] = [
    (Kind::Engineering, "Engineering", "engineering"),
    (Kind::Ui, "UI", "ui"),
    (Kind::Science, "Science", "science"),
];

/// What science delivers: experiments alone, or a paper, a system in production, or both.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub enum Deliverable {
    Experiments,
    Publication,
    Production,
    Both,
}

pub const DELIVERABLES: [(Deliverable, &str); 4] = [
    (Deliverable::Experiments, "Experiments"),
    (Deliverable::Publication, "Publication"),
    (Deliverable::Production, "Production"),
    (Deliverable::Both, "Both"),
];

/// The leads a person picks among: None for Cellix to recommend one.
pub const LEADS: [(Option<&str>, &str); 3] = [
    (None, "Recommended"),
    (Some("claude"), "Claude Code"),
    (Some("codex"), "Codex"),
];

/// A text box on the page.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    /// The objective, on the Outcome step, or on the Review while it's being edited.
    Objective,
    /// A criterion being added.
    Criterion,
    /// Why, for a change Manage harness is asking about.
    Reason,
}

/// What a press lands on.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub enum Hit {
    Scan,
    Answer,
    Step(Step),
    Field(Field),
    Kind(Kind),
    Deliverable(Deliverable),
    RemoveCriterion(usize),
    AddCriterion,
    Lead(Option<String>),
    Workflow(String),
    RoleAgent(String, String),
    EditObjective,
    StartLead,
    Next,
    Back,
    Cancel,
    SaveDraft,
    Approve,
    Manage,
    ScanAgain,
    Close,
    /// Manage harness's: pause or resume work, move the lead, mark an agent available or
    /// not, open the approved harness's Review, start over or remove the harness, and the
    /// foot's answer to what it asks.
    Pause,
    Resume,
    MoveLead(String),
    Available(String, bool),
    OpenReview,
    StartOver,
    RemoveHarness,
    /// Team's: pick the agent a role opens in, by its file's name, and open those of the
    /// harness's own with the lead.
    TeamAgent(String, String),
    OpenTeam,
    LeadHelp(LeadHelp),
    /// To assign's Give: a pinned to-do, by its id, to the session the harness would pick;
    /// and its ▾, the menu of everyone else.
    Assign(String),
    GiveMenu(String),
    /// Now's one press: the next to-do, by its id, given to who takes it.
    GiveNext(String),
    /// Now's: the lead's tab brought to the front.
    GoToLead,
    /// Now's, when the lead didn't start: the lead moved to this agent and started there.
    StartIn(String),
    /// Team's: a role that isn't open, opened in its agent.
    OpenRole(String),
    /// Team's, on a role nobody is: the menu of agents here that could be it (#198).
    LinkRole(String),
    /// Team's, on a role one agent is: that agent no longer that role; it runs on (#198).
    UnlinkRole(String),
    /// Harness settings, folded or unfolded.
    Settings,
    /// Assign's question: run the work as subagents or as a team.
    GiveAs(Mode),
    /// Reported's: the person has dealt with this report, by its id.
    ClearProblem(u64),
    /// Harness settings' Pace: fast, or the time the work needs.
    Fast(bool),
    /// Harness settings' Time limit, in minutes, or none.
    Limit(Option<u32>),
    /// The Review's, where the recorded approval can't be matched to its folder: asks, in
    /// the foot, to set it aside (#163).
    SetAside,
    Confirm,
    CancelAsk,
}

/// The approved harness as Manage harness shows it, read from its history
/// (`harness_revisions::manage`).
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct Manage {
    pub revision: String,
    /// The workflow, as the Review names it.
    pub workflow: String,
    /// The pause in force: its request, its reason and when, in seconds.
    pub paused: Option<(String, String, u64)>,
    /// The last pause or resume: whether it paused, its reason and when.
    pub last_change: Option<(bool, String, u64)>,
    pub lead: Option<String>,
    /// Whether who leads is recorded, as starting the lead or moving it records it: work is
    /// given out only by a recorded lead.
    pub lead_recorded: bool,
    /// The first agent after the lead that the harness falls back to.
    pub fallback: Option<String>,
    /// The coordination record's sequence, which a change is made against.
    pub sequence: u64,
    pub agents: Vec<AgentState>,
    /// This revision's reviews: assigned, passed, changes asked, waiting.
    pub reviews: [usize; 4],
    pub pinned: usize,
    pub accepted: usize,
    pub cost: Option<f64>,
    /// What the evaluation suggests changing, in its words.
    pub suggestions: Vec<String>,
    /// Work pinned to this revision that can be given out now.
    pub work: Vec<Work>,
    /// Work given out and not reported yet, by its to-do's number ("#2").
    pub out: Vec<String>,
    /// The same work as Now says it: its number, title and when it went out.
    pub doing: Vec<Doing>,
    /// When the revision was approved, in seconds, where the record says.
    pub approved_at: Option<u64>,
    /// How the person wants work paced, as agents are told it: fast, or the time it needs,
    /// and a time limit in minutes.
    pub fast: bool,
    pub limit: Option<u32>,
    /// What agents reported wrong with their task or setup, not cleared yet, newest first.
    pub problems: Vec<Reported>,
}

/// What an agent reported wrong, as Manage harness shows it until the person clears it.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct Reported {
    pub id: u64,
    /// The name the agent goes by here.
    pub by: String,
    /// The to-do it's about, as the agent named it.
    pub task: Option<String>,
    pub text: String,
    /// When, in seconds.
    pub at: u64,
}

/// Work given out and not reported yet, as Now's Doing says it.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct Doing {
    pub number: Option<u64>,
    pub title: String,
    /// When it went out, in milliseconds since the epoch.
    pub since: Option<u64>,
}

/// A to-do pinned to the approved harness that nobody has, and the stage it's at, as
/// `harness_revisions::manage::read` finds it.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct Work {
    pub task: String,
    /// Its number in the workspace's to-dos, `#12`, as the lead names it; None for a pin
    /// whose to-do isn't in the list.
    pub number: Option<u64>,
    pub title: String,
    /// The to-dos it waits on that aren't done yet, by number ("#1"): it can't go out first.
    pub after: Vec<String>,
    /// The workflow's stage and the role whose it is; None for work the lead does itself.
    pub stage: Option<String>,
    pub role: Option<String>,
    /// Taken by a session of its own, apart from the lead's.
    pub separate: bool,
    /// Done by the lead's own helpers, which it has to be able to start.
    pub delegate: bool,
    pub capabilities: Vec<String>,
    /// The providers the role would rather run on, first first.
    pub preferred: Vec<String>,
}

/// An agent the harness can use, with what was last said of it.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct AgentState {
    pub id: String,
    /// Reported available or not; None where nobody has said.
    pub available: Option<bool>,
    /// The reason last given for it, and when.
    pub said: Option<(String, u64)>,
}

/// An approved plan given out to the roles, as Manage harness shows it under Work's state.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
pub struct PlanShown {
    /// Where each step is, a line each: "Step 1 · Tester tab", "Step 2 · waits on 1".
    pub lines: Vec<String>,
    /// Quietly under them: what started together and how the roles work.
    pub caption: String,
    /// The steps out with a role, which State says are being worked on.
    pub out: Vec<u32>,
}

/// A change Manage harness asks about in its foot before it's made.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub enum Ask {
    Pause,
    Resume,
    Lead(String),
    Available(String, bool),
    /// Take the harness off and set up a new one: an agent reads the project, or the
    /// questions.
    StartOver,
    /// Take the harness off and work without one.
    Remove,
    /// Keep aside the recorded approval that can't be matched to this folder (#163), so the
    /// harness is approved again.
    SetAside,
    /// Give `work` out: delegated by `leader` for `worker` to pull, by their tabs' names, and
    /// the tabs as the person knows them ("the Project lead tab"), to say: a broker's name,
    /// `harness-lead-ed7a41364c1b`, told them nothing (13 December 2026).
    Assign {
        work: Box<Work>,
        leader: String,
        worker: String,
        tabs: (String, String),
    },
}

impl Hit {
    /// Whether the keyboard stops on it: a text box takes typing, the rest a press.
    pub fn field(&self) -> Option<Field> {
        match self {
            Hit::Field(field) => Some(*field),
            _ => None,
        }
    }
}

/// What a project's folder says of itself, as setup reads it: the paths it found and why it
/// suggests a kind of work.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct Seen {
    pub docs: bool,
    pub paths: Vec<String>,
    pub hints: Vec<String>,
}

/// A role Manage harness's Team can open: the harness's own, then the project's.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct Role {
    /// Its file's name without `.md`, which a pick is kept by.
    pub stem: String,
    pub name: String,
    /// Its stages in the approved workflow, or what it says it does.
    pub does: String,
    /// The project lead, opened as the approved harness's lead through the broker, in the
    /// agent that leads: moving the lead is what changes that.
    pub lead: bool,
    /// What it opens in: `claude` or `codex`; None where neither is installed.
    pub agent: Option<String>,
    pub ticked: bool,
    /// Open in a tab of the side pane already.
    pub running: bool,
    /// What its tab is doing, while it's open: "free", "working" or "needs you".
    pub word: String,
    /// Every agent here that is this role, by its name, oldest first, when there's more than
    /// one: Give picks the last (#198).
    pub open: Vec<String>,
    /// The one agent that is this role, by its tab's name, as the person knows it (#198).
    pub called: Option<String>,
    /// An agent here other than the lead could be linked to it, which Link an agent… offers
    /// while nobody is this role (#198).
    pub linkable: bool,
    /// One of the approved harness's own roles, which open once the lead has started.
    pub harness: bool,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origin {
    New,
    Saved,
    Offered,
    Approved,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct ReviewRole {
    pub id: String,
    pub name: String,
    pub agent: String,
    pub work: String,
}

/// Only the parts of a proposal printed on the Review page.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Review {
    pub objective: String,
    pub criteria: Vec<String>,
    pub kinds: Vec<String>,
    pub workflow: String,
    pub workflow_name: String,
    pub lead: Option<String>,
    pub roles: Vec<ReviewRole>,
    pub checks: Vec<(String, String)>,
    pub reasons: std::collections::BTreeMap<String, String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Shown {
    pub folder: String,
    pub name: String,
    pub step: Step,
    pub origin: Origin,
    pub state: String,
    pub objective: String,
    pub kinds: Vec<Kind>,
    pub deliverable: Deliverable,
    pub criteria: Vec<String>,
    pub lead: Option<String>,
    pub workflow: String,
    pub recommended: String,
    pub stages: Vec<(String, String)>,
    pub proposal: Option<Review>,
    pub criterion: Option<String>,
    pub editing: Option<String>,
    pub start_lead: bool,
    pub focus: Option<Hit>,
    pub note: Option<(String, bool)>,
    pub refused: Option<String>,
    pub set_aside: bool,
    pub scanning: bool,
    pub scanner: bool,
    pub seen: Seen,
    pub starting: bool,
    pub team_note: Option<(String, bool)>,
    pub work_note: Option<(String, bool)>,
    pub lead_failed: bool,
    pub lead_why: Option<LeadIssue>,
    pub settings_open: bool,
    pub manage: Option<Manage>,
    pub ask: Option<Ask>,
    pub reason: String,
    pub team: Vec<Role>,
    pub team_agents: Vec<String>,
    pub plan: Option<PlanShown>,
    pub give_as: Mode,
}

/// A window acts on the revision it last drew. Closing and reopening advances it too.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Page {
    pub revision: u64,
    pub shown: Shown,
    pub menu: Option<Menu>,
}

/// Edits travel with the press that uses them. No key round trips while typing.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct Press {
    pub edits: Vec<(Field, String)>,
    pub gesture: Gesture,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub enum Gesture {
    Choose { from: Hit, row: usize },
    Press(Hit),
    Enter(Field),
    Escape,
}

/// A menu is part of the revision it was opened on. Its actions stay on the
/// server, so a client can only pick an agent or a role it was offered.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct Menu {
    pub from: Hit,
    pub rows: Vec<MenuRow>,
}
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct MenuRow {
    pub label: String,
    pub detail: Option<String>,
    pub note: Option<String>,
    pub icon: Option<cellix_render::Icon>,
    pub heading: bool,
}
