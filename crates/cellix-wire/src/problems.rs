//! The Problems list of a window drawn from data (1.107): what the language servers and the
//! project's commands found, sent while a window has the list open. A press names the problem
//! as it was shown, so one that has gone since opens nothing else.

use serde::{Deserialize, Serialize};

/// First window with the list.
pub const SINCE: u16 = 107;

/// The most problems sent, and the most bytes of one's words.
pub const MOST: usize = 1000;
pub const WORDS: usize = 4096;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Item {
    pub error: bool,
    /// From 0.
    pub line: u32,
    pub message: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct File {
    /// From the workspace's folder.
    pub name: String,
    pub items: Vec<Item>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct List {
    pub files: Vec<File>,
    /// Problems past the most that are sent.
    #[serde(default)]
    pub more: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Press {
    /// Send the list, and keep it as it is, or stop.
    Watch(bool),
    /// Go to where it is.
    Open { file: String, item: Item },
    /// Hold a comment about it that asks the agent, as this window's draft `draft`.
    Ask {
        file: String,
        item: Item,
        draft: u64,
    },
    #[serde(other)]
    Unknown,
}
