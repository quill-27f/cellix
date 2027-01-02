//! The card in a window's corner that offers to install what a file's language, or the browser,
//! needs (1.107).

use serde::{Deserialize, Serialize};

use crate::state::ObjectId;

/// First window with the card.
pub const SINCE: u16 = 107;

/// The button that copies the command in the card's words, which the window does by itself.
pub const COPY_COMMAND: &str = "Copy Command";

/// The offer to keep what runs here past logout, whose command the window copies itself. Any
/// other offer's Copy Command is the server's to answer.
pub const LINGER_TITLE: &str = "Agents here stop when you disconnect";

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Offer {
    /// The file it's for, or 0 where it's for the whole workspace, as the browser's is.
    pub file: ObjectId,
    pub title: String,
    /// What's under the title, one paragraph, a command in it between backticks.
    pub words: String,
    /// The answer first.
    pub buttons: Vec<String>,
    /// While it installs: the title and the words in place of those, with nothing to press.
    pub busy: Option<(String, String)>,
}

/// A press on the card as it stood.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Answer {
    /// The title it had, so a press on an offer that has changed since does nothing.
    pub title: String,
    pub button: String,
}
