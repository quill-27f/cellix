//! What a notebook's cells printed (1.107). A notebook's words are its document's, with a
//! hidden line above each cell giving its number. What the cells printed isn't in those words,
//! so a window that watches the document is sent it beside them, and lays the page out itself.
//! It goes in the batch of the edit that numbered the cells, never in one before.

use serde::{Deserialize, Serialize};

use crate::state::ObjectId;

pub const SINCE: u16 = 107;
/// The longest line sent. No pane shows more of one.
pub const MOST_LINE: usize = 4 << 10;
/// What the cells of one notebook may come to. Those past it say they're left out.
pub const MOST_BYTES: usize = 512 << 10;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Kind {
    #[default]
    Text,
    Error,
    #[serde(other)]
    Unknown,
}

/// One thing a cell printed: the lines a page shows, and how many more there are.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Output {
    pub kind: Kind,
    pub text: String,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub more: u64,
}

/// What stands under one cell.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cell {
    /// The number it last ran as.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub count: Option<u64>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub running: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub outputs: Vec<Output>,
}

fn is_zero(n: &u64) -> bool {
    *n == 0
}

impl Cell {
    pub fn cost(&self) -> usize {
        let printed = self.outputs.iter().map(|o| 32 + o.text.len());
        32 + printed.sum::<usize>()
    }
}

/// The cells that changed, by their numbers, or every one that has something under it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cells {
    pub id: ObjectId,
    /// The cells not named have nothing under them.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub whole: bool,
    pub cells: Vec<(u32, Cell)>,
}
