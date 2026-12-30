//! Compass's values (#115 step 5): what a project is as Compass last read it, which a server
//! sends a state window to draw. cellix-review reads and writes them from a project's files
//! and git, and re-exports them; nothing here touches a disk.

pub mod architecture;
pub mod brief;
pub mod runtime;
pub mod scoreboard;

use std::collections::BTreeMap;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

/// The first terminal that draws the sidebar and identifies the Compass
/// batch it acted on.
pub const SIDEBAR_SINCE: u16 = 107;

/// At most half a regular batch goes to this reading.
pub const MOST_BYTES: usize = 4 << 20;

/// What a project is: a product ships releases; a research project also has runs and a paper.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    #[default]
    Product,
    Research,
}

/// One tracked project: its folder, as the person gave it, made whole.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tracked {
    pub folder: PathBuf,
    #[serde(default)]
    pub kind: Kind,
    /// The person said it's done: it stays in the list, finished, and needs nothing.
    #[serde(default, skip_serializing_if = "is_false")]
    pub finished: bool,
}

impl Tracked {
    pub fn new(folder: impl Into<PathBuf>, kind: Kind) -> Self {
        Self {
            folder: folder.into(),
            kind,
            finished: false,
        }
    }
}

/// What a note says happened.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NoteKind {
    /// The plan changed.
    Change,
    /// A decision was made.
    Decision,
    /// A decision was reversed.
    Reversed,
    /// An approach was dropped.
    Dropped,
    /// An approach was paused.
    Paused,
    /// Something was added to the plan.
    Added,
    /// The manuscript is out of date.
    Paper,
    /// A run started or finished.
    Run,
}

impl NoteKind {
    pub const ALL: [NoteKind; 8] = [
        NoteKind::Change,
        NoteKind::Decision,
        NoteKind::Reversed,
        NoteKind::Dropped,
        NoteKind::Paused,
        NoteKind::Added,
        NoteKind::Paper,
        NoteKind::Run,
    ];

    /// The kind the CLI writes.
    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.name() == name)
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Change => "change",
            Self::Decision => "decision",
            Self::Reversed => "reversed",
            Self::Dropped => "dropped",
            Self::Paused => "paused",
            Self::Added => "added",
            Self::Paper => "paper",
            Self::Run => "run",
        }
    }

    /// The words a sentence about one starts with.
    pub fn lead(self) -> &'static str {
        match self {
            Self::Change => "Plan changed",
            Self::Decision => "Decided",
            Self::Reversed => "Reversed",
            Self::Dropped => "Dropped",
            Self::Paused => "Paused",
            Self::Added => "Added",
            Self::Paper => "Paper out of date",
            Self::Run => "Run",
        }
    }

    pub fn event(self) -> EventKind {
        match self {
            Self::Change => EventKind::Change,
            Self::Decision => EventKind::Decision,
            Self::Reversed => EventKind::Reversed,
            Self::Dropped => EventKind::Dropped,
            Self::Paused => EventKind::Paused,
            Self::Added => EventKind::Added,
            Self::Paper => EventKind::Paper,
            Self::Run => EventKind::Run,
        }
    }
}

/// A note after the log is replayed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Note {
    pub id: String,
    pub kind: NoteKind,
    pub at: u64,
    /// One plain sentence.
    pub title: String,
    pub why: String,
    /// `you`, or the agent's name.
    pub by: String,
    /// The person's own are confirmed as written; an agent's wait for their yes.
    pub confirmed: bool,
    pub before: Option<String>,
    pub after: Option<String>,
    /// Where it was found: a commit, or a file with its line.
    pub from: Option<String>,
    /// The catch-up that wrote it.
    pub catch_up: Option<String>,
    /// `plan` or `answer` for a note taken as the person decided.
    pub captured: Option<String>,
    /// The agent session it was captured in.
    pub session: Option<String>,
    /// The files the work after it changed, from the project's folder, and its commits.
    pub files: Vec<String>,
    pub commits: Vec<String>,
}

/// How a catch-up ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CatchUpEnd {
    /// Its agent finished its turn.
    Finished,
    /// Its agent ended, or couldn't be given the work.
    Failed,
    /// The person stopped it.
    Stopped,
}

impl CatchUpEnd {
    pub fn name(self) -> &'static str {
        match self {
            Self::Finished => "finished",
            Self::Failed => "failed",
            Self::Stopped => "stopped",
        }
    }

    pub fn parse(name: &str) -> Option<Self> {
        [Self::Finished, Self::Failed, Self::Stopped]
            .into_iter()
            .find(|end| end.name() == name)
    }
}

/// One catch-up, as the log keeps it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CatchUp {
    pub id: String,
    /// When it started.
    pub at: u64,
    /// The agent that ran it.
    pub by: String,
    /// The name its agent was reached by among the agents in its window, so a window opened
    /// again while the agent still runs follows it on. Empty in logs from before it was kept.
    pub member: String,
    /// How it ended, and when; none while it runs, or where it never said.
    pub end: Option<CatchUpEnd>,
    pub ended: Option<u64>,
    /// What went wrong, in plain words, where it didn't finish.
    pub detail: String,
    /// The notes it wrote, answered or not.
    pub left: usize,
    /// Those still waiting for the person's yes or no.
    pub waiting: usize,
}

/// A project's catch-ups, and whether one is worth offering.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CatchUps {
    /// Oldest first.
    pub runs: Vec<CatchUp>,
    /// When the person last said not now to the offer.
    pub later: Option<u64>,
    /// Whether the project has history enough to catch up on: many commits, or a decision
    /// or plan file.
    pub worth: bool,
}

impl CatchUps {
    pub fn last(&self) -> Option<&CatchUp> {
        self.runs.last()
    }

    /// The last that finished: what "since" counts from.
    pub fn last_finished(&self) -> Option<&CatchUp> {
        self.runs
            .iter()
            .rev()
            .find(|run| run.end == Some(CatchUpEnd::Finished))
    }

    /// Notes from every catch-up still waiting for the person.
    pub fn waiting(&self) -> usize {
        self.runs.iter().map(|run| run.waiting).sum()
    }
}

/// Where a project is, in a word.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Status {
    /// An open decision, or a note waiting for the person's yes.
    NeedsYou,
    /// Commits in the last three days.
    Moving,
    /// Nothing for this many days.
    Quiet { days: u64 },
    /// The person said it's done.
    Finished,
}

impl Status {
    /// As the person reads it: "needs you", "moving", "quiet for 4 days", "finished".
    pub fn words(self) -> String {
        match self {
            Self::NeedsYou => "needs you".to_string(),
            Self::Moving => "moving".to_string(),
            Self::Quiet { days: 0 } => "quiet".to_string(),
            Self::Quiet { days: 1 } => "quiet for a day".to_string(),
            Self::Quiet { days } => format!("quiet for {days} days"),
            Self::Finished => "finished".to_string(),
        }
    }
}

/// What happened.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EventKind {
    Release,
    /// A branch merged that says it's a milestone.
    Milestone,
    /// An entry in the progress file.
    Progress,
    /// From the decision file, or a note.
    Decision,
    Change,
    Reversed,
    Dropped,
    Paused,
    Added,
    Paper,
    Run,
}

/// Where something was read: the evidence behind it, for the layer that shows identifiers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SourceKind {
    Commit,
    Tag,
    Changelog,
    Decisions,
    Progress,
    Status,
    Note,
    Todos,
    Results,
    Manuscript,
    Branch,
    Plan,
}

/// The evidence: its kind and a reference (a hash, a file and heading, a note's id).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Source {
    pub kind: SourceKind,
    pub reference: String,
}

impl Source {
    pub fn new(kind: SourceKind, reference: impl Into<String>) -> Self {
        Self {
            kind,
            reference: reference.into(),
        }
    }
}

/// One thing that happened, in time.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Event {
    pub kind: EventKind,
    pub at: u64,
    /// The takeaway, one plain sentence, with no identifiers.
    pub title: String,
    /// More plain words, such as a release's summary; empty when there's nothing more.
    pub plain: String,
    /// The reason, where one was given.
    pub why: String,
    /// Who said so: empty for what was read from the project, else `you` or an agent.
    pub by: String,
    /// False for what an agent wrote and the person hasn't confirmed.
    pub confirmed: bool,
    /// A note's id, to confirm or dismiss it by; empty otherwise.
    pub id: String,
    pub before: Option<String>,
    pub after: Option<String>,
    pub source: Source,
    /// Where a note says it was found: a commit, or a file with its line.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    /// The catch-up a note came from.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub catch_up: Option<String>,
    /// `plan` or `answer` for a note taken as the person decided.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub captured: Option<String>,
    /// For a note, the files the work after it changed and its commits.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub commits: Vec<String>,
}

impl Event {
    pub fn read(kind: EventKind, at: u64, title: String, plain: String, source: Source) -> Self {
        Self {
            kind,
            at,
            title,
            plain,
            why: String::new(),
            by: String::new(),
            confirmed: true,
            id: String::new(),
            before: None,
            after: None,
            source,
            from: None,
            catch_up: None,
            captured: None,
            files: Vec::new(),
            commits: Vec::new(),
        }
    }
}

/// Why the project needs the person.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NeedKind {
    /// A decision the decision file has open.
    Decide,
    /// An agent's note, for a yes or a no.
    Confirm,
    /// A catch-up's notes, reviewed together: the need's id is the catch-up's.
    Review,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Need {
    pub kind: NeedKind,
    /// One plain sentence.
    pub title: String,
    /// The decision's id (`D4`) or the note's.
    pub id: String,
    pub at: u64,
    pub source: Source,
}

/// A release, from a release commit, a `v` tag or a changelog section, matched by version.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Release {
    pub version: String,
    pub at: u64,
    /// The changelog section's first paragraph, plain; empty without one.
    pub summary: String,
    pub commit: Option<String>,
    pub tag: Option<String>,
}

/// Commits on one day, the committer's date in the local zone.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Day {
    /// `yyyy-mm-dd`.
    pub date: String,
    pub commits: u32,
}

/// A local branch not merged into the current HEAD: a path tried beside the main one.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SidePath {
    pub name: String,
    pub at: u64,
    pub subject: String,
}

/// The workspace's to-dos, counted.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TodoCount {
    pub open: usize,
    pub urgent: usize,
}

/// A decision from the decision file.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Decision {
    /// `D4`.
    pub id: String,
    pub title: String,
    /// The word in its brackets, as written: resolved, open…
    pub status: String,
    pub open: bool,
    /// When its heading first appeared in the file's history, else the file's own time.
    pub at: u64,
    /// The first paragraph under it, plain.
    pub plain: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FlagKind {
    /// The status page's date is older than the last commit.
    StatusBehind,
    NoPlan,
    NoDecisions,
    /// A run finished after the paper last changed.
    PaperBehindRuns,
}

/// Something about how the project is kept that the person may want to know.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Flag {
    pub kind: FlagKind,
    /// One plain sentence.
    pub plain: String,
    pub source: Source,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunStatus {
    Queued,
    Running,
    Finished,
    Failed,
}

impl RunStatus {
    /// The word a results file says it with, in any of the ways people write it.
    pub fn parse(word: &str) -> Option<Self> {
        match word.trim().to_ascii_lowercase().as_str() {
            "done" | "finished" | "complete" | "completed" | "success" | "succeeded" | "ok" => {
                Some(Self::Finished)
            }
            "running" | "training" | "started" | "in progress" | "in_progress" | "evaluating" => {
                Some(Self::Running)
            }
            "queued" | "pending" | "planned" | "waiting" | "scheduled" => Some(Self::Queued),
            "failed" | "error" | "crashed" | "killed" => Some(Self::Failed),
            _ => None,
        }
    }

    /// As the person reads it.
    pub fn words(self) -> &'static str {
        match self {
            Self::Queued => "Queued",
            Self::Running => "Running",
            Self::Finished => "Done",
            Self::Failed => "Failed",
        }
    }
}

/// A run author's reported interval for the primary metric. The Brief can present
/// these bounds, but they do not establish an interval for a difference between runs.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MetricInterval {
    pub metric: String,
    pub level: f64,
    pub lower: f64,
    pub upper: f64,
}

/// A run, from `runs/<folder>/results.json`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Run {
    /// Its `method`, else its `name`, else its folder's name.
    pub name: String,
    pub folder: String,
    /// The results file, from the project's folder.
    pub file: String,
    pub dataset: Option<String>,
    /// Optional explicit comparison metadata from this run's result record.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub evaluation_protocol: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub role: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub primary_metric: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub primary_metric_ci: Option<MetricInterval>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub status_inferred: bool,
    pub status: Option<RunStatus>,
    /// 0 to 1.
    pub progress: Option<f64>,
    /// Metric name to number, as the file has them.
    pub metrics: BTreeMap<String, f64>,
    pub started: Option<u64>,
    pub finished: Option<u64>,
    /// The person's or the agent's words about it, from the file.
    pub note: String,
    /// When the file last changed.
    pub at: u64,
    /// The seed it ran with, as the file writes it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub seed: Option<String>,
    /// The idea it tests: a literature scout's suggestion by its id, or the idea's own name.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub idea: Option<String>,
    /// What the idea expected, in the run's words.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hypothesis: Option<String>,
    /// Whether the idea held, as the run records it: confirmed, refuted or inconclusive.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub outcome: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub outcome_why: Option<String>,
    /// What an ablation leaves out.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ablation: Option<String>,
    /// Its config file, from the project's folder, where there is one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub config: Option<String>,
    /// The commit and the command it ran from.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub commit: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
    /// Where it trains, for a run copied here from another machine as it goes.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub live: Option<scoreboard::Live>,
}

impl Run {
    /// Its results file records successful completion, so its metrics can be ranked.
    pub fn completed(&self) -> bool {
        self.status == Some(RunStatus::Finished)
    }

    pub fn follow_up(&self) -> Option<String> {
        self.going()
            .then(|| format!("Check the run \"{}\" once it finishes", self.name))
    }

    /// Still going, or not started: its numbers aren't final.
    pub fn going(&self) -> bool {
        matches!(self.status, Some(RunStatus::Running | RunStatus::Queued))
    }
}

/// A row copied from a paper, from `runs/reference.json`: published numbers and where from.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Reference {
    pub name: String,
    #[serde(default)]
    pub source: String,
    #[serde(default)]
    pub dataset: Option<String>,
    #[serde(default)]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub evaluation_protocol: Option<String>,
    #[serde(default)]
    pub metrics: BTreeMap<String, f64>,
    /// A paper's numbers, or the serving system's.
    #[serde(default)]
    pub kind: scoreboard::ReferenceKind,
    /// When the paper was published or production measured.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub date: Option<u64>,
    /// When the row was added, by the literature scout or a person.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub added: Option<u64>,
    /// Where to read it: a link to the paper or the dashboard.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link: Option<String>,
}

/// How far a section of the manuscript has got.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SectionState {
    Written,
    /// It has a TODO, or under `DRAFT_WORDS` words.
    Draft,
    NotStarted,
}

/// A section of the manuscript.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Section {
    pub title: String,
    pub file: String,
    /// Its heading's line in its file, from one.
    pub line: usize,
    pub words: usize,
    /// It has a TODO, FIXME or `\todo` in it.
    pub todo: bool,
    pub empty: bool,
    /// An agent's note, not yet confirmed, says the paper no longer matches the work here.
    pub out_of_date: bool,
}

impl Section {
    pub fn follow_up(&self) -> Option<String> {
        match self.state() {
            SectionState::NotStarted => Some(format!("Write the {} section", self.title)),
            SectionState::Draft => Some(format!("Finish the {} section", self.title)),
            SectionState::Written => None,
        }
    }

    pub fn state(&self) -> SectionState {
        if self.empty || self.words == 0 {
            SectionState::NotStarted
        } else if self.todo || self.words < DRAFT_WORDS {
            SectionState::Draft
        } else {
            SectionState::Written
        }
    }
}

/// A figure in the paper: what it draws and its caption.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PaperFigure {
    /// As `\includegraphics` names it.
    pub named: String,
    /// The picture found for it, from the project's folder, as LaTeX finds it: from `paper/`,
    /// as named or with `.png`, `.pdf`, `.jpg` or `.jpeg`.
    pub path: Option<String>,
    pub caption: String,
    pub file: String,
    pub line: usize,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Research {
    pub runs: Vec<Run>,
    pub reference: Vec<Reference>,
    /// Every metric a row has, the reference file's in its order first, then the runs'.
    pub columns: Vec<String>,
    pub manuscript: Vec<Section>,
    pub figures: Vec<PaperFigure>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub architecture: Vec<architecture::Figure>,
    /// The paper's first file, from the project's folder.
    pub paper: Option<String>,
    /// Why the paper as a whole is behind the work, a plain sentence each.
    pub out_of_date: Vec<String>,
    /// What the project planned each metric to reach, from `runs/targets.json`.
    pub plan: scoreboard::Plan,
    /// The best so far against the target, the best published result and production.
    pub scoreboard: scoreboard::Scoreboard,
    /// What the results support for a paper, and what's missing.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub paper_check: Option<scoreboard::PaperCheck>,
    /// The literature scout's suggestions, from `runs/suggestions.json`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scout: Option<scoreboard::Scout>,
    /// Each idea tried or suggested, with its runs and what came of them.
    pub ledger: Vec<scoreboard::Idea>,
}

/// Maximum number of local results included in one project read.
pub const MOST_RUNS: usize = 200;

impl Research {
    /// The best value of a metric over the rows whose numbers are final: the published ones
    /// and the runs that finished. Lower is better for a loss, an error, perplexity or time.
    pub fn best(&self, metric: &str) -> Option<f64> {
        let values = self
            .reference
            .iter()
            .filter_map(|r| r.metrics.get(metric))
            .chain(
                self.runs
                    .iter()
                    .filter(|r| r.completed())
                    .filter_map(|r| r.metrics.get(metric)),
            )
            .copied()
            .filter(|v| v.is_finite());
        if lower_is_better(metric) {
            values.reduce(f64::min)
        } else {
            values.reduce(f64::max)
        }
    }
}

/// Project requirements read from a validated, saved harness proposal.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum HarnessReport {
    Proposed {
        objective: String,
        acceptance_criteria: Vec<String>,
        modules: Vec<String>,
        required_gates: Vec<String>,
    },
    Approved {
        objective: String,
        acceptance_criteria: Vec<String>,
        modules: Vec<String>,
        required_gates: Vec<String>,
        runtime: Box<runtime::Approved>,
    },
    ApprovalUnavailable,
    Unavailable,
}

/// One project, as Compass reads it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Project {
    pub root: PathBuf,
    pub name: String,
    pub kind: Kind,
    pub status: Status,
    /// One plain sentence.
    pub where_it_stands: String,
    /// Whether where it stands was read from a release, the progress file or a commit. If not,
    /// decisions, notes and runs supply the summary, refreshed as notes are answered.
    #[serde(default, skip_serializing_if = "is_false")]
    pub stands_read: bool,
    pub needs_you: Vec<Need>,
    /// Oldest first.
    pub events: Vec<Event>,
    /// Oldest first.
    pub releases: Vec<Release>,
    pub decisions: Vec<Decision>,
    pub last_commit: Option<u64>,
    /// Oldest first, only days with commits.
    pub activity_by_day: Vec<Day>,
    pub side_paths: Vec<SidePath>,
    pub todos: TodoCount,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub brief_states: BTreeMap<String, brief_actions::State>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub brief_synthesis: Option<brief_synthesis::Saved>,
    /// Questions asked of Compass, newest first, each with its answer once one is kept.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub asked: Vec<compass_ask::Asked>,
    pub flags: Vec<Flag>,
    pub research: Option<Research>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub harness: Option<HarnessReport>,
    /// What the brief is read from; a window is sent the brief itself, so it doesn't cross.
    #[serde(skip)]
    pub engineering: brief::Engineering,
    /// Agents' readings of its history, and whether one is worth offering.
    pub catch_ups: CatchUps,
    /// Every commit's time, newest first, for `since`. A window needs only the oldest, for
    /// where a lane starts.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub commit_times: Vec<u64>,
}

impl Project {
    /// What needs the person that can be shown and answered: every need but an agent's note
    /// whose event isn't read, which has nothing to show. Every count of what needs the person
    /// counts these, so a heading never says more than its list holds.
    pub fn needs_shown(&self) -> Vec<&Need> {
        self.needs_you
            .iter()
            .filter(|need| {
                need.kind != NeedKind::Confirm || self.events.iter().any(|e| e.id == need.id)
            })
            .collect()
    }
}

/// The point a plan is compared from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Since {
    /// The plan as it was first committed.
    Start,
    /// The plan as it was at this time: the last time the person looked.
    Time(u64),
}

/// A plan then and now: its headings kept, added and gone, and the changes and decisions
/// between, with their reasons.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Drift {
    /// The plan file, as the project names it.
    pub file: String,
    /// When the version compared was committed, or the time asked for where there was none.
    pub then: u64,
    /// Headings as they're written now, in the order they stand.
    pub kept: Vec<String>,
    pub added: Vec<String>,
    /// Headings as they were written then.
    pub gone: Vec<String>,
    /// Changes of plan and decisions after `then`, oldest first.
    pub events: Vec<Event>,
    /// "4 kept, 2 added, 1 gone; 1 change not confirmed."
    pub summary: String,
}

impl EventKind {
    /// A decision or a change of plan: what the plan's story is made of, as against what was
    /// shipped or logged.
    pub fn is_change(self) -> bool {
        matches!(
            self,
            Self::Decision
                | Self::Change
                | Self::Reversed
                | Self::Dropped
                | Self::Paused
                | Self::Added
        )
    }
}

pub fn is_false(value: &bool) -> bool {
    !*value
}

/// Under this many words, a section is a draft.
pub const DRAFT_WORDS: usize = 150;

/// Whether a smaller number is the better one, by the metric's name.
pub fn lower_is_better(metric: &str) -> bool {
    let name = metric.to_ascii_lowercase();
    [
        "loss",
        "error",
        "err",
        "perplexity",
        "ppl",
        "latency",
        "time",
        "seconds",
        "mse",
        "mae",
        "rmse",
        "wer",
        "cer",
        "fid",
        "memory",
    ]
    .iter()
    .any(|word| {
        name.split(|c: char| !c.is_ascii_alphanumeric())
            .any(|part| part == *word || (word.len() > 3 && part.starts_with(word)))
    })
}

/// A catch-up running in this window's side pane: its project, its id in the project's log,
/// the agent reading the history, and whether that agent is asking the person something.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Running {
    pub root: PathBuf,
    pub id: String,
    pub agent: String,
    pub asking: bool,
    /// What it waits on before it's given its work: for the agent to say it's ready, or, once
    /// it's been waited on that long, for the person or its screen to say it is.
    pub waiting: Waiting,
    /// The work went in as the start's own last argument, so it never waits on being ready:
    /// what's left to wait on is only the start's word.
    pub task_arg: bool,
}

/// What a catch-up's agent waits on before it's given its work.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Waiting {
    /// Nothing: it has it, or it's starting as agents do.
    #[default]
    No,
    /// Starting, and it hasn't said it's ready yet.
    Ready,
    /// It never said it was ready, as where its hooks don't reach Cellix: it's given the work
    /// once its screen shows it waiting for input, or the person says to.
    Told,
    /// Whether the work reached it is unknown, as where a window took the catch-up on from an
    /// earlier one, or its start never answered at all: the person sends it, and Cellix never
    /// does on a guess.
    Lost,
}

/// A preview is an explicit, one-time local read. It never joins the tracked projects
/// or starts the periodic reader used by the status bar and All projects.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LocalBrief {
    pub project: Project,
    pub brief: brief::Brief,
    pub checked: u64,
    pub current_synthesis: bool,
}

// ---------------------------------------------------------------------------------------
// Words, as every client says them

/// A day, in milliseconds.
pub const DAY: u64 = 86_400_000;

/// Markdown made plain: no emphasis, code marks or link targets, one space between words.
pub fn plain(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            '*' | '`' => {}
            ']' if chars.peek() == Some(&'(') => {
                for skipped in chars.by_ref() {
                    if skipped == ')' {
                        break;
                    }
                }
            }
            '[' => {}
            _ => out.push(ch),
        }
    }
    clip(&out.split_whitespace().collect::<Vec<_>>().join(" "))
}

/// The first sentence of some words, plain, capitalised and ended with a full stop.
pub fn sentence(text: &str) -> String {
    let text = plain(text);
    let mut end = text.len();
    let bytes = text.as_bytes();
    for (at, byte) in bytes.iter().enumerate() {
        if matches!(byte, b'.' | b'!' | b'?') && bytes.get(at + 1).is_none_or(|b| *b == b' ') {
            end = at + 1;
            break;
        }
    }
    let mut first = text[..end].trim().to_string();
    if first.is_empty() {
        return first;
    }
    if let Some(ch) = first.chars().next()
        && ch.is_lowercase()
    {
        first = ch.to_uppercase().collect::<String>() + &first[ch.len_utf8()..];
    }
    if !first.ends_with(['.', '!', '?']) {
        first.push('.');
    }
    first
}

/// The same words, starting in lower case unless they start with a name or an acronym.
pub fn lower_first(text: &str) -> String {
    let mut chars = text.chars();
    match (chars.next(), chars.next()) {
        (Some(first), Some(second)) if first.is_uppercase() && !second.is_uppercase() => {
            first.to_lowercase().collect::<String>() + &text[first.len_utf8()..]
        }
        _ => text.to_string(),
    }
}

/// What needs the person in `project`, in a sentence, counted as every count of it is
/// (`Project::needs_shown`). With `across`, how many need the person in every tracked project,
/// a count the bar and the sidebar say: where it's more, the sentence says which is which, as
/// "2 things here need you" read as a different count beside a bar's "3 need you" (the release
/// review of 0.36.0).
pub fn needs_said(project: &Project, across: Option<usize>) -> Option<String> {
    let needs = project.needs_shown();
    // Its title as it's written, a sentence of its own: lowered after a colon, it read "the
    // first: decide: How long…" (the release review of 0.36.0).
    let title = &needs.first()?.title;
    let mut chars = title.chars();
    let first: String = chars.next().map_or(String::new(), |c| {
        c.to_uppercase().collect::<String>() + chars.as_str()
    });
    let n = needs.len();
    let count = match across.filter(|all| *all > n) {
        None if n == 1 => "1 thing needs you".to_string(),
        None => format!("{n} things need you"),
        Some(all) if n == 1 => format!("1 thing here needs you, of {all} across tracked projects"),
        Some(all) => format!("{n} things here need you, of {all} across tracked projects"),
    };
    Some(if n == 1 {
        format!("{count}. {first}")
    } else {
        format!("{count}. First, {first}")
    })
}

/// What changed after `t`, as a few plain sentences: commits, releases, milestones,
/// decisions and changes of plan, and what needs the person now.
pub fn since(project: &Project, t: u64) -> Vec<String> {
    let mut said = Vec::new();
    let commits = project.commit_times.iter().filter(|at| **at > t).count();
    match commits {
        0 => {}
        1 => said.push("One commit.".to_string()),
        n => said.push(format!("{n} commits.")),
    }
    let released: Vec<&Release> = project.releases.iter().filter(|r| r.at > t).collect();
    match released.as_slice() {
        [] => {}
        [one] if one.summary.is_empty() => said.push(format!("Released {}.", one.version)),
        [one] => said.push(format!(
            "Released {}: {}",
            one.version,
            lower_first(&sentence(&one.summary))
        )),
        [first, .., last] => said.push(format!(
            "Released {} to {}, {} releases.",
            first.version,
            last.version,
            released.len()
        )),
    }
    let merged: Vec<String> = project
        .events
        .iter()
        .filter(|e| e.kind == EventKind::Milestone && e.at > t)
        .map(|e| {
            e.title
                .trim_start_matches("Merged ")
                .trim_end_matches('.')
                .to_string()
        })
        .collect();
    if !merged.is_empty() {
        said.push(format!("Merged {}.", merged.join(", ")));
    }
    let changed: Vec<&Event> = project
        .events
        .iter()
        .filter(|e| {
            e.at > t
                && !matches!(
                    e.kind,
                    EventKind::Release | EventKind::Milestone | EventKind::Progress
                )
        })
        .collect();
    for event in changed.iter().rev().take(3) {
        let mut line = event.title.clone();
        if !event.confirmed {
            line = format!("{} (unconfirmed)", line.trim_end_matches('.'));
            line.push('.');
        }
        said.push(line);
    }
    if changed.len() > 3 {
        said.push(format!(
            "And {} more changes and decisions.",
            changed.len() - 3
        ));
    }
    said.extend(needs_said(project, None));
    if said.is_empty() {
        said.push("Nothing has changed since then.".to_string());
    }
    said
}

/// A run's history, read from its `history.jsonl`: each metric's samples, step by step, for
/// the Runs view's charts. Absent values are gaps, never zeros: a metric without a value at
/// a step is simply not there, and its line breaks.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct RunHistory {
    /// Each metric's series, in the order each first appeared in the file.
    pub series: Vec<Series>,
}

/// One metric's samples, sorted by step.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Series {
    pub metric: String,
    /// (step, value), sorted by step; the same step may stand once per metric, the last
    /// line saying it winning.
    pub points: Vec<(f64, f64)>,
}

impl RunHistory {
    /// Whether the file said nothing readable.
    pub fn is_empty(&self) -> bool {
        self.series.is_empty()
    }

    /// A metric's series by name, once read.
    pub fn metric(&self, name: &str) -> Option<&Series> {
        self.series.iter().find(|s| s.metric == name)
    }
}

/// Longest words kept from a note or a file's paragraph.
pub const TEXT_LENGTH: usize = 2000;

/// Words cut to `TEXT_LENGTH` characters, an ellipsis saying so.
pub fn clip(text: &str) -> String {
    match text.char_indices().nth(TEXT_LENGTH) {
        Some((at, _)) => format!("{}…", &text[..at]),
        None => text.to_string(),
    }
}

/// The file a project's approved harness is kept in, from its folder.
pub const HARNESS_FILE: &str = ".cellix/harness.json";

/// What cellix-review's `brief_actions` keeps of a project.
pub mod brief_actions {
    /// How long Not now (Defer) keeps a recommendation out of the Brief: it then comes back on
    /// its own. Not useful (Ignore) keeps it out until its evidence changes, which gives it a
    /// new id, so the two aren't the same press under two names.
    pub const DEFER_DAYS: u64 = 7;

    use serde::{Deserialize, Serialize};

    #[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum State {
        Deferred,
        Ignored,
        AwaitingApproval,
        Scheduled,
        Accepted,
        InProgress,
        AwaitingValidation,
        Blocked,
    }
}

/// What cellix-review's `brief_synthesis` keeps of a project.
pub mod brief_synthesis {
    /// The evidence revision: what a summary was written from. It moves when a fact or a
    /// comparison changes, or the approved harness record does, and never with the read time,
    /// a to-do or a note being confirmed, so a summary isn't asked for again for nothing.
    pub fn revision(brief: &super::brief::Brief) -> String {
        let bytes = serde_json::to_vec(&(&brief.facts, &brief.comparisons))
            .expect("brief fields are serializable");
        let bytes = bytes.iter().chain(
            brief
                .approval_record_digest
                .as_deref()
                .unwrap_or("")
                .as_bytes(),
        );
        let hash = bytes.fold(0xcbf29ce484222325u64, |h, byte| {
            (h ^ u64::from(*byte)).wrapping_mul(0x100000001b3)
        });
        format!("brief-v2-{hash:016x}")
    }

    use serde::{Deserialize, Serialize};

    #[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
    pub struct Saved {
        /// 2 for a written summary; 0 or 1 for a selection of findings.
        #[serde(default)]
        pub version: u8,
        pub revision: String,
        pub by: String,
        pub at: u64,
        pub narrative: Vec<String>,
        /// For a written summary, the ids of the facts each paragraph cites; for a selection,
        /// the finding's files and source.
        pub evidence: Vec<Vec<String>>,
        /// For a written summary, a digest of the facts each paragraph cites as they read when
        /// it was written: a paragraph whose facts still read so still holds once other
        /// evidence moves on.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        pub cited: Vec<String>,
        /// For a status, how each block stands: the first is the bottom line, and each section
        /// opens with its heading on its first point.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        pub layout: Vec<Layout>,
    }

    impl Saved {
        pub fn written(&self) -> bool {
            self.version >= 2
        }

        /// A status, laid out in sections, rather than plain paragraphs.
        pub fn status(&self) -> bool {
            self.version >= 3
        }

        /// Each block with how it's laid out: plain paragraphs for a summary before statuses.
        pub fn blocks(&self) -> Vec<(&str, &Layout)> {
            static PLAIN: Layout = Layout {
                heading: None,
                point: false,
            };
            self.narrative
                .iter()
                .enumerate()
                .map(|(i, text)| (text.as_str(), self.layout.get(i).unwrap_or(&PLAIN)))
                .collect()
        }
    }

    /// How a block of a status is laid out.
    #[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
    pub struct Layout {
        /// The section this block opens, by its heading.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub heading: Option<String>,
        /// One of its section's points, drawn as one of a list.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        pub point: bool,
    }
}

/// What cellix-review's `compass_ask` keeps of a project.
pub mod compass_ask {
    use serde::{Deserialize, Serialize};

    /// A question asked of Compass, with its answer once one is kept.
    #[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
    pub struct Asked {
        pub id: String,
        pub question: String,
        pub by: String,
        pub at: u64,
        #[serde(skip_serializing_if = "Option::is_none")]
        pub answer: Option<Answered>,
    }

    /// An answer as it's kept.
    #[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
    pub struct Answered {
        pub by: String,
        pub at: u64,
        /// The evidence revision it was written from: an answer from an older one says so.
        pub revision: String,
        pub points: Vec<String>,
        /// What each point cites: fact ids or the project's files.
        pub evidence: Vec<Vec<String>>,
    }
}

/// A workspace's read-only preview of its brief, as a window is sent it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Preview {
    pub folder: PathBuf,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub report: Option<LocalBrief>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// Whether it's being read now.
    #[serde(default, skip_serializing_if = "is_false")]
    pub loading: bool,
}

/// A chart watches at most two runs, identified by folder even after
/// the table has reordered. A published result has no history.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunWatch {
    pub root: PathBuf,
    pub run: Option<String>,
    pub pinned: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Samples {
    pub root: PathBuf,
    pub folder: String,
    pub history: RunHistory,
}

/// What a server's Compass read and is doing, whole, as it sends a state window (1.32): what
/// its views draw, but for figures' pixels.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Shown {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub histories: Vec<Samples>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub chart_too_large: bool,
    /// 1.107: this reading could not fit. No project controls are offered.
    #[serde(default, skip_serializing_if = "is_false")]
    pub too_large: bool,
    /// The tracked projects as read, in the order they're tracked.
    pub projects: Vec<Project>,
    /// What's tracked, whether read yet or not.
    pub tracked: Vec<Tracked>,
    /// The tracked project of each of the window's folders, found where the folders are.
    #[serde(default)]
    pub folders: Vec<(PathBuf, Option<Tracked>)>,
    /// Whether the projects are a read of what's tracked now.
    #[serde(default, skip_serializing_if = "is_false")]
    pub fresh: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_read: Option<u64>,
    /// The project whose brief is being made now.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub brief_busy: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub briefs: Vec<(PathBuf, brief::Brief)>,
    /// Projects whose brief has a summary of its current evidence.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub current_syntheses: Vec<PathBuf>,
    /// The agent that would write a brief's summary, where one is installed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary_agent: Option<String>,
    /// The project whose summary an agent is writing now.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub writing_summary: Option<PathBuf>,
    /// The question an agent is answering for Ask Compass now, by its id.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub answering: Option<String>,
    #[serde(default)]
    pub summaries_a_day: usize,
    /// Plans compared, by project and moment: None where there was nothing to compare.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub drifts: Vec<((PathBuf, Since), Option<Drift>)>,
    /// The catch-up running in the server's window.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub running: Option<Running>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preview: Option<Preview>,
    /// When the person last looked at each tracked project, where they have: what a page's
    /// "Since you last looked" counts from.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub seen: Vec<(PathBuf, u64)>,
    /// Who a recommendation can be given to here, as Give's words and its ▾'s menu offer it
    /// (1.40, `GIVE_SINCE`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub give: Option<Givers>,
    /// The figures of the research papers this window asked for with `Press::Pictures`, as
    /// its server decoded them for this window's cell, each a bitmap sent before the batch
    /// that names it (1.43, `PICTURES_SINCE`). One that isn't here is drawn as on the cell
    /// tier: its caption and a way to open it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pictures: Vec<Pictured>,
}

/// The first minor whose server sends `Shown::give` and takes `BriefPress::GiveTo`.
pub const GIVE_SINCE: u16 = 40;

/// The first minor whose server takes `Press::Pictures` and sends `Shown::pictures`.
pub const PICTURES_SINCE: u16 = 43;

/// A paper's figure, as a window draws it: by the path the page names it by (the project's
/// root joined with the figure's path), the bitmap that holds its pixels, and its size in
/// cells (1.43).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Pictured {
    pub path: PathBuf,
    pub bitmap: u64,
    pub width: f32,
    pub height: f32,
}

/// Who Give gives to here: its words' one press, and its ▾'s menu, in headed groups (open
/// tabs, new agents, the harness), as the server's own window offers them (1.40).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Givers {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default: Option<Giver>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub groups: Vec<(String, Vec<Giver>)>,
}

/// One that work can be given to, as a menu's row shows it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Giver {
    pub label: String,
    /// Its mark: the agent's, or the harness's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<cellix_render::Icon>,
    /// The quieter words after it, as whether its tab is free.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    pub to: GiveTo,
}

/// Who it's given to (1.40).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum GiveTo {
    /// An agent's open tab, by its serial.
    Tab(u64),
    /// A new agent of this program.
    New(String),
    /// The approved harness's lead, which picks the role.
    Lead,
    /// One of the harness's roles, by its file's name.
    Role(String),
    #[serde(untagged)]
    Unknown(rmpv::Value),
}

/// What a state window asks of its server's Compass, as the person pressed it (1.32). What
/// only moves the window's own view (a tab of the page, a row opened, scrolling) stays with
/// the window.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Press {
    /// The project on the page can differ from the workspace (1.107).
    ProjectTodo(PathBuf, String),
    ProjectRun(PathBuf, String),
    /// A private draft on a recommendation. Only this link holds its anchor.
    Discuss {
        root: PathBuf,
        id: String,
        number: u64,
    },
    ManageHarness(PathBuf),
    SummarySettings,
    /// 1.107: confirm only the batch of notes shown to this window.
    AskAll {
        root: PathBuf,
        yes: bool,
    },
    AnswerAll {
        asked: u64,
        confirm: bool,
    },
    CatchUpTab,
    /// 1.107: stop watching on leaving the Runs page.
    Chart(Option<RunWatch>),
    /// Track the window's workspace as a product, or as research.
    Track {
        research: bool,
    },
    /// Track another workspace on this machine.
    TrackFolder(PathBuf),
    Untrack(PathBuf),
    /// A product becomes research, or research a product.
    SwitchKind(PathBuf),
    /// The person looked at these projects now.
    Looked(Vec<PathBuf>),
    /// Compare a project's plan since then; the answer comes in `Shown::drifts`.
    Drift(PathBuf, Since),
    /// Read what's tracked again now.
    Refresh,
    /// An agent's note, yes or no.
    Answer {
        root: PathBuf,
        id: String,
        yes: bool,
    },
    /// Start a catch-up with an agent, or put one off.
    CatchUp(PathBuf),
    CatchUpLater(PathBuf),
    /// Stop the running catch-up, or send its agent its instructions now.
    CatchUpStop,
    CatchUpSend,
    /// Look for related work for a research project.
    Scout(PathBuf),
    /// A to-do, from Compass's words.
    Todo(String),
    /// Plan a suggested run, by its id.
    PlanRun(String),
    /// Read the window's workspace once, untracked, as a product or as research.
    Preview {
        research: bool,
    },
    /// Take the harness this project's agents keep as its plan.
    AdoptHarness(PathBuf),
    /// A press in the Brief of the project at `root`: of its preview, or of what was read.
    Brief {
        root: PathBuf,
        preview: bool,
        press: BriefPress,
    },
    /// Ask Compass about the window's project.
    Ask(String),
    /// Open a file of the tracked project at `root` in the workspace, at `line` counting from
    /// one (1.38): `file` as a Brief's evidence names it, a link that may end in `:line`,
    /// where `evidence`, and otherwise a path from the project's folder. The server refuses a
    /// root that isn't a tracked project's and a file outside its folder, and answers this
    /// window alone with `Change::Opened`.
    Open {
        root: PathBuf,
        file: String,
        line: Option<u32>,
        evidence: bool,
    },
    /// The figures of the research project at `root`, decoded for this window's cell, to
    /// come in `Shown::pictures` (1.43, `PICTURES_SINCE`): asked once as its page shows them.
    Pictures(PathBuf),
    #[serde(untagged)]
    Unknown(rmpv::Value),
}

/// The first minor whose server takes `Press::Open`.
pub const OPEN_SINCE: u16 = 38;

/// What a press in a Brief asks of the server (1.32).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum BriefPress {
    /// Read the project again.
    Refresh,
    /// Have an agent write the Brief's summary.
    Write,
    /// Open a piece of evidence, by its link, in the workspace.
    Evidence(String),
    /// Give a recommendation, by its id, to the default agent.
    Give(String),
    /// Give a recommendation, by its id, to one its ▾'s menu offered (1.40).
    GiveTo(String, GiveTo),
    /// Do this to one recommendation, by its id.
    Act(String, BriefAct),
    /// Do this to the recommendations the window selected, as it saw them: if one has changed
    /// since, nothing is done.
    Selected(BriefAct, Vec<brief::Recommendation>),
    #[serde(untagged)]
    Unknown(rmpv::Value),
}

/// What's done to a recommendation.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum BriefAct {
    Request,
    Defer,
    Ignore,
    Restore,
    /// Run by the project's approved harness.
    Schedule,
}

impl Shown {
    /// Count named MessagePack bytes without building a second copy, stopping
    /// at the window's allowance. Leave room for the object and change tags.
    pub fn cost(&self, limit: usize) -> Option<usize> {
        struct Count(usize);
        impl std::io::Write for Count {
            fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
                self.0 = self
                    .0
                    .checked_sub(bytes.len())
                    .ok_or(std::io::ErrorKind::WriteZero)?;
                Ok(bytes.len())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        let mut left = Count(limit.checked_sub(64)?);
        rmp_serde::encode::write_named(&mut left, self).ok()?;
        Some(limit - left.0)
    }
}
