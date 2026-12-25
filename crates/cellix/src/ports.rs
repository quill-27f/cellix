//! The ports the workspace's programs listen on, for the Ports list: each with the tab whose
//! program (or something it started) holds it, and the command that listens. Found with the
//! same look at the machine as `clash`, a few seconds apart, off the main thread.

use std::collections::{BTreeMap, HashMap};

use crate::clash::{self, Open, Processes, Tab};

pub use cellix_components::ports::Listener;

/// What each tab's tree listens on, by port, the first tree's process taking it when two
/// share one; lowest port first.
pub fn found(
    tabs: &[Tab],
    trees: &[Vec<u32>],
    processes: &Processes,
    open: &HashMap<u32, Vec<Open>>,
) -> Vec<Listener> {
    let mut ports: BTreeMap<u16, Listener> = BTreeMap::new();
    for (index, tree) in trees.iter().enumerate() {
        for pid in tree {
            for item in open.get(pid).into_iter().flatten() {
                if let Open::Listen(port) = item {
                    ports.entry(*port).or_insert_with(|| Listener {
                        port: *port,
                        tab: tabs[index].name.clone(),
                        command: processes
                            .get(pid)
                            .map(|(_, command)| clash::short(command))
                            .unwrap_or_default(),
                    });
                }
            }
        }
    }
    ports.into_values().collect()
}

/// Looks now at what `tabs` listen on.
pub fn look(tabs: &[Tab]) -> Vec<Listener> {
    if tabs.is_empty() {
        return Vec::new();
    }
    let processes = clash::processes();
    let trees: Vec<Vec<u32>> = tabs
        .iter()
        .map(|tab| clash::tree(&processes, tab.pid))
        .collect();
    let all: Vec<u32> = trees.iter().flatten().copied().collect();
    let open = clash::open_by(&all);
    found(tabs, &trees, &processes, &open)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_port_is_named_with_the_tab_and_the_command_that_listens() {
        let tabs = [
            Tab {
                name: "Claude Code".into(),
                key: "Claude Code".into(),
                pid: 10,
            },
            Tab {
                name: "Terminal".into(),
                key: "Terminal".into(),
                pid: 20,
            },
        ];
        let processes: Processes = [
            (10, (1, "claude".to_string())),
            (11, (10, "node /app/server.js --verbose".to_string())),
            (20, (1, "zsh".to_string())),
            (21, (20, "npm run dev".to_string())),
        ]
        .into_iter()
        .collect();
        let trees = vec![clash::tree(&processes, 10), clash::tree(&processes, 20)];
        let open: HashMap<u32, Vec<Open>> = [
            (21, vec![Open::Listen(5173)]),
            (11, vec![Open::Listen(3000), Open::Listen(5173)]),
        ]
        .into_iter()
        .collect();
        let listeners = found(&tabs, &trees, &processes, &open);
        assert_eq!(
            listeners,
            [
                Listener {
                    port: 3000,
                    tab: "Claude Code".into(),
                    command: "node /app/server.js".into()
                },
                Listener {
                    port: 5173,
                    tab: "Claude Code".into(),
                    command: "node /app/server.js".into()
                },
            ]
        );
    }
}
