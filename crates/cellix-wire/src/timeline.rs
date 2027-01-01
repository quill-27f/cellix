//! A file's history under the Explorer (1.107): the newest commits that changed it. The server
//! reads git, and a window opens one by its hash.

use serde::{Deserialize, Serialize};

use crate::state::ObjectId;

/// First window that can ask.
pub const SINCE: u16 = 107;
/// Commits listed; the rest are in the file's whole history.
pub const SHOWN: usize = 6;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Press {
    /// Follow the act's document.
    Show,
    /// Follow none.
    Hide,
    /// What commit `0` did to the act's document.
    Open(String),
    #[serde(other)]
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Commit {
    pub hash: String,
    pub summary: String,
    /// Seconds since 1970.
    pub time: i64,
    /// The agent that made it, where the audit trail says one did.
    pub agent: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Told {
    pub id: ObjectId,
    /// Its name; empty for a file with no history to have, as one outside the workspace.
    pub name: String,
    pub reading: bool,
    /// How many there are, and the newest of them.
    pub total: u32,
    pub commits: Vec<Commit>,
}
