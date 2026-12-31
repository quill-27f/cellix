//! The page of a window with nothing open: what it can't know itself, as facts, and its
//! presses (1.107). Its words, its places and how it's drawn are the window's own.

use serde::{Deserialize, Serialize};

/// First window with the page.
pub const SINCE: u16 = 107;
/// How many files and folders opened lately it lists.
pub const RECENT_SHOWN: usize = 5;
/// How many agents found on the machine it offers to start.
pub const AGENTS_SHOWN: usize = 3;

/// A folder or file opened lately: its name, and the folder it's in as a person types it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Recent {
    pub name: String,
    pub within: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Page {
    /// The first agent that runs here, by name.
    pub running: Option<String>,
    /// A terminal or an agent stands in the side pane.
    pub beside: bool,
    /// VS Code's settings are there, and haven't been brought across.
    pub vscode: bool,
    /// The agents found on the machine: each one's name, and the program whose mark it wears.
    /// Its command stays with the workspace.
    pub agents: Vec<(String, String)>,
    pub commented: bool,
    pub harness: bool,
    pub tracked: bool,
    pub recent: Vec<Recent>,
}

/// What is pressed, with what the window was shown there, so a list that moved since never
/// opens or starts something else.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Press {
    Agent(u16, String),
    Recent(u16, Recent),
    /// Make a file of this name in the workspace's folder, and open it.
    NewDocument(String),
    Guide,
    ImportVsCode,
    #[serde(other)]
    Unknown,
}
