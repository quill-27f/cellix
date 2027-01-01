//! What a window drawn from data names at its prompt (1.107): a program's tab, and the file a
//! review is saved as. And what the menu of a tab does, which goes by the tab, not a path.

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
    /// The rows of the menu of the act's program's tab, in words (`Change::Menu`).
    Menu,
    /// Closes the files with nothing unsaved, but the act's.
    CloseOthers,
    /// Closes every file with nothing unsaved.
    CloseAll,
    /// Copies the path of the act's file, from the workspace's folder if `relative`.
    Path {
        relative: bool,
    },
    /// Opens the notes on the act's file.
    Notes,
    /// Opens the act's file on the computer the window is on.
    Offer(crate::files::Open),
    #[serde(other)]
    Unknown,
}
