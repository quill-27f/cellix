//! Compass: where each of the person's projects stands, read from what a project already
//! keeps (its commits and tags, changelog, decision, progress and status files, to-dos, and a
//! research project's runs and paper), with the reasons agents add in `.cellix/compass.jsonl`.
//! Every source is optional, and one that can't be read costs only itself. Nothing guessed is
//! shown as fact: what an agent wrote waits, unconfirmed, for the person's yes. Numbers come
//! only from results files. Times are milliseconds since the epoch, as in the to-dos.
//!
//! `read` is a plain function, for a background thread; `Cache` keeps a read until the
//! project's HEAD, its refs or one of the files read changes.

pub mod architecture;
pub mod brief;
pub mod runtime;
pub mod scoreboard;

use std::collections::{BTreeMap, HashMap};
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use serde::{Deserialize, Serialize};

use crate::git::git;
use crate::todos;

/// The log of what agents and the person said, one event a line, under the project.
pub const LOG: &str = ".cellix/compass.jsonl";
/// The person's own name, as a note's `by`.
pub const YOU: &str = "you";
/// The key in Cellix's settings file that holds what's tracked and when it was last looked at.
pub const SETTINGS_KEY: &str = "compass";
/// A day, in milliseconds.
pub const DAY: u64 = 86_400_000;
/// A project with commits this recent is moving.
pub const MOVING_DAYS: u64 = 3;
/// A release this close to the last commit still says where the project stands.
const RECENT_RELEASE_DAYS: u64 = 7;
/// Longest words kept from a note or a file's paragraph.
const TEXT_LENGTH: usize = 2000;
/// The most commits read: enough for years of a busy project, and a bound on a huge one.
const MOST_COMMITS: &str = "--max-count=20000";

const CHANGELOGS: [&str; 2] = ["CHANGELOG.md", "docs/CHANGELOG.md"];
const DECISIONS: [&str; 2] = ["docs/DECISIONS.md", "DECISIONS.md"];
const PROGRESS: [&str; 2] = ["docs/PROGRESS.md", "PROGRESS.md"];
const STATUS: [&str; 2] = ["docs/STATUS.md", "STATUS.md"];
const PLANS: [&str; 7] = [
    "docs/PLAN.md",
    "PLAN.md",
    "docs/ROADMAP.md",
    "ROADMAP.md",
    "docs/DESIGN.md",
    "DESIGN.md",
    "docs/PRODUCT-PLAN.md",
];
const RUNS: &str = "runs";
/// A run's history, one sample a line, which a trainer appends as it goes:
/// `{"step": 40, "metrics": {"val/loss": 0.31}}`.
pub const HISTORY: &str = "history.jsonl";
/// The most history lines read from one run, and the most of its bytes: a long run's tail
/// is read in, and the rest left, so a page of charts stays light.
pub const MOST_HISTORY_LINES: usize = 20_000;
pub const MOST_HISTORY_BYTES: u64 = 4 * 1024 * 1024;
const REFERENCE: &str = "runs/reference.json";
const PAPER: &str = "paper";

// ---------------------------------------------------------------------------------------
// What's tracked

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

/// Machine-wide, in Cellix's settings file under `compass`: the projects tracked, and when the
/// person last looked at each (folder → time).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Tracking {
    pub tracked: Vec<Tracked>,
    pub seen: BTreeMap<String, u64>,
}

/// Cellix's own settings file, `~/.config/cellix/settings.json`.
pub fn settings_file() -> Option<PathBuf> {
    let home = PathBuf::from(std::env::var_os("HOME")?);
    Some(home.join(".config/cellix/settings.json"))
}

impl Tracking {
    /// What a settings file says. Nothing tracked when it, or its `compass` key, can't be read.
    pub fn from_settings(file: &Path) -> Self {
        let Ok(text) = fs::read_to_string(file) else {
            return Self::default();
        };
        let Ok(serde_json::Value::Object(mut all)) = serde_json::from_str(&text) else {
            return Self::default();
        };
        all.remove(SETTINGS_KEY)
            .and_then(|value| serde_json::from_value(value).ok())
            .unwrap_or_default()
    }

    /// The person's own, from their settings file.
    pub fn load() -> Self {
        settings_file().map_or_else(Self::default, |file| Self::from_settings(&file))
    }

    /// The tracked project `folder` is, or is inside.
    pub fn find(&self, folder: &Path) -> Option<&Tracked> {
        self.tracked
            .iter()
            .filter(|t| folder.starts_with(&t.folder))
            .max_by_key(|t| t.folder.components().count())
    }

    /// Tracks a folder, or changes how it's tracked.
    pub fn track(&mut self, tracked: Tracked) {
        match self.tracked.iter_mut().find(|t| t.folder == tracked.folder) {
            Some(known) => *known = tracked,
            None => self.tracked.push(tracked),
        }
    }

    /// Stops tracking a folder, and forgets when it was looked at. False if it wasn't tracked.
    pub fn untrack(&mut self, folder: &Path) -> bool {
        let before = self.tracked.len();
        self.tracked.retain(|t| t.folder != folder);
        self.seen.remove(&key(folder));
        self.tracked.len() != before
    }

    /// The person looked at a project.
    pub fn look(&mut self, folder: &Path, at: u64) {
        self.seen.insert(key(folder), at);
    }

    /// When the person last looked at a project.
    pub fn seen(&self, folder: &Path) -> Option<u64> {
        self.seen.get(&key(folder)).copied()
    }
}

fn key(folder: &Path) -> String {
    folder.display().to_string()
}

fn is_false(value: &bool) -> bool {
    !*value
}

// ---------------------------------------------------------------------------------------
// The log: what agents and the person said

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

    fn event(self) -> EventKind {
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

/// One line of the log. `kind` is a note's kind, or `confirm`, `dismiss` or `edit`, which
/// name the note they're about by its `id`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Line {
    pub kind: String,
    pub at: u64,
    pub id: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub title: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub why: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub by: String,
    #[serde(default, skip_serializing_if = "is_false")]
    pub confirmed: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<String>,
    /// Where it was found: a commit, or a file with its line.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    /// The catch-up that wrote it, by its id: an agent reading the project's history.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub catch_up: Option<String>,
    /// Where a note was taken from as the person decided, rather than written by an agent:
    /// `plan` (a plan they approved) or `answer` (their answer to an agent's question).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub captured: Option<String>,
    /// The agent session a captured note came from: the edits and commits that session
    /// makes after it are linked to it (`link` lines).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
}

/// A `link` line's `title`: what it ties a note to, a file the work changed (its path from
/// the project's folder, in `from`) or a commit (its short hash).
pub const LINK: &str = "link";
pub const LINK_FILE: &str = "file";
pub const LINK_COMMIT: &str = "commit";
/// The most files and commits a note is linked to.
pub const LINKS_MOST: usize = 40;

/// A note after the log is replayed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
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

/// The log's path under a project.
pub fn log_file(root: &Path) -> PathBuf {
    root.join(LOG)
}

/// Adds a line to the project's log, in one short append, as the to-dos do.
pub fn record(root: &Path, line: &Line) -> io::Result<()> {
    let path = log_file(root);
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder)?;
        crate::tasks::ignore_own_files(folder)?;
    }
    let mut text = serde_json::to_string(line)?;
    text.push('\n');
    OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)?
        .write_all(text.as_bytes())
}

/// Every line of the log, in the order written; one that can't be read is skipped alone.
pub fn load(root: &Path) -> Vec<Line> {
    fs::read(log_file(root))
        .unwrap_or_default()
        .split(|byte| *byte == b'\n')
        .filter_map(|line| serde_json::from_slice(line).ok())
        .collect()
}

/// The notes a run of lines leaves, in the order written: dismissed ones gone, confirmed and
/// edited ones as they now are.
pub fn replay(lines: &[Line]) -> Vec<Note> {
    let mut notes: Vec<Note> = Vec::new();
    for line in lines {
        let at = notes.iter().position(|note| note.id == line.id);
        match (line.kind.as_str(), at) {
            ("confirm", Some(at)) => notes[at].confirmed = true,
            ("dismiss", Some(at)) => {
                notes.remove(at);
            }
            (LINK, Some(at)) => {
                let note = &mut notes[at];
                let list = match line.title.as_str() {
                    LINK_FILE => &mut note.files,
                    LINK_COMMIT => &mut note.commits,
                    _ => continue,
                };
                if let Some(to) = &line.from
                    && !list.contains(to)
                    && list.len() < LINKS_MOST
                {
                    list.push(to.clone());
                }
            }
            ("edit", Some(at)) => {
                if !line.title.is_empty() {
                    notes[at].title = line.title.clone();
                }
                if !line.why.is_empty() {
                    notes[at].why = line.why.clone();
                }
            }
            (kind, None) => {
                let Some(kind) = NoteKind::parse(kind) else {
                    continue;
                };
                notes.push(Note {
                    id: line.id.clone(),
                    kind,
                    at: line.at,
                    title: line.title.clone(),
                    why: line.why.clone(),
                    by: if line.by.is_empty() {
                        YOU.to_string()
                    } else {
                        line.by.clone()
                    },
                    confirmed: line.confirmed,
                    before: line.before.clone(),
                    after: line.after.clone(),
                    from: line.from.clone(),
                    catch_up: line.catch_up.clone(),
                    captured: line.captured.clone(),
                    session: line.session.clone(),
                    files: Vec::new(),
                    commits: Vec::new(),
                });
            }
            _ => {}
        }
    }
    notes
}

/// The project's notes.
pub fn notes(root: &Path) -> Vec<Note> {
    replay(&load(root))
}

/// What a new note says.
#[derive(Clone, Debug, Default)]
pub struct NewNote {
    pub title: String,
    pub why: String,
    pub by: String,
    pub before: Option<String>,
    pub after: Option<String>,
    /// When it happened, where that was before now: a note found in the project's history.
    pub at: Option<u64>,
    /// Where it was found: a commit, or a file with its line.
    pub from: Option<String>,
    /// The catch-up writing it.
    pub catch_up: Option<String>,
    /// `plan` or `answer`: taken as the person decided, not written by an agent.
    pub captured: Option<String>,
    /// The agent session it was captured in.
    pub session: Option<String>,
}

/// Writes a note, and returns its id. The person's own is confirmed as written; an agent's
/// waits for the person.
pub fn note(root: &Path, kind: NoteKind, new: NewNote) -> io::Result<String> {
    let id = todos::mint_id();
    let by = if new.by.trim().is_empty() {
        YOU.to_string()
    } else {
        new.by.trim().to_string()
    };
    record(
        root,
        &Line {
            kind: kind.name().to_string(),
            at: new.at.unwrap_or_else(todos::now),
            id: id.clone(),
            title: clip(new.title.trim()),
            why: clip(new.why.trim()),
            confirmed: by == YOU,
            by,
            before: new.before.map(|text| clip(text.trim())),
            after: new.after.map(|text| clip(text.trim())),
            from: (new.from.as_deref().map(str::trim))
                .filter(|text| !text.is_empty())
                .map(clip),
            catch_up: (new.catch_up.as_deref().map(str::trim))
                .filter(|id| !id.is_empty())
                .map(str::to_string),
            captured: new.captured.filter(|c| !c.is_empty()),
            session: new.session.filter(|s| !s.is_empty()),
        },
    )?;
    Ok(id)
}

/// The newest note captured in an agent's `session` that's still there (not dismissed):
/// what the session's later edits and commits are linked to.
pub fn captured_in<'a>(notes: &'a [Note], session: &str) -> Option<&'a Note> {
    notes
        .iter()
        .rev()
        .find(|note| note.captured.is_some() && note.session.as_deref() == Some(session))
}

/// Links a note to a file the work changed (`LINK_FILE`, its path from the project's
/// folder) or a commit (`LINK_COMMIT`, its short hash), once each and up to `LINKS_MOST`.
/// True when a line was written.
pub fn link(root: &Path, note: &Note, what: &str, to: &str) -> io::Result<bool> {
    let list = match what {
        LINK_FILE => &note.files,
        LINK_COMMIT => &note.commits,
        _ => return Ok(false),
    };
    let to = to.trim();
    if to.is_empty() || list.iter().any(|l| l == to) || list.len() >= LINKS_MOST {
        return Ok(false);
    }
    record(
        root,
        &Line {
            kind: LINK.into(),
            at: todos::now(),
            id: note.id.clone(),
            title: what.into(),
            from: Some(to.to_string()),
            ..Line::default()
        },
    )?;
    Ok(true)
}

/// The notes linked to a file, by its path from the project's folder: the decisions behind
/// why it is as it is, newest first.
pub fn why(root: &Path, file: &str) -> Vec<Note> {
    let mut found: Vec<Note> = notes(root)
        .into_iter()
        .filter(|note| note.files.iter().any(|f| f == file))
        .collect();
    found.reverse();
    found
}

/// The note `key` names: its id, or a prefix of one that names no other.
pub fn find_note<'a>(notes: &'a [Note], key: &str) -> Option<&'a Note> {
    if let Some(note) = notes.iter().find(|note| note.id == key) {
        return Some(note);
    }
    let mut found = notes.iter().filter(|note| note.id.starts_with(key));
    match (found.next(), found.next()) {
        (Some(note), None) if !key.is_empty() => Some(note),
        _ => None,
    }
}

fn answer(root: &Path, key: &str, kind: &str, title: &str, why: &str) -> io::Result<String> {
    let notes = notes(root);
    let Some(note) = find_note(&notes, key) else {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            format!("no note matches {key:?}"),
        ));
    };
    record(
        root,
        &Line {
            kind: kind.to_string(),
            at: todos::now(),
            id: note.id.clone(),
            title: clip(title.trim()),
            why: clip(why.trim()),
            by: YOU.to_string(),
            ..Line::default()
        },
    )?;
    Ok(note.id.clone())
}

/// The person's yes to a note. Returns the note's whole id.
pub fn confirm(root: &Path, key: &str) -> io::Result<String> {
    answer(root, key, "confirm", "", "")
}

/// The person's no: the note is gone from what Compass shows.
pub fn dismiss(root: &Path, key: &str) -> io::Result<String> {
    answer(root, key, "dismiss", "", "")
}

/// The person's own words for a note, its sentence or its reason; an empty one stays.
pub fn edit(root: &Path, key: &str, title: &str, why: &str) -> io::Result<String> {
    answer(root, key, "edit", title, why)
}

/// The person's yes or no to many notes at once, in one append: the ids answered.
pub fn answer_all(root: &Path, ids: &[String], yes: bool) -> io::Result<Vec<String>> {
    let notes = notes(root);
    let at = todos::now();
    let mut text = String::new();
    let mut done = Vec::new();
    for id in ids {
        let Some(note) = notes.iter().find(|n| n.id == *id) else {
            continue;
        };
        let line = Line {
            kind: if yes { "confirm" } else { "dismiss" }.to_string(),
            at,
            id: note.id.clone(),
            by: YOU.to_string(),
            ..Line::default()
        };
        text.push_str(&serde_json::to_string(&line)?);
        text.push('\n');
        done.push(note.id.clone());
    }
    if text.is_empty() {
        return Ok(done);
    }
    let path = log_file(root);
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder)?;
        crate::tasks::ignore_own_files(folder)?;
    }
    OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)?
        .write_all(text.as_bytes())?;
    Ok(done)
}

// ---------------------------------------------------------------------------------------
// Catching up: an agent reading a project's history for the reasons nobody recorded

/// The variable an agent started for a catch-up has, naming it: each note it writes carries
/// it, so the person can review them together.
pub const CATCH_UP_VAR: &str = "CELLIX_COMPASS_CATCH_UP";
/// A project with this many commits, or a decision or plan file, has history worth reading.
pub const CATCH_UP_WORTH: usize = 30;

/// How a catch-up ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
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
    fn name(self) -> &'static str {
        match self {
            Self::Finished => "finished",
            Self::Failed => "failed",
            Self::Stopped => "stopped",
        }
    }

    fn parse(name: &str) -> Option<Self> {
        [Self::Finished, Self::Failed, Self::Stopped]
            .into_iter()
            .find(|end| end.name() == name)
    }
}

/// One catch-up, as the log keeps it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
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
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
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

/// Notes that a catch-up started, by the agent `by`, reached by the name `member` among the
/// agents in its window (kept as the line's title): its id.
pub fn start_catch_up(root: &Path, by: &str, member: &str) -> io::Result<String> {
    let id = todos::mint_id();
    record(
        root,
        &Line {
            kind: "catch_up".to_string(),
            at: todos::now(),
            id: id.clone(),
            title: member.to_string(),
            by: by.to_string(),
            ..Line::default()
        },
    )?;
    Ok(id)
}

/// Notes the name catch-up `id`'s agent is reached by now, where its start asked again under
/// another: the one it asked for was taken. Its line again, with the same id.
pub fn rename_catch_up(root: &Path, id: &str, by: &str, member: &str) -> io::Result<()> {
    record(
        root,
        &Line {
            kind: "catch_up".to_string(),
            at: todos::now(),
            id: id.to_string(),
            title: member.to_string(),
            by: by.to_string(),
            ..Line::default()
        },
    )
}

/// Notes how a catch-up ended, with what went wrong where it didn't finish.
pub fn end_catch_up(root: &Path, id: &str, end: CatchUpEnd, detail: &str) -> io::Result<()> {
    record(
        root,
        &Line {
            kind: "catch_up_end".to_string(),
            at: todos::now(),
            id: id.to_string(),
            title: end.name().to_string(),
            why: clip(detail.trim()),
            ..Line::default()
        },
    )
}

/// The person's "not now" to catching up: the offer stays away until a catch-up runs.
pub fn catch_up_later(root: &Path) -> io::Result<()> {
    record(
        root,
        &Line {
            kind: "catch_up_later".to_string(),
            at: todos::now(),
            ..Line::default()
        },
    )
}

/// The catch-ups a log has, with the notes each wrote and those still waiting.
pub fn catch_ups(lines: &[Line], notes: &[Note]) -> CatchUps {
    let mut found = CatchUps::default();
    for line in lines {
        match line.kind.as_str() {
            // Its line again: the name it's reached by, asked for again under another.
            "catch_up" if found.runs.iter().any(|r| r.id == line.id) => {
                if let Some(run) = found.runs.iter_mut().find(|r| r.id == line.id) {
                    run.member = line.title.clone();
                }
            }
            "catch_up" => found.runs.push(CatchUp {
                id: line.id.clone(),
                at: line.at,
                by: line.by.clone(),
                member: line.title.clone(),
                end: None,
                ended: None,
                detail: String::new(),
                left: 0,
                waiting: 0,
            }),
            "catch_up_end" => {
                if let Some(run) = found.runs.iter_mut().find(|r| r.id == line.id) {
                    run.end = CatchUpEnd::parse(&line.title);
                    run.ended = Some(line.at);
                    run.detail = line.why.clone();
                }
            }
            "catch_up_later" => found.later = Some(line.at),
            kind if NoteKind::parse(kind).is_some() => {
                let id = line.catch_up.as_deref();
                if let Some(run) = found.runs.iter_mut().find(|r| Some(r.id.as_str()) == id) {
                    run.left += 1;
                }
            }
            _ => {}
        }
    }
    for run in &mut found.runs {
        run.waiting = notes
            .iter()
            .filter(|n| !n.confirmed && n.catch_up.as_deref() == Some(run.id.as_str()))
            .count();
    }
    found
}

/// What the sidebar and the bar say of a catch-up's notes waiting: one thing to do.
pub fn review_title(waiting: usize) -> String {
    if waiting == 1 {
        "A note from the catch-up waits for you".to_string()
    } else {
        format!("{waiting} notes from the catch-up wait for you")
    }
}

/// Counts again what each catch-up has waiting from the project's events, and the one need
/// each with any waiting stands for, after notes were answered: a catch-up's notes wait as
/// one thing to review, not one each.
pub fn recount_catch_ups(project: &mut Project) {
    for run in &mut project.catch_ups.runs {
        run.waiting = project
            .events
            .iter()
            .filter(|e| !e.confirmed && e.catch_up.as_deref() == Some(run.id.as_str()))
            .count();
    }
    let mut waiting: BTreeMap<String, (usize, u64)> = BTreeMap::new();
    for event in project.events.iter().filter(|e| !e.confirmed) {
        if let Some(id) = &event.catch_up {
            let entry = waiting.entry(id.clone()).or_insert((0, event.at));
            entry.0 += 1;
            entry.1 = entry.1.max(event.at);
        }
    }
    project
        .needs_you
        .retain(|need| need.kind != NeedKind::Review || waiting.contains_key(&need.id));
    for (id, (n, at)) in waiting {
        let started = project.catch_ups.runs.iter().find(|r| r.id == id);
        let at = started.map_or(at, |run| run.at);
        match project
            .needs_you
            .iter_mut()
            .find(|need| need.kind == NeedKind::Review && need.id == id)
        {
            Some(need) => need.title = review_title(n),
            None => project.needs_you.push(Need {
                kind: NeedKind::Review,
                title: review_title(n),
                id: id.clone(),
                at,
                source: Source::new(SourceKind::Note, format!("{LOG} catch-up {id}")),
            }),
        }
    }
    project.needs_you.sort_by_key(|need| need.at);
    if !project.stands_read {
        project.where_it_stands = recorded_summary(project);
    }
}

/// When `text` says: a date, `yyyy-mm-dd`, at its noon, or a commit, at its time, with its
/// short hash. None where it's neither.
pub fn when_of(root: &Path, text: &str) -> Option<(u64, Option<String>)> {
    let text = text.trim();
    if let Some(day) = whole_date(text) {
        return Some((day_ms(day) + DAY / 2, None));
    }
    if text.is_empty() || text.starts_with('-') {
        return None;
    }
    let commit = format!("{text}^{{commit}}");
    let out = git(root, &["show", "-s", "--format=%ct %h", &commit, "--"])?;
    let mut words = out.split_whitespace();
    let seconds: u64 = words.next()?.parse().ok()?;
    let hash = words.next().map(str::to_string);
    Some((seconds * 1000, hash))
}

fn clip(text: &str) -> String {
    match text.char_indices().nth(TEXT_LENGTH) {
        Some((at, _)) => format!("{}…", &text[..at]),
        None => text.to_string(),
    }
}

// ---------------------------------------------------------------------------------------
// The read model

/// Where a project is, in a word.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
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
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize)]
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
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize)]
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
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Source {
    pub kind: SourceKind,
    pub reference: String,
}

impl Source {
    fn new(kind: SourceKind, reference: impl Into<String>) -> Self {
        Self {
            kind,
            reference: reference.into(),
        }
    }
}

/// One thing that happened, in time.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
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
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub commits: Vec<String>,
}

impl Event {
    fn read(kind: EventKind, at: u64, title: String, plain: String, source: Source) -> Self {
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
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum NeedKind {
    /// A decision the decision file has open.
    Decide,
    /// An agent's note, for a yes or a no.
    Confirm,
    /// A catch-up's notes, reviewed together: the need's id is the catch-up's.
    Review,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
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
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Release {
    pub version: String,
    pub at: u64,
    /// The changelog section's first paragraph, plain; empty without one.
    pub summary: String,
    pub commit: Option<String>,
    pub tag: Option<String>,
}

/// Commits on one day, the committer's date in the local zone.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Day {
    /// `yyyy-mm-dd`.
    pub date: String,
    pub commits: u32,
}

/// A local branch not merged into the current HEAD: a path tried beside the main one.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct SidePath {
    pub name: String,
    pub at: u64,
    pub subject: String,
}

/// The workspace's to-dos, counted.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct TodoCount {
    pub open: usize,
    pub urgent: usize,
}

/// A decision from the decision file.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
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

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize)]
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
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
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
    fn parse(word: &str) -> Option<Self> {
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
#[derive(Clone, Debug, PartialEq, Serialize)]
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
    #[serde(skip_serializing_if = "is_false")]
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
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SectionState {
    Written,
    /// It has a TODO, or under `DRAFT_WORDS` words.
    Draft,
    NotStarted,
}

/// A section of the manuscript.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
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

/// Under this many words, a section is a draft.
pub const DRAFT_WORDS: usize = 150;

impl Section {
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
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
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

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Research {
    pub runs: Vec<Run>,
    pub reference: Vec<Reference>,
    /// Every metric a row has, the reference file's in its order first, then the runs'.
    pub columns: Vec<String>,
    pub manuscript: Vec<Section>,
    pub figures: Vec<PaperFigure>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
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

/// Project requirements read from a validated, saved harness proposal.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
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

pub type RuntimeReader = fn(&Path, &io::Result<crate::harness::Proposal>) -> Option<HarnessReport>;

fn harness_report(root: &Path, runtime: RuntimeReader) -> Option<HarnessReport> {
    let draft = crate::harness::read_file(&crate::harness::path(root));
    if let Some(report) = runtime(root, &draft) {
        return Some(report);
    }
    match draft {
        Ok(proposal) => Some(HarnessReport::Proposed {
            objective: proposal.contract.objective,
            modules: proposal
                .contract
                .modules
                .into_iter()
                .map(|m| m.id)
                .collect(),
            acceptance_criteria: proposal.contract.acceptance_criteria,
            required_gates: proposal.contract.required_gates,
        }),
        Err(error) if error.kind() == io::ErrorKind::NotFound => None,
        Err(_) => Some(HarnessReport::Unavailable),
    }
}

/// A signature for the saved proposal itself, including replacement by a symlink.
pub fn harness_stamp(root: &Path) -> Option<(SystemTime, u64)> {
    let meta = fs::symlink_metadata(crate::harness::path(root)).ok()?;
    Some((meta.modified().ok()?, meta.len()))
}

/// One project, as Compass reads it.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Project {
    pub root: PathBuf,
    pub name: String,
    pub kind: Kind,
    pub status: Status,
    /// One plain sentence.
    pub where_it_stands: String,
    /// Whether where it stands was read from a release, the progress file or a commit. If not,
    /// decisions, notes and runs supply the summary, refreshed as notes are answered.
    #[serde(skip)]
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
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub brief_states: BTreeMap<String, crate::brief_actions::State>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub brief_synthesis: Option<crate::brief_synthesis::Saved>,
    /// Questions asked of Compass, newest first, each with its answer once one is kept.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub asked: Vec<crate::compass_ask::Asked>,
    pub flags: Vec<Flag>,
    pub research: Option<Research>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub harness: Option<HarnessReport>,
    #[serde(skip)]
    pub engineering: brief::Engineering,
    /// Agents' readings of its history, and whether one is worth offering.
    pub catch_ups: CatchUps,
    /// Every commit's time, newest first, for `since`.
    #[serde(skip)]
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

/// One commit, as the log gives it.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Commit {
    hash: String,
    at: u64,
    /// The committer's date in the local zone, `yyyy-mm-dd`.
    day: String,
    parents: usize,
    subject: String,
}

/// What's read from git that only a new HEAD changes: the slow part, kept by `Cache`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct History {
    head: Option<String>,
    commits: Vec<Commit>,
    /// Decision id → when its heading first appeared.
    decided: HashMap<String, u64>,
    /// The decision file this was read for.
    decisions_file: Option<String>,
}

impl History {
    fn read(root: &Path, head: Option<String>, decisions_file: Option<&str>) -> Self {
        let Some(head) = head else {
            return Self::default();
        };
        let format = "--format=%H%x1f%ct%x1f%cd%x1f%P%x1f%s";
        let log = git(
            root,
            &[
                "log",
                format,
                "--date=format-local:%Y-%m-%d",
                MOST_COMMITS,
                &head,
            ],
        )
        .unwrap_or_default();
        let commits = log.lines().filter_map(parse_commit).collect();
        let decided = decisions_file.map_or_else(HashMap::new, |file| first_seen(root, file));
        Self {
            head: Some(head),
            commits,
            decided,
            decisions_file: decisions_file.map(str::to_string),
        }
    }
}

fn parse_commit(line: &str) -> Option<Commit> {
    let mut fields = line.split('\x1f');
    let hash = fields.next()?.to_string();
    let at = fields.next()?.parse::<u64>().ok()? * 1000;
    let day = fields.next()?.to_string();
    let parents = fields.next()?.split_whitespace().count();
    let subject = fields.next().unwrap_or("").to_string();
    Some(Commit {
        hash,
        at,
        day,
        parents,
        subject,
    })
}

/// When each decision heading first appeared in the file, from one pass over its history.
fn first_seen(root: &Path, file: &str) -> HashMap<String, u64> {
    let mut seen = HashMap::new();
    let Some(patches) = git(
        root,
        &[
            "log",
            "--reverse",
            "--format=%x1e%ct",
            "--unified=0",
            "--no-color",
            "--no-ext-diff",
            "-p",
            MOST_COMMITS,
            "--",
            file,
        ],
    ) else {
        return seen;
    };
    let mut at = 0;
    for line in patches.lines() {
        if let Some(time) = line.strip_prefix('\x1e') {
            at = time.trim().parse::<u64>().unwrap_or(0) * 1000;
        } else if let Some(added) = line.strip_prefix('+')
            && let Some(heading) = parse_decision_heading(added)
        {
            seen.entry(heading.0).or_insert(at);
        }
    }
    seen
}

/// `### D4 Title [status]` → (`D4`, title, status).
fn parse_decision_heading(line: &str) -> Option<(String, String, String)> {
    let rest = line.strip_prefix("### ")?.trim();
    let (id, rest) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
    let number = id.strip_prefix('D')?;
    if number.is_empty() || !number.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let rest = rest.trim();
    let (title, status) = match rest.rfind('[') {
        Some(open) if rest.ends_with(']') => (
            rest[..open].trim(),
            rest[open + 1..rest.len() - 1].trim().to_string(),
        ),
        _ => (rest, String::new()),
    };
    Some((id.to_string(), title.to_string(), status))
}

/// A status word that leaves a decision for the person.
fn is_open(status: &str) -> bool {
    let status = status.to_ascii_lowercase();
    status.starts_with("open")
        || matches!(
            status.as_str(),
            "pending" | "proposed" | "unresolved" | "undecided" | "question" | "needs you"
        )
}

/// Reads one project. Everything optional; nothing written anywhere.
pub fn read(tracked: &Tracked, now: u64) -> Project {
    read_with_runtime(tracked, now, |_, _| None)
}

pub fn read_with_runtime(tracked: &Tracked, now: u64, runtime: RuntimeReader) -> Project {
    let head = head(&tracked.folder);
    let decisions_file = first_file(&tracked.folder, &DECISIONS);
    let history = History::read(&tracked.folder, head, decisions_file);
    build(tracked, now, &history, runtime)
}

fn head(root: &Path) -> Option<String> {
    git(root, &["rev-parse", "--verify", "-q", "HEAD"]).map(|text| text.trim().to_string())
}

fn first_file(root: &Path, names: &[&'static str]) -> Option<&'static str> {
    names.iter().copied().find(|name| root.join(name).is_file())
}

fn read_first(root: &Path, names: &[&'static str]) -> Option<(&'static str, String)> {
    let name = first_file(root, names)?;
    Some((name, fs::read_to_string(root.join(name)).ok()?))
}

fn modified(path: &Path) -> Option<u64> {
    let time = fs::metadata(path).ok()?.modified().ok()?;
    let since = time.duration_since(SystemTime::UNIX_EPOCH).ok()?;
    u64::try_from(since.as_millis()).ok()
}

fn build(tracked: &Tracked, now: u64, history: &History, runtime: RuntimeReader) -> Project {
    let root = &tracked.folder;
    let name = root.file_name().map_or_else(
        || root.display().to_string(),
        |n| n.to_string_lossy().into(),
    );
    let mut events = Vec::new();
    let mut flags = Vec::new();
    let last = history.commits.first();
    let last_commit = last.map(|c| c.at);

    // Releases: commits, tags and the changelog, by version.
    let changelog = read_first(root, &CHANGELOGS);
    let releases = releases(root, history, changelog.as_ref().map(|(_, t)| t.as_str()));
    for release in &releases {
        let source = match (&release.commit, &release.tag) {
            (Some(hash), _) => Source::new(SourceKind::Commit, hash.clone()),
            (None, Some(tag)) => Source::new(SourceKind::Tag, tag.clone()),
            (None, None) => Source::new(
                SourceKind::Changelog,
                format!(
                    "{} [{}]",
                    changelog.as_ref().map_or("CHANGELOG.md", |(n, _)| n),
                    release.version
                ),
            ),
        };
        events.push(Event::read(
            EventKind::Release,
            release.at,
            format!("Released {}.", release.version),
            release.summary.clone(),
            source,
        ));
    }

    // Milestones: merges that say so.
    for commit in &history.commits {
        if commit.parents > 1
            && commit.subject.starts_with("Merge")
            && commit.subject.to_ascii_lowercase().contains("milestone")
        {
            events.push(Event::read(
                EventKind::Milestone,
                commit.at,
                format!("Merged {}.", merged_name(&commit.subject)),
                String::new(),
                Source::new(SourceKind::Commit, commit.hash.clone()),
            ));
        }
    }

    // Activity.
    let mut by_day: BTreeMap<&str, u32> = BTreeMap::new();
    for commit in &history.commits {
        *by_day.entry(commit.day.as_str()).or_default() += 1;
    }
    let activity_by_day = by_day
        .into_iter()
        .map(|(date, commits)| Day {
            date: date.to_string(),
            commits,
        })
        .collect();

    // Decisions.
    let mut decisions = Vec::new();
    match read_first(root, &DECISIONS) {
        Some((file, text)) => {
            let fallback = modified(&root.join(file)).unwrap_or(now);
            decisions = parse_decisions(&text, |id| {
                history.decided.get(id).copied().unwrap_or(fallback)
            });
            for decision in &decisions {
                let title = if decision.open {
                    format!("Open question: {}", sentence(&decision.title))
                } else {
                    format!("Decided: {}", sentence(&decision.title))
                };
                events.push(Event::read(
                    EventKind::Decision,
                    decision.at,
                    title,
                    decision.plain.clone(),
                    Source::new(SourceKind::Decisions, format!("{file} {}", decision.id)),
                ));
            }
        }
        None => flags.push(Flag {
            kind: FlagKind::NoDecisions,
            plain: "No decision file found, so the only decisions here are the ones noted."
                .to_string(),
            source: Source::new(SourceKind::Decisions, DECISIONS.join(" or ")),
        }),
    }
    if first_file(root, &PLANS).is_none() {
        flags.push(Flag {
            kind: FlagKind::NoPlan,
            plain: "No plan file found, so there's nothing to measure progress against."
                .to_string(),
            source: Source::new(SourceKind::Plan, PLANS.join(" or ")),
        });
    }

    // Progress.
    let mut latest_progress: Option<(u64, String)> = None;
    if let Some((file, text)) = read_first(root, &PROGRESS) {
        for (title, at) in parse_progress(&text) {
            if latest_progress.as_ref().is_none_or(|(when, _)| at >= *when) {
                latest_progress = Some((at, title.clone()));
            }
            events.push(Event::read(
                EventKind::Progress,
                at,
                sentence(&title),
                String::new(),
                Source::new(SourceKind::Progress, format!("{file} {title}")),
            ));
        }
    }

    // The status page.
    if let (Some((file, text)), Some(last)) = (read_first(root, &STATUS), last)
        && let Some(updated) = status_date(&text)
        && let Some(worked) = day_number(&last.day)
    {
        let behind = worked - updated;
        if behind > 0 {
            let days = if behind == 1 {
                "a day".to_string()
            } else {
                format!("{behind} days")
            };
            flags.push(Flag {
                kind: FlagKind::StatusBehind,
                plain: format!("The status page is {days} behind the work."),
                source: Source::new(SourceKind::Status, file),
            });
        }
    }

    // Notes. A catch-up's that wait are one thing to review, counted after.
    let mut needs = Vec::new();
    let lines = load(root);
    let notes = replay(&lines);
    let mut catch_ups = catch_ups(&lines, &notes);
    catch_ups.worth = history.commits.len() >= CATCH_UP_WORTH
        || first_file(root, &DECISIONS).is_some()
        || first_file(root, &PLANS).is_some();
    for note in notes {
        if !note.confirmed && note.catch_up.is_none() {
            needs.push(Need {
                kind: NeedKind::Confirm,
                title: format!(
                    "{} noted, for your yes: {}",
                    note.by,
                    lower_first(&sentence(&note.title))
                ),
                id: note.id.clone(),
                at: note.at,
                source: Source::new(SourceKind::Note, note.id.clone()),
            });
        }
        events.push(Event {
            kind: note.kind.event(),
            at: note.at,
            title: note_title(note.kind, &note.title),
            plain: String::new(),
            why: note.why.clone(),
            by: note.by.clone(),
            confirmed: note.confirmed,
            id: note.id.clone(),
            before: note.before.clone(),
            after: note.after.clone(),
            source: Source::new(SourceKind::Note, note.id),
            from: note.from,
            catch_up: note.catch_up,
            captured: note.captured,
            files: note.files,
            commits: note.commits,
        });
    }
    for decision in decisions.iter().filter(|d| d.open) {
        needs.push(Need {
            kind: NeedKind::Decide,
            title: format!("Decide: {}", sentence(&decision.title)),
            id: decision.id.clone(),
            at: decision.at,
            source: Source::new(
                SourceKind::Decisions,
                format!(
                    "{} {}",
                    first_file(root, &DECISIONS).unwrap_or(""),
                    decision.id
                ),
            ),
        });
    }
    needs.sort_by_key(|need| need.at);

    // To-dos.
    let items = todos::list(root);
    let mut count = TodoCount::default();
    for item in &items {
        if todos::effective(item, &items) != todos::State::Done {
            count.open += 1;
            if item.priority == todos::Priority::Urgent {
                count.urgent += 1;
            }
        }
    }

    let side_paths = side_paths(root, history.head.is_some());
    let mut research = (tracked.kind == Kind::Research).then(|| research(root));
    if let Some(research) = &mut research {
        // An agent's note that the paper no longer matches the work: on the section it
        // names, else on the paper as a whole, until the person answers it.
        for event in events
            .iter()
            .filter(|e| e.kind == EventKind::Paper && !e.confirmed)
        {
            let said = format!("{} {}", event.title, event.why).to_lowercase();
            let mut named = false;
            for section in &mut research.manuscript {
                if !section.title.is_empty() && said.contains(&section.title.to_lowercase()) {
                    section.out_of_date = true;
                    named = true;
                }
            }
            if !named {
                research.out_of_date.push(event.title.clone());
            }
        }
        let finished = research
            .runs
            .iter()
            .filter(|run| run.completed())
            .map(|run| run.at)
            .max();
        let written = paper_files(root)
            .iter()
            .filter_map(|file| modified(file))
            .max();
        if let (Some(finished), Some(written)) = (finished, written)
            && finished > written
        {
            research
                .out_of_date
                .push("A run finished after the paper last changed.".to_string());
            flags.push(Flag {
                kind: FlagKind::PaperBehindRuns,
                plain: "A run finished after the paper last changed.".to_string(),
                source: Source::new(SourceKind::Results, RUNS),
            });
        }
    }

    events.sort_by_key(|event| event.at);
    let read_stands = where_it_stands(&releases, latest_progress, last);
    let harness = harness_report(root, runtime);
    let mut brief_states = crate::brief_actions::project_states(&lines, &items);
    if let Some(HarnessReport::Approved { runtime, .. }) = &harness {
        for (id, state) in &runtime.recommendation_states {
            if let Some(current) = brief_states.get_mut(id) {
                // A receipt on reopened or removed work is historical. Keep the
                // current work state until validation closes the task again.
                if *current != crate::brief_actions::State::Blocked
                    && (*state != crate::brief_actions::State::Accepted
                        || *current == crate::brief_actions::State::AwaitingValidation)
                {
                    *current = *state;
                }
            }
        }
    }
    let mut project = Project {
        root: root.clone(),
        name,
        kind: tracked.kind,
        status: Status::Quiet { days: 0 },
        stands_read: read_stands.is_some(),
        where_it_stands: read_stands.unwrap_or_default(),
        needs_you: needs,
        events,
        releases,
        decisions,
        last_commit,
        activity_by_day,
        side_paths,
        todos: count,
        brief_states,
        brief_synthesis: None,
        asked: crate::compass_ask::asked(&lines),
        flags,
        harness,
        engineering: brief::engineering(root),
        research,
        catch_ups,
        commit_times: history.commits.iter().map(|c| c.at).collect(),
    };
    recount_catch_ups(&mut project);
    project.status = status_of(tracked.finished, &project.needs_you, last_commit, now);
    project.brief_synthesis = crate::brief_synthesis::latest(&lines, &project);
    project
}

/// Finished when the person said; needs you while anything waits on them; else moving or
/// quiet by the last commit.
pub fn status_of(finished: bool, needs: &[Need], last_commit: Option<u64>, now: u64) -> Status {
    if finished {
        Status::Finished
    } else if !needs.is_empty() {
        Status::NeedsYou
    } else {
        match last_commit {
            Some(at) if now.saturating_sub(at) < MOVING_DAYS * DAY => Status::Moving,
            Some(at) => Status::Quiet {
                days: now.saturating_sub(at) / DAY,
            },
            None => Status::Quiet { days: 0 },
        }
    }
}

/// The latest release's summary while the work hasn't gone far past it, else the latest
/// progress entry, else the last commit's subject: one sentence. None with none of them, for
/// the recorded notes or experiments to supply the summary.
fn where_it_stands(
    releases: &[Release],
    progress: Option<(u64, String)>,
    last: Option<&Commit>,
) -> Option<String> {
    if let Some(release) = releases.last()
        && last.is_none_or(|c| c.at.saturating_sub(release.at) <= RECENT_RELEASE_DAYS * DAY)
    {
        return Some(if release.summary.is_empty() {
            format!("Released {}.", release.version)
        } else {
            format!(
                "Released {}: {}",
                release.version,
                lower_first(&sentence(&release.summary))
            )
        });
    }
    // A heading or a subject written as commit shorthand ("Docs(reviews): C106f — (A) …")
    // isn't where a project stands: the recorded notes and runs say it instead.
    if let Some((_, title)) = progress
        && brief::readable(&title)
    {
        return Some(sentence(&title));
    }
    last.map(|commit| sentence(&without_ids(&commit.subject)))
        .filter(|subject| brief::readable(subject))
}

/// Where a project with no release, progress or commit to read stands, by what's recorded in
/// it, the takeaway first: what waits for the person's yes ("21 decisions and changes from the
/// catch-up wait for your yes."), then the latest decision or change, then recorded runs.
fn recorded_summary(project: &Project) -> String {
    let events = &project.events;
    let waiting: Vec<&Event> = events.iter().filter(|e| !e.confirmed).collect();
    if !waiting.is_empty() {
        let n = waiting.len();
        let what = if waiting.iter().all(|e| e.kind.is_change()) {
            if n == 1 {
                "decision or change"
            } else {
                "decisions and changes"
            }
        } else if n == 1 {
            "note"
        } else {
            "notes"
        };
        let from = if waiting.iter().all(|e| e.catch_up.is_some()) {
            " from the catch-up"
        } else {
            ""
        };
        let verb = if n == 1 { "waits" } else { "wait" };
        return format!("{n} {what}{from} {verb} for your yes.");
    }
    if let Some(event) = events
        .iter()
        .filter(|e| e.kind.is_change())
        .max_by_key(|e| e.at)
    {
        return sentence(&event.title);
    }
    if let Some(research) = &project.research
        && !research.runs.is_empty()
    {
        let n = research.runs.len();
        let runs = if n == 1 { "run" } else { "runs" };
        let done = research.runs.iter().filter(|run| run.completed()).count();
        return format!("{n} {runs} recorded, {done} completed.");
    }
    match &project.harness {
        Some(HarnessReport::Approved { runtime, .. }) => {
            if let Some(outcome) = runtime.recent_outcomes.first() {
                format!(
                    "Recorded acceptance for “{}”.",
                    outcome.title.trim_end_matches('.')
                )
            } else if let Some(event) = runtime.recent_coordination.last() {
                format!("{}.", event.change)
            } else {
                "Harness approved. No outcome accepted yet.".into()
            }
        }
        Some(HarnessReport::ApprovalUnavailable) => {
            "Harness approval could not be verified.".into()
        }
        Some(HarnessReport::Proposed { .. }) => "Proposal saved. No progress recorded yet.".into(),
        _ => {
            if let Some(research) = &project.research
                && !research.architecture.is_empty()
            {
                let sources = research
                    .architecture
                    .iter()
                    .map(|figure| figure.source.as_str())
                    .collect::<Vec<_>>();
                return format!("Model architecture declared in {}.", sources.join(" and "));
            }
            project.engineering.scope.as_ref().map_or_else(
                || "Nothing recorded yet.".to_string(),
                |(_, scope)| scope.clone(),
            )
        }
    }
}

/// A commit's subject without the identifiers it ends with, which belong to the evidence:
/// "Native phone apps first (D31, D14)" and "More ad formats, D39" are the words before them.
fn without_ids(subject: &str) -> String {
    let mut text = subject.trim();
    loop {
        let before = text;
        if let Some(inside) = text.strip_suffix(')')
            && let Some(open) = inside.rfind('(')
            && is_id_list(&inside[open + 1..])
        {
            text = inside[..open].trim_end();
        }
        if let Some(at) = text.rfind([',', ';', ':', '-', '\u{2013}', '\u{2014}'])
            && is_id_list(&text[at + 1..])
        {
            text = text[..at].trim_end();
        }
        if text == before {
            break;
        }
    }
    if text.is_empty() {
        subject.trim().to_string()
    } else {
        text.to_string()
    }
}

/// Words that are only identifiers: `D14`, `M8.5`, `#12`, by commas or spaces.
fn is_id_list(text: &str) -> bool {
    let mut any = false;
    for word in text.split([',', ' ']).filter(|w| !w.is_empty()) {
        if !is_id(word) {
            return false;
        }
        any = true;
    }
    any
}

/// `D14`, `M8.5`, `ADR12` or `#12`: a few capitals or a hash, then a number.
fn is_id(word: &str) -> bool {
    let digits = match word.strip_prefix('#') {
        Some(rest) => rest,
        None => {
            let letters = word.bytes().take_while(u8::is_ascii_uppercase).count();
            if !(1..=3).contains(&letters) {
                return false;
            }
            &word[letters..]
        }
    };
    !digits.is_empty()
        && digits.as_bytes()[0].is_ascii_digit()
        && digits.bytes().all(|b| b.is_ascii_digit() || b == b'.')
        && !digits.ends_with('.')
}

fn releases(root: &Path, history: &History, changelog: Option<&str>) -> Vec<Release> {
    fn entry<'a>(
        all: &'a mut BTreeMap<String, Release>,
        version: &str,
        at: u64,
    ) -> &'a mut Release {
        all.entry(version.to_string()).or_insert_with(|| Release {
            version: version.to_string(),
            at,
            summary: String::new(),
            commit: None,
            tag: None,
        })
    }
    let mut by_version: BTreeMap<String, Release> = BTreeMap::new();
    if let Some(text) = changelog {
        for (version, at, summary) in parse_changelog(text) {
            entry(&mut by_version, &version, at.unwrap_or(0)).summary = summary;
        }
    }
    let tags = if history.head.is_some() {
        git(
            root,
            &[
                "for-each-ref",
                "--format=%(refname:short)%1f%(creatordate:unix)",
                "refs/tags/v*",
            ],
        )
        .unwrap_or_default()
    } else {
        String::new()
    };
    for line in tags.lines() {
        let Some((tag, at)) = line.split_once('\x1f') else {
            continue;
        };
        let version = tag.trim_start_matches('v');
        if !is_version(version) {
            continue;
        }
        let at = at.trim().parse::<u64>().unwrap_or(0) * 1000;
        let release = entry(&mut by_version, version, at);
        release.tag = Some(tag.to_string());
        if release.commit.is_none() {
            release.at = at;
        }
    }
    // Oldest first, so a version released twice keeps its first commit.
    for commit in history.commits.iter().rev() {
        if let Some(version) = release_version(&commit.subject) {
            let release = entry(&mut by_version, version, commit.at);
            if release.commit.is_none() {
                release.commit = Some(commit.hash.clone());
                release.at = commit.at;
            }
        }
    }
    let mut all: Vec<Release> = by_version.into_values().collect();
    all.sort_by_key(|release| release.at);
    all
}

/// `Release 0.23.0` or `Release v1.2.3 …` → the version.
fn release_version(subject: &str) -> Option<&str> {
    let rest = subject.strip_prefix("Release ")?;
    let rest = rest.strip_prefix('v').unwrap_or(rest);
    let version = rest.split_whitespace().next()?;
    let version = version.trim_end_matches([':', ',', '.']);
    is_version(version).then_some(version)
}

/// `x.y.z`, with anything after a `-` or `+`.
fn is_version(text: &str) -> bool {
    let core = text.split(['-', '+']).next().unwrap_or("");
    let parts: Vec<&str> = core.split('.').collect();
    parts.len() == 3
        && parts
            .iter()
            .all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()))
}

/// Each `## [x.y.z] - date` section: its version, date, and first paragraph, plain.
fn parse_changelog(text: &str) -> Vec<(String, Option<u64>, String)> {
    let mut sections = Vec::new();
    let mut lines = text.lines().peekable();
    while let Some(line) = lines.next() {
        let Some(heading) = line.strip_prefix("## ") else {
            continue;
        };
        let heading = heading.trim();
        let version = heading
            .trim_start_matches('[')
            .split([']', ' '])
            .next()
            .unwrap_or("")
            .trim_start_matches('v');
        if !is_version(version) {
            continue;
        }
        let at = find_date(heading).map(day_ms);
        let mut paragraph = Vec::new();
        while let Some(next) = lines.peek() {
            if next.starts_with("## ") {
                break;
            }
            let next = lines.next().unwrap_or("").trim();
            if next.starts_with('#') || next.starts_with("- ") || next.starts_with("* ") {
                if paragraph.is_empty() {
                    continue;
                }
                break;
            }
            if next.is_empty() {
                if paragraph.is_empty() {
                    continue;
                }
                break;
            }
            paragraph.push(next);
        }
        sections.push((version.to_string(), at, plain(&paragraph.join(" "))));
    }
    sections
}

/// Each decision heading, with the first paragraph under it.
fn parse_decisions(text: &str, at: impl Fn(&str) -> u64) -> Vec<Decision> {
    let mut decisions: Vec<Decision> = Vec::new();
    let mut paragraph: Option<Vec<&str>> = None;
    let finish = |decisions: &mut Vec<Decision>, paragraph: &mut Option<Vec<&str>>| {
        if let (Some(lines), Some(last)) = (paragraph.take(), decisions.last_mut()) {
            last.plain = plain(&lines.join(" "));
        }
    };
    for line in text.lines() {
        if let Some((id, title, status)) = parse_decision_heading(line) {
            finish(&mut decisions, &mut paragraph);
            decisions.push(Decision {
                at: at(&id),
                id,
                title,
                open: is_open(&status),
                status,
                plain: String::new(),
            });
            paragraph = Some(Vec::new());
            continue;
        }
        if line.starts_with('#') {
            finish(&mut decisions, &mut paragraph);
            continue;
        }
        if let Some(lines) = paragraph.as_mut() {
            let line = line.trim();
            if line.is_empty() {
                if !lines.is_empty() {
                    finish(&mut decisions, &mut paragraph);
                }
            } else {
                lines.push(line);
            }
        }
    }
    finish(&mut decisions, &mut paragraph);
    decisions
}

/// `## Title (yyyy-mm-dd)` and `## yyyy-mm-dd: Title` headings: title and day.
fn parse_progress(text: &str) -> Vec<(String, u64)> {
    let mut entries = Vec::new();
    for line in text.lines() {
        let Some(heading) = line.strip_prefix("## ") else {
            continue;
        };
        let heading = heading.trim();
        if let Some(open) = heading.rfind('(')
            && heading.ends_with(')')
            && let Some(day) = whole_date(&heading[open + 1..heading.len() - 1])
        {
            entries.push((heading[..open].trim().to_string(), day_ms(day)));
        } else if let Some(day) = heading.get(..10).and_then(whole_date) {
            let title = heading[10..].trim_start_matches([':', ' ', '-', '—', '–']);
            entries.push((title.trim().to_string(), day_ms(day)));
        }
    }
    entries
}

/// The date on a status page's "Last updated" line, as a day number.
fn status_date(text: &str) -> Option<i64> {
    text.lines()
        .find(|line| line.to_ascii_lowercase().contains("last updated"))
        .and_then(find_date)
}

/// `Merge branch 'milestone-3-review'` → `milestone 3 review`.
fn merged_name(subject: &str) -> String {
    let name = subject
        .split('\'')
        .nth(1)
        .or_else(|| {
            subject
                .split(" from ")
                .nth(1)
                .and_then(|from| from.split_whitespace().next())
                .map(|from| from.rsplit('/').next().unwrap_or(from))
        })
        .unwrap_or(subject);
    name.replace(['-', '_'], " ")
}

fn side_paths(root: &Path, repository: bool) -> Vec<SidePath> {
    if !repository {
        return Vec::new();
    }
    let listed = git(
        root,
        &[
            "for-each-ref",
            "--no-merged=HEAD",
            "--sort=-committerdate",
            "--format=%(refname:short)%1f%(committerdate:unix)%1f%(subject)",
            "refs/heads",
        ],
    )
    .unwrap_or_default();
    listed
        .lines()
        .filter_map(|line| {
            let mut fields = line.split('\x1f');
            Some(SidePath {
                name: fields.next()?.to_string(),
                at: fields.next()?.trim().parse::<u64>().ok()? * 1000,
                subject: fields.next().unwrap_or("").to_string(),
            })
        })
        .collect()
}

// ---------------------------------------------------------------------------------------
// Research

/// The most runs read, and the largest results file: enough for a study, a bound on a sweep.
const MOST_RUNS: usize = 200;
pub const MOST_RESULTS_BYTES: u64 = 1_000_000;
/// Numbers in a results file that say where a run is, not how it did.
const NOT_METRICS: [&str; 10] = [
    "progress", "started", "finished", "start", "end", "epoch", "epochs", "step", "steps", "seed",
];

fn research(root: &Path) -> Research {
    let mut folders: Vec<PathBuf> = fs::read_dir(root.join(RUNS))
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.is_dir())
        .collect();
    folders.sort();
    let mut runs = Vec::new();
    let mut texts: Vec<String> = Vec::new();
    for folder in folders {
        if runs.len() >= MOST_RUNS {
            break;
        }
        let file = folder.join("results.json");
        let Ok(meta) = fs::metadata(&file) else {
            continue;
        };
        if meta.len() > MOST_RESULTS_BYTES {
            continue;
        }
        let Ok(text) = fs::read_to_string(&file) else {
            continue;
        };
        let Ok(serde_json::Value::Object(fields)) = serde_json::from_str(&text) else {
            continue;
        };
        let name = folder
            .file_name()
            .map_or_else(String::new, |n| n.to_string_lossy().into());
        let path = file
            .strip_prefix(root)
            .unwrap_or(&file)
            .display()
            .to_string();
        let named_config = fields
            .get("config_file")
            .and_then(|v| v.as_str())
            .filter(|n| !n.is_empty() && !n.contains(['/', '\\']) && !n.starts_with('.'))
            .map(str::to_string);
        let mut run = parse_run(fields, name, path, modified(&file).unwrap_or(0));
        let config = folder.join(named_config.as_deref().unwrap_or("config.json"));
        if config.is_file() {
            run.config = Some(
                config
                    .strip_prefix(root)
                    .unwrap_or(&config)
                    .display()
                    .to_string(),
            );
        }
        runs.push(run);
        texts.push(text);
    }
    let reference_text = fs::read(root.join(REFERENCE))
        .ok()
        .filter(|bytes| bytes.len() as u64 <= MOST_RESULTS_BYTES)
        .and_then(|bytes| String::from_utf8(bytes).ok())
        .unwrap_or_default();
    let reference = serde_json::from_str(&reference_text)
        .ok()
        .map(parse_reference)
        .unwrap_or_default();
    // The columns: as the reference file has them, then as each run adds more.
    let mut columns: Vec<String> = Vec::new();
    let mut add = |names: Vec<&String>, text: &str| {
        let mut names: Vec<&String> = names
            .into_iter()
            .filter(|name| !columns.contains(name))
            .collect();
        names.sort_by_key(|name| text.find(&format!("\"{name}\"")).unwrap_or(usize::MAX));
        for name in names {
            if !columns.contains(name) {
                columns.push(name.clone());
            }
        }
    };
    for row in &reference {
        add(row.metrics.keys().collect(), &reference_text);
    }
    for (run, text) in runs.iter().zip(&texts) {
        add(run.metrics.keys().collect(), text);
    }
    let lines = paper_lines(root);
    let paper = lines.first().map(|(file, ..)| {
        file.strip_prefix(root)
            .unwrap_or(file)
            .display()
            .to_string()
    });
    let mut live = scoreboard::read_live(root);
    for run in &mut runs {
        run.live = live.remove(&run.folder);
    }
    let mut research = Research {
        runs,
        reference,
        columns,
        manuscript: manuscript(root, &lines),
        figures: figures(root, &lines),
        architecture: architecture::read(root),
        paper,
        out_of_date: Vec::new(),
        plan: scoreboard::read_plan(root),
        scoreboard: scoreboard::Scoreboard::default(),
        paper_check: None,
        scout: scoreboard::read_scout(root),
        ledger: Vec::new(),
    };
    research.weigh();
    research
}

impl Research {
    /// Works out the scoreboard, the paper check, the scout's numbers and the ledger from
    /// what was read.
    pub fn weigh(&mut self) {
        let checked = self.scout.as_ref().and_then(|s| s.checked);
        self.scoreboard = scoreboard::scoreboard(self, &self.plan, checked);
        self.paper_check = scoreboard::paper_check(self, &self.plan, &self.scoreboard);
        if let Some(mut scout) = self.scout.take() {
            scoreboard::weigh(&mut scout, self, &self.scoreboard);
            self.scout = Some(scout);
        }
        self.ledger = scoreboard::ledger(self, self.scout.as_ref());
    }
}

/// Files underlying an operator-reviewed experiment. The result uses the same
/// reader as Compass charts. Filenames are relative to its run directory.
pub struct RunEvidence {
    pub config: String,
    pub trace: String,
}

pub fn executed_run_record(path: &str, bytes: &[u8]) -> Option<RunEvidence> {
    let parts: Vec<_> = path.split('/').collect();
    let ["runs", folder, "results.json"] = parts.as_slice() else {
        return None;
    };
    if folder.is_empty() || folder.starts_with('.') || bytes.len() as u64 > MOST_RESULTS_BYTES {
        return None;
    }
    let fields: serde_json::Map<String, serde_json::Value> = serde_json::from_slice(bytes).ok()?;
    // Relative filenames keep references with their experiment when moved.
    let reference = |key: &str, fallback: &str| {
        let name = match fields.get(key) {
            Some(v) => v.as_str()?,
            None => fallback,
        };
        (!name.is_empty()
            && name.len() <= 256
            && !name.starts_with('.')
            && !name.contains(['/', '\\'])
            && !name.chars().any(char::is_control)
            && name != "results.json")
            .then(|| format!("runs/{folder}/{name}"))
    };
    let config = reference("config_file", "config.json")?;
    let trace = reference("execution_log", "history.jsonl")?;
    if config == trace {
        return None;
    }
    let run = parse_run(fields, (*folder).into(), path.into(), 0);
    let known = |text: &Option<String>| text.as_ref().is_some_and(|s| !s.trim().is_empty());
    (run.completed()
        && !run.status_inferred
        && known(&run.dataset)
        && known(&run.evaluation_protocol)
        && (!run.metrics.is_empty() || !run.note.trim().is_empty()))
    .then_some(RunEvidence { config, trace })
}

/// Apply the chart reader's history semantics to bytes already opened within the
/// workspace. Other explicitly linked execution logs are read by the operator.
pub fn recorded_trace(path: &str, bytes: &[u8]) -> bool {
    if path.ends_with("/history.jsonl") {
        return String::from_utf8_lossy(bytes).lines().any(|line| {
            serde_json::from_str::<serde_json::Value>(line)
                .ok()
                .is_some_and(|value| {
                    history_step(&value)
                        .is_some_and(|(_, metrics)| metrics.values().any(|n| n.as_f64().is_some()))
                })
        });
    }
    !bytes.is_empty() && bytes.iter().any(|b| !b.is_ascii_whitespace())
}

/// A run from its results file, taking what's there in the shapes people write: its metrics
/// under `metrics` (or `results`), or as numbers at the top, as the first runs had them.
fn parse_run(
    fields: serde_json::Map<String, serde_json::Value>,
    folder: String,
    file: String,
    at: u64,
) -> Run {
    use serde_json::Value;
    let mut run = Run {
        name: folder.clone(),
        evaluation_protocol: None,
        role: None,
        primary_metric: None,
        primary_metric_ci: None,
        status_inferred: false,
        folder,
        file,
        dataset: None,
        status: None,
        progress: None,
        metrics: BTreeMap::new(),
        started: None,
        finished: None,
        note: String::new(),
        at,
        seed: None,
        idea: None,
        hypothesis: None,
        outcome: None,
        outcome_why: None,
        ablation: None,
        config: None,
        commit: None,
        command: None,
        live: None,
    };
    let mut method = None;
    let mut has_status = false;
    for (key, value) in fields {
        match (key.to_ascii_lowercase().as_str(), value) {
            ("method", Value::String(name)) => method = Some(name),
            ("name", Value::String(name)) => run.name = name,
            ("dataset", Value::String(name)) => run.dataset = Some(name),
            ("evaluation_protocol" | "protocol", Value::String(value)) => {
                run.evaluation_protocol = Some(value)
            }
            ("role", Value::String(value)) => run.role = Some(value),
            ("seed", Value::Number(n)) => run.seed = Some(n.to_string()),
            ("seed", Value::String(s)) => run.seed = Some(s),
            ("idea", Value::String(s)) => run.idea = Some(s),
            ("hypothesis", Value::String(s)) => run.hypothesis = Some(clip(&s)),
            ("outcome", Value::String(s)) => run.outcome = Some(s),
            ("outcome_why", Value::String(s)) => run.outcome_why = Some(clip(&s)),
            ("ablation", Value::String(s)) => run.ablation = Some(s),
            ("commit", Value::String(s)) => run.commit = Some(s),
            ("command", Value::String(s)) => run.command = Some(clip(&s)),
            ("primary_metric", Value::String(value)) => run.primary_metric = Some(value),
            ("primary_metric_ci", value) => {
                run.primary_metric_ci = serde_json::from_value(value).ok()
            }
            ("status" | "state", value) => {
                has_status |= !value.is_null();
                if let Some(word) = value.as_str() {
                    run.status = RunStatus::parse(word);
                }
            }
            ("progress", Value::Number(n)) => {
                run.progress = n
                    .as_f64()
                    .map(|p| if p > 1.0 { p / 100.0 } else { p }.clamp(0.0, 1.0));
            }
            ("started" | "start", value) => run.started = time_of(&value),
            ("finished" | "end" | "ended", value) => run.finished = time_of(&value),
            ("note" | "notes", Value::String(words)) => run.note = clip(&words),
            ("metrics" | "results", Value::Object(metrics)) => {
                for (name, value) in metrics {
                    if let Some(n) = value.as_f64() {
                        run.metrics.insert(name, n);
                    }
                }
            }
            (lower, Value::Number(n)) if !NOT_METRICS.contains(&lower) => {
                if let Some(n) = n.as_f64() {
                    run.metrics.insert(key, n);
                }
            }
            _ => {}
        }
    }
    if let Some(method) = method {
        run.name = method;
    }
    if !has_status {
        run.status_inferred = run.finished.is_some() || run.progress.is_some();
        run.status = if run.finished.is_some() {
            Some(RunStatus::Finished)
        } else if run.progress.is_some() {
            Some(RunStatus::Running)
        } else {
            None
        };
    }
    run
}

/// A time as a results file gives it: seconds or milliseconds since the epoch, or a date,
/// with or without its time of day.
fn time_of(value: &serde_json::Value) -> Option<u64> {
    match value {
        serde_json::Value::Number(n) => {
            let n = n.as_f64()?;
            (n > 0.0).then_some(if n < 1e11 { n * 1000.0 } else { n } as u64)
        }
        serde_json::Value::String(text) => {
            let day = whole_date(text.get(..10)?)?;
            let mut at = day_ms(day);
            let clock = text.get(11..16).unwrap_or("");
            if let Some((hours, minutes)) = clock.split_once(':')
                && let (Ok(h), Ok(m)) = (hours.parse::<u64>(), minutes.parse::<u64>())
            {
                at += (h * 60 + m) * 60_000;
            }
            Some(at)
        }
        _ => None,
    }
}

/// A paper's date: a year alone stands at its first day.
fn year_or_time(value: &serde_json::Value) -> Option<u64> {
    let year = match value {
        serde_json::Value::Number(n) => n.as_u64().filter(|y| (1900..3000).contains(y)),
        serde_json::Value::String(t) if t.len() == 4 => t.parse().ok(),
        _ => None,
    };
    match year {
        Some(year) => whole_date(&format!("{year}-01-01")).map(day_ms),
        None => time_of(value),
    }
}

/// The published rows, from a list of them or an object holding the list under `rows`; each
/// named by `name` or `method`, its source as `source` or `from`, its metrics as `metrics`
/// or as numbers beside its name.
fn parse_reference(value: serde_json::Value) -> Vec<Reference> {
    use serde_json::Value;
    let rows = match value {
        Value::Array(rows) => rows,
        Value::Object(mut fields) => match ["rows", "reference", "references", "papers"]
            .iter()
            .find_map(|key| fields.remove(*key))
        {
            Some(Value::Array(rows)) => rows,
            _ => Vec::new(),
        },
        _ => Vec::new(),
    };
    let mut found = Vec::new();
    for row in rows {
        let Value::Object(fields) = row else {
            continue;
        };
        let mut reference = Reference {
            name: String::new(),
            source: String::new(),
            evaluation_protocol: None,
            dataset: None,
            metrics: BTreeMap::new(),
            kind: scoreboard::ReferenceKind::Published,
            date: None,
            added: None,
            link: None,
        };
        for (key, value) in fields {
            match (key.to_ascii_lowercase().as_str(), value) {
                ("name" | "method" | "model", Value::String(name)) => reference.name = name,
                ("source" | "from" | "citation" | "paper", Value::String(words)) => {
                    reference.source = words;
                }
                ("dataset", Value::String(name)) => reference.dataset = Some(name),
                ("evaluation_protocol" | "protocol", Value::String(value)) => {
                    reference.evaluation_protocol = Some(value)
                }
                ("kind" | "role", Value::String(word)) => {
                    if let Some(kind) = scoreboard::ReferenceKind::parse(&word) {
                        reference.kind = kind;
                    }
                }
                ("production", Value::Bool(true)) => {
                    reference.kind = scoreboard::ReferenceKind::Production
                }
                ("date" | "published" | "year" | "measured", value) => {
                    reference.date = year_or_time(&value)
                }
                ("added", value) => reference.added = time_of(&value),
                ("link" | "url" | "arxiv" | "doi", Value::String(words)) => {
                    reference.link = Some(words)
                }
                ("metrics" | "results", Value::Object(metrics)) => {
                    for (name, value) in metrics {
                        if let Some(n) = value.as_f64() {
                            reference.metrics.insert(name, n);
                        }
                    }
                }
                (_, Value::Number(n)) => {
                    if let Some(n) = n.as_f64() {
                        reference.metrics.insert(key, n);
                    }
                }
                _ => {}
            }
        }
        if !reference.name.is_empty() {
            found.push(reference);
        }
    }
    found
}

/// The paper's lines, each with its file and its line number there: `paper/main.tex` with
/// what `\input` and `\include` bring in, where they bring it, else every `paper/*.tex` in
/// turn.
fn paper_lines(root: &Path) -> Vec<(PathBuf, usize, String)> {
    let folder = root.join(PAPER);
    let main = folder.join("main.tex");
    let mut lines = Vec::new();
    if main.is_file() {
        let mut seen = vec![main.clone()];
        taken_in(&folder, &main, &mut seen, &mut lines, 0);
        return lines;
    }
    let mut files: Vec<PathBuf> = fs::read_dir(&folder)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|e| e == "tex"))
        .collect();
    files.sort();
    for file in files {
        if let Ok(text) = fs::read_to_string(&file) {
            let numbered = text.lines().enumerate();
            lines.extend(numbered.map(|(at, line)| (file.clone(), at + 1, line.to_string())));
        }
    }
    lines
}

/// The paper's files, for when it last changed.
fn paper_files(root: &Path) -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = Vec::new();
    for (file, ..) in paper_lines(root) {
        if !files.contains(&file) {
            files.push(file);
        }
    }
    files
}

/// A file's lines, with those of the files it takes in at their places, a few levels down.
fn taken_in(
    folder: &Path,
    file: &Path,
    seen: &mut Vec<PathBuf>,
    lines: &mut Vec<(PathBuf, usize, String)>,
    depth: usize,
) {
    let Ok(text) = fs::read_to_string(file) else {
        return;
    };
    for (at, line) in text.lines().enumerate() {
        lines.push((file.to_path_buf(), at + 1, line.to_string()));
        if depth >= 4 {
            continue;
        }
        for name in commands(line, &["\\input{", "\\include{"]) {
            let mut path = folder.join(&name);
            if path.extension().is_none() {
                path.set_extension("tex");
            }
            if path.is_file() && !seen.contains(&path) {
                seen.push(path.clone());
                taken_in(folder, &path, seen, lines, depth + 1);
            }
        }
    }
}

/// The braced argument of each of `names` in a line, outside its comment.
fn commands(line: &str, names: &[&str]) -> Vec<String> {
    let line = uncommented(line);
    let mut found = Vec::new();
    for name in names {
        let mut rest = line;
        while let Some(at) = rest.find(name) {
            rest = &rest[at + name.len()..];
            if let Some(arg) = braced(rest) {
                found.push(arg.to_string());
            }
        }
    }
    found
}

/// The words up to the brace that closes one already open.
fn braced(text: &str) -> Option<&str> {
    let mut depth = 1;
    for (at, ch) in text.char_indices() {
        match ch {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(&text[..at]);
                }
            }
            _ => {}
        }
    }
    None
}

/// A line of TeX up to its first unescaped `%`.
fn uncommented(line: &str) -> &str {
    let bytes = line.as_bytes();
    for (at, byte) in bytes.iter().enumerate() {
        if *byte == b'%' && (at == 0 || bytes[at - 1] != b'\\') {
            return &line[..at];
        }
    }
    line
}

/// TeX made plain: its commands' names, braces and ties gone, their words kept.
fn tex_plain(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            '\\' => {
                // A command's name goes; an escaped letter stays as itself.
                if chars.peek().is_some_and(|c| c.is_ascii_alphabetic()) {
                    while chars.peek().is_some_and(|c| c.is_ascii_alphabetic()) {
                        chars.next();
                    }
                } else if let Some(next) = chars.next() {
                    out.push(next);
                }
            }
            '{' | '}' => {}
            '~' => out.push(' '),
            _ => out.push(ch),
        }
    }
    clip(&out.split_whitespace().collect::<Vec<_>>().join(" "))
}

/// The manuscript's sections, in the order the paper has them. Words in commands, and before
/// `\begin{document}`, aren't counted; a TODO in a comment still marks a section.
fn manuscript(root: &Path, lines: &[(PathBuf, usize, String)]) -> Vec<Section> {
    let starts = lines
        .iter()
        .position(|(_, _, line)| uncommented(line).contains("\\begin{document}"))
        .unwrap_or(0);
    let mut sections: Vec<Section> = Vec::new();
    for (file, number, line) in &lines[starts..] {
        let marked = line.contains("TODO") || line.contains("FIXME") || line.contains("\\todo");
        let code = uncommented(line);
        let heading = ["\\section{", "\\section*{"]
            .iter()
            .find_map(|cmd| code.find(cmd).map(|at| &code[at + cmd.len()..]))
            .and_then(braced);
        if let Some(title) = heading {
            sections.push(Section {
                title: tex_plain(title),
                file: file
                    .strip_prefix(root)
                    .unwrap_or(file)
                    .display()
                    .to_string(),
                line: *number,
                words: 0,
                todo: marked,
                empty: true,
                out_of_date: false,
            });
            continue;
        }
        let Some(section) = sections.last_mut() else {
            continue;
        };
        section.todo |= marked;
        section.words += code
            .split_whitespace()
            .filter(|word| !word.starts_with('\\') && word.chars().any(char::is_alphabetic))
            .count();
        section.empty = section.words == 0;
    }
    sections
}

/// The paper's figures: each `\includegraphics`, with the `\caption` of the figure it's in.
fn figures(root: &Path, lines: &[(PathBuf, usize, String)]) -> Vec<PaperFigure> {
    let folder = root.join(PAPER);
    let mut found: Vec<PaperFigure> = Vec::new();
    // The first figure of the environment the lines are in, for its caption.
    let mut first_here: Option<usize> = None;
    for (file, number, line) in lines {
        let code = uncommented(line);
        if code.contains("\\begin{figure") {
            first_here = Some(found.len());
        }
        let mut rest = code;
        while let Some(at) = rest.find("\\includegraphics") {
            rest = &rest[at + "\\includegraphics".len()..];
            // Past its options, in brackets, to its braced name.
            let after = rest
                .trim_start()
                .strip_prefix('[')
                .and_then(|r| r.find(']').map(|end| &r[end + 1..]))
                .unwrap_or(rest);
            let Some(named) = after.trim_start().strip_prefix('{').and_then(braced) else {
                continue;
            };
            let named = named.trim().to_string();
            let path = picture_of(&folder, &named)
                .map(|p| p.strip_prefix(root).unwrap_or(&p).display().to_string());
            found.push(PaperFigure {
                named,
                path,
                caption: String::new(),
                file: file
                    .strip_prefix(root)
                    .unwrap_or(file)
                    .display()
                    .to_string(),
                line: *number,
            });
        }
        for caption in commands(line, &["\\caption{"]) {
            let from = first_here.unwrap_or(found.len().saturating_sub(1));
            let from = from.min(found.len());
            if let Some(figure) = found[from..].iter_mut().find(|f| f.caption.is_empty()) {
                figure.caption = tex_plain(&caption);
            }
        }
        if code.contains("\\end{figure") {
            first_here = None;
        }
    }
    found
}

/// The picture a name in `\includegraphics` stands for, as LaTeX looks for it.
fn picture_of(folder: &Path, named: &str) -> Option<PathBuf> {
    let base = folder.join(named);
    if base.is_file() {
        return Some(base);
    }
    ["png", "pdf", "jpg", "jpeg"]
        .iter()
        .map(|extension| {
            let mut path = base.clone().into_os_string();
            path.push(".");
            path.push(extension);
            PathBuf::from(path)
        })
        .find(|path| path.is_file())
}

// ---------------------------------------------------------------------------------------
// Since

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

// ---------------------------------------------------------------------------------------
// The plan then and now

/// The plan file compared over time: the first of these the project has now.
pub const PLAN_FILES: [&str; 5] = [
    "docs/PLAN.md",
    "PLAN.md",
    "docs/ROADMAP.md",
    "ROADMAP.md",
    "docs/DESIGN.md",
];

/// The point a plan is compared from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Since {
    /// The plan as it was first committed.
    Start,
    /// The plan as it was at this time: the last time the person looked.
    Time(u64),
}

/// A plan then and now: its headings kept, added and gone, and the changes and decisions
/// between, with their reasons.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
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

/// The project's plan as it was at `from`, against the file as it is now. None without a
/// plan file.
pub fn drift(project: &Project, from: Since) -> Option<Drift> {
    let root = &project.root;
    let file = first_file(root, &PLAN_FILES)?;
    let now_text = fs::read_to_string(root.join(file)).ok()?;
    let found = match from {
        Since::Start => git(
            root,
            &[
                "log",
                "--reverse",
                "--format=%H%x1f%ct",
                MOST_COMMITS,
                "--",
                file,
            ],
        )
        .and_then(|log| log.lines().next().map(str::to_string)),
        Since::Time(t) => {
            let before = format!("--before={}", t / 1000);
            git(
                root,
                &["log", "-1", "--format=%H%x1f%ct", &before, "--", file],
            )
            .and_then(|log| log.lines().next().map(str::to_string))
        }
    };
    let (then_text, then) = match found.as_deref().and_then(|line| line.split_once('\x1f')) {
        Some((rev, at)) => {
            let shown = git(root, &["show", &format!("{rev}:{file}")]).unwrap_or_default();
            (shown, at.trim().parse::<u64>().unwrap_or(0) * 1000)
        }
        // Not committed by then: everything in it now came after.
        None => (
            String::new(),
            match from {
                Since::Time(t) => t,
                Since::Start => 0,
            },
        ),
    };
    let before = plan_headings(&then_text);
    let after = plan_headings(&now_text);
    let known = |list: &[String], heading: &str| {
        let key = heading_key(heading);
        list.iter().any(|h| heading_key(h) == key)
    };
    let kept: Vec<String> = after
        .iter()
        .filter(|h| known(&before, h))
        .cloned()
        .collect();
    let added: Vec<String> = after
        .iter()
        .filter(|h| !known(&before, h))
        .cloned()
        .collect();
    let gone: Vec<String> = before
        .iter()
        .filter(|h| !known(&after, h))
        .cloned()
        .collect();
    let events: Vec<Event> = project
        .events
        .iter()
        .filter(|e| e.at > then && e.kind.is_change())
        .cloned()
        .collect();
    let unconfirmed = events.iter().filter(|e| !e.confirmed).count();
    let tail = match unconfirmed {
        0 if events.is_empty() => "no changes of plan recorded.".to_string(),
        0 => "every change confirmed.".to_string(),
        1 => "1 change not confirmed.".to_string(),
        n => format!("{n} changes not confirmed."),
    };
    let summary = format!(
        "{} kept, {} added, {} gone; {tail}",
        kept.len(),
        added.len(),
        gone.len()
    );
    Some(Drift {
        file: file.to_string(),
        then,
        kept,
        added,
        gone,
        events,
        summary,
    })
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

/// A plan's section headings, `##` and `###`, plain, in order: not its title, and nothing in
/// a fenced block of code.
pub fn plan_headings(text: &str) -> Vec<String> {
    let mut headings = Vec::new();
    let mut fenced = false;
    for line in text.lines() {
        let trimmed = line.trim_start();
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            fenced = !fenced;
            continue;
        }
        if fenced {
            continue;
        }
        let Some(rest) = line
            .strip_prefix("### ")
            .or_else(|| line.strip_prefix("## "))
        else {
            continue;
        };
        let words = plain(rest.trim().trim_end_matches('#').trim());
        if !words.is_empty() {
            headings.push(words);
        }
    }
    headings
}

/// A heading as two versions of a plan are matched by: its words in lower case, without a
/// number before them or a stop after.
fn heading_key(heading: &str) -> String {
    let words = heading
        .trim_start_matches(|c: char| c.is_ascii_digit() || c == '.' || c == ')')
        .trim()
        .trim_end_matches(['.', ':']);
    words.to_lowercase()
}

// ---------------------------------------------------------------------------------------
// The cache

/// What a read depends on: HEAD, the refs, the files read, and the hour (status counts days).
#[derive(Clone, Debug, PartialEq, Eq)]
struct Stamp {
    harness: Option<(SystemTime, u64)>,
    runtime: Option<(SystemTime, u64)>,
    head: Option<String>,
    times: Vec<Option<(SystemTime, u64)>>,
    hour: u64,
    tracked: Tracked,
}

fn stamp_of(path: &Path) -> Option<(SystemTime, u64)> {
    let meta = fs::metadata(path).ok()?;
    Some((meta.modified().ok()?, meta.len()))
}

impl Stamp {
    fn of(tracked: &Tracked, now: u64) -> Self {
        let root = &tracked.folder;
        let found = git(root, &["rev-parse", "--git-common-dir", "HEAD"]).unwrap_or_default();
        let mut lines = found.lines();
        let common = lines.next().map(|dir| root.join(dir));
        let head = lines.next().map(str::to_string);
        let mut paths: Vec<PathBuf> = Vec::new();
        if let Some(common) = common {
            for name in ["packed-refs", "refs/heads", "refs/tags", "HEAD"] {
                paths.push(common.join(name));
            }
        }
        for name in CHANGELOGS
            .iter()
            .chain(&DECISIONS)
            .chain(&PROGRESS)
            .chain(&STATUS)
            .chain(&PLANS)
        {
            paths.push(root.join(name));
        }
        paths.push(log_file(root));
        paths.push(root.join(".cellix/todos.jsonl"));
        paths.push(root.join(brief::TASK_LOG));
        if tracked.kind == Kind::Research {
            paths.push(root.join(REFERENCE));
            paths.push(root.join(scoreboard::TARGETS));
            paths.push(root.join(scoreboard::SUGGESTIONS));
            paths.push(root.join(scoreboard::LIVE_STATE));
            paths.push(root.join(RUNS));
            paths.push(root.join(PAPER));
            if let Ok(folders) = fs::read_dir(root.join(RUNS)) {
                for folder in folders.flatten() {
                    // A run's snapshot and its history, which a trainer appends as it goes;
                    // a file gone or replaced changes the times, and a read follows.
                    paths.push(folder.path().join("results.json"));
                    paths.push(folder.path().join(HISTORY));
                    paths.push(folder.path().join("config.json"));
                }
            }
            paths.extend(paper_files(root));
        }
        let mut times: Vec<_> = paths.iter().map(|p| stamp_of(p)).collect();
        if tracked.kind == Kind::Research {
            times.extend(architecture::stamps(root));
        }
        Self {
            harness: harness_stamp(root),
            runtime: None,
            head,
            times,
            hour: now / 3_600_000,
            tracked: tracked.clone(),
        }
    }
}

/// Reads kept until what they were read from changes. One per window, or per thread.
#[derive(Default)]
pub struct Cache {
    kept: HashMap<PathBuf, (Stamp, History, Project)>,
}

impl Cache {
    pub fn new() -> Self {
        Self::default()
    }

    /// A project as `read` gives it: the last read while nothing it came from has changed,
    /// and git's history kept while HEAD is the same.
    pub fn read(&mut self, tracked: &Tracked, now: u64) -> Project {
        self.read_with_runtime(tracked, now, None, |_, _| None)
    }

    pub fn read_with_runtime(
        &mut self,
        tracked: &Tracked,
        now: u64,
        signature: Option<(SystemTime, u64)>,
        runtime: RuntimeReader,
    ) -> Project {
        let mut stamp = Stamp::of(tracked, now);
        stamp.runtime = signature;
        if let Some((kept, _, project)) = self.kept.get(&tracked.folder)
            && *kept == stamp
        {
            return project.clone();
        }
        let decisions_file = first_file(&tracked.folder, &DECISIONS);
        let history = match self.kept.remove(&tracked.folder) {
            Some((_, history, _))
                if history.head == stamp.head
                    && history.decisions_file.as_deref() == decisions_file =>
            {
                history
            }
            _ => History::read(&tracked.folder, stamp.head.clone(), decisions_file),
        };
        let project = build(tracked, now, &history, runtime);
        self.kept
            .insert(tracked.folder.clone(), (stamp, history, project.clone()));
        project
    }
}

// ---------------------------------------------------------------------------------------
// Words and dates

/// Markdown made plain: no emphasis, code marks or link targets, one space between words.
fn plain(text: &str) -> String {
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

/// A note as the timeline says it: its kind's lead, then its sentence ("Plan changed: search
/// waits until sync is done."). A sentence that already starts with the lead or its verb
/// ("plan changed: …", "Dropped syncing over SSH") isn't given it twice: the lead with a colon
/// is kept once, and a sentence that opens with the verb stands as it is.
fn note_title(kind: NoteKind, title: &str) -> String {
    let lead = kind.lead();
    let mut text = title.trim();
    let lead_lower = lead.to_lowercase();
    let lower = text.to_lowercase();
    if let Some(rest) = lower.strip_prefix(&lead_lower)
        && let Some(rest) = rest.trim_start().strip_prefix(':')
    {
        text = text[text.len() - rest.len()..].trim();
    }
    let lower = text.to_lowercase();
    let verb = match kind {
        NoteKind::Change => "changed",
        NoteKind::Decision => "decided",
        NoteKind::Reversed => "reversed",
        NoteKind::Dropped => "dropped",
        NoteKind::Paused => "paused",
        NoteKind::Added => "added",
        NoteKind::Paper | NoteKind::Run => "",
    };
    let first = lower
        .split(|c: char| !c.is_alphanumeric())
        .next()
        .unwrap_or("");
    if !verb.is_empty() && first == verb {
        return sentence(text);
    }
    format!("{lead}: {}", lower_first(&sentence(text)))
}

/// The same words, starting in lower case unless they start with a name or an acronym.
fn lower_first(text: &str) -> String {
    let mut chars = text.chars();
    match (chars.next(), chars.next()) {
        (Some(first), Some(second)) if first.is_uppercase() && !second.is_uppercase() => {
            first.to_lowercase().collect::<String>() + &text[first.len_utf8()..]
        }
        _ => text.to_string(),
    }
}

/// Days since 1970-01-01 of a proleptic Gregorian date.
fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let of_era = year - era * 400;
    let of_year = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    let of_cycle = of_era * 365 + of_era / 4 - of_era / 100 + of_year;
    era * 146_097 + of_cycle - 719_468
}

/// `yyyy-mm-dd` and nothing else, as a day number.
fn whole_date(text: &str) -> Option<i64> {
    let text = text.trim();
    let bytes = text.as_bytes();
    if bytes.len() != 10 || bytes[4] != b'-' || bytes[7] != b'-' {
        return None;
    }
    let year: i64 = text[..4].parse().ok()?;
    let month: i64 = text[5..7].parse().ok()?;
    let day: i64 = text[8..].parse().ok()?;
    ((1..=12).contains(&month) && (1..=31).contains(&day))
        .then(|| days_from_civil(year, month, day))
}

/// The first `yyyy-mm-dd` in some words, as a day number.
fn find_date(text: &str) -> Option<i64> {
    let bytes = text.as_bytes();
    (0..bytes.len().saturating_sub(9)).find_map(|at| {
        let window = text.get(at..at + 10)?;
        let digits = |range: std::ops::Range<usize>| {
            bytes[at + range.start..at + range.end]
                .iter()
                .all(u8::is_ascii_digit)
        };
        let before = at.checked_sub(1).map(|b| bytes[b]);
        (digits(0..4)
            && digits(5..7)
            && digits(8..10)
            && before.is_none_or(|b| !b.is_ascii_digit()))
        .then(|| whole_date(window))
        .flatten()
    })
}

/// A day number written `yyyy-mm-dd`.
fn day_number(date: &str) -> Option<i64> {
    whole_date(date)
}

/// The start of a day, in milliseconds since the epoch.
fn day_ms(day: i64) -> u64 {
    u64::try_from(day).unwrap_or(0) * DAY
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    const NOW_DAY: &str = "2026-12-02";

    fn run(root: &Path, args: &[&str], date: &str) {
        let output = Command::new("git")
            .arg("-C")
            .arg(root)
            .args(args)
            .env("GIT_AUTHOR_DATE", date)
            .env("GIT_COMMITTER_DATE", date)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }

    fn commit(root: &Path, file: &str, text: &str, subject: &str, date: &str) {
        let path = root.join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, text).unwrap();
        run(root, &["add", "-A"], date);
        run(root, &["commit", "-q", "-m", subject], date);
    }

    fn ms(date: &str) -> u64 {
        day_ms(whole_date(date).unwrap())
    }

    /// A product with two releases, a changelog, an open decision added after the first,
    /// progress headings in both styles, a status page a week old, a milestone merged and a
    /// branch left aside, and an agent's note waiting for the person.
    fn product() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        run(root, &["init", "-q", "-b", "main"], "2026-11-01T12:00:00Z");
        run(
            root,
            &["config", "user.email", "t@example.com"],
            "2026-11-01T12:00:00Z",
        );
        run(root, &["config", "user.name", "T"], "2026-11-01T12:00:00Z");
        commit(
            root,
            "docs/PLAN.md",
            "# Plan\n",
            "Plan the work",
            "2026-11-01T12:00:00Z",
        );
        commit(
            root,
            "docs/DECISIONS.md",
            "# Decisions\n\n### D1 Use SQLite [resolved]\n\nOne file is enough for one person.\n",
            "Decide the store",
            "2026-11-02T12:00:00Z",
        );
        commit(
            root,
            "CHANGELOG.md",
            "# Changelog\n\n## [0.1.0] - 2026-11-03\n\nThe first useful release.\n\n### Added\n- A thing.\n",
            "Release 0.1.0",
            "2026-11-03T12:00:00Z",
        );
        run(root, &["tag", "v0.1.0"], "2026-11-03T12:00:00Z");
        run(
            root,
            &["checkout", "-q", "-b", "milestone-2-sync"],
            "2026-11-04T12:00:00Z",
        );
        commit(root, "sync.txt", "sync\n", "Sync", "2026-11-04T12:00:00Z");
        run(root, &["checkout", "-q", "main"], "2026-11-05T12:00:00Z");
        commit(
            root,
            "other.txt",
            "x\n",
            "Other work",
            "2026-11-05T12:00:00Z",
        );
        run(
            root,
            &[
                "merge",
                "-q",
                "--no-ff",
                "milestone-2-sync",
                "-m",
                "Merge branch 'milestone-2-sync'",
            ],
            "2026-11-06T12:00:00Z",
        );
        commit(
            root,
            "docs/DECISIONS.md",
            "# Decisions\n\n### D1 Use SQLite [resolved]\n\nOne file is enough for one person.\n\n### D2 Sync over HTTP or SSH [open]\n\nBoth work; SSH needs no server.\n",
            "Ask about sync",
            "2026-11-20T12:00:00Z",
        );
        commit(
            root,
            "docs/PROGRESS.md",
            "# Progress\n\n## 2026-11-01: started\n\n- x\n\n## Sync works offline (2026-11-21)\n\n- y\n",
            "Progress",
            "2026-11-21T12:00:00Z",
        );
        commit(
            root,
            "docs/STATUS.md",
            "# Status\n\nLast updated: 2026-11-21.\n",
            "Status",
            "2026-11-21T13:00:00Z",
        );
        commit(
            root,
            "CHANGELOG.md",
            "# Changelog\n\n## [0.2.0] - 2026-11-28\n\n**Sync** works offline. And more.\n\n## [0.1.0] - 2026-11-03\n\nThe first useful release.\n",
            "Release 0.2.0",
            "2026-11-28T12:00:00Z",
        );
        run(
            root,
            &["checkout", "-q", "-b", "try-crdt"],
            "2026-11-29T12:00:00Z",
        );
        commit(
            root,
            "crdt.txt",
            "c\n",
            "Try a CRDT",
            "2026-11-29T12:00:00Z",
        );
        run(root, &["checkout", "-q", "main"], "2026-11-29T12:00:00Z");
        commit(
            root,
            "late.txt",
            "l\n",
            "Fix a typo",
            "2026-11-29T12:00:00Z",
        );
        dir
    }

    /// Everything Compass reads from a product, each from its own file, and what it makes of
    /// it: its releases and their summaries, the milestone, the decision left open and the
    /// day it was asked, progress, the stale status page, the branch left aside, and the
    /// agent's note that, with the open decision, makes it need the person.
    #[test]
    fn a_product_is_read_from_what_it_keeps() {
        let dir = product();
        let root = dir.path();
        let id = note(
            root,
            NoteKind::Dropped,
            NewNote {
                title: "dropped the CRDT approach".into(),
                why: "Merges were too slow for big files".into(),
                by: "claude".into(),
                ..NewNote::default()
            },
        )
        .unwrap();
        let mine = note(
            root,
            NoteKind::Change,
            NewNote {
                title: "Sync comes before search".into(),
                by: YOU.into(),
                ..NewNote::default()
            },
        )
        .unwrap();
        todos::add(root, "Fix the crash", YOU, YOU, None, "").unwrap();

        let now = ms(NOW_DAY);
        let project = read(&Tracked::new(root, Kind::Product), now);

        let versions: Vec<(&str, Option<&str>)> = project
            .releases
            .iter()
            .map(|r| (r.version.as_str(), r.tag.as_deref()))
            .collect();
        assert_eq!(versions, [("0.1.0", Some("v0.1.0")), ("0.2.0", None)]);
        assert_eq!(project.releases[1].summary, "Sync works offline. And more.");
        assert!(project.releases.iter().all(|r| r.commit.is_some()));
        assert_eq!(
            project.where_it_stands,
            "Released 0.2.0: sync works offline."
        );

        let open: Vec<&Decision> = project.decisions.iter().filter(|d| d.open).collect();
        assert_eq!(open.len(), 1);
        assert_eq!(open[0].id, "D2");
        assert_eq!(open[0].title, "Sync over HTTP or SSH");
        assert_eq!(open[0].plain, "Both work; SSH needs no server.");
        let asked = open[0].at;
        assert!(
            asked >= ms("2026-11-20") && asked < ms("2026-11-21"),
            "first seen when its heading was committed: {asked}"
        );
        assert!(project.decisions[0].at < ms("2026-11-03"), "D1 earlier");

        assert_eq!(project.status, Status::NeedsYou);
        let needs: Vec<(NeedKind, &str)> = project
            .needs_you
            .iter()
            .map(|n| (n.kind, n.title.as_str()))
            .collect();
        assert_eq!(
            needs,
            [
                (NeedKind::Decide, "Decide: Sync over HTTP or SSH."),
                (
                    NeedKind::Confirm,
                    "claude noted, for your yes: dropped the CRDT approach."
                ),
            ]
        );
        let dropped = project
            .events
            .iter()
            .find(|e| e.kind == EventKind::Dropped)
            .unwrap();
        assert!(!dropped.confirmed && dropped.by == "claude" && dropped.id == id);
        assert_eq!(dropped.why, "Merges were too slow for big files");
        let changed = project
            .events
            .iter()
            .find(|e| e.kind == EventKind::Change)
            .unwrap();
        assert!(changed.confirmed, "the person's own note is confirmed");
        assert_eq!(changed.id, mine);

        let milestone = project
            .events
            .iter()
            .find(|e| e.kind == EventKind::Milestone)
            .unwrap();
        assert_eq!(milestone.title, "Merged milestone 2 sync.");
        assert_eq!(milestone.source.kind, SourceKind::Commit);

        let progress: Vec<&str> = project
            .events
            .iter()
            .filter(|e| e.kind == EventKind::Progress)
            .map(|e| e.title.as_str())
            .collect();
        assert_eq!(progress, ["Started.", "Sync works offline."]);
        assert!(
            project.events.windows(2).all(|w| w[0].at <= w[1].at),
            "in time"
        );
        // Identifiers stay in the evidence, out of the sentences.
        for event in &project.events {
            assert!(
                !event.title.contains(&event.source.reference) || event.source.reference.is_empty(),
                "{event:?}"
            );
        }

        let flags: Vec<(FlagKind, &str)> = project
            .flags
            .iter()
            .map(|f| (f.kind, f.plain.as_str()))
            .collect();
        assert_eq!(
            flags,
            [(
                FlagKind::StatusBehind,
                "The status page is 8 days behind the work."
            )]
        );
        let side: Vec<&str> = project.side_paths.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(side, ["try-crdt"]);
        assert_eq!(project.todos, TodoCount { open: 1, urgent: 0 });
        assert_eq!(project.last_commit, Some(ms("2026-11-29") + 12 * 3_600_000));
        let commits: u32 = project.activity_by_day.iter().map(|d| d.commits).sum();
        assert_eq!(commits as usize, project.commit_times.len());
        assert!(project.research.is_none());
    }

    /// Once the person answers the note and the decision is resolved, nothing needs them:
    /// a project with commits in three days is moving, then quiet, and finished when marked.
    #[test]
    fn the_status_follows_what_needs_you_and_the_last_commit() {
        let dir = product();
        let root = dir.path();
        let id = note(
            root,
            NoteKind::Paused,
            NewNote {
                title: "Paused search".into(),
                by: "codex".into(),
                ..NewNote::default()
            },
        )
        .unwrap();
        let tracked = Tracked::new(root, Kind::Product);
        let now = ms(NOW_DAY);
        assert_eq!(read(&tracked, now).status, Status::NeedsYou);
        confirm(root, &id[..6]).unwrap();
        fs::write(
            root.join("docs/DECISIONS.md"),
            "### D2 Sync over HTTP or SSH [resolved]\n",
        )
        .unwrap();
        let project = read(&tracked, now);
        assert!(project.needs_you.is_empty(), "{:?}", project.needs_you);
        assert_eq!(project.status, Status::Moving);
        assert_eq!(
            read(&tracked, now + 10 * DAY).status,
            Status::Quiet { days: 12 }
        );
        let finished = Tracked {
            finished: true,
            ..tracked.clone()
        };
        assert_eq!(read(&finished, now).status, Status::Finished);

        // A dismissed note is gone; an edit gives it the person's words.
        let other = note(
            root,
            NoteKind::Added,
            NewNote {
                title: "Added export".into(),
                by: "codex".into(),
                ..NewNote::default()
            },
        )
        .unwrap();
        edit(root, &other, "Added export to CSV", "").unwrap();
        assert_eq!(notes(root).last().unwrap().title, "Added export to CSV");
        dismiss(root, &other).unwrap();
        assert!(notes(root).iter().all(|n| n.id != other));
        assert!(confirm(root, "zzzz").is_err());
    }

    /// A catch-up: notes found in the history stand at the day they happened, with where they
    /// were found, and wait as one thing to review rather than one each; the log keeps how
    /// the catch-up went, what it left and what still waits, and the person's "not now".
    #[test]
    fn a_catch_ups_notes_go_at_their_day_and_wait_together() {
        let dir = product();
        let root = dir.path();
        let tracked = Tracked::new(root, Kind::Product);
        let now = ms(NOW_DAY);
        // A plan and a decision file: worth catching up on, though it has few commits.
        let before = read(&tracked, now);
        assert!(before.catch_ups.worth);
        assert!(before.catch_ups.runs.is_empty());
        catch_up_later(root).unwrap();
        assert!(read(&tracked, now).catch_ups.later.is_some());

        let run = start_catch_up(root, "Claude Code", "catch-up").unwrap();
        // `--at` as a date, or a commit, whose own day is used and which is its source.
        let (march, none) = when_of(root, "2026-03-14").unwrap();
        assert_eq!(none, None);
        assert_eq!(march, ms("2026-03-14") + DAY / 2);
        let (planned, hash) = when_of(root, "v0.1.0").unwrap();
        assert_eq!(planned, ms("2026-11-03") + DAY / 2);
        let hash = hash.expect("a commit's short hash");
        assert!(when_of(root, "no-such-commit").is_none());
        assert!(when_of(root, "--all").is_none());
        let found = |title: &str, at: u64, from: &str| NewNote {
            title: title.into(),
            why: "Most people had no keys".into(),
            by: "Claude Code".into(),
            at: Some(at),
            from: Some(from.into()),
            catch_up: Some(run.clone()),
            ..NewNote::default()
        };
        let ssh = note(
            root,
            NoteKind::Dropped,
            found("Dropped syncing over SSH", planned, &hash),
        )
        .unwrap();
        let search = note(
            root,
            NoteKind::Change,
            found("Search waits until sync is done", march, "docs/PLAN.md:42"),
        )
        .unwrap();
        // One of the agent's own, not the catch-up's, waits on its own.
        note(
            root,
            NoteKind::Paused,
            NewNote {
                title: "Paused export".into(),
                by: "codex".into(),
                ..NewNote::default()
            },
        )
        .unwrap();
        end_catch_up(root, &run, CatchUpEnd::Finished, "").unwrap();

        let project = read(&tracked, now);
        let ssh_event = project.events.iter().find(|e| e.id == ssh).unwrap();
        assert_eq!(ssh_event.at, planned, "at the day it happened");
        assert_eq!(ssh_event.from.as_deref(), Some(hash.as_str()));
        assert_eq!(ssh_event.catch_up.as_deref(), Some(run.as_str()));
        let search_event = project.events.iter().position(|e| e.id == search).unwrap();
        let plan = project
            .events
            .iter()
            .position(|e| e.title == "Decided: Use SQLite.")
            .unwrap();
        assert!(search_event < plan, "placed among the events by its day");
        assert_eq!(project.status, Status::NeedsYou);
        let kinds: Vec<(NeedKind, &str)> = project
            .needs_you
            .iter()
            .map(|n| (n.kind, n.title.as_str()))
            .collect();
        // The catch-up's two as one, the agent's own note, and the open decision.
        assert_eq!(kinds.len(), 3, "{kinds:?}");
        assert!(kinds.contains(&(NeedKind::Review, "2 notes from the catch-up wait for you")));
        assert!(kinds.iter().any(|(kind, _)| *kind == NeedKind::Confirm));
        let caught = project.catch_ups.last().unwrap();
        assert_eq!(caught.by, "Claude Code");
        assert_eq!(caught.end, Some(CatchUpEnd::Finished));
        assert_eq!((caught.left, caught.waiting), (2, 2));
        assert_eq!(project.catch_ups.last_finished().unwrap().id, run);

        // Answered together, they're on the record, and nothing of the catch-up waits.
        let done = answer_all(root, &[ssh.clone(), search.clone()], true).unwrap();
        assert_eq!(done.len(), 2);
        let project = read(&tracked, now);
        assert!(
            project.needs_you.iter().all(|n| n.kind != NeedKind::Review),
            "{:?}",
            project.needs_you
        );
        let caught = project.catch_ups.last().unwrap();
        assert_eq!((caught.left, caught.waiting), (2, 0));
        assert!(project.events.iter().any(|e| e.id == ssh && e.confirmed));

        // One that didn't finish says why.
        let again = start_catch_up(root, "Codex", "catch-up").unwrap();
        end_catch_up(
            root,
            &again,
            CatchUpEnd::Failed,
            "Codex ended before it finished.",
        )
        .unwrap();
        let project = read(&tracked, now);
        let last = project.catch_ups.last().unwrap();
        assert_eq!(last.end, Some(CatchUpEnd::Failed));
        assert_eq!(last.detail, "Codex ended before it finished.");
        assert_eq!(project.catch_ups.last_finished().unwrap().id, run);
    }

    /// A subject's trailing identifiers go, whatever joins them on; words that only look like
    /// one, or a subject that is nothing but ids, stay.
    #[test]
    fn a_commit_subject_loses_the_ids_it_ends_with() {
        for (subject, plain) in [
            (
                "Native phone apps first (D31, D14)",
                "Native phone apps first",
            ),
            ("A lean look like Muse's (D30)", "A lean look like Muse's"),
            ("More ad formats, D39", "More ad formats"),
            ("Merge the sync work (M8.5) (#12)", "Merge the sync work"),
            ("Ship it: D4", "Ship it"),
            ("Bump to 2.0 (beta)", "Bump to 2.0 (beta)"),
            ("Use HTTP/2 everywhere", "Use HTTP/2 everywhere"),
            ("Fix the Q4 report, D9", "Fix the Q4 report"),
            ("D14", "D14"),
        ] {
            assert_eq!(without_ids(subject), plain, "{subject}");
        }
    }

    /// Where it stands falls back to the progress file once a release is far behind the
    /// work, then to the last commit.
    #[test]
    fn where_it_stands_is_one_sentence_from_the_freshest_source() {
        let dir = product();
        let root = dir.path();
        commit(
            root,
            "more.txt",
            "m\n",
            "fix the sync retry loop",
            "2026-12-20T12:00:00Z",
        );
        let tracked = Tracked::new(root, Kind::Product);
        let now = ms("2026-12-21");
        assert_eq!(read(&tracked, now).where_it_stands, "Sync works offline.");
        fs::remove_file(root.join("docs/PROGRESS.md")).unwrap();
        assert_eq!(
            read(&tracked, now).where_it_stands,
            "Fix the sync retry loop."
        );
        // The subject's own identifiers belong to the evidence, not the sentence.
        commit(
            root,
            "more.txt",
            "n\n",
            "Native phone apps first (D31, D14)",
            "2026-12-20T13:00:00Z",
        );
        assert_eq!(
            read(&tracked, now).where_it_stands,
            "Native phone apps first."
        );
        let empty = tempfile::tempdir().unwrap();
        let nothing = read(&Tracked::new(empty.path(), Kind::Product), now);
        assert_eq!(nothing.where_it_stands, "Nothing recorded yet.");
        assert_eq!(nothing.status, Status::Quiet { days: 0 });
        let kinds: Vec<FlagKind> = nothing.flags.iter().map(|f| f.kind).collect();
        assert_eq!(kinds, [FlagKind::NoDecisions, FlagKind::NoPlan]);
    }

    /// With no release, progress or commit to read, where it stands is said from the notes:
    /// what waits for the person's yes, then the latest decided or changed; never "Nothing
    /// recorded yet." over notes.
    #[test]
    fn where_it_stands_without_history_says_what_waits_then_the_latest_change() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let tracked = Tracked::new(root, Kind::Product);
        let now = ms("2026-12-21");
        let agent = |title: &str, day: &str| NewNote {
            title: title.into(),
            by: "Claude Code".into(),
            at: Some(ms(day)),
            ..NewNote::default()
        };
        let first = note(
            root,
            NoteKind::Decision,
            agent("Brands sign in on their own", "2026-12-01"),
        )
        .unwrap();
        let second = note(
            root,
            NoteKind::Change,
            agent("Gift cards wait until launch", "2026-12-10"),
        )
        .unwrap();
        let stands = || read(&tracked, now).where_it_stands;
        assert_eq!(stands(), "2 decisions and changes wait for your yes.");
        confirm(root, &second).unwrap();
        assert_eq!(stands(), "1 decision or change waits for your yes.");
        confirm(root, &first).unwrap();
        assert_eq!(stands(), "Plan changed: gift cards wait until launch.");
        // Answered where the read hasn't caught up, it's said again as the rest is counted.
        let mut project = read(&tracked, now);
        project.events.iter_mut().for_each(|e| e.confirmed = false);
        recount_catch_ups(&mut project);
        assert_eq!(
            project.where_it_stands,
            "2 decisions and changes wait for your yes."
        );
    }

    #[test]
    fn an_experiment_only_overview_counts_recorded_and_completed_runs() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let tracked = Tracked::new(root, Kind::Research);
        let summary = || read(&tracked, ms("2026-12-05")).where_it_stands;
        let add_run = |name, record| {
            let folder = root.join("runs").join(name);
            fs::create_dir_all(&folder).unwrap();
            fs::write(folder.join("results.json"), record).unwrap();
        };
        assert_eq!(summary(), "Nothing recorded yet.");
        add_run("baseline", r#"{"status":"finished"}"#);
        assert_eq!(summary(), "1 run recorded, 1 completed.");
        add_run("interrupted", r#"{"status":"failed"}"#);
        add_run("no-status", r#"{"progress":100}"#);
        add_run("incomplete-file", "{");
        assert_eq!(summary(), "3 runs recorded, 1 completed.");

        let id = note(
            root,
            NoteKind::Decision,
            NewNote {
                title: "Keep the original baseline".into(),
                by: "Researcher".into(),
                ..NewNote::default()
            },
        )
        .unwrap();
        assert_eq!(summary(), "1 decision or change waits for your yes.");
        confirm(root, &id).unwrap();
        assert_eq!(summary(), "Decided: keep the original baseline.");
    }

    /// What changed since a time: commits counted, releases as a range, the milestone, the
    /// decisions and notes, and what needs the person.
    #[test]
    fn since_says_what_changed_in_a_few_sentences() {
        let dir = product();
        let root = dir.path();
        note(
            root,
            NoteKind::Dropped,
            NewNote {
                title: "Dropped the CRDT approach".into(),
                by: "claude".into(),
                // On a day of the test's own: written at the clock's now, it went past the
                // test's "a day after today" once the clock passed 2 December.
                at: Some(ms("2026-12-01")),
                ..NewNote::default()
            },
        )
        .unwrap();
        let project = read(&Tracked::new(root, Kind::Product), ms(NOW_DAY));
        let said = since(&project, ms("2026-11-02") + 13 * 3_600_000);
        assert_eq!(
            said,
            [
                "9 commits.",
                "Released 0.1.0 to 0.2.0, 2 releases.",
                "Merged milestone 2 sync.",
                "Dropped the CRDT approach (unconfirmed).",
                "Open question: Sync over HTTP or SSH.",
                "2 things need you. First, Decide: Sync over HTTP or SSH.",
            ]
        );
        let later = since(&project, ms("2026-11-27"));
        assert_eq!(later[0], "2 commits.");
        assert_eq!(later[1], "Released 0.2.0: sync works offline.");
        let empty = Project {
            needs_you: Vec::new(),
            ..project.clone()
        };
        // A day after the note, which is written with the clock's time: from the day after
        // the fixture's today, the test failed once the clock had passed it.
        let after = ms(NOW_DAY).max(crate::todos::now()) + DAY;
        assert_eq!(since(&empty, after), ["Nothing has changed since then."]);
    }

    /// A research project's runs, the rows copied from papers, and its manuscript's sections
    /// with their words and TODOs; a run finished after the paper changed is flagged.
    #[test]
    fn a_research_project_reads_its_runs_and_paper() {
        let dir = product();
        let root = dir.path();
        fs::create_dir_all(root.join("paper")).unwrap();
        fs::write(
            root.join("paper/main.tex"),
            "\\documentclass{article}\n\\title{Ignored words here}\n\\begin{document}\n\\section{Introduction}\nWe study sync in three short words.\n\\input{method}\n\\section*{Results} % TODO numbers\n\\end{document}\n",
        )
        .unwrap();
        fs::write(
            root.join("paper/method.tex"),
            "\\section{Method}\nOur method is \\emph{simple}. % 100%\n",
        )
        .unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));
        for (folder, text) in [
            (
                "base",
                r#"{"name": "Baseline", "status": "finished", "accuracy": 0.81, "loss": 0.4, "note": "x"}"#,
            ),
            (
                "big",
                r#"{"status": "running", "progress": 0.5, "accuracy": 0.7}"#,
            ),
            ("broken", "not json"),
        ] {
            fs::create_dir_all(root.join("runs").join(folder)).unwrap();
            fs::write(root.join("runs").join(folder).join("results.json"), text).unwrap();
        }
        fs::write(
            root.join("runs/reference.json"),
            r#"[{"name": "Prior work", "source": "Smith 2024", "metrics": {"accuracy": 0.78}}]"#,
        )
        .unwrap();
        let project = read(&Tracked::new(root, Kind::Research), ms(NOW_DAY));
        let research = project.research.as_ref().unwrap();
        let runs: Vec<(&str, Option<RunStatus>, Option<f64>, usize)> = research
            .runs
            .iter()
            .map(|r| (r.name.as_str(), r.status, r.progress, r.metrics.len()))
            .collect();
        assert_eq!(
            runs,
            [
                ("Baseline", Some(RunStatus::Finished), None, 2),
                ("big", Some(RunStatus::Running), Some(0.5), 1),
            ]
        );
        assert_eq!(research.runs[0].metrics["accuracy"], 0.81);
        assert_eq!(research.reference[0].name, "Prior work");
        assert_eq!(research.reference[0].metrics["accuracy"], 0.78);
        let sections: Vec<(&str, usize, bool, bool)> = research
            .manuscript
            .iter()
            .map(|s| (s.title.as_str(), s.words, s.todo, s.empty))
            .collect();
        assert_eq!(
            sections,
            [
                ("Introduction", 7, false, false),
                ("Method", 3, false, false),
                ("Results", 0, true, true),
            ]
        );
        assert!(
            project
                .flags
                .iter()
                .any(|f| f.kind == FlagKind::PaperBehindRuns),
            "{:?}",
            project.flags
        );
    }

    /// A research project's table, paper and figures, from the files in the shapes people
    /// write them: runs with their metrics nested or flat, their status in words, progress as
    /// a share or a percentage and dates as text or seconds; published rows listed or under
    /// `rows`; the columns in the reference file's order; the best number of each column
    /// over the rows that are final, lower for a loss; sections by how far they've got; a
    /// figure found as LaTeX finds it, with its caption; and an agent's paper note on the
    /// section it names, or on the paper.
    #[test]
    fn a_research_table_paper_and_figures_are_read_as_written() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let write = |file: &str, text: &str| {
            let path = root.join(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        };
        write(
            "runs/reference.json",
            r#"{"rows": [
                {"method": "SASRec", "from": "Kang and McAuley 2018",
                 "metrics": {"Recall@10": 0.0605, "NDCG@10": 0.0318}},
                {"name": "TIGER", "source": "Rajput et al. 2023", "Recall@10": 0.0648, "NDCG@10": 0.0384}
            ]}"#,
        );
        write(
            "runs/a-ours/results.json",
            r#"{"method": "Ours", "dataset": "Beauty", "status": "done",
                "metrics": {"Recall@10": 0.0701, "NDCG@10": 0.0350, "loss": 1.2},
                "started": "2026-11-30T10:00", "finished": 1764590400, "note": "Three numbers per ID"}"#,
        );
        write(
            "runs/b-bigger/results.json",
            r#"{"method": "Bigger", "status": "Training", "progress": 40, "metrics": {"Recall@10": 0.09, "loss": 0.9}}"#,
        );
        write(
            "runs/c-huge/results.json",
            &format!(
                "{{\"method\": \"Huge\", \"pad\": \"{}\"}}",
                "x".repeat(1_100_000)
            ),
        );
        let long = "word ".repeat(160);
        write(
            "paper/main.tex",
            &format!(
                "\\begin{{document}}\n\\section{{Introduction}}\n{long}\n\\input{{method}}\n\\section{{Results}}\n\\begin{{figure}}\n\\includegraphics[width=\\linewidth]{{figs/arch}}\n\\caption{{The model \\emph{{as built}}}}\n\\end{{figure}}\n\\section{{Conclusion}}\n\\end{{document}}\n"
            ),
        );
        write(
            "paper/method.tex",
            "\\section{Method}\nIDs have four numbers. % TODO\n",
        );
        write("paper/figs/arch.png", "not really a picture");
        for title in [
            "The method section still says four numbers",
            "The paper is behind",
        ] {
            note(
                root,
                NoteKind::Paper,
                NewNote {
                    title: title.into(),
                    by: "claude".into(),
                    ..NewNote::default()
                },
            )
            .unwrap();
        }
        let project = read(&Tracked::new(root, Kind::Research), ms(NOW_DAY));
        let research = project.research.unwrap();

        let names: Vec<&str> = research.reference.iter().map(|r| r.name.as_str()).collect();
        assert_eq!(names, ["SASRec", "TIGER"]);
        assert_eq!(research.reference[0].source, "Kang and McAuley 2018");
        assert_eq!(research.reference[1].metrics["NDCG@10"], 0.0384);
        assert_eq!(research.columns, ["Recall@10", "NDCG@10", "loss"]);

        let ours = &research.runs[0];
        assert_eq!(
            (ours.name.as_str(), ours.folder.as_str()),
            ("Ours", "a-ours")
        );
        assert_eq!(ours.file, "runs/a-ours/results.json");
        assert_eq!(ours.dataset.as_deref(), Some("Beauty"));
        assert_eq!(ours.status, Some(RunStatus::Finished));
        assert_eq!(ours.started, Some(ms("2026-11-30") + 10 * 3_600_000));
        assert_eq!(ours.finished, Some(1_764_590_400_000));
        assert_eq!(ours.note, "Three numbers per ID");
        let bigger = &research.runs[1];
        assert_eq!(bigger.status, Some(RunStatus::Running));
        assert_eq!(bigger.progress, Some(0.4));
        assert!(bigger.going());
        assert_eq!(
            research.runs.len(),
            2,
            "the file over a megabyte is left out"
        );

        // The running row's better numbers aren't final, so they aren't the best.
        assert_eq!(research.best("Recall@10"), Some(0.0701));
        assert_eq!(research.best("loss"), Some(1.2));
        assert!(lower_is_better("val_loss") && lower_is_better("Perplexity"));
        assert!(lower_is_better("latency_ms") && !lower_is_better("Recall@10"));

        let sections: Vec<(&str, SectionState, usize, bool)> = research
            .manuscript
            .iter()
            .map(|s| (s.title.as_str(), s.state(), s.line, s.out_of_date))
            .collect();
        assert_eq!(
            sections,
            [
                ("Introduction", SectionState::Written, 2, false),
                ("Method", SectionState::Draft, 1, true),
                ("Results", SectionState::Draft, 5, false),
                ("Conclusion", SectionState::NotStarted, 10, false),
            ]
        );
        assert_eq!(research.manuscript[1].file, "paper/method.tex");
        assert_eq!(research.paper.as_deref(), Some("paper/main.tex"));
        assert_eq!(
            research.out_of_date,
            ["Paper out of date: the paper is behind."]
        );

        assert_eq!(research.figures.len(), 1);
        let figure = &research.figures[0];
        assert_eq!(figure.named, "figs/arch");
        assert_eq!(figure.path.as_deref(), Some("paper/figs/arch.png"));
        assert_eq!(figure.caption, "The model as built");
        assert_eq!((figure.file.as_str(), figure.line), ("paper/main.tex", 7));
    }

    /// The plan as first committed, and as it was at a time, against the file now: its
    /// headings kept (matched without their numbers), added and gone, the changes and
    /// decisions after then, and a line that sums it up.
    #[test]
    fn a_plan_is_compared_then_and_now() {
        let dir = product();
        let root = dir.path();
        commit(
            root,
            "docs/PLAN.md",
            "# Plan\n\n## 1. Scope\n\nOne person.\n\n## Store\n\n## Sync over SSH\n\n```\n## not a heading\n```\n",
            "Plan the store and sync",
            "2026-11-02T09:00:00Z",
        );
        commit(
            root,
            "docs/PLAN.md",
            "# Plan\n\n## Scope\n\n## Sync over HTTP\n\n### Offline first\n",
            "Change the plan",
            "2026-11-25T09:00:00Z",
        );
        note(
            root,
            NoteKind::Change,
            NewNote {
                title: "Sync goes over HTTP".into(),
                why: "SSH keys are a hurdle for most people".into(),
                by: "claude".into(),
                ..NewNote::default()
            },
        )
        .unwrap();
        let project = read(&Tracked::new(root, Kind::Product), ms(NOW_DAY));

        // From the start, the plan was only its title.
        let start = drift(&project, Since::Start).unwrap();
        assert_eq!(start.file, "docs/PLAN.md");
        assert_eq!(start.then, ms("2026-11-01") + 12 * 3_600_000);
        assert!(start.kept.is_empty() && start.gone.is_empty(), "{start:?}");
        assert_eq!(start.added, ["Scope", "Sync over HTTP", "Offline first"]);

        // From a time after the second version: the scope kept without its number.
        let mid = drift(&project, Since::Time(ms("2026-11-10"))).unwrap();
        assert_eq!(mid.then, ms("2026-11-02") + 9 * 3_600_000);
        assert_eq!(mid.kept, ["Scope"]);
        assert_eq!(mid.added, ["Sync over HTTP", "Offline first"]);
        assert_eq!(mid.gone, ["Store", "Sync over SSH"]);
        let titles: Vec<&str> = mid.events.iter().map(|e| e.title.as_str()).collect();
        assert_eq!(
            titles,
            [
                // Decided at noon on the day the plan was written, at nine.
                "Decided: Use SQLite.",
                "Open question: Sync over HTTP or SSH.",
                "Plan changed: sync goes over HTTP.",
            ]
        );
        assert_eq!(mid.events[2].why, "SSH keys are a hurdle for most people");
        assert_eq!(
            mid.summary,
            "1 kept, 2 added, 2 gone; 1 change not confirmed."
        );

        // Before the file was committed at all, everything in it came after.
        let before = drift(&project, Since::Time(ms("2026-10-01"))).unwrap();
        assert_eq!(before.then, ms("2026-10-01"));
        assert_eq!(before.added.len(), 3);

        // Without a plan file there's nothing to compare.
        fs::remove_file(root.join("docs/PLAN.md")).unwrap();
        assert!(drift(&project, Since::Start).is_none());
    }

    /// A cached read is the same as a fresh one, and a new commit or a changed file is seen.
    #[test]
    fn the_cache_keeps_a_read_until_its_sources_change() {
        let dir = product();
        let root = dir.path();
        let tracked = Tracked::new(root, Kind::Product);
        let now = ms(NOW_DAY);
        let mut cache = Cache::new();
        let first = cache.read(&tracked, now);
        assert_eq!(first, read(&tracked, now));
        assert_eq!(cache.read(&tracked, now), first);
        note(
            root,
            NoteKind::Decision,
            NewNote {
                title: "Chose SSH".into(),
                by: "claude".into(),
                ..NewNote::default()
            },
        )
        .unwrap();
        assert_eq!(cache.read(&tracked, now).needs_you.len(), 2);
        commit(
            root,
            "z.txt",
            "z\n",
            "Release 0.3.0",
            "2026-12-01T12:00:00Z",
        );
        let after = cache.read(&tracked, now);
        assert_eq!(after.releases.last().unwrap().version, "0.3.0");
        assert_eq!(after, read(&tracked, now));
    }

    #[test]
    fn tracking_lives_in_the_settings_file_beside_the_rest() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("settings.json");
        assert_eq!(Tracking::from_settings(&file), Tracking::default());
        fs::write(
            &file,
            r#"{"theme":"dark","compass":{"tracked":[{"folder":"/a/b","kind":"research"}],"seen":{"/a/b":5}}}"#,
        )
        .unwrap();
        let tracking = Tracking::from_settings(&file);
        let found = tracking.find(Path::new("/a/b/c")).unwrap();
        assert_eq!(found.kind, Kind::Research);
        assert!(tracking.find(Path::new("/a")).is_none());
        assert_eq!(tracking.seen(Path::new("/a/b")), Some(5));
        let mut changed = tracking.clone();
        assert!(changed.untrack(Path::new("/a/b")));
        assert!(changed.seen.is_empty() && changed.tracked.is_empty());
    }

    #[test]
    fn words_and_dates() {
        assert_eq!(sentence("the `cache` works. Then more"), "The cache works.");
        assert_eq!(sentence("v1.2 is out"), "V1.2 is out.");
        assert_eq!(whole_date("1970-01-02"), Some(1));
        assert_eq!(
            find_date("Last updated: **2026-11-24**."),
            whole_date("2026-11-24")
        );
        assert_eq!(find_date("12026-11-24"), None);
        assert_eq!(release_version("Release v1.2.3: notes"), Some("1.2.3"));
        assert_eq!(release_version("Release notes"), None);
        assert!(is_version("1.0.0-rc.1"));
        assert_eq!(
            parse_decision_heading("### D12 Meta development mode [resolved]"),
            Some((
                "D12".into(),
                "Meta development mode".into(),
                "resolved".into()
            ))
        );
        assert_eq!(parse_decision_heading("### Decisions"), None);
        assert_eq!(
            merged_name("Merge pull request #4 from me/milestone-3"),
            "milestone 3"
        );
    }
}

/// A run's history, read from its `history.jsonl`: each metric's samples, step by step, for
/// the Runs view's charts. Absent values are gaps, never zeros: a metric without a value at
/// a step is simply not there, and its line breaks.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct RunHistory {
    /// Each metric's series, in the order each first appeared in the file.
    pub series: Vec<Series>,
}

/// One metric's samples, sorted by step.
#[derive(Clone, Debug, PartialEq, Serialize)]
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

/// Reads a run's history: the latest lines of `runs/<id>/history.jsonl`, since the file
/// grows by append. Only the tail beyond `MOST_HISTORY_BYTES` is read, from a line's
/// start, and at most the latest `MOST_HISTORY_LINES` complete lines; a final line without
/// a trailing newline counts once it's whole. A line a trainer is still writing doesn't
/// read yet, and a line that can't be read costs only itself. Where two lines observe one
/// metric at one step, the later wins. A replaced or truncated file is read whole by the
/// caller, which reads again whenever the file changed.
pub fn read_history(path: &Path) -> RunHistory {
    use std::io::{Read, Seek, SeekFrom};
    let Ok(file) = fs::File::open(path) else {
        return RunHistory::default();
    };
    let Ok(len) = file.metadata().map(|meta| meta.len()) else {
        return RunHistory::default();
    };
    let mut file = file;
    if len > MOST_HISTORY_BYTES
        && file
            .seek(SeekFrom::Start(len - MOST_HISTORY_BYTES))
            .is_err()
    {
        return RunHistory::default();
    }
    let mut bytes = Vec::new();
    if file.read_to_end(&mut bytes).is_err() {
        return RunHistory::default();
    }
    // The seek cut mid-line: the window's first line is partial, and dropped.
    if len > MOST_HISTORY_BYTES {
        match bytes.iter().position(|b| *b == b'\n') {
            Some(n) => {
                bytes.drain(..n + 1);
            }
            None => bytes.clear(),
        }
    }
    history_series(&bytes)
}

fn history_step(
    value: &serde_json::Value,
) -> Option<(f64, &serde_json::Map<String, serde_json::Value>)> {
    Some((value["step"].as_f64()?, value["metrics"].as_object()?))
}

fn history_series(bytes: &[u8]) -> RunHistory {
    // Each metric keeps its first appearance's place, so the legend follows the file.
    let mut order: Vec<String> = Vec::new();
    // (step's bits, metric's name) -> value, the last line winning, folded in file order.
    let mut seen: std::collections::HashMap<(u64, String), f64> = std::collections::HashMap::new();
    // The latest complete lines: the file grows by append, and a final line without a
    // trailing newline counts once it's whole.
    let text = String::from_utf8_lossy(bytes);
    let mut lines: Vec<&str> = text.lines().collect();
    if lines.len() > MOST_HISTORY_LINES {
        lines.drain(..lines.len() - MOST_HISTORY_LINES);
    }
    for line in lines {
        let Ok(value) = serde_json::from_str::<serde_json::Value>(line) else {
            continue;
        };
        let Some((step, metrics)) = history_step(&value) else {
            continue;
        };
        for (name, number) in metrics {
            let Some(number) = number.as_f64() else {
                continue;
            };
            if !order.iter().any(|known| known == name) {
                order.push(name.clone());
            }
            seen.insert((step.to_bits(), name.clone()), number);
        }
    }
    let mut series: Vec<Series> = order
        .into_iter()
        .map(|metric| Series {
            metric,
            points: Vec::new(),
        })
        .collect();
    for series in series.iter_mut() {
        let metric = series.metric.clone();
        let mut points: Vec<(f64, f64)> = seen
            .iter()
            .filter(|((_, m), _)| *m == metric)
            .map(|((step, _), value)| (f64::from_bits(*step), *value))
            .collect();
        points.sort_by(|a, b| a.0.total_cmp(&b.0));
        // A step observed twice sorts beside itself, both holding the last line's value.
        points.dedup_by(|a, b| a.0 == b.0);
        series.points = points;
    }
    RunHistory { series }
}

#[cfg(test)]
mod history_tests {
    use super::*;
    use std::fs;

    /// A run's history is read as one series a metric, sorted by step, the last line's
    /// value winning at a step said twice; a metric absent from a step is a gap, never a
    /// zero; a line that can't be read costs only itself; and the last line, still being
    /// written, is left out for the next read, when it's whole.
    #[test]
    fn a_runs_history_is_read_as_series_with_later_lines_winning() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("history.jsonl");
        fs::write(
            &file,
            concat!(
                "{\"step\": 40, \"metrics\": {\"val/loss\": 0.31}}\n",
                "{\"step\": 41, \"metrics\": {\"val/loss\": 0.29, \"train/loss\": 0.5}}\n",
                "not json\n",
                "{\"step\": 41, \"metrics\": {\"val/loss\": 0.28}}\n",
                "{\"step\": 42, \"metrics\": {\"val/loss\": 0.27",
            ),
        )
        .unwrap();
        let history = read_history(&file);
        assert_eq!(history.series.len(), 2);
        assert_eq!(history.series[0].metric, "val/loss");
        assert_eq!(
            history.series[0].points,
            vec![(40.0, 0.31), (41.0, 0.28)],
            "the later line wins at step 41"
        );
        assert_eq!(history.series[1].metric, "train/loss");
        assert_eq!(history.series[1].points, vec![(41.0, 0.5)]);
        // The half-written last line isn't taken: once it's whole, it is.
        fs::write(&file, fs::read_to_string(&file).unwrap() + "}}\n").unwrap();
        let history = read_history(&file);
        assert_eq!(
            history.series[0].points,
            vec![(40.0, 0.31), (41.0, 0.28), (42.0, 0.27)]
        );
        // A whole final line without a trailing newline is taken too.
        fs::write(
            &file,
            fs::read_to_string(&file).unwrap()
                + "{\"step\": 43, \"metrics\": {\"val/loss\": 0.26}}",
        )
        .unwrap();
        let history = read_history(&file);
        assert_eq!(
            history.series[0].points,
            vec![(40.0, 0.31), (41.0, 0.28), (42.0, 0.27), (43.0, 0.26)]
        );
    }

    /// A history beyond the byte cap is read from a line's start, whole lines only.
    #[test]
    fn a_long_history_is_read_from_its_tail_whole_lines() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("history.jsonl");
        let mut log = String::new();
        for step in 0..200_000u32 {
            log.push_str(&format!(
                "{{\"step\": {step}, \"metrics\": {{\"loss\": {value:.4}}}}}\n",
                value = f64::from(step) / 1000.0
            ));
        }
        fs::write(&file, log).unwrap();
        let history = read_history(&file);
        let loss = history.metric("loss").expect("the metric");
        assert!(!loss.points.is_empty());
        assert!(
            loss.points.len() <= MOST_HISTORY_LINES,
            "{}",
            loss.points.len()
        );
        for pair in loss.points.windows(2) {
            assert!(pair[0].0 < pair[1].0, "sorted by step");
        }
        // The tail's first point is a whole line's: its step's value is its own.
        let first = loss.points[0];
        let as_written = first.0 / 1000.0;
        assert!(
            (first.1 - as_written).abs() < 0.0001,
            "the value matches its step"
        );
        // And the latest lines are what's kept, the file growing by append: the last
        // sample is the newest step.
        assert_eq!(loss.points.last().map(|(step, _)| *step), Some(199_999.0));
    }
}
