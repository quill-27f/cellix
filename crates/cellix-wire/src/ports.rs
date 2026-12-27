//! A workspace listener and this window's forwarding address (1.57).
use serde::{Deserialize, Serialize};

/// A port something of the workspace listens on.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Listener {
    pub port: u16,
    /// The tab whose program, or one it started, listens.
    pub tab: String,
    /// What listens, as a person reads it: the program and its first words.
    pub command: String,
}

/// A row: a port on the workspace's machine, who listens on it, and where this window
/// forwards it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PortRow {
    /// The remote port: what a row is told by, however the list is sorted or scrolled.
    pub id: u16,
    pub listener: Option<Listener>,
    /// The port this window listens on, on its own computer, when it forwards this one.
    pub local: Option<u16>,
}

/// What a row's button does.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum PortAction {
    /// Opens the port's page in the window's browser, forwarding it where it must.
    Open,
    /// Cancels this window's forward of the port.
    Stop,
}

impl PortAction {
    pub fn label(self) -> &'static str {
        match self {
            Self::Open => "Open in browser",
            Self::Stop => "Stop forwarding",
        }
    }
}

impl PortRow {
    /// The buttons it has, first to last: Stop forwarding only where it's forwarded.
    pub fn actions(&self) -> Vec<PortAction> {
        let mut actions = vec![PortAction::Open];
        if self.local.is_some() {
            actions.push(PortAction::Stop);
        }
        actions
    }

    /// Whether the button does anything: Open needs something listening, or it opens a page
    /// that isn't there.
    pub fn can(&self, action: PortAction) -> bool {
        match action {
            PortAction::Open => self.listener.is_some(),
            PortAction::Stop => true,
        }
    }

    /// The address the row's page is at on this computer: where it's forwarded, else the
    /// port itself (VS Code's Local Address). It is what a press opens.
    pub fn address(&self) -> String {
        format!("localhost:{}", self.local.unwrap_or(self.id))
    }

    /// What stands before the address: an arrow where the port goes somewhere else.
    pub fn lead(&self) -> &'static str {
        if self.local.is_some() {
            "  \u{2192} "
        } else {
            "  "
        }
    }

    /// Who listens, after the address; a port nothing listens on says so on a line of its own
    /// (`reason`).
    pub fn who(&self) -> String {
        match &self.listener {
            Some(l) => format!("  {} \u{b7} {}", l.command, l.tab),
            None => String::new(),
        }
    }

    /// Why Open is dimmed, for the quiet line under a row nothing listens behind: it stays in
    /// view at any width, where beside two buttons it had no room.
    pub fn reason(&self) -> Option<String> {
        self.listener
            .is_none()
            .then(|| format!("nothing listens on {} yet", self.id))
    }

    /// How many lines the row takes: its own, and the reason's under it.
    pub fn lines(&self) -> u16 {
        1 + u16::from(self.listener.is_none())
    }

    /// The address with nothing but its port, for a list too narrow for "localhost:": a port
    /// is never cut, so this is the least a row says of where it goes.
    pub fn address_least(&self) -> String {
        self.local.unwrap_or(self.id).to_string()
    }
}
