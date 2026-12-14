//! Tasks: the unit of agent work Cellix shows. A task is one agent session's turns, split where
//! the session sends a new plan after one was approved, or where the reviewer starts a new task
//! by hand. Agents' hooks append what happened to a log in the project's `.cellix` folder, and
//! the tasks are worked out from it each time it's read, so nothing else needs to agree on them.

use std::collections::HashMap;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::history::{Turn, checkpoint};

/// The log, one event a line, under the project.
const FILE: &str = ".cellix/tasks.jsonl";
/// What `.cellix/.gitignore` holds, so nothing Cellix keeps there shows as a change.
pub const IGNORED: &str = "threads.json\nthreads.json.tmp\nplans/\ntasks.jsonl\ntodos.jsonl\ncompass.jsonl\n.gitignore\nevidence/\nworktrees.json\nworktrees.json.tmp\n";
/// Where what agents attach as proof of their work is kept, under the project.
const EVIDENCE: &str = ".cellix/evidence";
/// Longest prompt kept. A pasted log can be megabytes; the start says what was asked.
const PROMPT_LENGTH: usize = 4000;
/// Longest test output kept, from the end, where failures are.
const OUTPUT_LENGTH: usize = 8000;
/// Longest name made from a prompt.
const NAME_LENGTH: usize = 70;
/// Set by the prompt hook for `cellix checkpoint`, which logs the prompt with its checkpoint:
/// the prompt, and the project whose log it goes in.
pub const EVENT_VAR: &str = "CELLIX_TASK_EVENT";
pub const ROOT_VAR: &str = "CELLIX_TASK_ROOT";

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
    },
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
    fn rank(&self) -> u8 {
        match self {
            Event::Split { .. } => 0,
            Event::Rename { .. } => 2,
            _ => 1,
        }
    }
}

/// Milliseconds since the epoch, now.
pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

fn file(root: &Path) -> PathBuf {
    root.join(FILE)
}

/// Makes sure `.cellix` ignores what Cellix keeps in it, including names added after a
/// `.gitignore` was first written: every missing line is added, and the rest left as they are.
pub fn ignore_own_files(folder: &Path) -> io::Result<()> {
    let ignore = folder.join(".gitignore");
    let mut text = fs::read_to_string(&ignore).unwrap_or_default();
    let mut changed = false;
    for line in IGNORED.lines() {
        if text.lines().any(|known| known == line) {
            continue;
        }
        if !text.is_empty() && !text.ends_with('\n') {
            text.push('\n');
        }
        text.push_str(line);
        text.push('\n');
        changed = true;
    }
    if changed {
        fs::write(ignore, text)
    } else {
        Ok(())
    }
}

/// Adds an event to the project's log. One short write in append mode, so hooks running at
/// once don't tear each other's lines.
pub fn record(root: &Path, event: &Event) -> io::Result<()> {
    let path = file(root);
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder)?;
        ignore_own_files(folder)?;
    }
    let mut line = serde_json::to_string(event)?;
    line.push('\n');
    OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)?
        .write_all(line.as_bytes())
}

/// Every event logged for the project, in the order written. A line that can't be read, as
/// one cut short by a full disk in the middle of a character, is skipped, and only that line.
pub fn load(root: &Path) -> Vec<Event> {
    fs::read(file(root))
        .unwrap_or_default()
        .split(|byte| *byte == b'\n')
        .filter_map(|line| serde_json::from_slice(line).ok())
        .collect()
}

/// Who changed a file or made a commit: an agent, by its program and the name Cellix knows it
/// by, and when.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Touch {
    pub at: u64,
    pub agent: String,
    pub name: String,
    pub session: String,
}

impl Touch {
    /// The agent as a person reads it: "Claude Code (pricing page)", or its program alone.
    pub fn who(&self) -> String {
        if self.name.is_empty() || self.name == self.agent {
            self.agent.clone()
        } else {
            format!("{} ({})", self.agent, self.name)
        }
    }
}

/// The audit trail: which agent last changed each file, and which agent made each commit,
/// from what agents' hooks logged. GitHub's Agent HQ logs agent identity per action; this is
/// the project's own (to-do 29).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Trail {
    /// Each file an agent changed, as the project names it, with its last change.
    pub files: HashMap<String, Touch>,
    /// Each commit an agent made, by its full hash.
    pub commits: HashMap<String, Touch>,
    /// Every change in the order logged, for `cellix audit`.
    pub log: Vec<(Touch, Vec<String>, Option<String>)>,
}

impl Trail {
    /// Who made the commit `hash`, which may be cut short as a short hash is.
    pub fn commit(&self, hash: &str) -> Option<&Touch> {
        if hash.len() < 7 {
            return None;
        }
        (self.commits.iter())
            .find(|(full, _)| full.starts_with(hash) || hash.starts_with(full.as_str()))
            .map(|(_, touch)| touch)
    }
}

/// Reads the audit trail from the project's log.
pub fn trail(root: &Path) -> Trail {
    let mut trail = Trail::default();
    for event in load(root) {
        let Event::Change {
            at,
            session,
            agent,
            name,
            files,
            commit,
        } = event
        else {
            continue;
        };
        let touch = Touch {
            at,
            agent,
            name,
            session,
        };
        for file in &files {
            trail.files.insert(file.clone(), touch.clone());
        }
        if let Some(hash) = &commit {
            trail.commits.insert(hash.clone(), touch.clone());
        }
        trail.log.push((touch, files, commit));
    }
    trail
}

/// When the log last changed, to know when to read it again.
pub fn changed(root: &Path) -> Option<SystemTime> {
    fs::metadata(file(root)).and_then(|m| m.modified()).ok()
}

/// The start of a prompt, as much as the log keeps.
pub fn clip_prompt(text: &str) -> String {
    match text.char_indices().nth(PROMPT_LENGTH) {
        Some((at, _)) => format!("{}…", &text[..at]),
        None => text.to_string(),
    }
}

/// The end of a test's output, as much as the log keeps.
pub fn clip_output(text: &str) -> String {
    let start = text
        .char_indices()
        .rev()
        .nth(OUTPUT_LENGTH)
        .map_or(0, |(at, _)| at);
    text[start..].to_string()
}

/// Checkpoints the tree for a prompt and logs the prompt with it in the log at `log`. The
/// prompt is logged even where there's no git to checkpoint.
pub fn checkpoint_prompt(root: &Path, label: &str, prompt: Option<(&Path, Event)>) -> Option<Turn> {
    let turn = checkpoint(root, label);
    if let Some((
        log,
        Event::Prompt {
            at,
            session,
            agent,
            text,
            threads,
            ..
        },
    )) = prompt
    {
        let event = Event::Prompt {
            at,
            session,
            agent,
            text,
            commit: turn.as_ref().map(|t| t.commit.clone()),
            threads,
        };
        let _ = record(log, &event);
    }
    turn
}

/// How a plan's review ended, or that it hasn't.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    Waiting,
    SentBack(String),
    /// With the folder its versions were put away in.
    Approved(Option<String>),
}

/// One version of a plan.
#[derive(Clone, Debug, PartialEq, Eq)]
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
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TestStep {
    pub at: u64,
    pub command: String,
    pub passed: bool,
    pub output: String,
}

/// One prompt and what the agent did with it.
#[derive(Clone, Debug, PartialEq, Eq)]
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
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DecisionStep {
    pub at: u64,
    /// The comment whose reply proposed the rewrite.
    pub thread: u32,
    /// Taken as it stood, or put in as a suggestion to accept or reject.
    pub accepted: bool,
}

impl TurnStep {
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
#[derive(Clone, Debug, PartialEq, Eq)]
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
#[derive(Clone, Debug, PartialEq, Eq)]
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

    fn approved(&self) -> bool {
        self.plans()
            .any(|p| matches!(p.outcome, Outcome::Approved(_)))
    }
}

/// A name from what was asked: its first line, cut to fit.
pub fn name_from(text: &str) -> String {
    let line = text
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or("");
    match line.char_indices().nth(NAME_LENGTH) {
        Some((at, _)) => format!("{}…", line[..at].trim_end()),
        None => line.to_string(),
    }
}

/// The tasks in a log, oldest first. `plan_title` gives a plan's heading, to name a task that
/// began with a plan and has no prompt to be named from.
pub fn tasks(events: &[Event], plan_title: impl Fn(&str) -> Option<String>) -> Vec<Task> {
    let mut events: Vec<&Event> = events.iter().collect();
    events.sort_by_key(|e| (e.at(), e.rank()));
    let mut tasks: Vec<Task> = Vec::new();
    // Each session's task in progress, by index into `tasks`.
    let mut current: HashMap<&str, usize> = HashMap::new();
    let mut splits: HashMap<&str, Vec<u64>> = HashMap::new();
    let mut names: HashMap<&str, &str> = HashMap::new();
    // Every turn in the project, as (task, step), to know where each one ended.
    let mut order: Vec<(usize, usize)> = Vec::new();

    let begin = |tasks: &mut Vec<Task>, session: &str, agent: &str, at: u64| {
        tasks.push(Task {
            id: format!("{session}@{at}"),
            name: String::new(),
            named: false,
            agent: agent.to_string(),
            session: session.to_string(),
            steps: Vec::new(),
        });
        tasks.len() - 1
    };

    for event in &events {
        match event {
            Event::Split { at, session } => splits.entry(session.as_str()).or_default().push(*at),
            Event::Rename { task, name, .. } => {
                names.insert(task.as_str(), name.as_str());
            }
            Event::Prompt {
                at,
                session,
                agent,
                text,
                commit,
                threads,
            } => {
                let split = splits
                    .get_mut(session.as_str())
                    .and_then(|s| s.iter().position(|t| t <= at).map(|i| s.remove(i)))
                    .is_some();
                let index = match current.get(session.as_str()) {
                    Some(&index) if !split => index,
                    _ => begin(&mut tasks, session, agent, *at),
                };
                current.insert(session.as_str(), index);
                let task = &mut tasks[index];
                let number = task.turns().count() + 1;
                task.steps.push(Step::Turn(TurnStep {
                    at: *at,
                    number,
                    text: text.clone(),
                    commit: commit.clone(),
                    until: None,
                    ended: None,
                    tests: Vec::new(),
                    threads: (*threads, None),
                    decisions: Vec::new(),
                }));
                if let Some(&(before, step)) = order.last()
                    && let Step::Turn(previous) = &mut tasks[before].steps[step]
                {
                    previous.until.clone_from(commit);
                    previous.ended = Some(*at);
                    previous.threads.1 = Some(*threads);
                }
                order.push((index, tasks[index].steps.len() - 1));
            }
            Event::Plan {
                at,
                session,
                agent,
                file,
            } => {
                let index = match current.get(session.as_str()) {
                    Some(&index) if tasks[index].approved() => {
                        // The turn that led to this plan began the new task, unless it was the
                        // one that carried out the plan approved before.
                        let approved_at = tasks[index]
                            .plans()
                            .filter_map(|p| p.answered)
                            .max()
                            .unwrap_or(0);
                        let moved = match tasks[index].steps.last() {
                            Some(Step::Turn(turn)) if turn.at > approved_at => {
                                tasks[index].steps.pop()
                            }
                            _ => None,
                        };
                        let start = moved.as_ref().map_or(*at, Step::at);
                        let new = begin(&mut tasks, session, agent, start);
                        if let Some(Step::Turn(mut turn)) = moved {
                            turn.number = 1;
                            if let Some(slot) = order.iter_mut().rev().find(|o| o.0 == index) {
                                *slot = (new, 0);
                            }
                            tasks[new].steps.push(Step::Turn(turn));
                        }
                        new
                    }
                    Some(&index) => index,
                    None => begin(&mut tasks, session, agent, *at),
                };
                current.insert(session.as_str(), index);
                let task = &mut tasks[index];
                let version = task.plans().count() + 1;
                task.steps.push(Step::Plan(PlanStep {
                    at: *at,
                    version,
                    file: file.clone(),
                    outcome: Outcome::Waiting,
                    answered: None,
                }));
            }
            Event::Answer {
                at,
                file,
                approved,
                note,
                kept,
            } => {
                let waiting = tasks.iter_mut().rev().find_map(|task| {
                    task.steps.iter_mut().rev().find_map(|step| match step {
                        Step::Plan(plan)
                            if plan.file == *file && plan.outcome == Outcome::Waiting =>
                        {
                            Some(plan)
                        }
                        _ => None,
                    })
                });
                if let Some(plan) = waiting {
                    plan.answered = Some(*at);
                    plan.outcome = if *approved {
                        Outcome::Approved(kept.clone())
                    } else {
                        Outcome::SentBack(note.clone())
                    };
                }
            }
            Event::Test {
                at,
                session,
                command,
                passed,
                output,
            } => {
                let turn = current.get(session.as_str()).and_then(|&index| {
                    tasks[index].steps.iter_mut().rev().find_map(|s| match s {
                        Step::Turn(t) => Some(t),
                        Step::Plan(_) => None,
                    })
                });
                if let Some(turn) = turn {
                    turn.tests.push(TestStep {
                        at: *at,
                        command: command.clone(),
                        passed: *passed,
                        output: output.clone(),
                    });
                }
            }
            // Decided after the turns are known, so the one holding its comment gets it.
            Event::Decision { .. } => {}
            // The audit trail's: read by `trail`, not part of a turn.
            Event::Change { .. } => {}
            // What's been reviewed is the queue's, and evidence is Review's, not a task's.
            Event::Reviewed { .. } | Event::Evidence { .. } => {}
        }
    }

    // A decision belongs to the turn that was the latest when its comment was made.
    for event in &events {
        let Event::Decision {
            at,
            thread,
            accepted,
        } = event
        else {
            continue;
        };
        let holder = tasks.iter_mut().rev().find_map(|task| {
            task.steps.iter_mut().rev().find_map(|step| match step {
                Step::Turn(turn) if turn.holds_thread(*thread) => Some(turn),
                _ => None,
            })
        });
        if let Some(turn) = holder {
            turn.decisions.push(DecisionStep {
                at: *at,
                thread: *thread,
                accepted: *accepted,
            });
        }
    }

    tasks.retain(|t| !t.steps.is_empty());
    for task in &mut tasks {
        if let Some(name) = names.get(task.id.as_str()) {
            task.name = (*name).to_string();
            task.named = true;
            continue;
        }
        let asked = task
            .turns()
            .map(|t| name_from(&t.text))
            .find(|n| !n.is_empty());
        let planned = task.plans().next().and_then(|p| plan_title(&p.file));
        task.name = asked
            .or(planned)
            .unwrap_or_else(|| "Untitled task".to_string());
    }
    tasks
}

/// How many turns back the queue looks: older ones are long reviewed or forgotten.
const QUEUE_DEPTH: usize = 40;

/// A turn whose changes wait for the person's review: who did it and what they were asked,
/// when, the checkpoint it began at and the next one (None for the latest turn, which runs to
/// the tree now), and how many files it changed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Waiting {
    pub at: u64,
    pub agent: String,
    pub text: String,
    pub commit: String,
    pub until: Option<String>,
    pub files: usize,
}

/// The turns whose changes wait for the person's review, oldest first: every prompt with a
/// checkpoint since the last commit, from it to the next checkpoint taken in the project (the
/// tree now for the latest), that changed a file and hasn't been opened in Review. A commit
/// takes what came before it out of the queue: what's committed was looked at. `head` is the
/// last commit's time, in milliseconds; reading what each turn changed asks git, so it's for a
/// background read or a press.
pub fn waiting(root: &Path, events: &[Event], head: Option<u64>) -> Vec<Waiting> {
    let reviewed: Vec<&str> = events
        .iter()
        .filter_map(|e| match e {
            Event::Reviewed { commit, .. } => Some(commit.as_str()),
            _ => None,
        })
        .collect();
    let mut prompts: Vec<(u64, &str, &str, &str)> = events
        .iter()
        .filter_map(|e| match e {
            Event::Prompt {
                at,
                agent,
                text,
                commit: Some(commit),
                ..
            } => Some((*at, agent.as_str(), text.as_str(), commit.as_str())),
            _ => None,
        })
        .collect();
    prompts.sort_by_key(|p| p.0);
    let start = prompts.len().saturating_sub(QUEUE_DEPTH);
    let mut found = Vec::new();
    for (index, (at, agent, text, commit)) in prompts.iter().enumerate().skip(start) {
        let until = prompts.get(index + 1).map(|next| next.3.to_string());
        // Each checkpoint is taken only when the tree changed, so two prompts can share one.
        if until.as_deref() == Some(*commit)
            || reviewed.contains(commit)
            || head.is_some_and(|head| *at <= head)
        {
            continue;
        }
        let files = match &until {
            Some(until) => crate::history::changed_between(root, commit, until).len(),
            None => crate::history::changed_since(root, commit).len(),
        };
        if files == 0 {
            continue;
        }
        found.push(Waiting {
            at: *at,
            agent: agent.to_string(),
            text: text.to_string(),
            commit: commit.to_string(),
            until,
            files,
        });
    }
    found
}

/// Which agents changed each file since the last commit, by the turns in the log: each
/// prompt with a checkpoint after `head` (the last commit's time, in milliseconds) runs to the
/// next checkpoint in the project, or the tree now, and the files changed in that span are its
/// agent's. Agents working at once share spans, so a file can be put to the one that prompted
/// last; the log is all there is to go by. Each file's agents are in the order they first
/// changed it.
pub fn authors(root: &Path, events: &[Event], head: Option<u64>) -> HashMap<PathBuf, Vec<String>> {
    let mut prompts: Vec<(u64, &str, &str)> = events
        .iter()
        .filter_map(|e| match e {
            Event::Prompt {
                at,
                agent,
                commit: Some(commit),
                ..
            } => Some((*at, agent.as_str(), commit.as_str())),
            _ => None,
        })
        .collect();
    prompts.sort_by_key(|p| p.0);
    let start = prompts.len().saturating_sub(QUEUE_DEPTH);
    let mut found: HashMap<PathBuf, Vec<String>> = HashMap::new();
    for (index, (at, agent, commit)) in prompts.iter().enumerate().skip(start) {
        if head.is_some_and(|head| *at <= head) {
            continue;
        }
        let changes = match prompts.get(index + 1).map(|next| next.2) {
            Some(until) if until == *commit => continue,
            Some(until) => crate::history::changed_between(root, commit, until),
            None => crate::history::changed_since(root, commit),
        };
        for change in changes {
            let agents = found.entry(change.path).or_default();
            if !agents.iter().any(|a| a == agent) {
                agents.push(agent.to_string());
            }
        }
    }
    found
}

/// The agents that prompted since the last commit, in the order they first did.
pub fn agents_since(events: &[Event], head: Option<u64>) -> Vec<String> {
    let mut prompts: Vec<(u64, &str)> = events
        .iter()
        .filter_map(|e| match e {
            Event::Prompt { at, agent, .. } if head.is_none_or(|head| *at > head) => {
                Some((*at, agent.as_str()))
            }
            _ => None,
        })
        .collect();
    prompts.sort_by_key(|p| p.0);
    let mut agents: Vec<String> = Vec::new();
    for (_, agent) in prompts {
        if !agents.iter().any(|a| a == agent) {
            agents.push(agent.to_string());
        }
    }
    agents
}

/// One thing an agent attached as proof of its work: when, who, the kept copy, from the
/// project's folder, and what it shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Evidence {
    pub at: u64,
    pub agent: String,
    pub file: PathBuf,
    pub note: String,
}

/// Keeps a copy of `source` under the project's `.cellix/evidence`, named for when it came, and
/// logs it as `agent`'s proof of the turn under way. A copy, so a screenshot in a temporary
/// folder is still there when the person reviews. Gives the copy's path from the project.
pub fn attach_evidence(root: &Path, source: &Path, agent: &str, note: &str) -> io::Result<PathBuf> {
    let at = now();
    let name = source
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "not a file"))?;
    let folder = root.join(EVIDENCE);
    fs::create_dir_all(&folder)?;
    if let Some(cellix) = folder.parent() {
        ignore_own_files(cellix)?;
    }
    let kept = Path::new(EVIDENCE).join(format!("{at}-{name}"));
    fs::copy(source, root.join(&kept))?;
    record(
        root,
        &Event::Evidence {
            at,
            agent: agent.to_string(),
            file: kept.display().to_string(),
            note: note.to_string(),
        },
    )?;
    Ok(kept)
}

/// What agents attached as proof from `from` up to `to` (on, where None), milliseconds since
/// the epoch, oldest first.
pub fn evidence(events: &[Event], from: u64, to: Option<u64>) -> Vec<Evidence> {
    let mut found: Vec<Evidence> = events
        .iter()
        .filter_map(|e| match e {
            Event::Evidence {
                at,
                agent,
                file,
                note,
            } if *at >= from && to.is_none_or(|to| *at < to) => Some(Evidence {
                at: *at,
                agent: agent.clone(),
                file: PathBuf::from(file),
                note: note.clone(),
            }),
            _ => None,
        })
        .collect();
    found.sort_by_key(|e| e.at);
    found
}

/// When the prompt that took `commit` as its checkpoint came, and when the next prompt in the
/// project did, which bound what that turn's evidence can be.
pub fn turn_span(events: &[Event], commit: &str) -> Option<(u64, Option<u64>)> {
    let mut prompts: Vec<(u64, Option<&str>)> = events
        .iter()
        .filter_map(|e| match e {
            Event::Prompt { at, commit, .. } => Some((*at, commit.as_deref())),
            _ => None,
        })
        .collect();
    prompts.sort_by_key(|p| p.0);
    let at = prompts.iter().position(|p| p.1 == Some(commit))?;
    // The prompt after the last one to share this checkpoint.
    let last = prompts[at..]
        .iter()
        .take_while(|p| p.1 == Some(commit))
        .count()
        + at;
    Some((prompts[at].0, prompts.get(last).map(|p| p.0)))
}

/// The last commit's time in milliseconds, for `waiting`.
pub fn head_time(root: &Path) -> Option<u64> {
    let seconds = crate::git::git(root, &["log", "-1", "--format=%ct"])?;
    seconds.trim().parse::<u64>().ok().map(|s| s * 1000)
}

/// The heading a plan starts with, as a name for its task.
pub fn plan_title(file: &str) -> Option<String> {
    let text = fs::read_to_string(file).ok()?;
    text.lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .map(|l| name_from(l.trim_start_matches('#')))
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

#[cfg(test)]
mod tests {
    use super::*;

    /// The audit trail says which agent last changed each file and which made each commit,
    /// found by a short hash too.
    #[test]
    fn the_trail_says_who_changed_a_file_and_made_a_commit() {
        let dir = tempfile::tempdir().unwrap();
        let change = |at, agent: &str, name: &str, files: &[&str], commit: Option<&str>| {
            let event = Event::Change {
                at,
                session: format!("{agent}-s"),
                agent: agent.into(),
                name: name.into(),
                files: files.iter().map(ToString::to_string).collect(),
                commit: commit.map(str::to_string),
            };
            record(dir.path(), &event).unwrap();
        };
        change(
            1,
            "Claude Code",
            "pricing page",
            &["src/a.rs", "README.md"],
            None,
        );
        change(2, "Codex", "codex-rev", &["src/a.rs"], None);
        change(
            3,
            "Claude Code",
            "pricing page",
            &[],
            Some("0123456789abcdef"),
        );
        let trail = trail(dir.path());
        assert_eq!(
            trail.files["src/a.rs"].who(),
            "Codex (codex-rev)",
            "the last"
        );
        assert_eq!(trail.files["README.md"].who(), "Claude Code (pricing page)");
        let made = trail.commit("0123456").expect("by its short hash");
        assert_eq!(made.agent, "Claude Code");
        assert!(trail.commit("fedcba9").is_none());
        assert_eq!(trail.log.len(), 3);
    }

    /// What an agent attaches is copied under `.cellix/evidence`, which git ignores, and
    /// belongs to the turn it came in.
    #[test]
    fn evidence_is_kept_and_belongs_to_its_turn() {
        let dir = crate::git::tests::repo();
        let root = dir.path();
        let first = checkpoint(root, "one").unwrap();
        fs::write(root.join("a.txt"), "a\n").unwrap();
        let second = checkpoint(root, "two").unwrap();
        let shot = dir.path().join("shot.png");
        fs::write(&shot, b"png").unwrap();
        let mut events = vec![Event::Prompt {
            at: now() - 10,
            session: "s".into(),
            agent: "Claude Code".into(),
            text: "one".into(),
            commit: Some(first.commit.clone()),
            threads: 0,
        }];
        let kept = attach_evidence(root, &shot, "Claude Code", "The refund page").unwrap();
        fs::remove_file(&shot).unwrap();
        assert!(root.join(&kept).exists(), "a copy, kept");
        assert!(kept.starts_with(".cellix/evidence"));
        let ignore = fs::read_to_string(root.join(".cellix/.gitignore")).unwrap();
        assert!(ignore.lines().any(|l| l == "evidence/"));
        events.extend(load(root));
        events.push(Event::Prompt {
            at: now() + 10,
            session: "s".into(),
            agent: "Claude Code".into(),
            text: "two".into(),
            commit: Some(second.commit.clone()),
            threads: 0,
        });
        let (from, to) = turn_span(&events, &first.commit).unwrap();
        let found = evidence(&events, from, to);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].note, "The refund page");
        let (from, to) = turn_span(&events, &second.commit).unwrap();
        assert!(
            evidence(&events, from, to).is_empty(),
            "not the next turn's"
        );
    }

    /// Each file is put to the agents whose turns changed it since the last commit; one both
    /// changed has both, in the order they came to it.
    #[test]
    fn files_are_put_to_the_agents_whose_turns_changed_them() {
        let dir = crate::git::tests::repo();
        let root = dir.path();
        let head = head_time(root);
        let prompt = |at: u64, agent: &str| {
            let turn = checkpoint(root, agent).unwrap();
            Event::Prompt {
                at,
                session: agent.into(),
                agent: agent.into(),
                text: "work".into(),
                commit: Some(turn.commit),
                threads: 0,
            }
        };
        let at = now();
        let first = prompt(at, "Claude Code");
        fs::write(root.join("queue.rs"), "fn push() {}\n").unwrap();
        fs::write(root.join("refund.rs"), "fn refund() {}\n").unwrap();
        let second = prompt(at + 1, "Codex");
        fs::write(root.join("queue.rs"), "fn push() {}\nfn pop() {}\n").unwrap();
        fs::write(root.join("bound.rs"), "fn bound() {}\n").unwrap();
        let found = authors(root, &[first, second], head);
        let of = |name: &str| found.get(Path::new(name)).cloned().unwrap_or_default();
        assert_eq!(of("queue.rs"), ["Claude Code", "Codex"]);
        assert_eq!(of("refund.rs"), ["Claude Code"]);
        assert_eq!(of("bound.rs"), ["Codex"]);
        let events = [
            Event::Prompt {
                at: at + 5,
                session: "b".into(),
                agent: "Codex".into(),
                text: String::new(),
                commit: None,
                threads: 0,
            },
            Event::Prompt {
                at,
                session: "a".into(),
                agent: "Claude Code".into(),
                text: String::new(),
                commit: None,
                threads: 0,
            },
        ];
        assert_eq!(agents_since(&events, head), ["Claude Code", "Codex"]);
    }

    /// The queue holds each turn that changed something since the last commit, oldest first,
    /// until it's opened in Review or committed; a turn that changed nothing isn't in it.
    #[test]
    fn turns_wait_for_review_oldest_first_until_reviewed() {
        let dir = crate::git::tests::repo();
        let root = dir.path();
        let head = head_time(root);
        let prompt = |at: u64, agent: &str, text: &str| {
            let turn = checkpoint(root, text).unwrap();
            Event::Prompt {
                at,
                session: agent.into(),
                agent: agent.into(),
                text: text.into(),
                commit: Some(turn.commit),
                threads: 0,
            }
        };
        let at = now();
        let first = prompt(at, "Claude Code", "Add a refund route");
        fs::write(root.join("refund.rs"), "fn refund() {}\n").unwrap();
        let second = prompt(at + 1, "Codex", "Only explain the queue");
        // Codex's turn changed nothing, so the next checkpoint is the same commit.
        let third = prompt(at + 2, "Codex", "Bound the queue");
        fs::write(root.join("queue.rs"), "fn push() {}\n").unwrap();
        let mut events = vec![first, second, third];
        let queue = waiting(root, &events, head);
        let asked: Vec<&str> = queue.iter().map(|w| w.text.as_str()).collect();
        assert_eq!(asked, ["Add a refund route", "Bound the queue"]);
        assert_eq!(queue[0].files, 1);
        assert!(queue[0].until.is_some() && queue[1].until.is_none());

        events.push(Event::Reviewed {
            at: at + 3,
            commit: queue[0].commit.clone(),
        });
        let queue = waiting(root, &events, head);
        assert_eq!(queue.len(), 1);
        assert_eq!(queue[0].agent, "Codex");
        // Committed, it's looked at.
        assert!(waiting(root, &events, Some(at + 5)).is_empty());
    }

    #[test]
    fn a_line_cut_inside_a_character_costs_only_that_line() {
        let dir = tempfile::tempdir().unwrap();
        record(dir.path(), &prompt(1, "s1", "First", 0)).unwrap();
        // A write cut short by a full disk, in the middle of a dash.
        let mut torn = serde_json::to_vec(&prompt(2, "s1", "Second — then", 0)).unwrap();
        let dash = torn.windows(3).position(|w| w == "—".as_bytes()).unwrap();
        torn.truncate(dash + 1);
        torn.push(b'\n');
        let mut log = fs::OpenOptions::new()
            .append(true)
            .open(file(dir.path()))
            .unwrap();
        std::io::Write::write_all(&mut log, &torn).unwrap();
        record(dir.path(), &prompt(3, "s1", "Third", 0)).unwrap();
        let texts: Vec<String> = load(dir.path())
            .into_iter()
            .filter_map(|event| match event {
                Event::Prompt { text, .. } => Some(text),
                _ => None,
            })
            .collect();
        assert_eq!(texts, ["First", "Third"]);
    }

    fn prompt(at: u64, session: &str, text: &str, threads: u32) -> Event {
        Event::Prompt {
            at,
            session: session.to_string(),
            agent: "Claude Code".to_string(),
            text: text.to_string(),
            commit: Some(format!("c{at}")),
            threads,
        }
    }

    fn plan(at: u64, session: &str) -> Event {
        Event::Plan {
            at,
            session: session.to_string(),
            agent: "Claude Code".to_string(),
            file: format!("/plans/{session}/Plan.md"),
        }
    }

    fn answer(at: u64, session: &str, approved: bool) -> Event {
        Event::Answer {
            at,
            file: format!("/plans/{session}/Plan.md"),
            approved,
            note: if approved {
                String::new()
            } else {
                "Only paid orders".to_string()
            },
            kept: approved.then(|| format!("/plans/{session}/Approved 1")),
        }
    }

    fn test(at: u64, session: &str, passed: bool) -> Event {
        Event::Test {
            at,
            session: session.to_string(),
            command: "cargo test".to_string(),
            passed,
            output: String::new(),
        }
    }

    #[test]
    fn a_session_is_one_task_and_a_plan_after_an_approved_one_starts_another() {
        let events = [
            prompt(10, "s1", "Add a refund route", 0),
            plan(12, "s1"),
            answer(14, "s1", false),
            plan(16, "s1"),
            answer(18, "s1", true),
            test(19, "s1", false),
            test(20, "s1", true),
            prompt(30, "s1", "Also reject unpaid orders", 2),
            test(31, "s1", true),
            // A new plan after the approved one: the prompt that led to it begins a new task.
            prompt(40, "s1", "Split refunds into partial and full", 3),
            plan(42, "s1"),
        ];
        let tasks = tasks(&events, |_| None);
        assert_eq!(tasks.len(), 2);
        let first = &tasks[0];
        assert_eq!(first.name, "Add a refund route");
        let kinds: Vec<String> = first
            .steps
            .iter()
            .map(|s| match s {
                Step::Turn(t) => format!("turn {}", t.number),
                Step::Plan(p) => format!("plan v{} {:?}", p.version, p.outcome),
            })
            .collect();
        assert_eq!(
            kinds,
            [
                "turn 1",
                "plan v1 SentBack(\"Only paid orders\")",
                "plan v2 Approved(Some(\"/plans/s1/Approved 1\"))",
                "turn 2"
            ]
        );
        let turns: Vec<&TurnStep> = first.turns().collect();
        assert_eq!(turns[0].tests.len(), 2);
        assert!(!turns[0].tests_failing());
        assert_eq!(turns[0].until.as_deref(), Some("c30"));
        assert_eq!(turns[1].until.as_deref(), Some("c40"));
        assert!(turns[1].holds_thread(3) && !turns[1].holds_thread(2) && !turns[1].holds_thread(4));

        let second = &tasks[1];
        assert_eq!(second.name, "Split refunds into partial and full");
        assert_eq!(second.id, "s1@40");
        let turn = second.turns().next().unwrap();
        assert_eq!(turn.number, 1);
        assert_eq!(turn.until, None);
        assert!(turn.holds_thread(99));
        assert_eq!(second.waiting_plan().map(|p| p.version), Some(1));
    }

    /// A reviewer's decision on a rewrite is kept by the turn that held its comment, in the
    /// task's history, and the log on disk brings it back. A comment made before the first
    /// prompt belongs to no turn, so its decision is dropped.
    #[test]
    fn a_decision_is_kept_by_the_turn_that_held_its_comment() {
        let dir = tempfile::tempdir().unwrap();
        let start = 10;
        for event in [
            prompt(start, "s1", "Add a refund route", 0),
            Event::Decision {
                at: start + 1000,
                thread: 3,
                accepted: true,
            },
            prompt(start + 2000, "s1", "Continue", 3),
            Event::Decision {
                at: start + 3000,
                thread: 5,
                accepted: false,
            },
            Event::Decision {
                at: start + 4000,
                thread: 0,
                accepted: true,
            },
        ] {
            record(dir.path(), &event).unwrap();
        }
        let tasks = tasks(&load(dir.path()), |_| None);
        let turns: Vec<&TurnStep> = tasks[0].turns().collect();
        assert_eq!(turns.len(), 2, "two turns");
        assert_eq!(
            turns[0].decisions,
            [DecisionStep {
                at: start + 1000,
                thread: 3,
                accepted: true,
            }]
        );
        assert_eq!(
            turns[1].decisions,
            [DecisionStep {
                at: start + 3000,
                thread: 5,
                accepted: false,
            }],
            "a suggestion kept, not taken"
        );
    }

    #[test]
    fn sessions_are_tasks_of_their_own_and_turns_end_at_the_next_in_the_project() {
        let events = [
            prompt(10, "a", "Fix the queue", 0),
            prompt(20, "b", "Write docs", 0),
            test(25, "a", false),
            prompt(30, "a", "Try again", 0),
        ];
        let tasks = tasks(&events, |_| None);
        assert_eq!(tasks.len(), 2);
        let a: Vec<&TurnStep> = tasks[0].turns().collect();
        assert_eq!(a.len(), 2);
        // Checkpoints are the project's, so a turn's changes end where any next turn began.
        assert_eq!(a[0].until.as_deref(), Some("c20"));
        assert!(a[0].tests_failing());
        assert_eq!(
            tasks[1].turns().next().unwrap().until.as_deref(),
            Some("c30")
        );
    }

    #[test]
    fn the_reviewer_can_split_and_rename_a_task() {
        let mut events = vec![
            prompt(10, "s", "One", 0),
            prompt(20, "s", "Two", 0),
            prompt(30, "s", "Three", 0),
        ];
        events.push(Event::Split {
            at: 20,
            session: "s".to_string(),
        });
        events.push(Event::Rename {
            at: 50,
            task: "s@20".to_string(),
            name: "The second half".to_string(),
        });
        let tasks = tasks(&events, |_| None);
        assert_eq!(tasks.len(), 2);
        assert_eq!(tasks[0].name, "One");
        assert_eq!(tasks[0].turns().count(), 1);
        assert_eq!(tasks[1].name, "The second half");
        assert!(tasks[1].named);
        let numbers: Vec<usize> = tasks[1].turns().map(|t| t.number).collect();
        assert_eq!(numbers, [1, 2]);
    }

    #[test]
    fn a_plan_with_no_prompt_names_its_task_from_its_heading() {
        let tasks = tasks(&[plan(5, "s")], |_| Some("Partial refunds".to_string()));
        assert_eq!(tasks[0].name, "Partial refunds");
    }

    #[test]
    fn the_log_keeps_its_events_and_stays_out_of_review() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join(".cellix");
        fs::create_dir_all(&folder).unwrap();
        // A .gitignore from before the log existed learns of it.
        fs::write(folder.join(".gitignore"), "threads.json\n").unwrap();
        record(dir.path(), &prompt(1, "s", "Hello", 0)).unwrap();
        record(dir.path(), &test(2, "s", true)).unwrap();
        fs::write(
            file(dir.path()),
            fs::read_to_string(file(dir.path())).unwrap() + "{\"kind\":\"pro",
        )
        .unwrap();
        assert_eq!(load(dir.path()).len(), 2);
        let ignore = fs::read_to_string(folder.join(".gitignore")).unwrap();
        assert!(ignore.lines().any(|l| l == "tasks.jsonl"));
    }

    #[test]
    fn long_prompts_and_outputs_are_clipped() {
        let long = "x".repeat(PROMPT_LENGTH + 10);
        assert!(clip_prompt(&long).ends_with('…'));
        assert_eq!(clip_prompt("short"), "short");
        let output = format!("{}FAILED", "y".repeat(OUTPUT_LENGTH * 2));
        assert!(clip_output(&output).ends_with("FAILED"));
        assert!(clip_output(&output).len() <= OUTPUT_LENGTH + 1);
        assert_eq!(name_from("\n  Add a route\nmore"), "Add a route");
    }
}
