//! What a window drawn from data names at its prompt (1.107): a program's tab, and the file a
//! review is saved as.

use serde::{Deserialize, Serialize};

/// First window with these.
pub const SINCE: u16 = 107;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Press {
    /// The name of the act's program's tab. Nothing gives it back its program's own.
    Tab(String),
    /// Asks what to offer as the saved review's name (`Change::ReviewName`).
    Review,
    SaveReview(String),
    #[serde(other)]
    Unknown,
}
