//! Agent Context as a window drawn from data holds it (1.107): what an agent works from in the
//! project, each row named by its place in its list. The server keeps the files' paths.

use serde::{Deserialize, Serialize};

/// First window with the view.
pub const SINCE: u16 = 107;

/// The most of each list a window is sent.
pub const MOST: usize = 1_000;
/// The most letters of a row's words a window is sent.
pub const LETTERS: usize = 300;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Row {
    Check(u32),
    Instruction(u32),
    Item(u32),
    /// A skill the session was told of that isn't in a file here, as a plugin's.
    Listed(u32),
    File(u32),
    #[serde(other)]
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Press {
    /// Reads it, for the agent running here if there is one, and keeps the window told.
    Show,
    Hide,
    /// The agent after the one shown.
    Next,
    /// Opens a row of the list with this serial.
    Open {
        serial: u64,
        row: Row,
    },
    #[serde(other)]
    Unknown,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Check {
    pub message: String,
    /// It changes what the agent does, rather than how well.
    pub warns: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Instruction {
    pub name: String,
    /// The place it's read in, for one the agent finds itself.
    pub number: Option<u32>,
    pub depth: u16,
    pub imported: bool,
    /// Read only once the agent works in its folder.
    pub later: bool,
    pub scope: String,
    pub lines: u32,
    /// Longer than the agent reads.
    pub over: bool,
    pub exists: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Kind {
    #[default]
    Skill,
    Subagent,
    Command,
    Hook,
    Mcp,
    #[serde(other)]
    Extension,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Item {
    pub kind: Kind,
    pub name: String,
    pub about: String,
    pub scope: String,
}

/// A file the session read or changed.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct File {
    pub name: String,
    pub folder: String,
    pub reads: u32,
    pub edited: bool,
    /// It changed since the session read it.
    pub stale: bool,
    pub tokens: u64,
}

/// What fills the context, in tokens.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Usage {
    pub window: u64,
    pub total: u64,
    pub before: u64,
    pub since: u64,
    /// The bar's parts: the system and its tools, instructions, listings, files, conversation.
    pub parts: [u64; 5],
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Page {
    pub serial: u64,
    pub agent: String,
    /// Whether anything has been read for this agent yet.
    pub loaded: bool,
    /// The agent's sessions are read, so what its last one read is listed.
    pub sessions: bool,
    /// When the session last wrote its transcript, in seconds since 1970.
    pub wrote: Option<u64>,
    pub usage: Option<Usage>,
    pub checks: Vec<Check>,
    pub instructions: Vec<Instruction>,
    pub items: Vec<Item>,
    /// Skills with no file here: the name, and what it's for.
    pub listed: Vec<(String, String)>,
    pub files: Vec<File>,
}
