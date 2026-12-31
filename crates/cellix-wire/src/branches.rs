//! Switching branches from a window drawn from data (1.107): the workspace lists its
//! repository's branches, and moves to one it has, or to a new one.

use serde::{Deserialize, Serialize};

/// First window with the list.
pub const SINCE: u16 = 107;

/// What stands by the branch checked out, where another says how long ago it moved.
pub const HERE: &str = "current";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Press {
    List,
    Switch(String),
    New(String),
    #[serde(other)]
    Unknown,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct List {
    /// The serial of the press it answers.
    pub serial: u64,
    /// Each branch's name and when it last moved, the one checked out first.
    pub rows: Vec<(String, String)>,
}
