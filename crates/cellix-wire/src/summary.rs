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
}

/// The tabs of the layer above the workspaces.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum AboveTab {
    Workspaces,
    Projects,
    Notifications,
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
