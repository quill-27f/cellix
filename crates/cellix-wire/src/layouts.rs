//! The person's own layouts of the side pane, kept on the workspace's machine, and what a window
//! drawn from data asks of them (1.107). A window cuts its own pane; the workspace keeps the
//! list, and starts a layout's sessions.

use serde::{Deserialize, Serialize};

use crate::state::ObjectId;

pub const SINCE: u16 = 107;

/// One cut of a pane: the group it divides, whether the new one is at its right, and the
/// percent the first keeps.
pub type Cut = (u16, bool, u16);

/// A layout the person saved.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Saved {
    pub name: String,
    pub cuts: Vec<Cut>,
    /// The side pane's columns, the line beside the file included.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<u16>,
    /// Under the file, where there's room beside it, and the rows it was dragged to there.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub under: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<u16>,
    /// The agents' own page.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub agents: bool,
    /// The group each session it starts goes in, in the order they start.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub starts: Vec<u16>,
}

/// What the workspace has of them.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct List {
    /// In the person's order.
    pub saved: Vec<Saved>,
    /// The layout the workspace opened in, by its number, which a window takes as it opens.
    #[serde(default)]
    pub opened: u16,
    /// How the pane last stood in a window, which the next to open takes, over a restart too.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub standing: Option<Box<Standing>>,
}

/// How a window's pane is cut, and which program is where.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Standing {
    /// The layout in use, by its number.
    pub layout: u16,
    pub cuts: Vec<Cut>,
    pub agents: bool,
    pub zoom: bool,
    /// The side pane's columns, where the person chose them.
    pub width: Option<u16>,
    /// Under the file, where there's room beside it, and the rows it was dragged to there.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub under: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<u16>,
    /// The programs and the group each is in.
    pub groups: Vec<(ObjectId, u16)>,
    /// The program in front of each group.
    pub front: Vec<(u16, ObjectId)>,
}

impl List {
    pub fn is_empty(&self) -> bool {
        self.saved.is_empty() && self.opened == 0 && self.standing.is_none()
    }
}

/// The window's splits as they are, to keep under a name.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Save {
    pub name: String,
    /// Starts the same agents in it again.
    pub start: bool,
    /// New workspaces open in it.
    pub default: bool,
    pub cuts: Vec<Cut>,
    pub width: Option<u16>,
    /// Under the file, where there's room beside it, and the rows it was dragged to there.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub under: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<u16>,
    pub agents: bool,
    /// The programs and the group each is in.
    pub groups: Vec<(ObjectId, u16)>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Press {
    Save(Box<Save>),
    /// The window's pane stands so now.
    Stand(Box<Standing>),
    /// Starts what the layout called `name` starts in these groups, which are empty in the
    /// window that chose it.
    Start {
        name: String,
        groups: Vec<u16>,
    },
    #[serde(other)]
    Unknown,
}
