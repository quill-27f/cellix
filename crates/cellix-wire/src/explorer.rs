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
}
