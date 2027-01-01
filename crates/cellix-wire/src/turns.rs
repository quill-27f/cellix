//! Every turn of a big chat in a window drawn from data (1.107): its transcript's page holds
//! only the last of it, so all of it is read, or searched, on the server when asked.

use crate::git::List;
use serde::{Deserialize, Serialize};

/// First window that can ask.
pub const SINCE: u16 = 107;

/// The most letters looked for.
pub const LETTERS: usize = 1_000;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Press {
    /// Reads every turn of the chat whose page the act is for, and opens them as text.
    All,
    /// Lists where the words are in any of its turns.
    Find(String),
    /// Stops whichever is under way.
    Stop,
    /// A row of the list the act `list` asked for.
    Pick { list: u64, index: u32 },
    #[serde(other)]
    Unknown,
}

/// What's under way for the window, and what it came to.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Told {
    /// Esc stops it.
    pub running: bool,
    pub list: Option<List>,
}
