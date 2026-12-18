//! The Ports list as data: what a workspace's programs listen on and what a window forwards,
//! as rows with a stable id each (the remote port) and the actions a row offers. Every client
//! lays out and draws the same rows; a press resolves to `(id, action)`, so a window that
//! draws from state can send it as it is.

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

    /// What a narrow list says instead.
    pub fn short(self) -> &'static str {
        match self {
            Self::Open => "Open",
            Self::Stop => "Stop",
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

    /// Where it's forwarded, then who listens: what stands after its number.
    pub fn parts(&self) -> (String, String) {
        let forward = self
            .local
            .map(|local| format!("  \u{2192} localhost:{local}"))
            .unwrap_or_default();
        let who = match &self.listener {
            Some(l) => format!("  {} \u{b7} {}", l.command, l.tab),
            None => "  nothing listens now".to_string(),
        };
        (forward, who)
    }
}

/// The rows: every port listened on, and forwards of ports nothing listens on now, by port.
/// `forwards` are `(remote, local)`.
pub fn rows(listeners: &[Listener], forwards: &[(u16, u16)]) -> Vec<PortRow> {
    let local = |port: u16| forwards.iter().find(|f| f.0 == port).map(|f| f.1);
    let mut rows: Vec<PortRow> = listeners
        .iter()
        .map(|l| PortRow {
            id: l.port,
            listener: Some(l.clone()),
            local: local(l.port),
        })
        .collect();
    for (remote, local) in forwards {
        if !rows.iter().any(|r| r.id == *remote) {
            rows.push(PortRow {
                id: *remote,
                listener: None,
                local: Some(*local),
            });
        }
    }
    rows.sort_by_key(|r| r.id);
    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    fn listener(port: u16) -> Listener {
        Listener {
            port,
            tab: "Terminal".into(),
            command: "node server.js".into(),
        }
    }

    #[test]
    fn rows_join_listeners_and_forwards_by_the_remote_port() {
        let rows = rows(
            &[listener(5173), listener(3000)],
            &[(5173, 51001), (8080, 51002)],
        );
        let ids: Vec<u16> = rows.iter().map(|r| r.id).collect();
        assert_eq!(ids, [3000, 5173, 8080]);
        assert_eq!(rows[0].local, None);
        assert_eq!(rows[1].local, Some(51001));
        assert_eq!(rows[2].listener, None);
        assert_eq!(rows[0].actions(), [PortAction::Open]);
        assert_eq!(rows[1].actions(), [PortAction::Open, PortAction::Stop]);
        assert_eq!(rows[2].parts().1, "  nothing listens now");
    }
}
