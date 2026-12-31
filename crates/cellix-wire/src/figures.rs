//! Visible pictures in rendered documents (1.107). The page sets their width.
//! Only the host resolves a source. The bitmap ledger carries the pixels.

use crate::state::ObjectId;
use serde::{Deserialize, Serialize};

pub const SINCE: u16 = 107;
pub const MOST: usize = 32;
pub const MAX_WIDTH: u16 = 8192;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Source {
    /// A Markdown image line. Check its path again, even on a predicted edit.
    Project { line: u32, digest: u64 },
    /// The output's position in the notebook and the reading that named it.
    Printed { cell: u32, output: u32, stamp: u64 },
    #[serde(other)]
    Unknown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Slot {
    pub source: Source,
    pub width: u16,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Want {
    pub id: ObjectId,
    pub revision: u64,
    pub slot: Slot,
}

/// Replaces the whole window's list. An empty one releases every picture.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Watch {
    pub generation: u64,
    pub visible: Vec<Want>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Picture {
    pub bitmap: u64,
    /// Size at the width requested, before reduction for the ledger.
    pub width: u32,
    pub height: u32,
}

/// One entry per slot in this watch, in order. None leaves the text alternative.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Shown {
    pub generation: u64,
    pub pictures: Vec<Option<Picture>>,
}
