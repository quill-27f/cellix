//! Git's lists in a window drawn from data (1.107): stashes to apply, pop or drop, the commits
//! that changed a file, and what a file can be compared with. The workspace lists them, and
//! keeps what each row stands for.

use crate::source::Keep;
use serde::{Deserialize, Serialize};

/// First window with the lists.
pub const SINCE: u16 = 107;

/// The most of what a window copied that's compared with.
pub const MOST_COPIED: usize = 1 << 20;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum StashPick {
    Apply,
    Pop,
    Drop,
}

/// What to do about a file's conflicts from a line of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Conflict {
    Next,
    Previous,
    Compare,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Press {
    /// Lists the stashes, for one to be done this with.
    Stashes(StashPick),
    /// Pops the newest.
    PopLatest,
    Stash {
        keep: Keep,
        message: String,
    },
    /// Lists the commits that changed the act's file.
    History,
    /// Lists what the act's file can be compared with, with what this window copied last.
    Compare {
        copied: Option<String>,
    },
    Conflict {
        line: u32,
        how: Conflict,
    },
    /// A row of the list the act `list` asked for.
    Pick {
        list: u64,
        index: u32,
    },
    #[serde(other)]
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Row {
    pub label: String,
    /// At the row's far end.
    pub note: String,
    /// Space over it, apart from the rows before.
    pub apart: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct List {
    /// The serial of the act it answers.
    pub serial: u64,
    /// What the empty field says.
    pub hint: String,
    pub rows: Vec<Row>,
}
