//! The folder finder of a window drawn from data (1.107): the workspace lists and ranks the
//! folders of its own machine for what's typed, and keeps their paths. A pick names a row of
//! the last search it answered.

use serde::{Deserialize, Serialize};

/// First window with the finder.
pub const SINCE: u16 = 107;

/// What a row says of the folder a typed path names: there's nowhere further to go in it.
pub const THIS_FOLDER: &str = "this folder";

/// What a new folder starts with, beside the folder itself.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Starts {
    pub git: bool,
    pub harness: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Press {
    /// The first of a finder just opened is `fresh`, and what an earlier one listed is let go.
    Search {
        fresh: bool,
        text: String,
        starts: Starts,
    },
    /// Open the row, or with none, the folder that was typed.
    Pick { search: u64, row: Option<u32> },
    #[serde(other)]
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Row {
    /// Between groups.
    Gap,
    /// A quiet line, as the path a new folder will have.
    Note(String),
    /// A folder as a person types it, its own name, and a word about it.
    Folder {
        written: String,
        name: String,
        note: String,
    },
    /// Make this folder and open it.
    New {
        written: String,
        harness: bool,
    },
    /// Why it can't be made.
    Cant {
        written: String,
        why: String,
    },
    /// Whether a new folder starts a git repository, and has its harness set up.
    Git(bool),
    Harness(bool),
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct List {
    /// The serial of the search it answers.
    pub search: u64,
    pub rows: Vec<Row>,
    /// The row picked first.
    pub selected: u32,
}
