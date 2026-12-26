//! What a client reads from a workspace without drawing it: the terminal client's bar, its
//! layer and Agents column, and Desktop's sidebar, alerts and quit. Times are ages in
//! milliseconds, since an `Instant` means nothing in another process.

use cellix_render::Icon;
use serde::{Deserialize, Serialize};

/// What a workspace's tile in the bar says.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum TileState {
    NeedsYou,
    Working,
    /// An agent finished its turn this long ago.
    Done {
        ago_ms: u64,
    },
    /// This many sessions stopped with the machine.
    Stopped(u32),
    /// Something's running, with nothing to say about it.
    Idle,
    #[default]
    Nothing,
    #[serde(other)]
    Unknown,
}

/// How much an agent wants the person, which is the order the list keeps.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Urgency {
    NeedsYou,
    /// Finished while nobody was looking at it, until somebody does.
    Done,
    Working,
    Idle,
    #[serde(other)]
    Unknown,
}

/// One agent in the list.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentRow {
    pub icon: Icon,
    pub name: String,
    pub urgency: Urgency,
    /// How long since what it's doing last changed, if it ever said.
    pub ago_ms: Option<u64>,
    /// What it's asking, while it needs you.
    pub detail: String,
    /// Its own session's id.
    pub session: String,
    /// The agent that started it, by session id.
    pub parent: Option<String>,
    /// The slot of the colour of the lead over it, where one is. (1.46)
    #[serde(default, deserialize_with = "crate::or_default")]
    pub hangs: Option<u8>,
    /// The slot of its own colour, where it's a lead with helpers. (1.46)
    #[serde(default, deserialize_with = "crate::or_default")]
    pub leads: Option<u8>,
    /// Whether a lead's helpers are folded away; none where it has none. (1.46)
    #[serde(default, deserialize_with = "crate::or_default")]
    pub folded: Option<bool>,
    /// It's no agent but the line over those whose starter isn't here. (1.46)
    #[serde(default, deserialize_with = "crate::or_default")]
    pub heading: bool,
}

/// What waits, as `inbox::Kind` has it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum InboxKind {
    Permission,
    Plan,
    Finished,
    Reply,
    TestFailed,
    Context,
    Compass,
    Clash,
    /// An agent asks the person a question to answer, not leave to do something. (1.21)
    /// A peer before 1.21 is sent `Permission` in its place, which it raises as needing you.
    Question,
    #[serde(other)]
    Unknown,
}

impl InboxKind {
    /// The kind as a peer at `minor` reads it: a question is a request for leave below 1.21,
    /// where it would be dropped as unknown. Both ends send through it, the server's Summary
    /// and a window's shared inbox in Chrome alike.
    pub fn for_minor(self, minor: u16) -> Self {
        match self {
            Self::Question if minor < 21 => Self::Permission,
            kind => kind,
        }
    }
}

/// Where a press on a waiting item goes, in its workspace.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum InboxTarget {
    /// An agent's session, by the agent's name.
    Session(String),
    Plan,
    /// A comment, by its number.
    Thread(u32),
    Tests,
    Compass,
    #[serde(other)]
    Unknown,
}

/// One thing waiting for the person.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct InboxItem {
    pub kind: InboxKind,
    /// Stays the same while it's the same thing.
    pub key: String,
    pub title: String,
    pub detail: String,
    pub ago_ms: u64,
    pub target: InboxTarget,
    /// Whether Allow and Deny on its row answer it.
    pub answerable: bool,
    /// The workspace's folder, which a press goes to. Empty in a workspace's own `Summary`.
    pub folder: String,
    /// What the workspace is called.
    pub place: String,
    /// Whether it's the workspace the list is shown in.
    pub here: bool,
    /// Which time it was noted, no two the same, for a press to name what the window showed
    /// (`WireCommand::DismissShown`, 1.34). 0, and left out, from a server before.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub occurrence: u64,
    /// The request as its card shows it, a line each, for a row that answers it (#172, 1.43):
    /// sent only to a window that answers from its list (`Caps::list_answers`), and none for a
    /// request its card shows more of than words, or one too long to send. Empty otherwise.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub words: Vec<String>,
    /// The request offers Allow once, as its card does: never Always in its place.
    #[serde(default, skip_serializing_if = "is_false")]
    pub allow_once: bool,
    /// The request offers Deny once.
    #[serde(default, skip_serializing_if = "is_false")]
    pub reject_once: bool,
}

impl InboxItem {
    /// Begins the key of a session that may still be running, as Cellix ended before it was known
    /// to have stopped.
    pub const RUNS: &str = "runs:";
    /// Begins the key of a session that ended with Cellix's server.
    pub const ENDED: &str = "ended:";
    /// Begins the key of an agent that ran on after the person stopped it, and has stopped since:
    /// the name its record is kept by follows, whose card resumes it.
    pub const STOPPED_SINCE: &str = "stopped-since:";

    /// Begins the key of an agent's wish to start another, which its card asks: a press shows
    /// that card, with the tab of the agent that asks where that's known.
    pub const START: &str = "start:";

    /// Begins the key of a notebook's kernel that nobody saw end: a press opens that notebook,
    /// which its server knows by the key (#322). The kind stays `Finished`, all that a window of
    /// before knows of it.
    pub const KERNEL: &str = "kernel:";

    /// Begins the key of what came of a stop asked for on the Machine page, where not all of it is
    /// known to have ended (#381). It's the window's own row, in no workspace's list: a press
    /// opens Machine.
    pub const STOP: &str = "stop:";

    /// Whether the row of `key` is a note rather than something done, whatever its kind: it's
    /// marked so, and stays until the person dismisses it, through a press and Clear finished.
    pub fn is_note(key: &str) -> bool {
        key.starts_with(Self::KERNEL) || key.starts_with(Self::STOP)
    }

    /// Whether `key` is of a session of an earlier Cellix, which none here is known to be: a
    /// press on its row lists the agents, never brings one forward (codex-review on #347).
    pub fn of_none_here(key: &str) -> bool {
        key.starts_with(Self::RUNS) || key.starts_with(Self::ENDED)
    }

    /// What the button on the row of `key` says, where that isn't its kind's own word: the same
    /// in the terminal and in Desktop.
    pub fn press(key: &str) -> Option<&'static str> {
        if Self::of_none_here(key) {
            Some("Show Agents")
        } else if key.starts_with(Self::STOPPED_SINCE) {
            Some("Show to Resume")
        } else if key.starts_with(Self::START) {
            Some("Show Question")
        } else if key.starts_with(Self::KERNEL) {
            Some("Open Notebook")
        } else if key.starts_with(Self::STOP) {
            Some("Open Machine")
        } else {
            None
        }
    }

    /// The same, where the row may be one no tab is known for, `unknown`, as its target
    /// without a name says: a press on that lists the agents (#365).
    pub fn pressed(key: &str, unknown: bool) -> Option<&'static str> {
        Self::press(key).or(unknown.then_some("Show Agents"))
    }
}

impl InboxItem {
    /// What a row answering this request was drawn from, as both ends make it: its words and
    /// what it offers, each field length-prefixed so no two requests trade characters between
    /// fields (#172). A window sends it back with its answer, and the workspace makes it again
    /// from the request as it stands, so an answer to words that have changed is refused.
    pub fn shown(&self) -> u64 {
        shown(&self.words, self.allow_once, self.reject_once)
    }
}

/// `InboxItem::shown`, from the request's parts.
pub fn shown(words: &[String], allow_once: bool, reject_once: bool) -> u64 {
    // FNV-1a, 64 bits: stable across builds and machines, as `DefaultHasher` isn't.
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    let mut eat = |bytes: &[u8]| {
        for &b in bytes {
            hash ^= u64::from(b);
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
    };
    eat(&(words.len() as u64).to_le_bytes());
    for line in words {
        eat(&(line.len() as u64).to_le_bytes());
        eat(line.as_bytes());
    }
    eat(&[u8::from(allow_once), u8::from(reject_once)]);
    hash
}

/// The tabs of the layer above the workspaces.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum AboveTab {
    Workspaces,
    Projects,
    Notifications,
    /// Came with 1.47. An older peer reads it as `Unknown`, and keeps the page it has.
    Machine,
    #[serde(other)]
    Unknown,
}

/// The room the status bar wants, in columns: where its trailing items start, if it has
/// them, and all it needs with nothing cut.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct StatusRoom {
    pub tail: Option<u16>,
    pub full: u16,
}

/// Where a Quit asked in a client stands.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum QuitResult {
    #[default]
    Idle,
    Pending,
    Cancelled,
    Stopped,
    Kept,
    #[serde(other)]
    Unknown,
}

/// An agent that was started and has no tab: a Stop goes through without it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MayRunOn {
    pub name: String,
    /// It's still starting; else it doesn't answer.
    pub starting: bool,
}

/// What Desktop's quit reads: today's `ClientState`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuitState {
    /// Whether the sessions can be kept running.
    pub can_keep: bool,
    /// Whether anything runs that Stop would end.
    pub has_jobs: bool,
    /// Whether a file has unsaved edits.
    pub dirty: bool,
    pub result: QuitResult,
    /// What Stop and Quit would end, as this window would be told: each program by name, then
    /// the other windows. `stop` names it all, and is what a Stop chosen from it carries
    /// (`WireCommand::StopShown`), so nothing else is ended. None from before 1.34 (#107).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ends: Vec<String>,
    /// Those of `ends` a Stop may not reach, so nobody is promised their end: not part of what
    /// `stop` names, as it changes with an agent that's the same (1.47, #347).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub may_run_on: Vec<MayRunOn>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stop: Option<String>,
    /// Why the last Stop this window chose was let go, nothing stopped: its dialog comes back
    /// saying so. None from before 1.34, which Desktop reads as a plain Cancelled (#107).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refused: Option<String>,
}

/// A workspace as the client's chrome sees it. Sent when it changes, at most twice a second.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Summary {
    pub title: String,
    pub folder: String,
    pub branch: Option<String>,
    pub tile: TileState,
    pub agents: Vec<AgentRow>,
    pub inbox: Vec<InboxItem>,
    /// Keys this window may announce. Empty means mirror silently.
    /// Older servers omit this and leave notification policy to Desktop. (1.10)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub announce: Option<Vec<String>>,
    /// How many sessions stopped with the machine.
    pub stopped: u32,
    /// Whether the workspace asks a question every client shows (`App::asking`).
    pub asking: bool,
    pub status: StatusRoom,
    pub quit: QuitState,
    /// Whether Compass is showing.
    pub compass: bool,
    /// The server's Cellix version.
    pub version: String,
    /// How full the front agent's context is, in percent, where its transcript says. (1.1)
    #[serde(default)]
    pub context: Option<u8>,
    /// Whether the workspace has changes to review. (1.1)
    #[serde(default)]
    pub changes: bool,
    /// The other windows attached to the workspace, without this one (1.25, #108).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub others: Vec<Elsewhere>,
    /// Set while memory is short on the machine the workspace runs on; absent from an older
    /// server, and None, is not short. (1.47)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub memory_short: Option<MemoryShort>,
}

/// Memory that is short. (1.47)
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemoryShort {
    /// The bytes free, where the system says.
    #[serde(default)]
    pub free: Option<u64>,
}

/// Another window attached to the same workspace: its view, what kind of client it is and
/// the machine it runs on, where it said (1.25, #108).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Elsewhere {
    pub view: u32,
    pub kind: crate::ClientKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub machine: Option<String>,
}

impl Summary {
    /// A client may drain several summaries in one poll. Preserve delivery
    /// for rows that are still present until its inbox has seen them.
    pub fn carry_announcements(&mut self, earlier: &Self) {
        let (Some(next), Some(old)) = (&mut self.announce, &earlier.announce) else {
            return;
        };
        for key in old {
            if next.len() == 100 {
                break;
            }
            if !next.contains(key) && self.inbox.iter().rev().take(100).any(|i| i.key == *key) {
                next.push(key.clone());
            }
        }
    }
}

fn is_zero(n: &u64) -> bool {
    *n == 0
}

fn is_false(b: &bool) -> bool {
    !*b
}
