//! The Explorer's right-click menu in a window drawn from data (1.107): what it does to the
//! workspace's files. Every path is from the workspace's folder, with "/" between names, and
//! empty for that folder itself.

use serde::{Deserialize, Serialize};

/// First window with the menu.
pub const SINCE: u16 = 107;

/// The most rows one press acts on.
pub const MOST: usize = 10_000;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Press {
    /// A new file, which opens in the window that asked, or a new folder.
    New {
        dir: String,
        name: String,
        folder: bool,
    },
    Rename {
        path: String,
        name: String,
    },
    /// Asks first, as the workspace's question.
    Delete(Vec<String>),
    /// Holds files to paste in a folder here.
    Copy {
        paths: Vec<String>,
        cut: bool,
    },
    Paste(String),
    /// Copies the paths themselves, a line each.
    Paths {
        paths: Vec<String>,
        relative: bool,
    },
    /// Opens it on the window's own computer, or brings it there.
    Offer {
        open: crate::files::Open,
        path: String,
    },
    /// Sends a file to the window's terminal, which saves it on the person's computer: kitty's
    /// file transfer.
    SaveToLocal(String),
    /// Brings `local`, a file on that computer, into a folder here the same way.
    Receive {
        dir: String,
        local: String,
    },
    /// Stops the transfer under way.
    StopTransfer,
    #[serde(other)]
    Unknown,
}

/// What the menu offers besides what every window's does.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Facts {
    /// Files are held, to paste.
    #[serde(default)]
    pub held: bool,
    /// The window's computer can open a file itself.
    #[serde(default)]
    pub opens: bool,
    /// That computer is another one than the workspace's.
    #[serde(default)]
    pub remote: bool,
    /// The window's terminal takes and sends files.
    #[serde(default)]
    pub transfers: bool,
    /// One is on its way, which Esc stops.
    #[serde(default)]
    pub moving: bool,
    /// An agent is connected as to an editor, and is told what's selected.
    #[serde(default)]
    pub heard: bool,
}
