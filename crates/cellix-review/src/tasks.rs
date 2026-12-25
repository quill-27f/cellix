//! Tasks: the unit of agent work Cellix shows. A task is one agent session's turns, split where
//! the session sends a new plan after one was approved, or where the reviewer starts a new task
//! by hand. Agents' hooks append what happened to a log in the project's `.cellix` folder, and
//! the tasks are worked out from it each time it's read, so nothing else needs to agree on them.

use std::collections::HashMap;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use crate::history::{Turn, checkpoint};
pub use cellix_wire::review::tasks::*;
pub use cellix_wire::review::{Evidence, Waiting, name_from};

/// The log, one event a line, under the project.
const FILE: &str = ".cellix/tasks.jsonl";
/// What `.cellix/.gitignore` holds, so nothing Cellix keeps there shows as a change.
pub const IGNORED: &str = "threads.json\nthreads.json.tmp\nthreads.json.*.tmp\nthreads.mine-*.json\nthreads.mine-*.open\nthreads.theirs-*.json\nplans/\ntasks.jsonl\ntodos.jsonl\ncompass.jsonl\n.gitignore\nevidence/\nworktrees.json\nworktrees.json.tmp\n";
/// Where what agents attach as proof of their work is kept, under the project.
const EVIDENCE: &str = ".cellix/evidence";
/// Longest prompt kept. A pasted log can be megabytes; the start says what was asked.
const PROMPT_LENGTH: usize = 4000;
/// Longest test output kept, from the end, where failures are.
const OUTPUT_LENGTH: usize = 8000;
/// For `cellix checkpoint`, to log a prompt with its checkpoint, as the tour's scenes do:
/// the prompt, and the project whose log it goes in.
pub const EVENT_VAR: &str = "CELLIX_TASK_EVENT";
pub const ROOT_VAR: &str = "CELLIX_TASK_ROOT";

fn file(root: &Path) -> PathBuf {
    root.join(FILE)
}

/// Makes sure `.cellix` ignores what Cellix keeps in it, including names added after a
/// `.gitignore` was first written: every missing line is added, and the rest left as they are.
/// Every byte that's there stays, text or not. One that can't be read or added to, a link, or
/// what isn't a file is the person's own doing, and is left alone.
pub fn ignore_own_files(folder: &Path) -> io::Result<()> {
    let ignore = folder.join(".gitignore");
    let mut new = fs::OpenOptions::new();
    match new.write(true).create_new(true).open(&ignore) {
        Ok(mut file) => return file.write_all(IGNORED.as_bytes()),
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
        Err(e) => return Err(e),
    }
    let Ok(mut file) = crate::harness::open_regular_to_add(&ignore) else {
        return Ok(());
    };
    let mut known = Vec::new();
    if io::Read::read_to_end(&mut file, &mut known).is_err() {
        return Ok(());
    }
    let has = |line: &str| {
        let mut lines = known.split(|byte| *byte == b'\n');
        lines.any(|known| known.strip_suffix(b"\r").unwrap_or(known) == line.as_bytes())
    };
    let missing: Vec<&str> = IGNORED.lines().filter(|line| !has(line)).collect();
    if missing.is_empty() {
        return Ok(());
    }
    let unended = !known.is_empty() && !known.ends_with(b"\n");
    let start = if unended { "\n" } else { "" };
    let _ = file.write_all(format!("{start}{}\n", missing.join("\n")).as_bytes());
    Ok(())
}

/// Adds an event to the project's log. One short write in append mode, so hooks running at
/// once don't tear each other's lines. After a line a full disk cut short it begins on one of
/// its own: it was read as part of that one, and skipped with it. That holds for what's torn as
/// the end is looked at, not for what another program tears between that and the append.
pub fn record(root: &Path, event: &Event) -> io::Result<()> {
    let path = file(root);
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder)?;
        ignore_own_files(folder)?;
    }
    let mut log = OpenOptions::new()
        .create(true)
        .read(true)
        .append(true)
        .open(path)?;
    let mut line = serde_json::to_string(event)?;
    line.push('\n');
    if log.metadata()?.len() > 0 {
        let mut last = [0];
        io::Seek::seek(&mut log, io::SeekFrom::End(-1))?;
        io::Read::read_exact(&mut log, &mut last)?;
        if last != *b"\n" {
            line.insert(0, '\n');
        }
    }
    log.write_all(line.as_bytes())
}

/// Every event logged for the project, in the order written, then the prompts sent from here
/// that aren't in the log yet. A line that can't be read, as one cut short by a full disk in the
/// middle of a character, is skipped, and only that line.
pub fn load(root: &Path) -> Vec<Event> {
    // Looked at before the log: one written meanwhile is then in both, and counts once.
    let waiting: Vec<Event> = (sent().waiting.iter())
        .filter(|sent| sent.root == root)
        .map(|sent| sent.event.clone())
        .collect();
    let mut events: Vec<Event> = fs::read(file(root))
        .unwrap_or_default()
        .split(|byte| *byte == b'\n')
        .filter_map(|line| serde_json::from_slice(line).ok())
        .collect();
    for event in waiting {
        if !events.contains(&event) {
            events.push(event);
        }
    }
    events
}

/// A prompt that was sent and isn't in its project's log yet.
struct Sent {
    number: u64,
    root: PathBuf,
    event: Event,
}

/// The prompts sent from this process. The log is written after a prompt goes, on a disk that may
/// be slow or full, and until then the turn before it would pass for the latest: undoing that one
/// took the new one's changes too (codex-review on #397). So all that reads the log reads those
/// that wait for it too.
struct AllSent {
    waiting: Vec<Sent>,
    /// The last one's number.
    number: u64,
    /// How many were sent from here, by project.
    counts: std::collections::BTreeMap<PathBuf, u64>,
}

static SENT: std::sync::Mutex<AllSent> = std::sync::Mutex::new(AllSent {
    waiting: Vec::new(),
    number: 0,
    counts: std::collections::BTreeMap::new(),
});

fn sent() -> std::sync::MutexGuard<'static, AllSent> {
    SENT.lock().unwrap_or_else(|e| e.into_inner())
}

/// How a project's prompts stood as a checkpoint for the next was begun.
pub struct Began {
    root: PathBuf,
    count: u64,
}

impl Began {
    /// To be taken before the checkpoint's git is started.
    pub fn now(root: &Path) -> Self {
        Self {
            root: root.to_path_buf(),
            count: sent().counts.get(root).copied().unwrap_or(0),
        }
    }

    /// Whether another prompt was sent in the project since. The checkpoint can then be of a time
    /// before that one's changes, so it's no beginning for a turn sent after them: undoing it
    /// took them too (codex-review on #397).
    pub fn crossed(&self) -> bool {
        Self::now(&self.root).count != self.count
    }
}

/// A prompt that's in the history, and still has to be written to its log.
#[must_use]
pub struct ToLog(u64);

/// Puts a prompt in its project's history as it's sent, with the checkpoint its turn began at.
/// Its time is this moment's, not when it was asked: another agent's turn may have begun while
/// it waited, and the later of the two is the one that was sent later. Where the clock was set back
/// between them, what `tasks` makes of the two goes by the log's order as well.
pub fn say_sent(root: &Path, mut prompt: Event, turn: Option<&Turn>) -> ToLog {
    let mut sent = sent();
    *sent.counts.entry(root.to_path_buf()).or_default() += 1;
    if let Event::Prompt { at, commit, .. } = &mut prompt {
        *at = now();
        *commit = turn.map(|turn| turn.commit.clone());
    }
    sent.number += 1;
    let number = sent.number;
    sent.waiting.push(Sent {
        number,
        root: root.to_path_buf(),
        event: prompt,
    });
    ToLog(number)
}

impl ToLog {
    /// Writes it to the log, after those sent before it that aren't there yet. One that can't be
    /// written holds back the ones after it, and is tried again with the next: a log that had the
    /// later one first would tell another order (codex-review on #397). Until then they stay in
    /// this process's history.
    pub fn write(self) {
        let own = (sent().waiting.iter())
            .find(|sent| sent.number == self.0)
            .map(|sent| sent.root.clone());
        let Some(root) = own else {
            return;
        };
        // One writer at a time for a project, so none is written twice.
        let writing = writing(&root);
        let _writing = writing.lock().unwrap_or_else(|e| e.into_inner());
        // The other lock isn't held while the disk is waited for: every reader takes it.
        let due: Vec<(u64, Event)> = (sent().waiting.iter())
            .filter(|sent| sent.root == root && sent.number <= self.0)
            .map(|sent| (sent.number, sent.event.clone()))
            .collect();
        for (number, event) in due {
            if record(&root, &event).is_err() {
                return;
            }
            sent().waiting.retain(|sent| sent.number != number);
        }
    }
}

/// What a writer to a project's log holds as it writes. Each project has its own: a disk that
/// hangs under one mustn't keep another's prompts from theirs (codex-review on #397).
fn writing(root: &Path) -> std::sync::Arc<std::sync::Mutex<()>> {
    type Held = std::collections::BTreeMap<PathBuf, std::sync::Arc<std::sync::Mutex<()>>>;
    static WRITING: std::sync::Mutex<Held> = std::sync::Mutex::new(Held::new());
    let mut held = WRITING.lock().unwrap_or_else(|e| e.into_inner());
    held.entry(root.to_path_buf()).or_default().clone()
}

/// Whether a prompt sent from here isn't in its project's log yet. Another program may have
/// logged one sent after it by then, so where turns end isn't sure, and none is undone by itself.
pub fn behind(root: &Path) -> bool {
    sent().waiting.iter().any(|sent| sent.root == root)
}

/// Which prompts a history has, as one number: another one changes it, whatever its time, and
/// one that gets from here to the log doesn't. So does one that has only begun: its hook can be
/// killed, and then its agent works with nothing more said of it (codex-review on #398).
pub fn identity(events: &[Event]) -> u64 {
    let mut prompts: Vec<(u64, &str, &str)> = (events.iter())
        .filter_map(|event| match event {
            Event::Prompt {
                at, session, text, ..
            } => Some((*at, session.as_str(), text.as_str())),
            Event::Begins { at, attempt } => Some((*at, "", attempt.as_str())),
            _ => None,
        })
        .collect();
    prompts.sort_unstable();
    let mut hash = std::hash::DefaultHasher::new();
    std::hash::Hash::hash(&prompts, &mut hash);
    std::hash::Hasher::finish(&hash)
}

/// Whether a history's latest prompt went without a checkpoint, or one sent at the same moment.
/// One that began and isn't there may have: its hook was killed, or is at it now.
pub fn latest_unsaved(events: &[Event]) -> bool {
    let prompts = events.iter().filter_map(|event| match event {
        Event::Prompt { at, commit, .. } => Some((*at, commit.is_none())),
        _ => None,
    });
    let mut begun = false;
    for event in events {
        match event {
            Event::Begins { .. } => begun = true,
            // Those from before it are earlier than the latest.
            Event::Prompt { .. } => begun = false,
            _ => {}
        }
    }
    begun || prompts.max().is_some_and(|(_, unsaved)| unsaved)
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

/// What tells whether the history changed, to know when to read it again: when its log did and
/// how long it is, and which prompts wait to be in it.
pub type Changed = (Option<(Option<SystemTime>, u64)>, Vec<u64>);

pub fn changed(root: &Path) -> Changed {
    let waiting = (sent().waiting.iter())
        .filter(|sent| sent.root == root)
        .map(|sent| sent.number)
        .collect();
    let log = fs::metadata(file(root)).ok();
    let written = log.map(|log| (log.modified().ok(), log.len()));
    (written, waiting)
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
    if let Some((log, prompt)) = prompt {
        log_prompt(log, prompt, turn.as_ref());
    }
    turn
}

/// Logs a prompt a hook lets go, stamped now: it's sent as the hook comes back, not as it was
/// asked, and another agent's turn may have begun in between.
pub fn log_sent(log: &Path, mut prompt: Event, turn: Option<&Turn>) {
    if let Event::Prompt { at, .. } = &mut prompt {
        *at = now();
    }
    log_prompt(log, prompt, turn);
}

/// Logs a prompt with the checkpoint its turn began at, or with none.
fn log_prompt(log: &Path, prompt: Event, turn: Option<&Turn>) {
    if let Event::Prompt {
        at,
        session,
        agent,
        text,
        threads,
        attempt,
        ..
    } = prompt
    {
        let event = Event::Prompt {
            at,
            session,
            agent,
            text,
            commit: turn.map(|t| t.commit.clone()),
            threads,
            attempt,
        };
        let _ = record(log, &event);
    }
}

/// What a log, in its own order, says isn't sure of its prompts.
///
/// A hook logs its prompt once it has the checkpoint, so by then another agent can have been sent
/// its own and have written: the checkpoint is from before that, and undoing the turn it began
/// took the other's changes too (codex-review on #398). So the hook logs first that it begins, and
/// what stands between its two lines went by.
#[derive(Default)]
struct Doubts {
    /// Those whose checkpoint another prompt went past.
    crossed: std::collections::HashSet<*const Event>,
    /// Those whose turn may have ended by a prompt that isn't in the log, by when at the latest it
    /// was begun: its hook was killed, and its agent went to work all the same.
    ended: HashMap<*const Event, u64>,
}

impl Doubts {
    fn of(events: &[&Event]) -> Doubts {
        struct Begun {
            at: u64,
            before: Option<*const Event>,
            after: Option<*const Event>,
        }
        let mut doubts = Doubts::default();
        // By the attempt's own name: one session, or none, can have several at once.
        let mut begun: HashMap<&str, Begun> = HashMap::new();
        let mut latest = None;
        for event in events {
            match event {
                Event::Begins { at, attempt } => {
                    let new = Begun {
                        at: *at,
                        before: latest,
                        after: None,
                    };
                    begun.insert(attempt.as_str(), new);
                }
                Event::Prompt { attempt, .. } => {
                    let this = std::ptr::from_ref(*event);
                    if let Some(attempt) = attempt {
                        // With its first line not there, what went by can't be told.
                        let own = begun.remove(attempt.as_str());
                        if own.is_none_or(|own| own.after.is_some()) {
                            doubts.crossed.insert(this);
                        }
                    }
                    for other in begun.values_mut() {
                        other.after.get_or_insert(this);
                    }
                    latest = Some(this);
                }
                _ => {}
            }
        }
        for lost in begun.into_values() {
            for prompt in [lost.before, lost.after].into_iter().flatten() {
                doubts.ended.insert(prompt, lost.at);
            }
        }
        doubts
    }
}

/// The tasks in a log, oldest first. `plan_title` gives a plan's heading, to name a task that
/// began with a plan and has no prompt to be named from.
///
/// Turns are put in order by their times, and a log's lines are in the order they were sent. A
/// clock that was set back, or two prompts whose hooks ended the other way round, has the two
/// differ: then a turn's end can't be told, and it's one that wasn't saved, so it isn't undone by
/// itself. It took the changes of a turn sent after it (codex-review on #397).
pub fn tasks(events: &[Event], plan_title: impl Fn(&str) -> Option<String>) -> Vec<Task> {
    let mut events: Vec<&Event> = events.iter().collect();
    // Which prompt was sent next, by the log, for each.
    let mut sent_next: HashMap<*const Event, Option<&Event>> = HashMap::new();
    let mut next = None;
    for event in events
        .iter()
        .rev()
        .filter(|e| matches!(e, Event::Prompt { .. }))
    {
        sent_next.insert(std::ptr::from_ref(*event), next);
        next = Some(*event);
    }
    let doubts = Doubts::of(&events);
    events.sort_by_key(|e| (e.at(), e.rank()));
    let mut tasks: Vec<Task> = Vec::new();
    // Each session's task in progress, by index into `tasks`.
    let mut current: HashMap<&str, usize> = HashMap::new();
    let mut splits: HashMap<&str, Vec<u64>> = HashMap::new();
    let mut names: HashMap<&str, &str> = HashMap::new();
    // Every turn in the project, as (task, step), to know where each one ended.
    let mut order: Vec<(usize, usize, &Event)> = Vec::new();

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
                attempt: _,
            } => {
                let commit = &commit
                    .clone()
                    .filter(|_| !doubts.crossed.contains(&std::ptr::from_ref(*event)));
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
                if let Some(&(before, step, prompt)) = order.last()
                    && let Step::Turn(previous) = &mut tasks[before].steps[step]
                {
                    let sent = sent_next
                        .get(&std::ptr::from_ref(prompt))
                        .copied()
                        .flatten();
                    let sure = !doubts.ended.contains_key(&std::ptr::from_ref(prompt));
                    if sure && sent.is_some_and(|sent| std::ptr::eq(sent, *event)) {
                        previous.until.clone_from(commit);
                    }
                    previous.ended = Some(*at);
                    previous.threads.1 = Some(*threads);
                }
                order.push((index, tasks[index].steps.len() - 1, *event));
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
                                *slot = (new, 0, slot.2);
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
            // `Doubts` has read them, in the log's order.
            Event::Begins { .. } => {}
        }
    }
    // The last by its time isn't the latest where the log has one sent after it, or may lack one.
    if let Some(&(last, step, prompt)) = order.last()
        && let Step::Turn(turn) = &mut tasks[last].steps[step]
    {
        let prompt = std::ptr::from_ref(prompt);
        let after = sent_next.get(&prompt).copied().flatten().map(Event::at);
        let lost = doubts.ended.get(&prompt).map(|at| turn.at.max(*at));
        turn.ended = after.or(lost);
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

#[cfg(test)]
mod tests {
    use super::*;

    fn asked(session: &str, text: &str) -> Event {
        Event::Prompt {
            at: 0,
            session: session.into(),
            agent: "Claude Code".into(),
            text: text.into(),
            commit: None,
            threads: 0,
            attempt: None,
        }
    }

    /// A line a full disk cut short is all that's lost: the prompt after it is one of its own,
    /// before its log has it and after. Read as part of the torn line it was gone, and the turn
    /// before it passed for the latest again (codex-review on #397).
    #[test]
    fn a_prompt_after_a_torn_line_is_kept() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        say_sent(root, asked("a", "the first"), None).write();
        let mut log = OpenOptions::new().append(true).open(file(root)).unwrap();
        log.write_all(b"{\"kind\":\"prompt\",\"at\":17").unwrap();
        let first = load(root);
        assert_eq!(first.len(), 1);
        let second = say_sent(root, asked("b", "the second"), None);
        let before = load(root);
        assert_eq!(before.len(), 2);
        assert_ne!(identity(&before), identity(&first));
        second.write();
        assert!(sent().waiting.iter().all(|sent| sent.root != root));
        assert_eq!(load(root), before);
        // Whole lines get nothing between them.
        record(root, &before[1]).unwrap();
        let written = fs::read_to_string(file(root)).unwrap();
        assert!(!written.contains("\n\n"), "{written}");
        assert_eq!(written.lines().count(), 4);
    }

    /// A clock set back an hour between two prompts has the later one come first by its time.
    /// Neither is undone by itself then, nor the one before them, whose end by the times would be
    /// after the other's changes: not before the log has it, nor after, nor read again. The next
    /// in order is as ever. And each prompt changes the history's identity (codex-review on #397).
    #[test]
    fn a_turn_whose_order_is_in_doubt_isnt_undone_by_itself() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let turn = |commit: &str| Turn {
            commit: commit.into(),
            number: 1,
            label: String::new(),
        };
        let at_time = |time: u64, text: &str| {
            let mut prompt = asked(text, text);
            if let Event::Prompt { at, commit, .. } = &mut prompt {
                *at = time;
                *commit = Some(format!("c-{text}"));
            }
            prompt
        };
        let can_undo = |events: &[Event]| {
            let tasks = tasks(events, |_| None);
            let mut turns: Vec<_> = tasks.iter().flat_map(Task::turns).collect();
            turns.sort_by_key(|turn| turn.text.clone());
            turns.iter().map(|turn| turn.can_undo()).collect::<Vec<_>>()
        };
        let hour = 3_600_000;
        record(root, &at_time(now() - hour, "1 before")).unwrap();
        record(root, &at_time(now() + hour, "2 ahead")).unwrap();
        assert_eq!(can_undo(&load(root)), [true, true]);
        let began = Began::now(root);
        assert!(!began.crossed());
        let first = identity(&load(root));
        let sent = say_sent(root, asked("3", "3 sent now"), Some(&turn("c-3")));
        assert!(began.crossed());
        assert!(!Began::now(&root.join("other")).crossed());
        let waiting = load(root);
        assert_eq!(can_undo(&waiting), [false, false, false]);
        assert_ne!(identity(&waiting), first);
        sent.write();
        assert_eq!(load(root), waiting);
        assert_eq!(can_undo(&load(root)), [false, false, false]);
        assert_eq!(identity(&load(root)), identity(&waiting));
        // Once the clock is past it, the turns after are in order again.
        record(root, &at_time(now() + 2 * hour, "4 later")).unwrap();
        record(root, &at_time(now() + 3 * hour, "5 last")).unwrap();
        assert_eq!(can_undo(&load(root)), [false, false, false, true, true]);
    }

    /// A prompt whose log can't be written holds back the one sent after it, so the log never has
    /// them the other way round. With the clock set back between them that would agree with their
    /// times, and each turn passed for one it could be undone as (codex-review on #397).
    #[test]
    fn a_prompt_that_cant_be_logged_holds_back_the_next() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let turn = |commit: &str| Turn {
            commit: commit.into(),
            number: 1,
            label: String::new(),
        };
        let ends = |events: &[Event]| {
            let tasks = tasks(events, |_| None);
            let mut turns: Vec<_> = tasks.iter().flat_map(Task::turns).collect();
            turns.sort_by_key(|turn| turn.text.clone());
            turns.iter().map(|turn| turn.can_undo()).collect::<Vec<_>>()
        };
        let texts = |events: &[Event]| -> Vec<String> {
            let text = |event: &Event| match event {
                Event::Prompt { text, .. } => Some(text.clone()),
                _ => None,
            };
            events.iter().filter_map(text).collect()
        };
        say_sent(root, asked("a", "a"), Some(&turn("c-a"))).write();
        assert!(!behind(root));
        // Something stands in the log's place, so nothing can be written.
        let aside = root.join("aside");
        let away = || {
            fs::rename(file(root), &aside).unwrap();
            fs::create_dir(file(root)).unwrap();
        };
        let back = || {
            fs::remove_dir(file(root)).unwrap();
            fs::rename(&aside, file(root)).unwrap();
        };
        let ahead = say_sent(root, asked("b", "b"), Some(&turn("c-b")));
        // Sent by a clock that was an hour ahead, and has been set back.
        for sent in &mut sent().waiting {
            if let Event::Prompt { at, .. } = &mut sent.event
                && sent.number == ahead.0
            {
                *at += 3_600_000;
            }
        }
        away();
        ahead.write();
        let next = say_sent(root, asked("c", "c"), Some(&turn("c-c")));
        back();
        assert!(behind(root));
        assert_eq!(texts(&load(root)), ["a", "b", "c"]);
        assert_eq!(ends(&load(root)), [false, false, false]);
        // The next one's write has the first one written before it.
        next.write();
        assert!(!behind(root));
        assert_eq!(texts(&load(root)), ["a", "b", "c"]);
        assert_eq!(ends(&load(root)), [false, false, false]);
        // Still not to be written, neither is.
        let (one, two) = (
            say_sent(root, asked("d", "d"), None),
            say_sent(root, asked("e", "e"), None),
        );
        away();
        one.write();
        two.write();
        back();
        assert_eq!(fs::read_to_string(file(root)).unwrap().lines().count(), 3);
        assert_eq!(texts(&load(root)), ["a", "b", "c", "d", "e"]);
        assert!(behind(root));
    }

    /// A log that hangs as it's written holds only its own project's prompts: another's are in
    /// theirs at once (codex-review on #397). Here the one is a pipe that's full.
    #[cfg(unix)]
    #[test]
    fn a_log_that_hangs_holds_no_other_projects() {
        use std::io::Read;
        use std::os::unix::ffi::OsStrExt;
        use std::os::unix::fs::OpenOptionsExt;
        use std::time::{Duration, Instant};
        let (hung, works) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        fs::create_dir(hung.path().join(".cellix")).unwrap();
        let pipe = file(hung.path());
        let name = std::ffi::CString::new(pipe.as_os_str().as_bytes()).unwrap();
        // SAFETY: the name ends in a NUL and outlives the call.
        assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);
        let mut full = OpenOptions::new()
            .read(true)
            .write(true)
            .custom_flags(libc::O_NONBLOCK)
            .open(&pipe)
            .unwrap();
        // By ever less, so there's not room for one byte more.
        for size in [4096, 1] {
            while full.write(&vec![b'\n'; size]).is_ok() {}
        }
        let stuck = say_sent(hung.path(), asked("a", "held"), None);
        let stuck = std::thread::spawn(move || stuck.write());
        let began = Instant::now();
        while writing(hung.path()).try_lock().is_ok() {
            assert!(began.elapsed() < Duration::from_secs(30), "never writing");
            std::thread::sleep(Duration::from_millis(5));
        }
        let root = works.path().to_path_buf();
        let (done, written) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            say_sent(&root, asked("b", "goes"), None).write();
            let _ = done.send(());
        });
        let written = written.recv_timeout(Duration::from_secs(10));
        let (held, behind) = (!stuck.is_finished(), behind(hung.path()));
        // Read empty first, whatever came of it, so nothing is left hanging.
        let mut read = [0; 4096];
        while !stuck.is_finished() {
            let _ = full.read(&mut read);
            std::thread::sleep(Duration::from_millis(1));
        }
        stuck.join().unwrap();
        assert!(written.is_ok(), "the other's waited for it");
        assert!(held && behind, "it never hung");
        assert_eq!(load(works.path()).len(), 1);
        assert!(!super::behind(works.path()) && !super::behind(hung.path()));
    }

    /// A prompt another's went past as its checkpoint was taken has none of its own to undo to,
    /// however well that went, and nor does the other's turn end anywhere sure (codex-review on
    /// #398). One nothing went past is as ever, and so is one from before hooks said they begin.
    #[test]
    fn a_checkpoint_another_prompt_went_past_isnt_undone_to() {
        // Older lines, then one alone, then a in the middle of which b goes, then b alone.
        let events = [
            prompt(10, "a", "Older", 0),
            begins(20, "one"),
            told(21, "a", "one"),
            begins(30, "two"),
            begins(31, "three"),
            told(32, "b", "three"),
            told(33, "a", "two"),
            begins(40, "four"),
            told(41, "b", "four"),
        ];
        assert_eq!(can_undo(&events), [true, true, false, false, true]);
        // One whose first line isn't there.
        assert_eq!(can_undo(&[told(10, "a", "one")]), [false]);
    }

    /// Several at once under one session, or none, are told apart, also by the lines as they're
    /// read again: a third one's beginning, whose hook died, had the first pass for one that
    /// nothing went past (codex-review on #398).
    #[test]
    fn prompts_of_one_session_at_once_arent_mixed_up() {
        for session in ["s", ""] {
            let events = [
                begins(10, "a"),
                begins(11, "b"),
                told(12, session, "b"),
                begins(13, "c"),
                told(14, session, "a"),
            ];
            assert_eq!(can_undo(&events), [false, false], "{session:?}");
            let dir = tempfile::tempdir().unwrap();
            for event in &events {
                record(dir.path(), event).unwrap();
            }
            let read = load(dir.path());
            assert_eq!(read, events);
            assert_eq!(can_undo(&read), [false, false], "{session:?}, read again");
        }
    }

    /// A hook that was killed logged only that it began, and its agent went to work all the same,
    /// in the turn before it or the next one. Neither is undone by itself; those after are.
    #[test]
    fn a_prompt_whose_hook_was_killed_leaves_no_turn_around_it_sure() {
        let mut events = vec![
            begins(10, "one"),
            told(11, "a", "one"),
            begins(20, "two"),
            told(21, "a", "two"),
        ];
        assert_eq!(can_undo(&events), [true, true]);
        assert!(!latest_unsaved(&events));
        let before = identity(&events);
        events.push(begins(30, "killed"));
        assert!(latest_unsaved(&events) && identity(&events) != before);
        assert_eq!(can_undo(&events), [true, false]);
        events.extend([begins(40, "three"), told(41, "b", "three")]);
        assert!(!latest_unsaved(&events));
        assert_eq!(can_undo(&events), [true, false, false]);
        events.extend([begins(50, "four"), told(51, "b", "four")]);
        assert_eq!(can_undo(&events), [true, false, false, true]);
    }

    fn begins(at: u64, attempt: &str) -> Event {
        Event::Begins {
            at,
            attempt: attempt.into(),
        }
    }

    /// The prompt of the hook that began as `name`, with its checkpoint.
    fn told(at: u64, session: &str, name: &str) -> Event {
        let mut event = prompt(at, session, name, 0);
        if let Event::Prompt { attempt, .. } = &mut event {
            *attempt = Some(name.into());
        }
        event
    }

    fn can_undo(events: &[Event]) -> Vec<bool> {
        let tasks = tasks(events, |_| None);
        let mut turns: Vec<_> = tasks.iter().flat_map(Task::turns).collect();
        turns.sort_by_key(|turn| turn.at);
        turns.iter().map(|turn| turn.can_undo()).collect()
    }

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
            attempt: None,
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
            attempt: None,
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
                attempt: None,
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
                attempt: None,
            },
            Event::Prompt {
                at,
                session: "a".into(),
                agent: "Claude Code".into(),
                text: String::new(),
                commit: None,
                threads: 0,
                attempt: None,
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
                attempt: None,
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
            attempt: None,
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

    /// The lines a later version adds go after what a person's own file has, whose every byte
    /// stays, text or not; one that's a link or not a file is left alone (codex-review).
    #[test]
    fn a_persons_ignore_file_keeps_every_byte() {
        let dir = tempfile::tempdir().unwrap();
        let ignore = dir.path().join(".gitignore");
        for (theirs, start) in [
            (&b"mine/\xff\xfe\r\nthreads.json"[..], &b"\n"[..]),
            (b"a\n", b""),
        ] {
            fs::write(&ignore, theirs).unwrap();
            ignore_own_files(dir.path()).unwrap();
            let now = fs::read(&ignore).unwrap();
            let added = now.strip_prefix(theirs).expect("every byte that was there");
            let added = added.strip_prefix(start).unwrap();
            let added = std::str::from_utf8(added).unwrap();
            assert!(added.lines().any(|l| l == "tasks.jsonl"), "{added}");
            let had = theirs.ends_with(b"threads.json");
            assert_eq!(added.lines().any(|l| l == "threads.json"), !had);
            ignore_own_files(dir.path()).unwrap();
            assert_eq!(fs::read(&ignore).unwrap(), now, "added once");
        }
        fs::remove_file(&ignore).unwrap();
        fs::create_dir(&ignore).unwrap();
        ignore_own_files(dir.path()).unwrap();
        assert_eq!(fs::read_dir(&ignore).unwrap().count(), 0);
    }

    #[test]
    #[cfg(unix)]
    fn an_ignore_file_that_cant_be_read_is_left_alone() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let ignore = dir.path().join(".gitignore");
        fs::write(&ignore, "mine\n").unwrap();
        // Writable and not readable, which was taken for empty and written over.
        fs::set_permissions(&ignore, fs::Permissions::from_mode(0o200)).unwrap();
        ignore_own_files(dir.path()).unwrap();
        fs::set_permissions(&ignore, fs::Permissions::from_mode(0o600)).unwrap();
        // Root reads it all the same, and then adds to it.
        assert!(fs::read_to_string(&ignore).unwrap().starts_with("mine\n"));

        fs::remove_file(&ignore).unwrap();
        let elsewhere = dir.path().join("elsewhere");
        std::os::unix::fs::symlink(&elsewhere, &ignore).unwrap();
        ignore_own_files(dir.path()).unwrap();
        assert!(!elsewhere.exists(), "written through a link");
        fs::write(&elsewhere, "theirs\n").unwrap();
        ignore_own_files(dir.path()).unwrap();
        assert_eq!(fs::read_to_string(&elsewhere).unwrap(), "theirs\n");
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
