//! The map of a file beside its code (1.107). A window says how many rows it has for one, and
//! the server sends the bars of the file's words, then again only the rows that change.

use serde::{Deserialize, Serialize};

use crate::state::{EditedLines, ObjectId, Token};

/// First window that can ask.
pub const SINCE: u16 = 107;
/// The most rows of a map.
pub const MOST_ROWS: u16 = 512;
/// The most runs of changed lines down its edge.
pub const MOST_EDITED: usize = 4096;

/// A word, in 256ths of its row.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Bar {
    pub x: u8,
    pub y: u8,
    pub w: u8,
    pub token: Option<Token>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Map {
    pub id: ObjectId,
    /// The rows it was made for: what was asked.
    pub rows: u16,
    /// The file's lines.
    pub lines: u32,
    /// The rows that aren't as they were last sent, whole.
    pub changed: Vec<(u16, Vec<Bar>)>,
    /// The lines that differ from the last commit, where they aren't as last sent.
    pub edited: Option<Vec<EditedLines>>,
}
