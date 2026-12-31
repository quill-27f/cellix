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
    /// Raw output number and page stamp. Text remains the fallback.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub picture: Option<(u32, u64)>,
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
    /// The notebook's kernel, where the window doesn't have it as it is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kernel: Option<Kernel>,
}

/// What a kernel is doing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Doing {
    #[default]
    NotStarted,
    Idle,
    /// With this many cells sent and not done.
    Running(u32),
    Stopping,
    /// It was told to stop, and nobody saw it end.
    MayRun,
    #[serde(other)]
    Unknown,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Kernel {
    pub name: String,
    /// What a new cell is written in.
    pub language: String,
    pub doing: Doing,
}

/// What a person does to a notebook. Its code is what the window showed (`digest`): the server
/// runs no other, as someone may have changed it on the way.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Press {
    /// Runs the code cell line `line` is in.
    Run {
        line: u32,
        code: u64,
    },
    All {
        code: u64,
    },
    Interrupt,
    Restart,
    Clear,
    #[serde(other)]
    Unknown,
}

/// A number for the code of these cells in their order, the same in every version: FNV-1a over
/// each one's bytes and its end.
pub fn digest<'a>(cells: impl IntoIterator<Item = &'a str>) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    for code in cells {
        // 0xff ends a cell: it's in no text.
        for byte in code.bytes().chain([0xff]) {
            hash = (hash ^ u64::from(byte)).wrapping_mul(0x100_0000_01b3);
        }
    }
    hash
}
