//! The Project setup page: a harness set up in a tab of its own, as Settings is, in place of
//! the terminal's questions. An existing project first picks between an agent that reads it
//! and the questions; a new one answers them (the outcome, then the team); and every way ends
//! on the Review, where the harness is shown in words and any part of it changes in place,
//! through the same `harness_setup::apply` the terminal's numbered changes use.
//!
//! Laid out once by a pen that either draws or only notes where its controls are, so what's
//! pressed is what was drawn there, as Compass's page is.

use std::path::{Path, PathBuf};

use cellix_render::{Bounds, Font, Grid, Icon, Measure, Rect, Rgb, Style};

use crate::fanout::Mode;
use crate::field::TextBox;
use crate::harness::Proposal;
use crate::harness_setup::{self as setup, LeadHelp, LeadIssue};
use crate::palette::Input;
use crate::theme::{Theme, mix};

/// Words that explain, smaller than a row's own.
const NOTE: u8 = 90;
/// A page's title, as Settings' is.
const TITLE: u8 = 160;
/// The Review's own heading, a little smaller than the questions' title.
const HEADING: u8 = 115;
/// A section's heading in capitals.
const CAPS: u8 = 80;
/// The questions' column, and the Review's, at most: 60 and 70 columns, the boards' 540 and
/// 630 px.
const QUESTIONS_WIDTH: u16 = 60;
const REVIEW_WIDTH: u16 = 70;
/// The Review's labels' column, with the cell after it: the board's 108 px and its gap.
const LABEL: u16 = 13;
/// A role's name's column.
const ROLE_NAME: u16 = 15;
/// Under this many columns the Review stacks a label over what it labels, and a row of
/// choices too long for its row puts each on a row of its own.
const NARROW: u16 = 52;
/// The rows the foot takes: a row of air with its rule, the buttons, and a row of air under
/// them, so neither the rule nor the sheet's edge stands within 8 px of a button.
const FOOT_ROWS: u16 = 3;
/// A tag's air either side of its words, in columns where there are pixels: about 10 px.
const TAG_PAD: f32 = 0.6;
/// A tag's air either side of its words in pixels, which no column is narrower than.
const TAG_AIR_PX: f32 = 10.0;
/// A ghost button's air either side of its words under the pointer, in columns: 5 px.
const GHOST_AIR: f32 = 0.3;
/// How far the foot's controls are lowered in their row, so they stand midway between the
/// foot's rule and the sheet's edge: 28 px over them and 54 under left the space at the
/// foot the person has faulted before.
const FOOT_DROP: f32 = 0.25;
/// The switch at the Review's foot.
const START_LEAD: &str = "Start the lead";

/// Where the page is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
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
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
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
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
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

/// Where what the Review shows came from.
#[derive(Debug)]
pub enum Origin {
    /// Answers given here, not saved yet.
    New,
    /// The workspace's saved draft, as it was read: changes are saved over only it.
    Saved(Proposal),
    /// An agent's proposal, and the draft that was saved when it was offered, if any.
    Offered { saved: Option<Proposal> },
    /// Approved as it's saved: shown, not changed here.
    Approved,
}

/// A text box on the page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    /// The objective, on the Outcome step, or on the Review while it's being edited.
    Objective,
    /// A criterion being added.
    Criterion,
    /// Why, for a change Manage harness is asking about.
    Reason,
}

/// What a press lands on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Hit {
    Scan,
    Answer,
    Step(Step),
    Field(Field),
    Kind(Kind),
    Deliverable(Deliverable),
    RemoveCriterion(usize),
    AddCriterion,
    Lead(Option<&'static str>),
    Workflow(&'static str),
    RoleAgent(String, &'static str),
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
    TeamAgent(String, &'static str),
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
    GiveAs(crate::fanout::Mode),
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
#[derive(Clone, Debug, Default, PartialEq)]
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
#[derive(Clone, Debug, Default, PartialEq, Eq)]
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
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Doing {
    pub number: Option<u64>,
    pub title: String,
    /// When it went out, in milliseconds since the epoch.
    pub since: Option<u64>,
}

/// A to-do pinned to the approved harness that nobody has, and the stage it's at, as
/// `harness_revisions::manage::read` finds it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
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
#[derive(Clone, Debug, PartialEq)]
pub struct AgentState {
    pub id: String,
    /// Reported available or not; None where nobody has said.
    pub available: Option<bool>,
    /// The reason last given for it, and when.
    pub said: Option<(String, u64)>,
}

/// An approved plan given out to the roles, as Manage harness shows it under Work's state.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PlanShown {
    /// Where each step is, a line each: "Step 1 · Tester tab", "Step 2 · waits on 1".
    pub lines: Vec<String>,
    /// Quietly under them: what started together and how the roles work.
    pub caption: String,
    /// The steps out with a role, which State says are being worked on.
    pub out: Vec<u32>,
}

/// A role Manage harness's Team can open: the harness's own, then the project's.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TeamRole {
    /// Its file's name without `.md`, which a pick is kept by.
    pub stem: String,
    pub name: String,
    /// Its stages in the approved workflow, or what it says it does.
    pub does: String,
    /// The project lead, opened as the approved harness's lead through the broker, in the
    /// agent that leads: moving the lead is what changes that.
    pub lead: bool,
    /// What it opens in: `claude` or `codex`; None where neither is installed.
    pub agent: Option<&'static str>,
    pub ticked: bool,
    /// Open in a tab of the side pane already.
    pub running: bool,
    /// What its tab is doing, while it's open: "free", "working" or "needs you".
    pub word: &'static str,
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
    /// What the agent it opens in is told first: the role's file.
    pub prompt: String,
}

/// A change Manage harness asks about in its foot before it's made.
#[derive(Clone, Debug, PartialEq, Eq)]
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
#[derive(Clone, Debug, Default)]
pub struct Seen {
    pub paths: Vec<String>,
    pub hints: Vec<String>,
}

impl Seen {
    /// Reads `root` as the terminal's setup does (`harness::assessment::assess`), and the
    /// tests and CI the Harness Architect reads too.
    pub fn read(root: &Path) -> (Self, Vec<Kind>, Deliverable) {
        let report = crate::harness::assessment::assess(root);
        let mut kinds = Vec::new();
        let mut deliverable = Deliverable::Experiments;
        let mut hints = Vec::new();
        for suggestion in &report.inferred_modules {
            hints.push(suggestion.reason.to_string());
            match suggestion.module {
                "publication" => {
                    kinds.push(Kind::Science);
                    deliverable = Deliverable::Publication;
                }
                "ui" => kinds.push(Kind::Ui),
                "science" => kinds.push(Kind::Science),
                "engineering" => kinds.push(Kind::Engineering),
                _ => {}
            }
        }
        if kinds.is_empty() {
            kinds.push(Kind::Engineering);
        }
        let mut paths: Vec<String> = report
            .observed_paths
            .iter()
            .map(|p| p.to_string())
            .collect();
        for extra in ["tests", ".github/workflows", ".gitlab-ci.yml", "test"] {
            if root.join(extra).exists() {
                paths.push(extra.to_string());
            }
        }
        (Self { paths, hints }, kinds, deliverable)
    }

    fn has(&self, any: &[&str]) -> bool {
        self.paths.iter().any(|p| {
            any.iter()
                .any(|a| p == a || p.starts_with(&format!("{a}/")))
        })
    }
}

/// The page.
pub struct Page {
    pub root: PathBuf,
    /// The project's name: its folder's.
    pub name: String,
    pub step: Step,
    /// Answers to the questions.
    pub objective: TextBox,
    pub kinds: Vec<Kind>,
    pub deliverable: Deliverable,
    pub criteria: Vec<String>,
    pub lead: Option<&'static str>,
    /// The workflow picked, or None for the one the kinds call for.
    pub workflow: Option<&'static str>,
    /// What the Review shows and changes.
    pub proposal: Option<Proposal>,
    pub origin: Origin,
    /// An agent's reasons for its choices, as `harness_setup::reason` reads them.
    pub reasons: Option<serde_json::Value>,
    /// The box a criterion is typed into, while it's open.
    pub criterion: Option<TextBox>,
    /// The Review's objective, while it's being edited.
    pub editing: Option<TextBox>,
    pub start_lead: bool,
    /// The control with the keyboard.
    pub focus: Option<Hit>,
    /// Rows of the page scrolled past its top.
    pub top: u16,
    /// What the last thing done came to, and whether it's a problem.
    pub note: Option<(String, bool)>,
    /// Why the workspace's recorded approval can't be used, where it can't: shown above the
    /// note while the page is open, so a refused approval isn't taken for none (#163).
    pub refused: Option<String>,
    /// Whether the refusal is one setting the record aside answers: a record that can't be
    /// matched to its folder (`harness_revisions::unmatched`).
    pub set_aside: bool,
    /// When the foot asked to set the approval aside, by the app's clock: its Set aside is
    /// taken only once it has stood there `DIALOG_ARM`, as other answers that lose something.
    pub asked_at: Option<std::time::Instant>,
    /// How many clicks in a row the press now being used is (1 for a key): the second of a
    /// double click never sets an approval aside, wherever it lands.
    pub clicks: u8,
    /// The Harness Architect's session while it reads, by its serial.
    pub scanning: Option<u64>,
    /// The agent a scan starts: None where neither Claude Code nor Codex is installed.
    pub scanner: Option<&'static str>,
    pub seen: Seen,
    /// What starting the lead came to, once the broker answers.
    pub lead_start: Option<std::sync::mpsc::Receiver<Result<String, LeadIssue>>>,
    /// The roles Team opens once the lead has started, and none if it doesn't: a reviewer
    /// with no lead to give it work sat waiting on nothing (the person, 13 December 2026).
    pub after_lead: Vec<TeamRole>,
    /// What Team's last press came to, under its button, where it was pressed.
    pub team_note: Option<(String, bool)>,
    /// What To assign's last press came to, under its rows, where it was pressed: said at
    /// the page's top, a refusal went unseen and Assign read as doing nothing (the person, 13
    /// December 2026).
    pub work_note: Option<(String, bool)>,
    /// Whether Team's last start of the lead failed, for the state to say so.
    pub lead_failed: bool,
    /// Why it failed, in the person's words, for Now to say beside Retry.
    pub lead_why: Option<LeadIssue>,
    /// Harness settings unfolded: Pause, who leads, the agents it can use, replace or remove.
    pub settings_open: bool,
    /// The lead is started once the move the foot asks about is made: Now's "Start in …
    /// instead".
    pub start_after_move: bool,
    /// The lead told of work given out, and its answer to come.
    pub telling: Option<(String, std::sync::mpsc::Receiver<String>)>,
    /// Manage harness's view of the approved harness.
    pub manage: Option<Manage>,
    /// When Manage harness last read it, to see work the lead pins as it pins it.
    pub manage_read: Option<std::time::Instant>,
    /// The change Manage harness is asking about, and the reason being typed for it.
    pub ask: Option<Ask>,
    pub reason: TextBox,
    /// The roles Team can open, and the agents it offers them, installed, of Claude Code and
    /// Codex.
    pub team: Vec<TeamRole>,
    pub team_agents: Vec<&'static str>,
    /// An approved plan's steps given out to the roles (`app::fan_out`).
    pub plan: Option<PlanShown>,
    /// How the roles work on the work Assign gives out: as subagents or as a team.
    pub give_as: crate::fanout::Mode,
}

impl Page {
    /// Whether the lead's last start left it open whether it runs.
    pub(crate) fn lead_unsure(&self) -> bool {
        self.lead_failed && self.lead_why.as_ref().is_some_and(|issue| issue.unsure)
    }

    /// A page for `root`, on the questions, or for an existing project on its first screen.
    pub fn new(root: &Path, adopt: bool) -> Self {
        let (seen, kinds, deliverable) = Seen::read(root);
        Self {
            root: root.to_path_buf(),
            name: crate::compass_view::folder_name(root),
            step: if adopt { Step::Choose } else { Step::Outcome },
            objective: TextBox::new(""),
            kinds,
            deliverable,
            criteria: Vec::new(),
            lead: None,
            workflow: None,
            proposal: None,
            origin: Origin::New,
            reasons: None,
            criterion: None,
            editing: None,
            start_lead: true,
            focus: (!adopt).then_some(Hit::Field(Field::Objective)),
            top: 0,
            note: None,
            refused: None,
            set_aside: false,
            asked_at: None,
            clicks: 1,
            scanning: None,
            scanner: None,
            seen,
            lead_start: None,
            after_lead: Vec::new(),
            team_note: None,
            work_note: None,
            telling: None,
            lead_failed: false,
            lead_why: None,
            settings_open: false,
            start_after_move: false,
            manage_read: None,
            manage: None,
            ask: None,
            reason: TextBox::new(""),
            team: Vec::new(),
            team_agents: Vec::new(),
            plan: None,
            give_as: crate::fanout::Mode::default(),
        }
    }

    /// The page on Manage harness, for the approved harness as `manage` reads it.
    pub fn managing(root: &Path, manage: Manage) -> Self {
        let mut page = Self::new(root, false);
        page.step = Step::Manage;
        page.focus = None;
        page.manage = Some(manage);
        page
    }

    /// The page on the Review of `proposal`, which came from `origin`.
    pub fn reviewing(root: &Path, proposal: Proposal, origin: Origin) -> Self {
        let mut page = Self::new(root, false);
        page.answers_from(&proposal);
        page.proposal = Some(proposal);
        page.origin = origin;
        page.step = Step::Review;
        page.focus = None;
        page
    }

    /// Whether the Review only shows: an approved harness changes in Manage harness.
    pub fn read_only(&self) -> bool {
        matches!(self.origin, Origin::Approved)
    }

    /// The kinds of work the answers ask for, as the catalog names them.
    pub fn asked_kinds(&self) -> Vec<&'static str> {
        let mut out: Vec<&'static str> = KINDS
            .iter()
            .filter(|(kind, _, _)| self.kinds.contains(kind))
            .map(|(_, _, id)| *id)
            .collect();
        if self.kinds.contains(&Kind::Science) {
            match self.deliverable {
                Deliverable::Experiments => {}
                Deliverable::Publication => out.push("publication"),
                Deliverable::Production => out.push("production"),
                Deliverable::Both => out.extend(["publication", "production"]),
            }
        }
        out
    }

    /// The answers as a proposal shows them, so the questions open on what the Review had.
    pub fn answers_from(&mut self, proposal: &Proposal) {
        self.objective = TextBox::new(&proposal.contract.objective);
        self.criteria = proposal.contract.acceptance_criteria.clone();
        let kinds = setup::kinds(proposal);
        let has = |id: &str| kinds.iter().any(|k| k == id);
        self.kinds = KINDS
            .iter()
            .filter(|(_, _, id)| has(id))
            .map(|(kind, _, _)| *kind)
            .collect();
        self.deliverable = match (has("publication"), has("production")) {
            (true, true) => Deliverable::Both,
            (true, false) => Deliverable::Publication,
            (false, true) => Deliverable::Production,
            (false, false) => Deliverable::Experiments,
        };
        self.lead = LEADS
            .iter()
            .find(|(id, _)| *id == proposal.strategy.preferred_lead.as_deref())
            .and_then(|(id, _)| *id);
        self.workflow = setup::WORKFLOWS
            .iter()
            .find(|(id, _)| *id == setup::workflow_id(proposal))
            .map(|(id, _)| *id);
    }

    /// The workflow the Team step shows as picked: the person's, or the one the kinds call
    /// for.
    pub fn workflow_shown(&self) -> &'static str {
        self.workflow.unwrap_or_else(|| self.workflow_recommended())
    }

    /// The workflow the kinds of work call for.
    pub fn workflow_recommended(&self) -> &'static str {
        let kinds = self.asked_kinds();
        crate::harness::preview("x", &kinds, &[], None)
            .map(|p| crate::harness::workflow::recommended(&p))
            .unwrap_or("single-lead")
    }

    /// The Review's state, as its tag says it.
    pub fn state(&self) -> &'static str {
        match &self.origin {
            Origin::New => "Draft, not saved",
            // Approved once, by a record that can't be used now (#163).
            Origin::Saved(saved)
                if self.proposal.as_ref() == Some(saved) && self.refused.is_some() =>
            {
                "Approval can't be used"
            }
            Origin::Saved(saved) if self.proposal.as_ref() == Some(saved) => {
                "Draft saved, not approved"
            }
            Origin::Saved(_) => "Changes not saved",
            Origin::Offered { .. } => "Proposed by Harness Architect",
            Origin::Approved => "Approved",
        }
    }

    /// The text box with the keyboard, if one has it.
    pub fn field_mut(&mut self) -> Option<&mut TextBox> {
        match self.focus.as_ref()?.field()? {
            Field::Objective if self.step == Step::Review => self.editing.as_mut(),
            Field::Objective => Some(&mut self.objective),
            Field::Criterion => self.criterion.as_mut(),
            Field::Reason => Some(&mut self.reason),
        }
    }

    fn field(&self, field: Field) -> Option<&TextBox> {
        match field {
            Field::Objective if self.step == Step::Review => self.editing.as_ref(),
            Field::Objective => Some(&self.objective),
            Field::Criterion => self.criterion.as_ref(),
            Field::Reason => Some(&self.reason),
        }
    }
}

/// What the page is drawn with.
pub struct Look<'a> {
    pub hover: Option<(u16, u16)>,
    pub theme: &'a Theme,
    pub measure: &'a dyn Measure,
}

/// Where everything was laid: each control's place on screen, the page's rows and the rows
/// it shows, and each control's row on the page, to scroll to it.
pub struct Laid {
    pub spots: Vec<(Rect, Hit)>,
    pub rows: u16,
    pub shown: u16,
    pub places: Vec<(u16, Hit)>,
    /// The foot's controls, which stay where they are.
    pub foot: Vec<Hit>,
    /// The rows To assign's note takes on the page, first and last, to scroll it into view.
    pub noted: Option<(u16, u16)>,
}

impl Laid {
    /// What the keyboard steps through, in order: every control on the page, scrolled out of
    /// sight or not, then the foot's, each once.
    pub fn stops(&self) -> Vec<Hit> {
        let mut out: Vec<Hit> = Vec::new();
        for hit in self.places.iter().map(|(_, h)| h).chain(&self.foot) {
            if !out.contains(hit) {
                out.push(hit.clone());
            }
        }
        out
    }

    /// What's at `(x, y)`.
    pub fn at(&self, x: u16, y: u16) -> Option<Hit> {
        self.spots
            .iter()
            .rev()
            .find(|(rect, _)| rect.contains(x, y))
            .map(|(_, hit)| hit.clone())
    }

    /// Where `hit` is on screen.
    pub fn rect(&self, hit: &Hit) -> Option<Rect> {
        self.spots.iter().find(|(_, h)| h == hit).map(|(r, _)| *r)
    }
}

/// How a button looks: the one filled per row, a quiet one, words alone, or one that takes
/// something away, in a wash of the error's colour.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Weight {
    Primary,
    Quiet,
    Ghost,
    Danger,
}

/// Lays a surface out a row at a time: draws where it has a grid, and notes where each control
/// is either way. Rows are the surface's own, counted from its top.
struct Pen<'g> {
    grid: Option<&'g mut Grid>,
    theme: &'g Theme,
    measure: &'g dyn Measure,
    hover: Option<(u16, u16)>,
    focus: Option<&'g Hit>,
    ground: Rgb,
    area: Rect,
    top: u16,
    spots: Vec<(Rect, Hit)>,
    places: Vec<(u16, Hit)>,
    /// The rows To assign's note takes on the page, first and last.
    noted: Option<(u16, u16)>,
}

impl Pen<'_> {
    fn y(&self, r: u16) -> Option<u16> {
        let y = (self.area.y + r).checked_sub(self.top)?;
        (y >= self.area.y && y < self.area.bottom()).then_some(y)
    }

    fn cells(&self) -> bool {
        self.measure.in_cells()
    }

    fn style(&self, fg: Rgb, bold: bool) -> Style {
        Style {
            fg,
            bg: self.ground,
            bold,
            italic: false,
            underline: false,
            painted: false,
        }
    }

    /// The dimmer of the two quiet greys, for labels and asides, in either theme. The gutter's
    /// is the dimmer in the dark and the darker in the light, where labels read as strong as
    /// what they label (the ui-expert's review of the page, 276 and 278).
    fn quiet(&self) -> Rgb {
        if self.theme.is_light() {
            self.theme.secondary_words()
        } else {
            self.theme.gutter.fg
        }
    }

    /// The stronger quiet grey, for headings and what explains.
    fn second(&self) -> Rgb {
        if self.theme.is_light() {
            self.theme.gutter.fg
        } else {
            self.theme.secondary_words()
        }
    }

    /// Notes a control a row tall from `x`, `w` wide, on row `r`; true when the pointer is on
    /// it.
    fn spot(&mut self, (x, r): (u16, u16), w: u16, hit: Hit) -> bool {
        self.places.push((r, hit.clone()));
        let Some(y) = self.y(r) else {
            return false;
        };
        let rect = Rect::new(x, y, w, 1);
        self.spots.push((rect, hit));
        self.hover.is_some_and(|(hx, hy)| rect.contains(hx, hy))
    }

    /// A control several rows tall, as a card.
    fn spot_rows(&mut self, (x, r): (u16, u16), (w, rows): (u16, u16), hit: Hit) -> bool {
        self.places.push((r, hit.clone()));
        let Some(top) = (0..rows).find_map(|i| self.y(r + i)) else {
            return false;
        };
        let bottom = ((self.area.y + r + rows).saturating_sub(self.top)).min(self.area.bottom());
        let rect = Rect::new(x, top, w, bottom.saturating_sub(top));
        self.spots.push((rect, hit));
        self.hover.is_some_and(|(hx, hy)| rect.contains(hx, hy))
    }

    fn focused(&self, hit: &Hit) -> bool {
        self.focus == Some(hit)
    }

    /// The ring round a control with the keyboard: its row's height, a little wider than the
    /// control, so it stands a few pixels clear of the chip inside it. Settings' ring, a fifth
    /// of a row past the row, stood far round a small button on a tall row.
    fn ring(&mut self, rect: Rect) {
        let focus = self.theme.focus;
        if let Some(grid) = self.grid.as_deref_mut() {
            let ring = Bounds::cells(
                f32::from(rect.x) - 0.3,
                f32::from(rect.y),
                f32::from(rect.w) + 0.6,
                1.0,
            );
            grid.panel(ring, 26, None, Some(focus));
        }
    }

    /// Words from `x` on row `r`, cut at `right`; gives where they end, in columns.
    fn words(
        &mut self,
        (x, r): (u16, u16),
        text: &str,
        (fg, bold, size): (Rgb, bool, u8),
        right: u16,
    ) -> f32 {
        let font = Font {
            bold,
            size,
            ..Font::default()
        };
        let room = f32::from(right.saturating_sub(x));
        let shown = crate::context::elide_in(text, room, font, self.measure);
        let end = f32::from(x) + self.measure.width(&shown, font);
        let Some(y) = self.y(r) else {
            return end;
        };
        let style = self.style(fg, bold);
        if let Some(grid) = self.grid.as_deref_mut() {
            grid.label_at(f32::from(x), x, y, &shown, style, right, size);
        }
        end
    }

    /// Words whose right edge is at `right`.
    fn words_right(&mut self, (right, r): (u16, u16), text: &str, (fg, size): (Rgb, u8)) {
        let Some(y) = self.y(r) else {
            return;
        };
        let style = self.style(fg, false);
        if let Some(grid) = self.grid.as_deref_mut() {
            grid.label_right(right, y, text, style, size);
        }
    }

    /// A paragraph wrapped between `x` and `right` from row `r`: the rows it took.
    fn para(&mut self, (x, r): (u16, u16), text: &str, (fg, size): (Rgb, u8), right: u16) -> u16 {
        let font = Font {
            size,
            ..Font::default()
        };
        let width = f32::from(right.saturating_sub(x).max(8));
        let lines = crate::threads::wrap_in(text, width, font, self.measure);
        for (i, line) in lines.iter().enumerate() {
            self.words((x, r + i as u16), line, (fg, false, size), right);
        }
        (lines.len() as u16).max(1)
    }

    /// A section's heading in small capitals, with a rule from its end to `right`.
    fn heading(&mut self, (x, r): (u16, u16), name: &str, right: u16) {
        let caps = name.to_uppercase();
        let fg = self.second();
        let end = self.words((x, r), &caps, (fg, true, CAPS), right);
        let Some(y) = self.y(r) else {
            return;
        };
        let line = self.theme.border;
        if let Some(grid) = self.grid.as_deref_mut() {
            let from = end + 1.0;
            let to = f32::from(right);
            if to > from {
                grid.hairline(
                    Bounds::cells(from, f32::from(y) + 0.5, to - from, 0.0),
                    line,
                );
            }
        }
    }

    /// A rule across from `x` to `right`, `at` of a row under row `r`'s top.
    fn rule(&mut self, (x, r): (u16, u16), right: u16, at: f32) {
        let Some(y) = self.y(r) else {
            return;
        };
        let color = self.theme.border;
        if let Some(grid) = self.grid.as_deref_mut() {
            let line = Bounds::cells(f32::from(x), f32::from(y) + at, f32::from(right - x), 0.0);
            grid.hairline(line, color);
        }
    }

    /// How wide a button with these words is.
    fn button_width(&self, label: &str) -> u16 {
        crate::measures::button_cells(label, self.measure)
            .chars()
            .count() as u16
    }

    /// How wide a button of words alone is where there are pixels, in columns: its words, as
    /// the kit's ghost button is, with 5 px of air either side only under the pointer.
    fn ghost_words(&self, label: &str) -> f32 {
        let font = Font {
            size: NOTE,
            ..Font::default()
        };
        self.measure.width(label, font)
    }

    /// A button of words alone, its words from `x` (or, with `end`, ending there), so they
    /// stand on the column as the words round them do and nothing of it reaches past the
    /// column; the board's ghost buttons. Gives the column after it.
    fn ghost(&mut self, (x, r): (u16, u16), label: &str, hit: Hit, end: bool) -> u16 {
        self.ghost_in((x, r), label, (hit, end), None)
    }

    /// A ghost button in `colour` at rest, as a link is in the accent.
    fn ghost_in(
        &mut self,
        (x, r): (u16, u16),
        label: &str,
        (hit, end): (Hit, bool),
        colour: Option<Rgb>,
    ) -> u16 {
        if self.cells() {
            let x = if end {
                x.saturating_sub(self.button_width(label))
            } else {
                x
            };
            return self.button((x, r), label, Weight::Quiet, hit);
        }
        let words = self.ghost_words(label);
        let letters = label.chars().count() as u16;
        let width = (words.ceil() as u16).max(letters);
        let (ink, cell) = if end {
            (f32::from(x) - words, x.saturating_sub(width))
        } else {
            (f32::from(x), x)
        };
        let focused = self.focused(&hit);
        let on = self.spot((cell, r), width, hit);
        let theme = self.theme;
        let fg = if on {
            theme.text.fg
        } else {
            colour.unwrap_or_else(|| self.second())
        };
        let style = Style {
            painted: true,
            ..self.style(fg, false)
        };
        let ground = self.ground;
        if let (Some(y), Some(grid)) = (self.y(r), self.grid.as_deref_mut()) {
            if on {
                let chip = Bounds::cells(
                    ink - GHOST_AIR,
                    f32::from(y) + 0.06,
                    words + 2.0 * GHOST_AIR,
                    0.88,
                );
                grid.panel(chip, 22, Some(theme.quiet_button(ground)), None);
            }
            grid.put_str(cell, y, label, style, cell + letters);
            grid.button_words(ink + words / 2.0, y, label, fg);
        }
        if focused && let Some(y) = self.y(r) {
            let focus = theme.focus;
            if let Some(grid) = self.grid.as_deref_mut() {
                let ring = Bounds::cells(
                    ink - GHOST_AIR - 0.3,
                    f32::from(y),
                    words + 2.0 * GHOST_AIR + 0.6,
                    1.0,
                );
                grid.panel(ring, 26, None, Some(focus));
            }
        }
        if end { x } else { x + width }
    }

    /// A button from `x` on row `r`; gives the column after it.
    fn button(&mut self, (x, r): (u16, u16), label: &str, weight: Weight, hit: Hit) -> u16 {
        if weight == Weight::Ghost {
            return self.ghost((x, r), label, hit, false);
        }
        let cells = crate::measures::button_cells(label, self.measure);
        let width = cells.chars().count() as u16;
        let focused = self.focused(&hit);
        let on = self.spot((x, r), width, hit);
        let theme = self.theme;
        let (fill, fg) = match weight {
            Weight::Primary => (theme.button, theme.button_text),
            Weight::Quiet => (theme.quiet_button(self.ground), theme.text.fg),
            Weight::Ghost => (self.ground, self.second()),
            Weight::Danger => (mix(self.ground, theme.error, 0.2), theme.error),
        };
        let fill = if on { theme.quiet_button(fill) } else { fill };
        let fg = if on && weight == Weight::Ghost {
            theme.text.fg
        } else {
            fg
        };
        let style = self.style(fg, false);
        if let (Some(y), Some(grid)) = (self.y(r), self.grid.as_deref_mut()) {
            grid.button(x, y, &cells, label, fill, style);
        }
        if focused && let Some(y) = self.y(r) {
            self.ring(Rect::new(x, y, width, 1));
        }
        x + width
    }

    /// The width of a toggle button: its words, and a check before them when it's on.
    fn toggle_width(&self, label: &str, on: bool) -> u16 {
        let check = if on { 2 } else { 0 };
        let letters = label.chars().count() as u16 + check;
        if self.cells() {
            letters + 2
        } else {
            // Never fewer cells than its words have letters, so the screen's text says them.
            (crate::measures::button_width(label, self.measure) + check).max(letters)
        }
    }

    /// A kind of work's toggle: filled with a check when it's on, quiet when it's off.
    fn toggle_button(&mut self, (x, r): (u16, u16), label: &str, on: bool, hit: Hit) -> u16 {
        let width = self.toggle_width(label, on);
        let focused = self.focused(&hit);
        let hovered = self.spot((x, r), width, hit);
        let theme = self.theme;
        let (fill, fg) = if on {
            (theme.button, theme.button_text)
        } else {
            (theme.quiet_button(self.ground), theme.text.fg)
        };
        let fill = if hovered {
            theme.quiet_button(fill)
        } else {
            fill
        };
        let cells = if on {
            format!("[✓ {label}]")
        } else {
            format!("[{label}]")
        };
        let cells = if self.cells() {
            cells
        } else {
            let text = if on {
                format!("✓ {label}")
            } else {
                label.to_string()
            };
            let held: String = text.chars().take(width as usize).collect();
            format!("{held:^w$}", w = width as usize)
        };
        let style = self.style(fg, false);
        let in_cells = self.cells();
        if let (Some(y), Some(grid)) = (self.y(r), self.grid.as_deref_mut()) {
            grid.button(x, y, &cells, "", fill, style);
            if !in_cells {
                let middle = f32::from(x) + f32::from(width) / 2.0 + if on { 0.9 } else { 0.0 };
                grid.button_words(middle, y, label, fg);
                if on {
                    let words = crate::measures::button_width(label, self.measure);
                    let at = middle - f32::from(words) / 2.0 - 0.4;
                    grid.small_glyph(at, y, Icon::Check, fg, "✓", style);
                }
            }
        }
        if focused && let Some(y) = self.y(r) {
            self.ring(Rect::new(x, y, width, 1));
        }
        x + width
    }

    /// A choice's width in a row of choices.
    fn choice_width(&self, label: &str) -> u16 {
        let letters = label.chars().count() as u16;
        if self.cells() {
            return letters + 2;
        }
        let font = Font {
            size: NOTE,
            ..Font::default()
        };
        // Never fewer cells than its letters, so the screen's text says it whole.
        ((self.measure.width(label, font) + 2.4).ceil() as u16).max(letters)
    }

    /// A row of choices from `x`, one of them picked, as Settings draws them. Too wide for
    /// `right`, each takes a row of its own. Gives the rows it took.
    fn choices(&mut self, at: (u16, u16), options: &[(String, bool, Hit)], right: u16) -> u16 {
        self.choices_as(at, options, right, false)
    }

    /// As `choices`, the picked one in the selection's quiet band where a primary button
    /// stands beside them, so the button is the one accent fill.
    fn choices_as(
        &mut self,
        (x, r): (u16, u16),
        options: &[(String, bool, Hit)],
        right: u16,
        quiet: bool,
    ) -> u16 {
        let widths: Vec<u16> = options
            .iter()
            .map(|(l, _, _)| self.choice_width(l))
            .collect();
        let total: u16 = widths.iter().sum();
        let stacked = x + total > right;
        let mut row = r;
        let mut at = x;
        let mut laid: Vec<Vec<(Rect, String, bool, Hit)>> = vec![Vec::new()];
        for ((label, on, hit), width) in options.iter().zip(widths) {
            if stacked && at > x {
                row += 1;
                at = x;
                laid.push(Vec::new());
            }
            let focused = self.focused(hit);
            self.spot((at, row), width, hit.clone());
            if let Some(y) = self.y(row) {
                laid.last_mut().unwrap().push((
                    Rect::new(at, y, width, 1),
                    label.clone(),
                    *on,
                    hit.clone(),
                ));
                if focused {
                    self.ring(Rect::new(at, y, width, 1));
                }
            }
            at += width;
        }
        let (hover, ground, cells) = (self.hover, self.ground, self.cells());
        let theme = self.theme;
        if let Some(grid) = self.grid.as_deref_mut() {
            for line in &laid {
                let segments: Vec<(Rect, &str, bool)> = line
                    .iter()
                    .map(|(rect, label, on, _)| (*rect, label.as_str(), *on))
                    .collect();
                let around = (hover, ground, cells);
                if quiet {
                    crate::settings_page::draw_segments_quiet(grid, &segments, around, theme);
                } else {
                    crate::settings_page::draw_segments(grid, &segments, around, theme);
                }
            }
        }
        row - r + 1
    }

    /// A text box from `x`, `w` wide, on row `r`.
    fn field(&mut self, (x, r): (u16, u16), w: u16, (text, hint): (&TextBox, &str), hit: Hit) {
        let focused = self.focused(&hit);
        let whole_row = matches!(hit, Hit::Field(Field::Objective | Field::Reason));
        self.spot((x, r), w, hit);
        let Some(y) = self.y(r) else {
            return;
        };
        let (ground, theme, measure) = (self.ground, self.theme, self.measure);
        if let Some(grid) = self.grid.as_deref_mut() {
            let input = Input::of(text, hint, focused, ground);
            // The objective and the reason each have a row. Use its height
            // so a descender clears the field's border.
            let air = if whole_row && grid.roomy {
                0.0
            } else {
                cellix_render::FIELD_AIR
            };
            crate::palette::input_with_air(
                grid,
                Rect::new(x, y, w, 1),
                &input,
                measure,
                theme,
                air,
            );
        }
    }

    /// Words whose ink starts at `ink` and whose letters start in cell `cell`: on pixels the
    /// ink keeps its painted spacing while the cells read whole, as Compass's do. Gives both
    /// ends.
    fn say(
        &mut self,
        (ink, cell): (f32, u16),
        r: u16,
        text: &str,
        (fg, bold, size): (Rgb, bool, u8),
        right: u16,
    ) -> (f32, u16) {
        let font = Font {
            bold,
            size,
            ..Font::default()
        };
        let ends = (
            ink + self.measure.width(text, font),
            cell + text.chars().count() as u16,
        );
        let Some(y) = self.y(r) else {
            return ends;
        };
        let style = self.style(fg, bold);
        if let Some(grid) = self.grid.as_deref_mut() {
            grid.label_at(ink, cell, y, text, style, right, size);
        }
        ends
    }

    /// A tag of quiet words on a chip, its ink from `x` and its letters from cell `cell`;
    /// gives where each ends.
    /// A tag's air either side of its words in columns: `TAG_PAD`, or where columns are
    /// narrow the columns that make 10 px, so the words keep 8 px or more from the chip's edge.
    fn tag_pad(&self) -> f32 {
        match self.measure.cell_pixels() {
            Some((w, _)) if w > 0 => TAG_PAD.max(TAG_AIR_PX / w as f32),
            _ => TAG_PAD,
        }
    }

    fn tag(&mut self, (x, cell): (f32, u16), r: u16, text: &str, fg: Rgb) -> (f32, u16) {
        let font = Font {
            size: CAPS,
            ..Font::default()
        };
        let pad = if self.cells() { 1.0 } else { self.tag_pad() };
        let wide = if self.cells() {
            text.chars().count() as f32
        } else {
            self.measure.width(text, font)
        };
        let end = x + wide + pad * 2.0;
        let ends = if self.cells() {
            (end, end.ceil() as u16)
        } else {
            (end, cell + text.chars().count() as u16 + 2)
        };
        let Some(y) = self.y(r) else {
            return ends;
        };
        let fill = self.theme.quiet_button(self.ground);
        let style = Style {
            painted: true,
            ..self.style(fg, false)
        };
        let cells = self.cells();
        let edge = self.area.right();
        if let Some(grid) = self.grid.as_deref_mut() {
            if !cells {
                // Most of an airy row, so its small capitals keep 8 px or more over and under
                // them, as they keep either side.
                let chip = Bounds::cells(x, f32::from(y) + 0.05, wide + pad * 2.0, 0.9);
                grid.panel(chip, 20, Some(fill), None);
            }
            let first = if cells { x.ceil() as u16 + 1 } else { cell + 1 };
            let last = (first + text.chars().count() as u16).min(edge);
            grid.put_str(first, y, text, style, last);
            grid.text_run((x + pad, f32::from(y)), end, text, (fg, false), font);
            grid.centre_span_since(grid.paint.len() - 1);
        }
        ends
    }

    /// A small icon, its left at `x`.
    /// Give's split button from `x` on row `r`: its words give to who the harness would pick,
    /// its ▾ opens the menu of everyone else. Gives the column after it.
    fn give_split(
        &mut self,
        (x, r): (u16, u16),
        (label, icon): (&str, Option<(Icon, Rgb)>),
        primary: bool,
        (main, arrow): (Hit, Hit),
    ) -> u16 {
        let (main_w, arrow_w) = crate::give::widths(label, icon.is_some(), self.measure);
        let focused = (self.focused(&main), self.focused(&arrow));
        let on_main = self.spot((x, r), main_w, main);
        let on_arrow = self.spot((x + main_w, r), arrow_w, arrow);
        let (theme, measure, ground) = (self.theme, self.measure, self.ground);
        if let (Some(y), Some(grid)) = (self.y(r), self.grid.as_deref_mut()) {
            crate::give::draw(
                grid,
                (x, y),
                &crate::give::Look {
                    label,
                    icon,
                    primary,
                    ground,
                    large: false,
                },
                (on_main, on_arrow),
                (theme, measure),
            );
        }
        if let Some(y) = self.y(r) {
            if focused.0 {
                self.ring(Rect::new(x, y, main_w, 1));
            }
            if focused.1 {
                self.ring(Rect::new(x + main_w, y, arrow_w, 1));
            }
        }
        x + main_w + arrow_w
    }

    /// An empty box, VS Code's 16 px with round corners, for a role that isn't open: `☐` on
    /// cells.
    fn empty_box(&mut self, (x, r): (u16, u16), colour: Rgb) {
        let in_cells = self.cells();
        let shown = Style {
            painted: true,
            ..self.style(colour, false)
        };
        if let (Some(y), Some(grid)) = (self.y(r), self.grid.as_deref_mut()) {
            grid.put_str(x, y, "☐", shown, x + 1);
            if !in_cells {
                // As tall as an agent's mark beside its name.
                let (w, h) = (1.5, 1.5 * 17.0 / 37.0);
                let bounds = Bounds::cells(f32::from(x), f32::from(y) + (1.0 - h) / 2.0, w, h);
                grid.panel(bounds, 8, None, Some(colour));
            }
        }
    }

    fn icon(&mut self, (x, r): (f32, u16), icon: Icon, color: Rgb, fallback: &str) {
        let Some(y) = self.y(r) else {
            return;
        };
        let style = self.style(color, false);
        if let Some(grid) = self.grid.as_deref_mut() {
            grid.small_glyph(x, y, icon, color, fallback, style);
        }
    }

    /// How wide a switch with these words is: its track, a column, and its words, never fewer
    /// cells than their letters.
    fn switch_width(&self, label: &str) -> u16 {
        let words = self.measure.width(
            label,
            Font {
                size: NOTE,
                ..Font::default()
            },
        );
        let track = crate::settings_page::TOGGLE_COLUMNS;
        // On pixels its words' own width, so it stands two columns from the button after it
        // as the buttons stand from each other; it drifted off by itself at its letters'.
        let words = if self.cells() {
            label.chars().count() as u16
        } else {
            words.ceil() as u16
        };
        track + 1 + words
    }

    /// A switch, its track from `x`, and its words after it.
    fn switch(&mut self, (x, r): (u16, u16), label: &str, on: bool, hit: Hit) -> u16 {
        let track = crate::settings_page::TOGGLE_COLUMNS;
        let width = self.switch_width(label);
        let focused = self.focused(&hit);
        self.spot((x, r), width, hit);
        let Some(y) = self.y(r) else {
            return x + width;
        };
        let (theme, measure) = (self.theme, self.measure);
        if let Some(grid) = self.grid.as_deref_mut() {
            crate::settings_page::switch_knob(grid, y, x + track, on, (theme, measure));
        }
        let fg = self.second();
        self.words((x + track + 1, r), label, (fg, false, NOTE), x + width + 1);
        if focused {
            self.ring(Rect::new(x, y, width, 1));
        }
        x + width
    }

    /// A raised card from `x` to `right`, `rows` tall from row `r`, reaching `above` of a row
    /// over its first and `below` under its last.
    /// Moves what was painted since `from` down by `by` of a row, where there are pixels.
    fn drop_since(&mut self, from: Option<usize>, by: f32) {
        if let (Some(from), Some(grid)) = (from, self.grid.as_deref_mut())
            && !self.measure.in_cells()
        {
            grid.lift_since(from, -by);
        }
    }

    fn card_padded(
        &mut self,
        (x, r): (u16, u16),
        (right, rows): (u16, u16),
        (above, below): (f32, f32),
    ) {
        let top = f32::from(self.area.y + r) - f32::from(self.top);
        if top + f32::from(rows) <= f32::from(self.area.y) || top >= f32::from(self.area.bottom()) {
            return;
        }
        let theme = self.theme;
        let fill = mix(self.ground, theme.text.fg, 0.06);
        let (from, to) = self.body_rows(top - above, top + f32::from(rows) + below);
        if let Some(grid) = self.grid.as_deref_mut() {
            let bounds = Bounds::cells(f32::from(x), from, f32::from(right - x), to - from);
            grid.panel(bounds, 30, Some(fill), Some(theme.border));
        }
    }

    /// Rows `from` to `to` cut to the page's body: a panel scrolled part way out of it painted
    /// over the tab row above (the ui-expert's review, 17 December 2026).
    fn body_rows(&self, from: f32, to: f32) -> (f32, f32) {
        (
            from.max(f32::from(self.area.y)),
            to.min(f32::from(self.area.bottom())),
        )
    }

    /// A raised card from `x` to `right`, `rows` tall from row `r`, its line brighter under the
    /// pointer.
    fn card(
        &mut self,
        (x, r): (u16, u16),
        (right, rows): (u16, u16),
        hovered: bool,
        focused: bool,
    ) {
        let top = f32::from(self.area.y + r) - f32::from(self.top);
        let theme = self.theme;
        let fill = mix(self.ground, theme.text.fg, 0.035);
        let edge = if focused {
            theme.focus
        } else if hovered {
            theme.popup_border
        } else {
            theme.border
        };
        if top + f32::from(rows) <= f32::from(self.area.y) || top >= f32::from(self.area.bottom()) {
            return;
        }
        let (from, to) = self.body_rows(top - 0.3, top + f32::from(rows) + 0.3);
        if let Some(grid) = self.grid.as_deref_mut() {
            let bounds = Bounds::cells(f32::from(x), from, f32::from(right - x), to - from);
            grid.panel(bounds, 30, Some(fill), Some(edge));
        }
    }
}

/// Lays the page out in `area`, the sheet: its body, scrolled, and its foot, fixed at the
/// sheet's foot. Draws it where there's a grid.
pub fn lay(grid: Option<&mut Grid>, area: Rect, page: &Page, look: &Look) -> Laid {
    let foot_rows = foot_rows(page, area, look.measure);
    let body = Rect::new(area.x, area.y, area.w, area.h.saturating_sub(foot_rows));
    let foot = Rect::new(area.x, body.bottom(), area.w, area.bottom() - body.bottom());
    let mut grid = grid;
    if let Some(grid) = grid.as_deref_mut() {
        grid.fill(area, look.theme.text);
    }
    let mut pen = Pen {
        grid,
        theme: look.theme,
        measure: look.measure,
        hover: look.hover,
        focus: page.focus.as_ref(),
        ground: look.theme.text.bg,
        area: body,
        top: page.top,
        spots: Vec::new(),
        places: Vec::new(),
        noted: None,
    };
    let width = match page.step {
        Step::Review | Step::Manage => REVIEW_WIDTH,
        _ => QUESTIONS_WIDTH,
    };
    let width = width.min(area.w.saturating_sub(4));
    let x = area.x + (area.w - width) / 2;
    let right = x + width;
    let rows = match page.step {
        Step::Choose => choose(&mut pen, page, (x, right)),
        Step::Outcome => outcome(&mut pen, page, (x, right)),
        Step::Team => team(&mut pen, page, (x, right)),
        Step::Review => review(&mut pen, page, (x, right)),
        Step::Manage => manage(&mut pen, page, (x, right)),
    };
    let rows = rows + 1;
    // The foot, on rows of its own that don't scroll.
    pen.area = foot;
    pen.top = 0;
    let shown = body.h;
    let before = pen.places.len();
    foot_row(&mut pen, page, (x, right));
    // A foot's place is its own: scrolling never brings it into view.
    let foot: Vec<Hit> = pen.places.drain(before..).map(|(_, hit)| hit).collect();
    // A thumb at the sheet's edge where the page is longer than it shows.
    if rows > shown
        && let Some(grid) = pen.grid.as_deref_mut()
    {
        let length = (f32::from(shown) * f32::from(shown) / f32::from(rows)).max(1.2);
        let room = f32::from(shown) - length;
        let most = f32::from(rows - shown).max(1.0);
        let at = f32::from(body.y) + room * f32::from(page.top.min(rows - shown)) / most;
        let bar = Bounds::cells(f32::from(area.right()) - 0.5, at, 0.25, length);
        grid.panel(bar, 10, Some(look.theme.scrollbar), None);
    }
    Laid {
        spots: pen.spots,
        rows,
        shown,
        places: pen.places,
        foot,
        noted: pen.noted,
    }
}

/// The rows the foot takes: its buttons on one row where they fit, on two where they don't.
fn foot_rows(page: &Page, area: Rect, measure: &dyn Measure) -> u16 {
    if page.step == Step::Manage || page.ask == Some(Ask::SetAside) {
        // What it asks takes two rows more: the question, and the box for why.
        let width = REVIEW_WIDTH.min(area.w.saturating_sub(4));
        return match &page.ask {
            Some(ask) => {
                let (question, does, _, _) = ask_words(page, ask);
                // The box for why; giving work out, how its roles work goes beside the buttons.
                let why = u16::from(!matches!(ask, Ask::Assign { .. } | Ask::SetAside));
                // Counted as `manage_foot` draws them, with the measure: by cells, proportional
                // words came out a row short and left one empty under the buttons.
                let lines = |text: &str, width: u16, size: u8| {
                    let font = Font {
                        size,
                        ..Font::default()
                    };
                    let width = f32::from(width.max(8));
                    (crate::threads::wrap_in(text, width, font, measure).len() as u16).max(1)
                };
                FOOT_ROWS + why + lines(&question, width - 2, 100) + lines(&does, width, NOTE)
            }
            None => FOOT_ROWS,
        };
    }
    let width = match page.step {
        Step::Review => REVIEW_WIDTH,
        _ => QUESTIONS_WIDTH,
    }
    .min(area.w.saturating_sub(4));
    let (left, middle, buttons) = foot_parts(page);
    let wide = |label: &str| {
        crate::measures::button_cells(label, measure)
            .chars()
            .count() as u16
    };
    let all: u16 = left.iter().map(|(l, _, _)| wide(l) + 2).sum::<u16>()
        + middle.map_or(0, |_| {
            crate::settings_page::TOGGLE_COLUMNS + 1 + START_LEAD.chars().count() as u16 + 2
        })
        + buttons.iter().map(|(l, _, _)| wide(l) + 2).sum::<u16>();
    if all <= width {
        FOOT_ROWS
    } else {
        FOOT_ROWS + 1
    }
}

type FootButton = (&'static str, Weight, Hit);

/// What the foot holds: the button on its left, the switch, and the buttons on its right, the
/// last of them the one filled.
fn foot_parts(page: &Page) -> (Vec<FootButton>, Option<bool>, Vec<FootButton>) {
    let new = matches!(page.origin, Origin::New);
    match page.step {
        Step::Choose => (vec![("Cancel", Weight::Ghost, Hit::Cancel)], None, vec![]),
        Step::Outcome => (
            vec![("Cancel", Weight::Ghost, Hit::Cancel)],
            None,
            vec![("Next", Weight::Primary, Hit::Next)],
        ),
        Step::Team => (
            vec![("Back", Weight::Ghost, Hit::Back)],
            None,
            vec![("Next", Weight::Primary, Hit::Next)],
        ),
        Step::Manage => (vec![], None, vec![("Close", Weight::Quiet, Hit::Close)]),
        Step::Review if page.read_only() && page.lead_failed => {
            let mut actions = Vec::new();
            if let Some(help) = page.lead_why.as_ref().and_then(|issue| issue.help) {
                actions.push((help.label(), Weight::Quiet, Hit::LeadHelp(help)));
            }
            actions.push(("Manage harness", Weight::Primary, Hit::Manage));
            (vec![("Close", Weight::Ghost, Hit::Close)], None, actions)
        }
        Step::Review if page.read_only() => (
            vec![("Close", Weight::Ghost, Hit::Close)],
            None,
            vec![("Manage harness", Weight::Primary, Hit::Manage)],
        ),
        Step::Review => {
            let left = if new {
                ("Back", Weight::Ghost, Hit::Back)
            } else {
                ("Cancel", Weight::Ghost, Hit::Cancel)
            };
            let mut right = Vec::new();
            if matches!(page.origin, Origin::Offered { .. }) {
                right.push(("Scan again", Weight::Quiet, Hit::ScanAgain));
            }
            right.push(("Save draft", Weight::Quiet, Hit::SaveDraft));
            // A recorded approval that can't be matched to its folder takes setting aside
            // before approving again, which would be refused: one press, in Approve's place.
            if page.set_aside {
                right.push(("Set aside old approval", Weight::Danger, Hit::SetAside));
            } else {
                right.push(("Approve", Weight::Primary, Hit::Approve));
            }
            (vec![left], Some(page.start_lead), right)
        }
    }
}

fn foot_row(pen: &mut Pen, page: &Page, (x, right): (u16, u16)) {
    pen.rule((pen.area.x + 1, 0), pen.area.right().saturating_sub(1), 0.5);
    let controls = pen.grid.as_deref().map(Grid::painted_so_far);
    // The Review's question to set an approval aside is asked as Manage's are.
    if page.step == Step::Manage || page.ask == Some(Ask::SetAside) {
        manage_foot(pen, page, (x, right));
        // Close alone stands midway, as the other feet's buttons do; a question's box and
        // buttons keep their rows, as a box is drawn in its row's cells.
        if let (Some(from), Some(grid)) = (controls, pen.grid.as_deref_mut())
            && !pen.measure.in_cells()
            && page.ask.is_none()
        {
            grid.lift_since(from, -FOOT_DROP);
        }
        return;
    }
    let (left, switch, buttons) = foot_parts(page);
    let two = pen.area.h > FOOT_ROWS;
    let mut at = x;
    for (label, weight, hit) in &left {
        at = pen.button((at, 1), label, *weight, hit.clone()) + 2;
    }
    let button_row = if two { 2 } else { 1 };
    let widths: u16 = buttons
        .iter()
        .map(|(l, _, _)| pen.button_width(l) + 2)
        .sum::<u16>();
    let mut start = right.saturating_sub(widths.saturating_sub(2));
    if let Some(on) = switch {
        let words = START_LEAD;
        let wide = pen.switch_width(words);
        let place = if two {
            right.saturating_sub(wide)
        } else {
            start.saturating_sub(wide + 2)
        };
        pen.switch((place, 1), words, on, Hit::StartLead);
    } else if matches!(page.step, Step::Outcome | Step::Team) && !two {
        let fg = pen.quiet();
        let hint = "Enter goes on";
        let w = pen.measure.width(
            hint,
            Font {
                size: NOTE,
                ..Font::default()
            },
        );
        let end = start.saturating_sub(2);
        if f32::from(end) - w > f32::from(at) {
            pen.words_right((end, 1), hint, (fg, NOTE));
        }
    }
    start = start.max(if two { x } else { at });
    for (label, weight, hit) in buttons {
        start = pen.button((start, button_row), label, weight, hit) + 2;
    }
    // Midway between the rule and the sheet's edge, where there are pixels to move.
    if let (Some(from), Some(grid)) = (controls, pen.grid.as_deref_mut())
        && !pen.measure.in_cells()
    {
        grid.lift_since(from, -FOOT_DROP);
    }
}

/// The steps across the top: where the page is, and on a new project's way, a press goes back
/// to one.
fn steps(pen: &mut Pen, page: &Page, (x, r): (u16, u16), right: u16) -> u16 {
    let new = matches!(page.origin, Origin::New);
    let options: Vec<(String, bool, Hit)> = [
        (Step::Outcome, "1 Outcome"),
        (Step::Team, "2 Team"),
        (Step::Review, "3 Review"),
    ]
    .iter()
    .filter(|(step, _)| new || *step == page.step || page.step == Step::Review)
    .map(|(step, label)| (label.to_string(), *step == page.step, Hit::Step(*step)))
    .collect();
    let rows = pen.choices((x, r), &options, right);
    if !new {
        // Only the Review's: its steps say where it is, and a press does nothing.
        pen.spots.retain(|(_, hit)| !matches!(hit, Hit::Step(_)));
        pen.places.retain(|(_, hit)| !matches!(hit, Hit::Step(_)));
    }
    rows
}

/// What the steps row has at its right end: the folder on the questions, the state on the
/// Review.
fn steps_tail(pen: &mut Pen, page: &Page, r: u16, (x, right): (u16, u16)) {
    if page.step == Step::Review {
        let state = page.state();
        // Who proposed it is said in small quiet words, as the Adopt board has it; a draft's
        // state is a tag.
        if matches!(page.origin, Origin::Offered { .. }) {
            let quiet = pen.quiet();
            pen.words_right((right, r), state, (quiet, NOTE));
            return;
        }
        // A refused approval's tag in the error's colour, on the tag's own fill: a red fill
        // would read as the foot's Set aside, a button.
        let fg = if page.read_only() {
            pen.theme.git_added
        } else if page.refused.is_some() && state == "Approval can't be used" {
            pen.theme.error
        } else {
            pen.second()
        };
        let font = Font {
            size: CAPS,
            ..Font::default()
        };
        let pad = if pen.cells() {
            2.0
        } else {
            pen.tag_pad() * 2.0
        };
        let wide = if pen.cells() {
            state.chars().count() as f32
        } else {
            pen.measure.width(state, font)
        };
        let cell = right.saturating_sub(state.chars().count() as u16 + 2);
        pen.tag((f32::from(right) - wide - pad, cell), r, state, fg);
    } else {
        // The folder, after the steps and clear of them: the whole path where it fits, else its
        // name.
        let fg = pen.quiet();
        let steps: u16 = ["1 Outcome", "2 Team", "3 Review"]
            .iter()
            .map(|label| pen.choice_width(label))
            .sum();
        let room = f32::from(right.saturating_sub(x + steps + 2));
        let home = crate::settings::home();
        let path = match home.as_deref().and_then(|h| page.root.strip_prefix(h).ok()) {
            Some(rest) => format!("~/{}", rest.display()),
            None => page.root.display().to_string(),
        };
        let font = Font {
            size: NOTE,
            ..Font::default()
        };
        let shown = [path, page.name.clone()]
            .into_iter()
            .find(|words| pen.measure.width(words, font) <= room);
        if let Some(shown) = shown {
            pen.words_right((right, r), &shown, (fg, NOTE));
        }
    }
}

/// An existing project's first screen: an agent reads it, or the questions, and what the agent
/// would read.
fn choose(pen: &mut Pen, page: &Page, (x, right): (u16, u16)) -> u16 {
    let heading = pen.theme.heading;
    pen.words(
        (x, 1),
        &format!("Adopt a harness for {}", page.name),
        (heading, true, TITLE),
        right,
    );
    let second = pen.second();
    let said = pen.para(
        (x, 2),
        "Nothing in the project changes until you approve.",
        (second, 100),
        right,
    );
    let at = 2 + said;
    let mut r = at + note(pen, page, (x, at), right) + 1;
    let usable = page.scanner.is_some();
    let state = if page.scanning.is_some() {
        Some(("reading…", pen.theme.git_added))
    } else if !usable {
        Some(("needs Claude Code or Codex", pen.quiet()))
    } else {
        None
    };
    let said = if page.scanning.is_some() {
        "Harness Architect is reading the project in the side pane. Its proposal opens here."
    } else {
        "Harness Architect reads the repository and proposes a setup, with its reasons."
    };
    let icon = if usable {
        pen.theme.accent
    } else {
        pen.quiet()
    };
    r += choice_card(
        pen,
        (x, r, right),
        (Icon::Search, icon, "⌕"),
        ("Scan with an agent", usable, state),
        said,
        Hit::Scan,
    ) + 2;
    r += choice_card(
        pen,
        (x, r, right),
        (Icon::ListTask, second, "☐"),
        ("Answer the questions", !usable, None),
        "The new-project steps, filled in from what Cellix could see.",
        Hit::Answer,
    ) + 1;
    pen.heading((x, r), "What it reads", right);
    r += 1;
    let seen = &page.seen;
    let docs: Vec<&str> = std::iter::once("docs")
        .chain(cellix_review::compass::PLAN_FILES.iter().copied())
        .chain(["DECISIONS.md", "PROGRESS.md"])
        .collect();
    for (words, found) in [
        (
            "README, AGENTS.md and CLAUDE.md",
            seen.has(&["README.md", "AGENTS.md", "CLAUDE.md"]),
        ),
        ("docs and plans", seen.has(&docs)),
        (
            "tests and CI",
            seen.has(&[
                "tests",
                "test",
                ".github/workflows",
                ".gitlab-ci.yml",
                "Cargo.toml",
                "package.json",
                "pyproject.toml",
            ]),
        ),
        ("runs and the paper", seen.has(&["runs", "paper/main.tex"])),
        (
            "git history and to-dos",
            seen.has(&[".git", ".cellix/todos.jsonl"]),
        ),
    ] {
        if found {
            let green = pen.theme.git_added;
            pen.icon((f32::from(x), r), Icon::Check, green, "✓");
            pen.words((x + 2, r), words, (pen.theme.text.fg, false, 100), right);
        } else {
            let quiet = pen.quiet();
            // A dot in the middle of the checks' column, as the board's 7 px one.
            if let Some(y) = pen.y(r) {
                let style = pen.style(quiet, false);
                let cells = pen.cells();
                if let Some(grid) = pen.grid.as_deref_mut() {
                    if cells {
                        grid.put_str(x, y, "·", style, x + 1);
                    } else {
                        let dot =
                            Bounds::cells(f32::from(x) + 0.36, f32::from(y) + 0.37, 0.76, 0.26);
                        grid.panel(dot, 60, Some(quiet), None);
                    }
                }
            }
            pen.words(
                (x + 2, r),
                &format!("{words}, none here"),
                (quiet, false, 100),
                right,
            );
        }
        r += 1;
    }
    r
}

/// One of the first screen's two ways in, a card a press takes: its mark, its name, a tag
/// when it's the one recommended, its state at the right, and what it does, wrapped under.
/// Gives the rows it took.
fn choice_card(
    pen: &mut Pen,
    (x, r, right): (u16, u16, u16),
    (icon, colour, fallback): (Icon, Rgb, &str),
    (name, recommended, state): (&str, bool, Option<(&str, Rgb)>),
    said: &str,
    hit: Hit,
) -> u16 {
    let inner = x + 2;
    // A chevron at its right end says a press goes on from it; its words stop short of it.
    let arrow = right.saturating_sub(3);
    let end = arrow.saturating_sub(1);
    let font = Font {
        size: NOTE,
        ..Font::default()
    };
    let width = f32::from(end.saturating_sub(inner).max(8));
    let lines = crate::threads::wrap_in(said, width, font, pen.measure);
    let rows = 1 + (lines.len() as u16).max(1);
    let focused = pen.focused(&hit);
    let hovered = pen.spot_rows((x, r), (right - x, rows), hit);
    pen.card((x, r), (right, rows), hovered, focused);
    pen.icon((f32::from(inner), r), icon, colour, fallback);
    let quiet = pen.quiet();
    let middle = r + (rows - 1) / 2;
    pen.icon((f32::from(arrow), middle), Icon::ChevronRight, quiet, "›");
    let fg = pen.theme.text.fg;
    let second = pen.second();
    let (ink, cell) = pen.say(
        (f32::from(inner + 2), inner + 2),
        r,
        name,
        (fg, true, 100),
        end,
    );
    // The state outranks the tag where the row has room for one of them.
    let state_room = state.map_or(0, |(words, _)| words.chars().count() as u16 + 2);
    if recommended && cell + 1 + "recommended".len() as u16 + 2 + state_room <= end {
        pen.tag((ink + 1.0, cell + 1), r, "recommended", second);
    }
    if let Some((words, fg)) = state {
        pen.words_right((end, r), words, (fg, NOTE));
    }
    for (i, line) in lines.iter().enumerate() {
        pen.words((inner, r + 1 + i as u16), line, (second, false, NOTE), end);
    }
    rows
}

/// The title over the questions, its note and the steps.
fn questions_head(pen: &mut Pen, page: &Page, (x, right): (u16, u16)) -> u16 {
    let heading = pen.theme.heading;
    pen.words(
        (x, 1),
        &format!("Set up {}", page.name),
        (heading, true, TITLE),
        right,
    );
    let second = pen.second();
    let said = pen.para(
        (x, 2),
        "A few questions, then a harness you can change before it starts.",
        (second, 100),
        right,
    );
    let at = 3 + said;
    let rows = steps(pen, page, (x, at), right);
    if rows == 1 {
        steps_tail(pen, page, at, (x, right));
    }
    let r = at + rows;
    r + note(pen, page, (x, r), right) + 1
}

/// What the last thing done came to, under what it's about: a problem in the error's colour.
/// The rows it took.
fn note(pen: &mut Pen, page: &Page, (x, r): (u16, u16), right: u16) -> u16 {
    let mut rows = 0;
    // A recorded approval that can't be used, above what was last done (#163).
    if let Some(why) = &page.refused {
        // The name mid-sentence, as the heading has it: a folder's name may start in lower case.
        let fact = format!("The approval for {} can't be used", page.name);
        // Where the page offers the press: the fact in the error's colour, then why and the way
        // on quietly, naming no command and no button's words, true while it asks too.
        let way = format!(": {}", crate::harness_setup::SET_ASIDE);
        match why.strip_suffix(&way).filter(|_| page.set_aside) {
            Some(reason) => {
                rows += pen.para((x, r), &format!("{fact}."), (pen.theme.error, NOTE), right);
                let mut chars = reason.chars();
                let reason: String = chars
                    .next()
                    .map(|c| c.to_uppercase().chain(chars).collect())
                    .unwrap_or_default();
                let on =
                    format!("{reason}. Set it aside at the foot, then approve the harness again.");
                let quiet = pen.quiet();
                rows += pen.para((x, r + rows), &on, (quiet, NOTE), right);
            }
            None => {
                let said = format!("{fact}: {why}.");
                rows += pen.para((x, r), &said, (pen.theme.error, NOTE), right);
            }
        }
    }
    let Some((note, problem)) = &page.note else {
        return rows;
    };
    if rows > 0 {
        rows += 1;
    }
    // A lead that may be running is no failure: as in Manage harness.
    let unsure = (page.lead_why.as_ref()).is_some_and(|i| i.unsure && note.ends_with(&i.why));
    let fg = match problem {
        true if unsure => guess_colour(pen.theme),
        true => pen.theme.error,
        false => pen.theme.git_added,
    };
    rows + pen.para((x, r + rows), note, (fg, NOTE), right)
}

/// A question in bold, with quiet words at its right end.
fn question(pen: &mut Pen, (x, r): (u16, u16), words: &str, aside: Option<&str>, right: u16) {
    let fg = pen.theme.text.fg;
    pen.words((x, r), words, (fg, true, 100), right);
    if let Some(aside) = aside {
        let quiet = pen.quiet();
        pen.words_right((right, r), aside, (quiet, NOTE));
    }
}

/// Step 1: what the project should deliver, the kinds of work, and how it's known to be done.
fn outcome(pen: &mut Pen, page: &Page, (x, right): (u16, u16)) -> u16 {
    let mut r = questions_head(pen, page, (x, right));
    question(
        pen,
        (x, r),
        "What should this project deliver?",
        None,
        right,
    );
    pen.field(
        (x, r + 1),
        right - x,
        (&page.objective, "Say it in one sentence"),
        Hit::Field(Field::Objective),
    );
    let quiet = pen.second();
    r += 2;
    r += pen.para(
        (x, r),
        "One sentence. It becomes the approved objective, which agents can't change.",
        (quiet, NOTE),
        right,
    );
    r += 1;
    r = kinds_rows(pen, page, (x, r), right, &page.kinds, page.deliverable);
    r += 1;
    question(
        pen,
        (x, r),
        "How will you know it's done?",
        Some("optional"),
        right,
    );
    r += 1;
    r = criteria_rows(pen, page, (x, r), right, &page.criteria);
    r
}

/// The kinds of work: a question, the toggles, and for science what it delivers.
fn kinds_rows(
    pen: &mut Pen,
    page: &Page,
    (x, r): (u16, u16),
    right: u16,
    on: &[Kind],
    deliverable: Deliverable,
) -> u16 {
    let mut r = r;
    if page.step != Step::Review {
        question(
            pen,
            (x, r),
            "What kind of work is it?",
            Some("pick any"),
            right,
        );
        r += 1;
    }
    r += toggles(pen, (x, r), right, on);
    if on.contains(&Kind::Science) {
        let options: Vec<(String, bool, Hit)> = DELIVERABLES
            .iter()
            .map(|(d, label)| (label.to_string(), *d == deliverable, Hit::Deliverable(*d)))
            .collect();
        r += pen.choices((x, r), &options, right);
    }
    if page.step != Step::Review {
        let quiet = pen.second();
        r += pen.para(
            (x, r),
            "UI adds rendered checks of each journey; Science adds experiments and baselines.",
            (quiet, NOTE),
            right,
        );
        // Why a kind is already on, in the dimmer grey, as a sentence of its own.
        for hint in &page.seen.hints {
            let quiet = pen.quiet();
            let mut letters = hint.chars();
            let hint: String = letters
                .next()
                .map(|first| first.to_lowercase().chain(letters).collect())
                .unwrap_or_default();
            let said = format!("On because Cellix saw: {hint}");
            r += pen.para((x, r), &said, (quiet, NOTE), right);
        }
    }
    r
}

/// The kinds' toggles on a row, wrapped where the row is short: the rows they took.
fn toggles(pen: &mut Pen, (x, r): (u16, u16), right: u16, on: &[Kind]) -> u16 {
    let mut at = x;
    let mut row = r;
    for (kind, label, _) in KINDS {
        let picked = on.contains(&kind);
        let width = pen.toggle_width(label, picked);
        if at > x && at + width > right {
            row += 1;
            at = x;
        }
        at = pen.toggle_button((at, row), label, picked, Hit::Kind(kind)) + 2;
    }
    row - r + 1
}

/// The criteria, each with its ×, and a box or a button to add one: the row after them.
fn criteria_rows(
    pen: &mut Pen,
    page: &Page,
    (x, r): (u16, u16),
    right: u16,
    criteria: &[String],
) -> u16 {
    let mut r = r;
    let quiet = pen.quiet();
    let fg = pen.theme.text.fg;
    for (index, criterion) in criteria.iter().enumerate() {
        pen.words((x, r), &(index + 1).to_string(), (quiet, false, 100), right);
        let close = right.saturating_sub(3);
        pen.words(
            (x + 2, r),
            criterion,
            (fg, false, 100),
            close.saturating_sub(1),
        );
        if !page.read_only() {
            let hit = Hit::RemoveCriterion(index);
            let focused = pen.focused(&hit);
            let hovered = pen.spot((close, r), 3, hit);
            let colour = if hovered { fg } else { quiet };
            if let Some(y) = pen.y(r) {
                let style = pen.style(colour, false);
                let cells = pen.cells();
                if let Some(grid) = pen.grid.as_deref_mut() {
                    if hovered && !cells {
                        grid.panel(
                            crate::measures::glyph_chip(f32::from(close) + 2.0, y, pen.measure),
                            30,
                            Some(pen.theme.quiet_button(pen.ground)),
                            None,
                        );
                    }
                    grid.glyph(f32::from(close) + 1.5, y, Icon::Close, colour, "×", style);
                }
                if focused {
                    pen.ring(Rect::new(close, y, 3, 1));
                }
            }
        }
        r += 1;
    }
    if page.read_only() {
        if criteria.is_empty() {
            pen.words((x, r), "None of your own", (quiet, false, 100), right);
            r += 1;
        }
        return r;
    }
    match &page.criterion {
        Some(box_) => {
            pen.field(
                (x, r),
                right - x,
                (box_, "A result you can check, then Enter"),
                Hit::Field(Field::Criterion),
            );
        }
        None => {
            pen.button(
                (x, r),
                "+ Add a criterion",
                Weight::Ghost,
                Hit::AddCriterion,
            );
        }
    }
    r + 1
}

/// Step 2: who leads, and how the agents work together.
fn team(pen: &mut Pen, page: &Page, (x, right): (u16, u16)) -> u16 {
    let mut r = questions_head(pen, page, (x, right));
    question(pen, (x, r), "Who leads the work?", None, right);
    r += 1;
    let options: Vec<(String, bool, Hit)> = LEADS
        .iter()
        .map(|(id, label)| (label.to_string(), *id == page.lead, Hit::Lead(*id)))
        .collect();
    r += pen.choices((x, r), &options, right);
    r += lead_lines(pen, page.lead, (x, r), right);
    r += 1;
    question(pen, (x, r), "How do the agents work together?", None, right);
    r += 1;
    let picked = page.workflow_shown();
    let options: Vec<(String, bool, Hit)> = setup::WORKFLOWS
        .iter()
        .map(|(id, label)| (label.to_string(), *id == picked, Hit::Workflow(id)))
        .collect();
    r += pen.choices((x, r), &options, right);
    let kinds = page.asked_kinds();
    let shown = crate::harness::preview("x", &kinds, &[], None)
        .and_then(|mut p| crate::harness::workflow::select(&mut p, picked).map(|()| p));
    if let Ok(proposal) = &shown {
        r += stage_line(pen, proposal, (x, r), right);
    }
    r += workflow_lines(pen, picked, page.workflow_recommended(), (x, r), right);
    r
}

/// One line under the lead's choices for each, saying what picking it does; the picked one
/// in the page's second colour and the others quieter.
fn lead_lines(pen: &mut Pen, lead: Option<&str>, (x, r): (u16, u16), right: u16) -> u16 {
    let (second, quiet) = (pen.second(), pen.quiet());
    let mut used = 0;
    for (id, name) in LEADS {
        let said = format!("{name}: {}", lead_note(id));
        let fg = if id == lead { second } else { quiet };
        used += pen.para((x, r + used), &said, (fg, NOTE), right);
    }
    used
}

/// One line under the workflow's choices for each, saying how the agents work in it and
/// which one is recommended for these kinds of work.
fn workflow_lines(
    pen: &mut Pen,
    picked: &str,
    recommended: &str,
    (x, r): (u16, u16),
    right: u16,
) -> u16 {
    let (second, quiet) = (pen.second(), pen.quiet());
    let mut used = 0;
    for (id, name) in setup::WORKFLOWS {
        let said = format!("{name}: {}", workflow_note(id, id == recommended));
        let fg = if id == picked { second } else { quiet };
        used += pen.para((x, r + used), &said, (fg, NOTE), right);
    }
    used
}

fn lead_note(lead: Option<&str>) -> &'static str {
    match lead {
        None => "starts whichever agent is signed in.",
        Some("claude") => "starts Claude Code as the lead.",
        _ => "starts Codex as the lead.",
    }
}

fn workflow_note(id: &str, recommended: bool) -> String {
    let said = match id {
        "independent-review" => "starts a second agent to check the lead.",
        "native-design" => "starts a designer for the journey.",
        _ => "one agent, checking its own work.",
    };
    if recommended {
        format!("{said} Recommended for this work.")
    } else {
        said.to_string()
    }
}

/// The workflow's stages as tags and arrows, wrapped at `right`: the rows they took.
fn stage_line(pen: &mut Pen, proposal: &Proposal, (x, r): (u16, u16), right: u16) -> u16 {
    let stages = setup::stages(proposal);
    // The ink and the cells go along apart: on pixels the ink keeps its painted spacing and
    // the cells keep every letter, so the screen's text reads whole.
    let (mut ink, mut cell) = (f32::from(x), x);
    let mut row = r;
    let second = pen.second();
    let quiet = pen.quiet();
    for (index, (role, words)) in stages.iter().enumerate() {
        // An arrow leads each stage after the first, so a stage that goes to the next row
        // takes its arrow with it rather than leaving it at the end of the row before.
        let arrow = if index > 0 { 2 } else { 0 };
        // On cells a stage takes its letters; on pixels its ink, and the cells under it, which
        // only the screen's text reads, may be cut at the row's end. Wrapping at the letters
        // on pixels broke the line on every pane, wide or not (the ui-expert's review).
        let wraps = if pen.cells() {
            let needs = arrow + role.chars().count() as u16 + 3 + words.chars().count() as u16;
            cell + needs > right
        } else {
            let tag = pen.measure.width(
                role,
                Font {
                    size: CAPS,
                    ..Font::default()
                },
            ) + pen.tag_pad() * 2.0;
            let said = pen.measure.width(
                words,
                Font {
                    size: NOTE,
                    ..Font::default()
                },
            );
            ink + f32::from(arrow) + tag + 0.6 + said > f32::from(right)
        };
        if cell > x && wraps {
            row += 1;
            (ink, cell) = (f32::from(x), x);
        }
        if index > 0 {
            // An arrow, not the tree's chevron, which at a row's start reads as one to fold.
            let (_, after) = pen.say((ink, cell), row, "→", (quiet, false, NOTE), right);
            (ink, cell) = (ink + 1.6, after + 1);
        }
        let (tag_ink, tag_cell) = pen.tag((ink, cell), row, role, second);
        let at = (tag_ink + 0.6, tag_cell + 1);
        let (words_ink, words_cell) = pen.say(at, row, words, (second, false, NOTE), right);
        (ink, cell) = (words_ink + 0.8, words_cell + 1);
    }
    row - r + 1
}

/// Where the Review's values start, and whether each label stands over its value.
fn columns(x: u16, right: u16) -> (u16, bool) {
    if right - x < NARROW {
        (x, true)
    } else {
        (x + LABEL, false)
    }
}

/// A label in the Review's left column; stacked, on a row of its own. Gives the row its value
/// starts on.
fn label(pen: &mut Pen, (x, r): (u16, u16), words: &str, stacked: bool) -> u16 {
    let quiet = pen.quiet();
    pen.words((x, r), words, (quiet, false, 100), x + LABEL - 1);
    if stacked { r + 1 } else { r }
}

/// An agent's reason for a choice, under it, a guess in the colour of what needs a look.
fn reason(pen: &mut Pen, page: &Page, key: &str, (x, r): (u16, u16), right: u16) -> u16 {
    let Some(reason) = setup::reason(page.reasons.as_ref(), key) else {
        return 0;
    };
    let fg = if setup::is_guess(&reason) {
        guess_colour(pen.theme)
    } else {
        pen.quiet()
    };
    pen.para((x, r), &reason, (fg, NOTE), right)
}

/// What a guess is said in: the board's peach, the colour of what wants a look, in either
/// theme. The dark theme's attention is the red of a block, which beside an agent's
/// suggestion read as an error (the ui-expert's review, 279).
/// `words` to start a sentence: its first letter a capital ("The Project lead tab").
pub fn sentence(words: &str) -> String {
    let mut letters = words.chars();
    letters.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(letters).collect()
    })
}

pub fn guess_colour(theme: &Theme) -> Rgb {
    theme.warning()
}

/// Step 3: the harness in words, every part changed in place.
fn review(pen: &mut Pen, page: &Page, (x, right): (u16, u16)) -> u16 {
    let Some(proposal) = &page.proposal else {
        return 0;
    };
    let rows = steps(pen, page, (x, 1), right);
    let mut r = 1 + rows;
    if rows == 1 {
        steps_tail(pen, page, 1, (x, right));
    } else {
        steps_tail(pen, page, r, (x, right));
        r += 1;
    }
    r += 1;
    let heading = pen.theme.heading;
    pen.words(
        (x, r),
        &format!("The harness for {}", page.name),
        (heading, true, HEADING),
        right,
    );
    r += 1;
    let second = pen.second();
    let said = match &page.origin {
        // Its revision's hash told the person nothing (13 December 2026).
        Origin::Approved => "Approved. Change it in Manage harness.".to_string(),
        Origin::Offered { .. } => {
            "Each choice says why. Change any of them; your answer wins.".into()
        }
        _ => "Change anything here. Nothing starts until you approve it.".into(),
    };
    r += pen.para((x, r), &said, (second, NOTE), right);
    r += note(pen, page, (x, r), right);
    r += 1;
    let (value, stacked) = columns(x, right);
    let fg = pen.theme.text.fg;
    let editable = !page.read_only();

    // What counts as done.
    pen.heading((x, r), "What counts as done", right);
    r += 1;
    let at = label(pen, (x, r), "Objective", stacked);
    match &page.editing {
        Some(box_) => {
            pen.field(
                (value, at),
                right - value,
                (box_, "One sentence, then Enter"),
                Hit::Field(Field::Objective),
            );
            r = at + 1;
        }
        None => {
            let edit = pen.button_width("Edit");
            let stop = if editable {
                right.saturating_sub(edit + 1)
            } else {
                right
            };
            let rows = pen.para((value, at), &proposal.contract.objective, (fg, 100), stop);
            if editable {
                // Its words end at the column's end, as the words beside it do at theirs.
                pen.ghost((right, at), "Edit", Hit::EditObjective, true);
            }
            r = at + rows;
        }
    }
    r += reason(pen, page, "objective", (value, r), right);
    let at = label(pen, (x, r), "Criteria", stacked);
    r = criteria_rows(
        pen,
        page,
        (value, at),
        right,
        &proposal.contract.acceptance_criteria,
    );
    r += reason(pen, page, "criteria", (value, r), right);
    let at = label(pen, (x, r), "Kind", stacked);
    let kinds = setup::kinds(proposal);
    let on: Vec<Kind> = KINDS
        .iter()
        .filter(|(_, _, id)| kinds.iter().any(|k| k == id))
        .map(|(kind, _, _)| *kind)
        .collect();
    let deliverable = match (
        kinds.iter().any(|k| k == "publication"),
        kinds.iter().any(|k| k == "production"),
    ) {
        (true, true) => Deliverable::Both,
        (true, false) => Deliverable::Publication,
        (false, true) => Deliverable::Production,
        (false, false) => Deliverable::Experiments,
    };
    if editable {
        r = kinds_rows(pen, page, (value, at), right, &on, deliverable);
    } else {
        let names: Vec<&str> = kinds.iter().map(|k| setup::kind_name(k)).collect();
        pen.words((value, at), &names.join(", "), (fg, false, 100), right);
        r = at + 1;
    }
    r += reason(pen, page, "kind", (value, r), right);
    r += 1;

    // How the agents work.
    pen.heading((x, r), "How the agents work", right);
    r += 1;
    let at = label(pen, (x, r), "Workflow", stacked);
    let id = setup::workflow_id(proposal);
    if editable {
        let options: Vec<(String, bool, Hit)> = setup::WORKFLOWS
            .iter()
            .map(|(known, name)| (name.to_string(), *known == id, Hit::Workflow(known)))
            .collect();
        r = at + pen.choices((value, at), &options, right);
    } else {
        pen.words(
            (value, at),
            &setup::workflow_name(proposal),
            (fg, false, 100),
            right,
        );
        r = at + 1;
    }
    r += stage_line(pen, proposal, (value, r), right);
    if editable {
        r += workflow_lines(pen, id, page.workflow_recommended(), (value, r), right);
    }
    r += reason(pen, page, "workflow", (value, r), right);
    let at = label(pen, (x, r), "Lead", stacked);
    let lead = proposal.strategy.preferred_lead.as_deref();
    if editable {
        let options: Vec<(String, bool, Hit)> = LEADS
            .iter()
            .map(|(known, name)| (name.to_string(), *known == lead, Hit::Lead(*known)))
            .collect();
        r = at + pen.choices((value, at), &options, right);
    } else {
        let name = setup::agent_name(lead.unwrap_or("recommended"));
        pen.words((value, at), name, (fg, false, 100), right);
        r = at + 1;
    }
    r += lead_lines(pen, lead, (value, r), right);
    r += reason(pen, page, "lead", (value, r), right);
    r += 1;

    // Roles.
    pen.heading((x, r), "Roles it adds to this project", right);
    r += 1;
    if editable {
        // What a role's agent choices do, once for them all.
        let quiet = pen.quiet();
        r += pen.para(
            (x, r),
            "Same as lead uses the lead's agent. Claude Code or Codex starts its own.",
            (quiet, NOTE),
            right,
        );
    }
    for id in setup::roles(proposal) {
        r = role_row(pen, page, proposal, &id, (x, r), right);
    }
    r += 1;

    // Checks.
    pen.heading((x, r), "Checks before acceptance", right);
    r += 1;
    let green = pen.theme.git_added;
    let checks = setup::checks(proposal);
    // What adds each check is said on every row or, where one row hasn't room, on none.
    let with_kinds = checks.iter().all(|(words, from)| {
        x + 2 + words.chars().count() as u16 + 2 + from.chars().count() as u16 <= right
    });
    for (words, from) in checks {
        pen.icon((f32::from(x), r), Icon::Check, green, "✓");
        if with_kinds {
            // The check, and quietly after it what adds it.
            let (ink, cell) = pen.say(
                (f32::from(x + 2), x + 2),
                r,
                &words,
                (fg, false, 100),
                right,
            );
            let quiet = pen.quiet();
            pen.say((ink + 0.8, cell + 2), r, &from, (quiet, false, NOTE), right);
        } else {
            // Too long for the row with its kind: the check alone, cut short where it must be.
            pen.words((x + 2, r), &words, (fg, false, 100), right);
        }
        r += 1;
    }
    r
}

/// A role: its mark, its name, what it does, and its agent, which a role other than the lead
/// picks on a row of two choices.
fn role_row(
    pen: &mut Pen,
    page: &Page,
    proposal: &Proposal,
    id: &str,
    (x, r): (u16, u16),
    right: u16,
) -> u16 {
    let lead = id == "lead";
    let agent = if lead {
        proposal
            .strategy
            .preferred_lead
            .clone()
            .unwrap_or_else(|| "recommended".into())
    } else {
        setup::role_agent(proposal, id).unwrap_or_default()
    };
    // A role that names no agent runs on the lead's, and carries the lead's mark.
    let runs_on = match agent.as_str() {
        "" => proposal.strategy.preferred_lead.clone().unwrap_or_default(),
        other => other.to_string(),
    };
    let (icon, colour) = match runs_on.as_str() {
        "claude" => crate::agents::mark("claude", pen.theme),
        "codex" => crate::agents::mark("codex", pen.theme),
        _ => (Icon::Agents, pen.quiet()),
    };
    pen.icon((f32::from(x), r), icon, colour, "•");
    let fg = pen.theme.text.fg;
    let name = setup::role_title(id);
    pen.words((x + 2, r), &name, (fg, true, 100), x + 2 + ROLE_NAME - 1);
    let narrow = right - x < NARROW;
    let choosing = !lead && !page.read_only();
    // One is always lit: Same as lead where the role names no agent of its own, saying which
    // agent that is where the lead is chosen ("As lead" didn't, to-do #71). Narrow, the long
    // words stacked the choices a row each, so there it stays "As lead".
    let as_lead = match proposal.strategy.preferred_lead.as_deref() {
        _ if narrow => "As lead".to_string(),
        Some(lead) => format!("Same as lead ({})", setup::agent_name(lead)),
        None => "Same as lead".to_string(),
    };
    let options: Vec<(String, bool, Hit)> = [
        (setup::AS_LEAD, as_lead.as_str()),
        ("claude", "Claude Code"),
        ("codex", "Codex"),
    ]
    .iter()
    .map(|(program, label)| {
        let picked = agent == *program || (agent.is_empty() && *program == setup::AS_LEAD);
        (
            label.to_string(),
            picked,
            Hit::RoleAgent(id.to_string(), program),
        )
    })
    .collect();
    let choice_width: u16 = options.iter().map(|(l, _, _)| pen.choice_width(l)).sum();
    let second = pen.second();
    let work = setup::role_work(proposal, id);
    // Where its work and its choices don't fit on one row, as with "Same as lead (Claude
    // Code)", its work goes under its name rather than be cut to a word.
    let letters = work.chars().count() as u16;
    let work_width = if pen.cells() {
        letters
    } else {
        let font = Font {
            size: NOTE,
            ..Font::default()
        };
        (pen.measure.width(&work, font).ceil() as u16).max(letters)
    };
    let crowded =
        choosing && x + 2 + ROLE_NAME + work_width + 1 > right.saturating_sub(choice_width);
    // Crowded but wide enough: the choices stay beside the name, its work goes under it.
    if crowded && !narrow && x + 2 + ROLE_NAME < right.saturating_sub(choice_width) {
        pen.choices((right - choice_width, r), &options, right);
        pen.words((x + 2, r + 1), &work, (second, false, NOTE), right);
        return r + 2;
    }
    if narrow || crowded {
        // Its work under its name, with its agent after it in the same quiet words, or its
        // choices on a row of their own.
        if choosing {
            pen.words((x + 2, r + 1), &work, (second, false, NOTE), right);
            let at = r + 2;
            return at + pen.choices((x + 2, at), &options, right);
        }
        let shown = format!("{work} · {}", agent_words(&agent));
        pen.words((x + 2, r + 1), &shown, (second, false, NOTE), right);
        return r + 2;
    }
    let stop = if choosing {
        right.saturating_sub(choice_width + 1)
    } else {
        right.saturating_sub(14)
    };
    pen.words((x + 2 + ROLE_NAME, r), &work, (second, false, NOTE), stop);
    if choosing {
        pen.choices((right - choice_width, r), &options, right);
    } else {
        let quiet = pen.quiet();
        pen.words_right((right, r), &agent_words(&agent), (quiet, NOTE));
    }
    r + 1
}

fn agent_words(agent: &str) -> String {
    match agent {
        "" => "as the lead".into(),
        other => setup::agent_name(other).to_string(),
    }
}

/// The words for an agent: Claude Code for `claude`, Codex for `codex`, else its id.
fn agent(id: &str) -> &str {
    setup::agent_name(id)
}

/// Now, in seconds, as the harness's records count time.
fn now_s() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// When, as the person says it: today, yesterday or the date.
fn when(at: u64) -> String {
    crate::compass_view::when_words(at, now_s())
}

/// A tag whose right end is at `right`, on row `r`.
fn tag_right(pen: &mut Pen, (right, r): (u16, u16), text: &str, fg: Rgb) {
    let font = Font {
        size: CAPS,
        ..Font::default()
    };
    let pad = if pen.cells() {
        2.0
    } else {
        pen.tag_pad() * 2.0
    };
    let wide = if pen.cells() {
        text.chars().count() as f32
    } else {
        pen.measure.width(text, font)
    };
    let cell = right.saturating_sub(text.chars().count() as u16 + 2);
    pen.tag((f32::from(right) - wide - pad, cell), r, text, fg);
}

/// Buttons whose last ends at `right`, two columns apart, on row `r`.
fn buttons_right(pen: &mut Pen, (right, r): (u16, u16), buttons: &[(String, Weight, Hit)]) {
    let widths: u16 = buttons
        .iter()
        .map(|(l, _, _)| pen.button_width(l) + 2)
        .sum::<u16>();
    let mut at = right.saturating_sub(widths.saturating_sub(2));
    for (label, weight, hit) in buttons {
        at = pen.button((at, r), label, *weight, hit.clone()) + 2;
    }
}

/// Manage harness's label column: the Review's where there's room, ten cells (its longest
/// label and two) where there's less, and stacked only where even that would split a value.
fn manage_columns(x: u16, right: u16) -> (u16, bool) {
    match right - x {
        w if w >= NARROW => (x + LABEL, false),
        w if w >= 34 => (x + MANAGE_LABEL, false),
        _ => (x, true),
    }
}

/// How far Now's card's words stand under its top, in rows: a quarter row's air.
const CARD_DROP: f32 = 0.25;

/// The narrow label column: "Accepted" and "Fallback", the longest labels, and two cells.
const MANAGE_LABEL: u16 = 10;

/// An agent's mark and its name from `x`; gives where the name's ink and cells end.
fn agent_named(pen: &mut Pen, (x, r): (u16, u16), id: &str, bold: bool, stop: u16) -> (f32, u16) {
    let (icon, colour) = crate::agents::mark(id, pen.theme);
    pen.icon((f32::from(x), r), icon, colour, "•");
    let fg = pen.theme.text.fg;
    pen.say(
        (f32::from(x + 2), x + 2),
        r,
        agent(id),
        (fg, bold, 100),
        stop,
    )
}

/// Where the harness stands, from the sessions as well as the record: its tag's word, the
/// State row's words and colour, and what Now says of the lead.
struct RunState {
    tag: &'static str,
    words: String,
    fg: Rgb,
    /// The lead's tab is open.
    lead_open: bool,
    /// Its start failed and nothing is starting it again: Now offers Retry.
    retry: bool,
    /// What Now's Lead row says of it, and in what colour.
    lead_word: &'static str,
    lead_fg: Rgb,
}

/// The harness's state as the page says it. From the sessions, not the record alone:
/// "Running" in green with no lead open, or after the lead didn't start, said work was going
/// on when nothing was (13 December 2026).
fn run_state(pen: &Pen, page: &Page, m: &Manage) -> RunState {
    let quiet = pen.quiet();
    let green = pen.theme.git_added;
    let held = guess_colour(pen.theme);
    let lead = page.team.iter().find(|r| r.lead);
    let lead_open = lead.is_none_or(|r| r.running);
    let retry = m.paused.is_none() && !lead_open && page.lead_failed && page.lead_start.is_none();
    let (tag, words, fg) = if m.paused.is_some() {
        ("Paused", "Paused by you".to_string(), held)
    } else if !lead_open && page.lead_start.is_some() {
        ("Starting", "Starting the lead…".to_string(), quiet)
    } else if !lead_open && page.lead_unsure() {
        ("Lead unclear", "The lead may be running".to_string(), held)
    } else if !lead_open && page.lead_failed {
        (
            "Lead failed",
            "Lead failed to start".to_string(),
            pen.theme.error,
        )
    } else if !m.out.is_empty() || page.plan.as_ref().is_some_and(|p| !p.out.is_empty()) {
        // To-dos given out, and a plan's steps out with roles, which work with no lead open.
        let mut out = m.out.clone();
        if let Some(steps) = page.plan.as_ref().filter(|p| !p.out.is_empty()) {
            let word = if steps.out.len() == 1 {
                "step"
            } else {
                "steps"
            };
            out.push(format!("{word} {}", crate::fanout::listed(&steps.out)));
        }
        ("Working", format!("Working on {}", out.join(", ")), green)
    } else if !lead_open {
        (
            "Not started",
            "Not started: start the lead".to_string(),
            quiet,
        )
    } else {
        ("Running", "Running".to_string(), green)
    };
    let (lead_word, lead_fg) = match tag {
        "Paused" => ("paused", held),
        "Starting" => ("starting…", quiet),
        "Lead failed" => ("failed to start", pen.theme.error),
        "Lead unclear" => ("may be running", held),
        "Not started" => ("not started", quiet),
        // Work out through another tab says nothing of the lead's own: not started.
        _ if !lead_open => ("not started", quiet),
        _ => match lead.map(|r| r.word) {
            Some("free") if m.out.is_empty() => ("free", quiet),
            Some("needs you") => ("needs you", pen.theme.attention),
            _ if !m.out.is_empty() => ("working", green),
            Some("working") => ("working", green),
            _ => ("running", green),
        },
    };
    RunState {
        tag,
        words,
        fg,
        lead_open,
        retry,
        lead_word,
        lead_fg,
    }
}

/// Manage harness: on top, under its title, what's going on now and the one button for the
/// next press; under it the team, the work to give out and how it's going in a line; and the
/// harness's settings folded under those, each with what changes it, as they were. A change
/// is asked about in the foot first.
fn manage(pen: &mut Pen, page: &Page, (x, right): (u16, u16)) -> u16 {
    let Some(m) = &page.manage else {
        return 0;
    };
    let state = run_state(pen, page, m);
    let second = pen.second();
    let heading = pen.theme.heading;
    let tag_room = state.tag.chars().count() as u16 + 4;
    pen.words(
        (x, 1),
        &format!("Manage {}", page.name),
        (heading, true, HEADING),
        right.saturating_sub(tag_room),
    );
    tag_right(pen, (right, 1), state.tag, state.fg);
    let mut r = 2;
    let open = "Open its review";
    let link = pen.ghost_words(open).ceil() as u16 + 1;
    // When it was approved, not its revision's hash, which told the person nothing (13
    // December 2026); the review behind the link has it. Narrow, the date is what's kept.
    let approved = m.approved_at.map_or_else(
        || "approved".to_string(),
        |at| format!("approved {}", when(at)),
    );
    let said = if right - x < NARROW {
        sentence(&approved)
    } else {
        format!("{} · {approved}", m.workflow)
    };
    pen.words(
        (x, r),
        &said,
        (second, false, NOTE),
        right.saturating_sub(link + 1),
    );
    let accent = pen.theme.accent;
    pen.ghost_in((right, r), open, (Hit::OpenReview, true), Some(accent));
    r += 1;
    r += note(pen, page, (x, r), right);
    r += 1;
    let (after, pressed) = now_card(pen, page, m, &state, (x, right), r);
    r = after + 1;
    r = reported(pen, m, (x, right), r);
    r = team_rows(pen, page, &state, (x, right), r);
    r = work_rows(pen, page, m, (x, right), r, pressed);
    r = going(pen, m, (x, right), r);
    settings(pen, page, m, &state, (x, right), r)
}

/// How long ago `since`, in milliseconds since the epoch, as Now's Doing says it.
fn for_how_long(since: u64) -> String {
    let now = cellix_review::todos::now();
    let minutes = now.saturating_sub(since) / 60_000;
    match minutes {
        0 => "just now".into(),
        1..=59 => format!("{minutes} min"),
        60..=2879 => format!("{} h", minutes / 60),
        _ => format!("{} days", minutes / 1440),
    }
}

/// A role's name as a sentence's subject says it: "the lead", "the tester".
fn the_role(name: &str) -> String {
    format!("the {}", name.to_lowercase())
}

/// Now: a card with who leads and what its tab is doing, the work out and the next to give,
/// and the one button for the next press, with what it does beside it. Gives the row after.
fn now_card(
    pen: &mut Pen,
    page: &Page,
    m: &Manage,
    state: &RunState,
    (x, right): (u16, u16),
    mut r: u16,
) -> (u16, bool) {
    pen.heading((x, r), "Now", right);
    r += 1;
    let fg = pen.theme.text.fg;
    let quiet = pen.quiet();
    let second = pen.second();
    let (inner, end) = (x + 2, right.saturating_sub(2));
    // The values on the page's column where there's room, as Harness settings' are.
    let value = if end - inner >= 34 {
        manage_columns(x, right).0.max(inner + 9)
    } else {
        inner + 7
    };
    let font = Font {
        size: NOTE,
        ..Font::default()
    };
    let rows_of = |pen: &Pen, text: &str, from: u16, to: u16| -> u16 {
        let width = f32::from(to.saturating_sub(from).max(8));
        (crate::threads::wrap_in(text, width, font, pen.measure).len() as u16).max(1)
    };
    // Why the lead didn't start, or what starting it says while it starts.
    let lead_said = (page.lead_failed || page.lead_start.is_some())
        .then(|| page.team_note.as_ref().map(|(said, _)| said.clone()))
        .flatten();
    let cause = state
        .retry
        .then(|| {
            page.lead_why
                .as_ref()
                .map(|issue| issue.why.clone())
                .or_else(|| lead_said.clone())
        })
        .flatten();
    let next = m.work.first();
    let number = |n: Option<u64>| n.map_or_else(|| "it".to_string(), |n| format!("#{n}"));
    let lead_role = page.team.iter().find(|role| role.lead);
    // Who takes the next to-do, as To assign would give it: the role's own tab for a stage of
    // its own, else the lead; and whether it's free to.
    let taker = next.map(|work| {
        let role = (work.separate)
            .then(|| {
                page.team
                    .iter()
                    .find(|t| Some(&t.stem) == work.role.as_ref())
            })
            .flatten();
        match role {
            Some(role) => (role.name.clone(), role.running, role.word),
            None if work.separate => (
                work.role
                    .as_deref()
                    .map_or("its role".into(), crate::roles::title),
                false,
                "",
            ),
            None => (
                "lead".to_string(),
                state.lead_open,
                lead_role.map_or("", |r| r.word),
            ),
        }
    });
    // The words beside the button, and the buttons: a quiet one at the left, the one filled
    // at the right.
    let mut buttons: Vec<(String, Weight, Hit)> = Vec::new();
    let caption: Option<String> = if let Some((_, why, _)) = &m.paused {
        buttons.push(("Resume…".into(), Weight::Primary, Hit::Resume));
        Some(format!("Paused: {why}"))
    } else if page.lead_start.is_some() {
        Some(
            lead_said
                .clone()
                .unwrap_or_else(|| "Starting the lead…".into()),
        )
    } else if state.retry {
        // Not while the lead may be running: that start is refused.
        let other = (page.team_agents.iter())
            .find(|id| Some(**id) != m.lead.as_deref())
            .filter(|_| !page.lead_unsure())
            .filter(|id| {
                !m.agents
                    .iter()
                    .any(|a| a.id == **id && a.available == Some(false))
            });
        if let Some(other) = other {
            buttons.push((
                format!("Start in {}", agent(other)),
                Weight::Quiet,
                Hit::StartIn(other.to_string()),
            ));
        }
        buttons.push(("Retry".into(), Weight::Primary, Hit::OpenTeam));
        None
    } else if !state.lead_open {
        match lead_role.and_then(|role| role.agent) {
            Some(id) => {
                buttons.push(("Start the lead".into(), Weight::Primary, Hit::OpenTeam));
                Some(format!("Starts {}, then the other roles.", agent(id)))
            }
            None => Some("Install Claude Code or Codex to start the lead.".into()),
        }
    } else {
        match (next, &taker) {
            (Some(work), _) if !work.after.is_empty() => Some(format!(
                "{} waits on {}.",
                sentence(&number(work.number)),
                work.after.join(" and ")
            )),
            (Some(work), Some((name, true, word))) if *word != "working" => {
                let who = if work.separate {
                    name.clone()
                } else {
                    "the lead".into()
                };
                buttons.push((
                    format!("Give {} to {who}", number(work.number)),
                    Weight::Primary,
                    Hit::GiveNext(work.task.clone()),
                ));
                Some(format!("{} is free.", sentence(&the_role(name))))
            }
            (Some(work), Some((name, true, _))) => Some(format!(
                "{} is working; give {} when it's free.",
                sentence(&the_role(name)),
                number(work.number)
            )),
            (Some(work), Some((name, false, _))) => Some(format!(
                "Open {} below to give it {}.",
                the_role(name),
                number(work.number)
            )),
            _ => Some("Tell the lead what to do in its tab, or give it a to-do.".into()),
        }
    };
    let button_room: u16 = (buttons.iter())
        .map(|(label, _, _)| pen.button_width(label) + 2)
        .sum();
    let foot_from = if buttons.len() > 1 {
        end
    } else {
        end.saturating_sub(button_room)
    };
    // The card's rows: Lead and why it failed, Doing, Next, then a clear row and its foot.
    let cause_rows = cause.as_ref().map_or(0, |c| rows_of(pen, c, value, end));
    // An approved plan's steps given out to the roles (`app::fan_out`): where each step is, a
    // line each, then quietly what started together and how the roles work.
    let plan = page.plan.as_ref().filter(|p| !p.lines.is_empty());
    let plan_rows = plan.map_or(0, |plan| {
        let caption = if plan.caption.is_empty() {
            0
        } else {
            rows_of(pen, &plan.caption, value, end)
        };
        plan.lines.len() as u16 + caption
    });
    let doing_rows = u16::from(!m.doing.is_empty()) + plan_rows;
    let foot_rows = match &caption {
        Some(words) if buttons.len() <= 1 => rows_of(pen, words, inner, foot_from.max(inner + 8)),
        _ if !buttons.is_empty() => 1,
        _ => 0,
    };
    // While the foot asks something, its button is the one filled: Now's goes quiet.
    if page.ask.is_some() {
        for (_, weight, _) in &mut buttons {
            *weight = Weight::Quiet;
        }
    }
    let rows = 1 + cause_rows + doing_rows + 1 + if foot_rows > 0 { 1 + foot_rows } else { 0 };
    // The card from its first row's top, clear of the heading over it, and past its last
    // row, clear of the button in it; what's in it a quarter row down, for air under its top.
    pen.card_padded((x, r), (right, rows), (0.0, 0.3 + CARD_DROP));
    let from = pen.grid.as_deref().map(Grid::painted_so_far);
    let lead_label = |pen: &mut Pen, r: u16, words: &str| {
        pen.words(
            (inner, r),
            words,
            (quiet, false, 100),
            value.saturating_sub(1),
        );
    };

    // Lead: its agent, what it's doing, and the way to its tab.
    lead_label(pen, r, "Lead");
    let link = if state.lead_open {
        Some(("Go to its tab", Hit::GoToLead))
    } else if state.retry {
        page.lead_why
            .as_ref()
            .and_then(|issue| issue.help)
            .map(|help| (help.label(), Hit::LeadHelp(help)))
    } else if lead_role.is_some_and(|role| role.agent.is_none()) {
        Some(("Open terminal", Hit::LeadHelp(LeadHelp::Terminal)))
    } else {
        None
    };
    let go_room = link
        .as_ref()
        .map_or(0, |(label, _)| pen.ghost_words(label).ceil() as u16 + 2);
    let stop = end.saturating_sub(go_room);
    let (ink, cell) = match &m.lead {
        Some(lead) => agent_named(pen, (value, r), lead, true, stop),
        None => {
            let ink = pen.words((value, r), "Not chosen yet", (quiet, false, 100), stop);
            (ink, value + 14)
        }
    };
    pen.say(
        (ink + 1.0, cell + 1),
        r,
        state.lead_word,
        (state.lead_fg, false, NOTE),
        stop,
    );
    if let Some((label, hit)) = link {
        let accent = pen.theme.accent;
        pen.ghost_in((end, r), label, (hit, true), Some(accent));
    }
    r += 1;
    if let Some(cause) = &cause {
        r += pen.para((value, r), cause, (second, NOTE), end);
    }

    // Doing: what's out, and for how long.
    if let Some(first) = m.doing.first() {
        lead_label(pen, r, "Doing");
        let title = match first.number {
            Some(n) => format!("#{n} {}", first.title),
            None => first.title.clone(),
        };
        let mut aside = first.since.map(|s| format!("· {}", for_how_long(s)));
        if m.doing.len() > 1 {
            let more = format!("· and {} more", m.doing.len() - 1);
            aside = Some(aside.map_or(more.clone(), |a| format!("{a} {more}")));
        }
        let aside_room = aside.as_ref().map_or(0, |a| {
            (pen.measure.width(a, font).ceil() as u16).max(a.chars().count() as u16) + 1
        });
        let ink = pen.words(
            (value, r),
            &title,
            (fg, false, 100),
            end.saturating_sub(aside_room),
        );
        if let Some(aside) = &aside {
            let cell =
                (value + title.chars().count() as u16 + 1).min(end.saturating_sub(aside_room - 1));
            pen.say((ink + 0.8, cell), r, aside, (quiet, false, NOTE), end);
        }
        r += 1;
    }
    if let Some(plan) = plan {
        if m.doing.is_empty() {
            lead_label(pen, r, "Doing");
        }
        for line in &plan.lines {
            pen.words((value, r), line, (fg, false, 100), end);
            r += 1;
        }
        if !plan.caption.is_empty() {
            r += pen.para((value, r), &plan.caption, (quiet, NOTE), end);
        }
    }

    // Next: the next to give out, and whether it's ready or what it waits for.
    lead_label(pen, r, "Next");
    match next {
        Some(work) => {
            let title = match work.number {
                Some(n) => format!("#{n} {}", work.title),
                None => work.title.clone(),
            };
            let aside = if !work.after.is_empty() {
                format!("· after {}", work.after.join(", "))
            } else if !state.lead_open || m.paused.is_some() {
                "· waits for the lead".to_string()
            } else {
                "· ready".to_string()
            };
            let aside_room = (pen.measure.width(&aside, font).ceil() as u16)
                .max(aside.chars().count() as u16)
                + 1;
            let ink = pen.words(
                (value, r),
                &title,
                (fg, false, 100),
                end.saturating_sub(aside_room),
            );
            let cell =
                (value + title.chars().count() as u16 + 1).min(end.saturating_sub(aside_room - 1));
            pen.say((ink + 0.8, cell), r, &aside, (quiet, false, NOTE), end);
        }
        None => {
            pen.words(
                (value, r),
                "Nothing waiting to be given out",
                (quiet, false, 100),
                end,
            );
        }
    }
    r += 1;
    if foot_rows == 0 {
        pen.drop_since(from, CARD_DROP);
        return (r, false);
    }
    r += 1;
    // The foot: what the button does, or the quiet choice beside Retry, and the one filled.
    let mut at = inner;
    if let Some(words) = &caption
        && buttons.len() <= 1
    {
        pen.para((inner, r), words, (second, NOTE), foot_from.max(inner + 8));
    }
    // The quiet choice at the left, the last button at the right.
    let last = buttons.pop();
    for (label, weight, hit) in &buttons {
        at = pen.button((at, r), label, *weight, hit.clone()) + 2;
    }
    let primary: Vec<(String, Weight, Hit)> = last.into_iter().collect();
    let pressed = primary.iter().any(|(_, w, _)| *w == Weight::Primary);
    buttons_right(pen, (end, r), &primary);
    pen.drop_since(from, CARD_DROP);
    (r + foot_rows, pressed)
}

/// Team: one row a role, its agent's mark and name and what its tab is doing, or, for one
/// that isn't open, its agent and the button that opens it there. Under them what the last
/// press here came to. Gives the row after it.
fn team_rows(
    pen: &mut Pen,
    page: &Page,
    state: &RunState,
    (x, right): (u16, u16),
    mut r: u16,
) -> u16 {
    if page.team.is_empty() {
        return r;
    }
    pen.heading((x, r), "Team", right);
    r += 1;
    let quiet = pen.quiet();
    let second = pen.second();
    let green = pen.theme.git_added;
    let fg = pen.theme.text.fg;
    // One column for every row's agent, past the longest name.
    let longest = (page.team.iter())
        .map(|role| role.name.chars().count() as u16)
        .max()
        .unwrap_or(0);
    let names_end = (x + 2 + longest + 2)
        .max(x + 15)
        .min(right.saturating_sub(20));
    for role in &page.team {
        // The right first: what its tab is doing, why the lead isn't open, or Open in.
        let (status, button): (Option<(&str, Rgb)>, Option<String>) = if role.running {
            let colour = match role.word {
                "working" => green,
                "needs you" => pen.theme.attention,
                _ => quiet,
            };
            // One open shows its tab, or the helper, whoever started it (#198).
            let open = (!role.lead).then(|| "Open".to_string());
            (Some((role.word, colour)), open)
        } else if role.lead {
            match state.tag {
                "Lead failed" => (Some(("failed", pen.theme.error)), None),
                "Lead unclear" => (Some(("may be running", state.lead_fg)), None),
                "Starting" => (Some(("starting…", quiet)), None),
                _ => (Some(("not started", quiet)), None),
            }
        } else if role.harness && !state.lead_open {
            (None, None)
        } else {
            (None, role.agent.map(|id| format!("Open in {}", agent(id))))
        };
        let mut stop = right;
        if let Some(label) = &button {
            let wide = pen.button_width(label);
            pen.button(
                (right.saturating_sub(wide), r),
                label,
                Weight::Quiet,
                Hit::OpenRole(role.stem.clone()),
            );
            stop = right.saturating_sub(wide + 2);
        }
        // Beside Open, the quiet way to name which agent is this role, or that it isn't: an
        // agent started without saying, or one the person wants as it (#198).
        let link = if role.lead {
            None
        } else if role.running && role.open.is_empty() {
            Some(("Unlink", Hit::UnlinkRole(role.stem.clone())))
        } else if !role.running && role.linkable && role.harness {
            Some(("Link an agent…", Hit::LinkRole(role.stem.clone())))
        } else {
            None
        };
        // A quiet button with its own ground, as Open in is: a press, never a status's grey
        // (the ui-expert's review of #198).
        if let Some((label, hit)) = link {
            let wide = pen.button_width(label);
            pen.button((stop.saturating_sub(wide), r), label, Weight::Quiet, hit);
            stop = stop.saturating_sub(wide + 2);
        }
        if let Some((words, colour)) = status {
            pen.words_right((stop, r), words, (colour, NOTE));
            stop = stop.saturating_sub(words.chars().count() as u16 + 2);
        }
        // Its mark: the agent's, open; an empty box, not.
        let (mark, colour) = role.agent.map_or((Icon::Program, quiet), |id| {
            crate::agents::mark(id, pen.theme)
        });
        if role.running || role.lead {
            pen.icon((f32::from(x), r), mark, colour, "•");
        } else {
            pen.empty_box((x, r), quiet);
        }
        let name_fg = if role.running || role.lead {
            fg
        } else {
            second
        };
        pen.words(
            (x + 2, r),
            &role.name,
            (name_fg, false, 100),
            names_end.saturating_sub(1),
        );
        // Its agent, or why it isn't open.
        let said = if let Some(picked) = role.open.last() {
            // Two agents are this role: Give picks the newest.
            format!("{} agents · Give picks {picked}", role.open.len())
        } else if role.running || role.lead {
            match &role.called {
                // Which agent it is, by its tab's name: its mark says which program, and
                // both took more than the row has beside Unlink and Open.
                Some(called) if !role.lead => called.clone(),
                _ => role.agent.map_or("no agent installed", agent).to_string(),
            }
        } else if role.harness && !state.lead_open {
            "opens once the lead starts".to_string()
        } else if role.agent.is_none() {
            "no agent installed".to_string()
        } else {
            "not open".to_string()
        };
        pen.words((names_end, r), &said, (quiet, false, NOTE), stop);
        r += 1;
    }
    // What the last press here came to: a start of the lead says it in Now.
    if let Some((said, problem)) = &page.team_note
        && !page.lead_failed
        && page.lead_start.is_none()
    {
        let colour = if *problem { pen.theme.error } else { green };
        r += 1 + pen.para((x, r + 1), said, (colour, NOTE), right);
    }
    r + 1
}

/// How it's going, in a line: how many to-dos are done, its reviews and its cost, and under
/// it what the evaluation suggests. Gives the row after it.
fn going(pen: &mut Pen, m: &Manage, (x, right): (u16, u16), mut r: u16) -> u16 {
    pen.heading((x, r), "How it's going", right);
    r += 1;
    let fg = pen.theme.text.fg;
    let quiet = pen.quiet();
    let second = pen.second();
    let [assigned, ..] = m.reviews;
    let done = format!("Done {} of {}", m.accepted, m.pinned);
    let (ink, cell) = pen.say((f32::from(x), x), r, &done, (fg, false, 100), right);
    let rest = if m.out.is_empty() && assigned == 0 && m.accepted == 0 {
        "· nothing given out yet".to_string()
    } else {
        let reviews = if assigned == 1 {
            "1 review".to_string()
        } else {
            format!("{assigned} reviews")
        };
        let cost = m.cost.map_or_else(
            || "cost not recorded".to_string(),
            |cost| format!("{cost:.2} per accepted outcome"),
        );
        format!("· {reviews} · {cost}")
    };
    pen.say((ink + 0.8, cell + 1), r, &rest, (quiet, false, NOTE), right);
    r += 1;
    for suggestion in m.suggestions.iter().take(3) {
        r += pen.para((x, r), suggestion, (second, NOTE), right);
    }
    r + 1
}

/// How many reports Reported shows; the rest are counted under them.
const REPORTS_SHOWN: usize = 3;

/// Reported: what agents said stops them (a missing file, a credential that fails), under
/// Now, where the person looks first, each with who said it, when and about which to-do, and
/// Clear once they've dealt with it. Nothing while nobody has reported anything. Agents
/// reported through `cellix harness report` from 17 December 2026; before, a broken setup was
/// worked around or said in a reply that scrolled away. Gives the row after it.
fn reported(pen: &mut Pen, m: &Manage, (x, right): (u16, u16), mut r: u16) -> u16 {
    if m.problems.is_empty() {
        return r;
    }
    pen.heading((x, r), "Reported by agents", right);
    r += 1;
    let fg = pen.theme.text.fg;
    let quiet = pen.quiet();
    // Who said it in the colour of what needs a look, as it stops the work.
    let warning = pen.theme.warning();
    for problem in m.problems.iter().take(REPORTS_SHOWN) {
        let clear = "Clear";
        let wide = pen.button_width(clear);
        let stop = right.saturating_sub(wide + 2);
        let mut said = format!("{} · {}", problem.by, when(problem.at));
        if let Some(task) = &problem.task {
            let task = task.trim_start_matches('#');
            let task = if task.bytes().all(|b| b.is_ascii_digit()) {
                format!("#{task}")
            } else {
                task.to_string()
            };
            said.push_str(&format!(" · about {task}"));
        }
        pen.words((x, r), &said, (warning, false, NOTE), stop);
        pen.button(
            (right.saturating_sub(wide), r),
            clear,
            Weight::Quiet,
            Hit::ClearProblem(problem.id),
        );
        r += 1;
        // The words are under the button's row, so they take the column's whole width.
        r += pen.para((x, r), &problem.text, (fg, 100), right);
    }
    let more = m.problems.len().saturating_sub(REPORTS_SHOWN);
    if more > 0 {
        let words = if more == 1 {
            "1 more reported: clear these to see it".to_string()
        } else {
            format!("{more} more reported: clear these to see them")
        };
        r += pen.para((x, r), &words, (quiet, NOTE), right);
    }
    r + 1
}

/// Harness settings: a row that folds and unfolds them, saying what's in it while folded, and
/// unfolded whether work runs, who leads, what each role opens in, the agents it can use and
/// replace or remove, as they were. Gives the row after it.
fn settings(
    pen: &mut Pen,
    page: &Page,
    m: &Manage,
    state: &RunState,
    (x, right): (u16, u16),
    mut r: u16,
) -> u16 {
    let fg = pen.theme.text.fg;
    let quiet = pen.quiet();
    let second = pen.second();
    let green = pen.theme.git_added;
    let open = page.settings_open;
    let focused = pen.focused(&Hit::Settings);
    let hovered = pen.spot((x, r), right - x, Hit::Settings);
    if let (Some(y), true) = (pen.y(r), hovered || focused) {
        let wash = pen.theme.row_hover;
        if let Some(grid) = pen.grid.as_deref_mut() {
            let band = Bounds::cells(
                f32::from(x) - 0.5,
                f32::from(y) + 0.06,
                f32::from(right - x) + 1.0,
                0.88,
            );
            grid.panel(band, 12, Some(wash), None);
        }
    }
    let (chevron, fallback) = if open {
        (Icon::ChevronDown, "▾")
    } else {
        (Icon::ChevronRight, "›")
    };
    pen.icon((f32::from(x), r), chevron, second, fallback);
    pen.heading((x + 2, r), "Harness settings", right);
    if focused && let Some(y) = pen.y(r) {
        pen.ring(Rect::new(x, y, right - x, 1));
    }
    r += 1;
    // What's in it, folded or not, so the heading is never bare and nothing jumps.
    let words = "Pause, pace, who leads, agents it can use, replace or remove";
    r += pen.para((x + 2, r), words, (quiet, NOTE), right);
    if !open {
        return r;
    }
    r += 1;
    let (value, stacked) = manage_columns(x, right);

    // Work: whether it runs, and Pause or Resume. Pause stays where the harness can still be
    // held, not over a failed start, which Now's Retry starts again (14 December 2026).
    pen.heading((x, r), "Work", right);
    r += 1;
    let at = label(pen, (x, r), "State", stacked);
    let button = match &m.paused {
        Some(_) => Some(("Resume…", Hit::Resume)),
        None if state.retry => None,
        None => Some(("Pause…", Hit::Pause)),
    };
    let wide = button.as_ref().map_or(0, |(b, ..)| pen.button_width(b));
    let stop = right.saturating_sub(wide + 2);
    let (ink, cell) = pen.say(
        (f32::from(value), value),
        at,
        &state.words,
        (state.fg, false, 100),
        stop,
    );
    if let Some((_, _, since)) = &m.paused {
        let words = format!("· {}", when(*since));
        pen.say(
            (ink + 0.8, cell + 1),
            at,
            &words,
            (quiet, false, NOTE),
            stop,
        );
    }
    if let Some((button, hit)) = button {
        pen.button((right.saturating_sub(wide), at), button, Weight::Quiet, hit);
    }
    r = at + 1;
    if let Some((paused, reason, at_s)) = &m.last_change {
        let (name, words) = if *paused {
            ("Why", reason.clone())
        } else {
            ("Changed", format!("Resumed {}: {reason}", when(*at_s)))
        };
        let at = label(pen, (x, r), name, stacked);
        r = at + pen.para((value, at), &words, (second, 100), right);
    }
    // Pace: what agents are told with their work of being quick or thorough, and the time
    // to plan for (17 December 2026, to-do #123). Picked at once, as an agent's pick is: it
    // changes what agents are told from now on, and nothing already said.
    // Each track ends on the column's edge, as Roles open in's and the buttons do.
    let track = |pen: &mut Pen, name: &str, options: &[(String, bool, Hit)], r: u16| {
        let at = label(pen, (x, r), name, stacked);
        let wide: u16 = options.iter().map(|(l, _, _)| pen.choice_width(l)).sum();
        let from = right.saturating_sub(wide).max(value);
        at + pen.choices((from, at), options, right)
    };
    let options = [
        (
            "Take the time needed".to_string(),
            !m.fast,
            Hit::Fast(false),
        ),
        ("Finish fast".to_string(), m.fast, Hit::Fast(true)),
    ];
    r = track(pen, "Pace", &options, r);
    let options: Vec<(String, bool, Hit)> = [None, Some(60), Some(120), Some(240)]
        .into_iter()
        .map(|limit| {
            let words = limit.map_or("None".to_string(), |m| format!("{} h", m / 60));
            (words, m.limit == limit, Hit::Limit(limit))
        })
        .collect();
    r = track(pen, "Time limit", &options, r);
    r += 1;

    // Who leads.
    pen.heading((x, r), "Who leads", right);
    r += 1;
    let at = label(pen, (x, r), "Lead", stacked);
    let others: Vec<&AgentState> = m
        .agents
        .iter()
        .filter(|a| Some(&a.id) != m.lead.as_ref() && a.available != Some(false))
        .take(2)
        .collect();
    let moves: Vec<(String, Weight, Hit)> = others
        .iter()
        .map(|a| {
            (
                format!("Move to {}…", agent(&a.id)),
                Weight::Quiet,
                Hit::MoveLead(a.id.clone()),
            )
        })
        .collect();
    let room: u16 = moves.iter().map(|(l, _, _)| pen.button_width(l) + 2).sum();
    let stop = right.saturating_sub(room);
    match &m.lead {
        Some(lead) => {
            agent_named(pen, (value, at), lead, true, stop);
        }
        None => {
            pen.words((value, at), "Not chosen yet", (quiet, false, 100), stop);
        }
    }
    buttons_right(pen, (right, at), &moves);
    r = at + 1;
    if let Some(fallback) = &m.fallback {
        let at = label(pen, (x, r), "Fallback", stacked);
        let (ink, cell) = agent_named(pen, (value, at), fallback, false, right);
        let lead = m.lead.as_deref().map_or("the lead", agent);
        let words = format!("when {lead} is unavailable");
        pen.say(
            (ink + 0.8, cell + 1),
            at,
            &words,
            (quiet, false, NOTE),
            right,
        );
        r = at + 1;
    }
    r += 1;

    // What each role that isn't open opens in, kept for every session on the machine.
    let pickable: Vec<&TeamRole> = (page.team.iter())
        .filter(|role| !role.lead && !role.running)
        .collect();
    if !pickable.is_empty() && !page.team_agents.is_empty() {
        pen.heading((x, r), "Roles open in", right);
        r += 1;
        for role in pickable {
            let options: Vec<(String, bool, Hit)> = page
                .team_agents
                .iter()
                .map(|id| {
                    (
                        agent(id).to_string(),
                        role.agent == Some(*id),
                        Hit::TeamAgent(role.stem.clone(), id),
                    )
                })
                .collect();
            let wide: u16 = options.iter().map(|(l, _, _)| pen.choice_width(l)).sum();
            let from = right.saturating_sub(wide);
            pen.words((x, r), &role.name, (fg, false, 100), from.saturating_sub(2));
            r += pen.choices((from, r), &options, right);
        }
        r += 1;
    }

    // The agents it can use.
    pen.heading((x, r), "Agents it can use", right);
    r += 1;
    // The switch ends on the column's edge, as the buttons above do; its spot's last cell
    // is the air after its track.
    let track = crate::settings_page::TOGGLE_COLUMNS;
    // One column for every row's status: the values' column, or past the longest name.
    let longest = m
        .agents
        .iter()
        .map(|a| agent(&a.id).chars().count() as u16)
        .max()
        .unwrap_or(0);
    let status = value.max(x + 2 + longest + 2);
    for a in &m.agents {
        let stop = right.saturating_sub(track + 2);
        let (_, cell) = agent_named(pen, (x, r), &a.id, false, stop);
        let (words, colour) = match a.available {
            Some(true) => ("available", green),
            Some(false) => ("unavailable", pen.theme.error),
            None => ("availability unknown", quiet),
        };
        let start = status.max(cell + 1);
        let from = (f32::from(start), start);
        let (ink, cell) = pen.say(from, r, words, (colour, false, NOTE), stop);
        if let Some((reason, _)) = &a.said {
            let words = format!("· {reason}");
            pen.say((ink + 0.8, cell + 1), r, &words, (quiet, false, NOTE), stop);
        }
        // On unless it's marked unavailable: work goes to an agent nobody has reported on, as
        // the scheduler has it, so turning one off is what's asked about.
        let on = a.available != Some(false);
        pen.switch(
            (right.saturating_sub(track), r),
            "",
            on,
            Hit::Available(a.id.clone(), !on),
        );
        r += 1;
    }
    r += pen.para(
        (x, r),
        "Switching one asks why. The lead moves only when you say so.",
        (quiet, NOTE),
        right,
    );
    r += 1;

    // Replace it, or work without one: each a row of the page's own, its button on the
    // right as every change here has, and words short enough for one row at 72 columns.
    pen.heading((x, r), "Replace or remove", right);
    r += 1;
    let rows = [
        (
            "Replace",
            "Drafted by an agent or by you",
            "Replace…",
            Hit::StartOver,
        ),
        ("Remove", "Work without one", "Remove…", Hit::RemoveHarness),
    ];
    for (name, words, button, hit) in rows {
        let at = label(pen, (x, r), name, stacked);
        let wide = pen.button_width(button);
        let stop = right.saturating_sub(wide + 2);
        pen.button((right.saturating_sub(wide), at), button, Weight::Quiet, hit);
        r = at + pen.para((value, at), words, (second, NOTE), stop);
    }
    r
}

/// Manage harness's To assign from row `r`: each pinned to-do nobody has, its number and what
/// it waits on, with Give: one press to who the harness would pick, its ▾ for anyone else. The
/// first ready is filled where Now has no button of its own. With none, and none out, where
/// the next work comes from. Nothing while work is out, but what the last press came to.
/// Gives the row after it.
fn work_rows(
    pen: &mut Pen,
    page: &Page,
    m: &Manage,
    (x, right): (u16, u16),
    mut r: u16,
    now_pressed: bool,
) -> u16 {
    if m.work.is_empty() {
        // What the last press came to stays where it was pressed, the work it gave out gone.
        if page.work_note.is_some() {
            pen.heading((x, r), "To assign", right);
            return r + work_note(pen, page, (x, right), r) + 1;
        }
        // Work pinned and not accepted yet is out with an agent: nothing to say here.
        if m.pinned > m.accepted || m.paused.is_some() {
            return r;
        }
        pen.heading((x, r), "To assign", right);
        r += 1;
        // Optional: work typed to the lead needs no to-do, so nothing here is waited on.
        let words = "Nothing to give out yet. Give the lead a to-do from To-dos, or tell it what to do in its tab.";
        let quiet = pen.quiet();
        let rows = pen.para((x, r), words, (quiet, NOTE), right);
        return r + rows + 1;
    }
    pen.heading((x, r), "To assign", right);
    r += 1;
    let fg = pen.theme.text.fg;
    let quiet = pen.quiet();
    let font = Font {
        size: NOTE,
        ..Font::default()
    };
    // One filled button a view: Now's, or the foot's while it asks something.
    let mut filled = now_pressed || page.ask.is_some();
    for work in &m.work {
        // Who one press gives it to: the role's own tab for a stage of its own, else the lead.
        let role = (work.separate)
            .then(|| {
                page.team
                    .iter()
                    .find(|t| Some(&t.stem) == work.role.as_ref())
            })
            .flatten();
        let (label, icon) = match (work.separate, role) {
            (true, Some(role)) => (
                format!("Give to {}", role.name),
                role.agent.map(|id| crate::agents::mark(id, pen.theme)),
            ),
            (true, None) => (
                format!(
                    "Give to {}",
                    work.role
                        .as_deref()
                        .map_or("its role".into(), crate::roles::title)
                ),
                None,
            ),
            // The lead's own tab, or, until it's open, a tab of its agent, which takes it as
            // the lead: named so, as the question after says.
            _ => match (state_lead_open(page), m.lead.as_deref()) {
                (false, Some(id)) => (
                    format!("Give to {}", agent(id)),
                    Some(crate::agents::mark(id, pen.theme)),
                ),
                _ => ("Give to the lead".to_string(), Some((Icon::Harness, fg))),
            },
        };
        let primary = !filled && work.after.is_empty();
        filled |= primary;
        let (main, arrow) = crate::give::widths(&label, icon.is_some(), pen.measure);
        let at = right.saturating_sub(main + arrow);
        pen.give_split(
            (at, r),
            (&label, icon),
            primary,
            (
                Hit::Assign(work.task.clone()),
                Hit::GiveMenu(work.task.clone()),
            ),
        );
        let stop = at.saturating_sub(2);
        // Its number first, as the lead names it ("#1 first"), then what it waits on.
        let title = match work.number {
            Some(n) => format!("#{n} {}", work.title),
            None => work.title.clone(),
        };
        let aside = (!work.after.is_empty()).then(|| format!("· after {}", work.after.join(", ")));
        let aside_room = aside.as_ref().map_or(0, |a| {
            (pen.measure.width(a, font).ceil() as u16).max(a.chars().count() as u16) + 1
        });
        let ink = pen.words(
            (x, r),
            &title,
            (fg, false, 100),
            stop.saturating_sub(aside_room),
        );
        if let Some(aside) = &aside {
            let cell = (x + title.chars().count() as u16 + 1).min(stop.saturating_sub(aside_room));
            pen.say((ink + 0.8, cell), r, aside, (quiet, false, NOTE), stop);
        }
        r += 1;
    }
    r + work_note(pen, page, (x, right), r) + 1
}

/// Whether the harness's lead has a tab open, as Now and Team say it.
fn state_lead_open(page: &Page) -> bool {
    page.team.iter().find(|r| r.lead).is_none_or(|r| r.running)
}

/// What To assign's last press came to, a row under its rows: the rows it took.
fn work_note(pen: &mut Pen, page: &Page, (x, right): (u16, u16), r: u16) -> u16 {
    let Some((said, problem)) = &page.work_note else {
        return 0;
    };
    let fg = if *problem {
        pen.theme.error
    } else {
        pen.theme.git_added
    };
    let rows = pen.para((x, r + 1), said, (fg, NOTE), right);
    pen.noted = Some((r + 1, r + rows));
    1 + rows
}

/// What Manage harness asks before a change: the question, what it does, the words for its
/// button and the hint in the box for why.
fn ask_words(page: &Page, ask: &Ask) -> (String, String, &'static str, &'static str) {
    let m = page.manage.as_ref();
    match ask {
        Ask::Pause => (
            format!("Pause {}?", page.name),
            "No new work goes out; what's out stays with its agent. The reason is kept with the pause.".into(),
            "Pause",
            "waiting on the ledger export",
        ),
        Ask::Resume => (
            format!("Resume {}?", page.name),
            m.and_then(|m| m.paused.as_ref()).map_or_else(
                || "New work goes out again.".to_string(),
                |(_, why, _)| format!("New work goes out again. Paused because: {why}"),
            ),
            "Resume",
            "the export is back",
        ),
        Ask::Lead(to) => {
            let from = m.and_then(|m| m.lead.as_deref()).map_or("nobody", agent);
            (
                format!("Move the lead from {from} to {}?", agent(to)),
                format!("This records who leads. Start {} from Agents.", agent(to)),
                "Move the lead",
                "over its limit this week",
            )
        }
        Ask::Available(id, true) => (
            format!("Mark {} available?", agent(id)),
            "Your report, kept with your reason. Cellix doesn't check it.".into(),
            "Mark available",
            "its quota is back",
        ),
        Ask::Available(id, false) => (
            format!("Mark {} unavailable?", agent(id)),
            "No work goes to it while it's marked so.".into(),
            "Mark unavailable",
            "out of quota until Monday",
        ),
        Ask::StartOver => (
            format!("Replace {}'s harness?", page.name),
            "Its file, draft and unchanged roles are deleted, its record kept, and you set up a new one.".into(),
            "Start over",
            "the project changed course",
        ),
        Ask::Assign {
            work,
            leader,
            worker,
            tabs: (lead_tab, work_tab),
        } => {
            let stage = work
                .stage
                .as_ref()
                .map_or_else(String::new, |s| format!("Stage {s}. "));
            let can = if work.delegate {
                format!(" You confirm {lead_tab} can start its own helpers.")
            } else if work.capabilities.is_empty() {
                String::new()
            } else {
                format!(
                    " You confirm {work_tab} can supply {}.",
                    work.capabilities.join(", ")
                )
            };
            let hands = if worker == leader {
                format!(
                    "{} is told to start on it.",
                    sentence(lead_tab)
                )
            } else {
                format!(
                    "{} hands it on to {work_tab}, told to start on it.",
                    sentence(lead_tab)
                )
            };
            // What the choice under it changes, for the work it gives out.
            let how = match page.give_as {
                Mode::Subagents if worker == leader => {
                    " As subagents: each role it hands a part to reports only to the lead."
                        .to_string()
                }
                Mode::Subagents => format!(" As subagents: {work_tab} reports only to the lead."),
                Mode::Team => {
                    " As a team: the roles open here message each other directly.".to_string()
                }
            };
            (
                format!("Give “{}” to {work_tab}?", work.title),
                format!("{stage}{hands}{can}{how}"),
                "Give",
                "",
            )
        }
        Ask::Remove => (
            format!("Remove {}'s harness?", page.name),
            "Its file, draft and unchanged roles are deleted and its record kept; started agents keep running.".into(),
            "Remove harness",
            "we don't need one here",
        ),
        Ask::SetAside => (
            format!("Set aside the old approval for {}?", page.name),
            "The old record is kept with removed harnesses, and nothing in it is trusted. Any agent it gave work to must have stopped. Then approve the harness again.".into(),
            "Set aside",
            "",
        ),
    }
}

/// The mark a question in the foot stands behind: the agent it's about, or the pause.
fn ask_mark(pen: &Pen, ask: &Ask) -> (Icon, Rgb, &'static str) {
    match ask {
        Ask::Pause => (Icon::Stop, guess_colour(pen.theme), "■"),
        Ask::Resume => (Icon::Play, pen.theme.git_added, "▶"),
        Ask::StartOver => (Icon::Restart, pen.theme.accent, "↻"),
        Ask::Remove => (Icon::Trash, pen.theme.error, "×"),
        // As Remove's: the record goes where removed ones are kept.
        Ask::SetAside => (Icon::Trash, pen.theme.error, "×"),
        Ask::Lead(id) | Ask::Available(id, _) => {
            let (icon, colour) = crate::agents::mark(id, pen.theme);
            (icon, colour, "•")
        }
        Ask::Assign { .. } => (Icon::Send, pen.theme.accent, "➤"),
    }
}

/// Manage harness's foot: Close, or what it asks before a change: its question beside its
/// mark, what it does, a box for why, and its buttons, each on rows of its own.
fn manage_foot(pen: &mut Pen, page: &Page, (x, right): (u16, u16)) {
    let quiet = pen.quiet();
    let Some(ask) = &page.ask else {
        let close = pen.button_width("Close");
        pen.words(
            (x, 1),
            "Each change is kept with its reason.",
            (quiet, false, NOTE),
            right.saturating_sub(close + 2),
        );
        pen.button(
            (right.saturating_sub(close), 1),
            "Close",
            Weight::Quiet,
            Hit::Close,
        );
        return;
    };
    let (question, does, confirm, hint) = ask_words(page, ask);
    let fg = pen.theme.text.fg;
    let (icon, colour, fallback) = ask_mark(pen, ask);
    pen.icon((f32::from(x), 1), icon, colour, fallback);
    let mut r = 1 + pen.para((x + 2, 1), &question, (fg, 100), right);
    r += pen.para((x, r), &does, (quiet, NOTE), right);
    // Taking the harness away is said in the error's colour, as nothing else here is.
    let weight = if matches!(ask, Ask::Remove | Ask::SetAside) {
        Weight::Danger
    } else {
        Weight::Primary
    };
    let buttons = [
        ("Cancel".to_string(), Weight::Quiet, Hit::CancelAsk),
        (confirm.to_string(), weight, Hit::Confirm),
    ];
    // Giving work out keeps no reason: the scheduler records who and what; setting an
    // approval aside keeps why it couldn't be matched.
    if !matches!(ask, Ask::Assign { .. } | Ask::SetAside) {
        let (value, _) = manage_columns(x, right);
        let value = if value == x { x + 5 } else { value };
        label(pen, (x, r), "Why", false);
        pen.field(
            (value, r),
            right - value,
            (&page.reason, hint),
            Hit::Field(Field::Reason),
        );
    } else {
        r = r.saturating_sub(1);
    }
    // The buttons stand a quarter row down, midway between the box and the sheet's edge, as
    // the other feet's do between their rule and that edge.
    let from = pen.grid.as_deref().map(Grid::painted_so_far);
    if matches!(ask, Ask::Assign { .. }) {
        // On the buttons' row, left of them, how the roles work on it, which `does` above
        // says the effect of: the row Why takes in other questions.
        let wide: u16 = (buttons.iter())
            .map(|(b, ..)| pen.button_width(b) + 2)
            .sum();
        label(pen, (x, r + 1), "Run as", false);
        let (value, _) = manage_columns(x, right);
        let value = if value == x { x + 8 } else { value };
        let options: Vec<(String, bool, Hit)> = [Mode::Subagents, Mode::Team]
            .into_iter()
            .map(|mode| {
                (
                    mode.label().to_string(),
                    page.give_as == mode,
                    Hit::GiveAs(mode),
                )
            })
            .collect();
        pen.choices_as((value, r + 1), &options, right.saturating_sub(wide), true);
    }
    buttons_right(pen, (right, r + 1), &buttons);
    // Giving work out has a sentence over its controls, which stand half a row clear of it and
    // of the sheet's edge, the room a lone control has; the other questions' a quarter.
    let drop = if matches!(ask, Ask::Assign { .. }) {
        0.5
    } else {
        FOOT_DROP
    };
    if let (Some(from), Some(grid)) = (from, pen.grid.as_deref_mut())
        && !pen.measure.in_cells()
    {
        grid.lift_since(from, -drop);
    }
}

/// The rows from a control's place to bring it into view, scrolled as little as does: the new
/// top.
pub fn reveal(laid: &Laid, top: u16, hit: &Hit) -> u16 {
    let Some((r, _)) = laid.places.iter().find(|(_, h)| h == hit) else {
        return top;
    };
    let r = *r;
    let shown = laid.shown.max(1);
    if r < top + 1 {
        r.saturating_sub(1)
    } else if r + 2 > top + shown {
        (r + 2).saturating_sub(shown)
    } else {
        top
    }
}

/// The furthest the page scrolls.
pub fn most(laid: &Laid) -> u16 {
    laid.rows.saturating_sub(laid.shown)
}

/// The text of the box `field` while it shows, for a press to place the caret in.
pub fn press_field(page: &Page, field: Field, rect: Rect, x: f32, look: &Look) -> Option<usize> {
    let text = page.field(field)?;
    let input = Input::of(text, "", true, look.theme.text.bg);
    Some(crate::palette::input_press(rect, &input, x, look.measure))
}
