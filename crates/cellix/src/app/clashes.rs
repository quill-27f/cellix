//! Agents meeting on a port or a file (`crate::clash`): looked for every few seconds while two
//! or more tabs of the pane run, off the main thread; each said on both agents' rows in the
//! Agents list, naming the other, while it lasts. A port is news too, said once as it's found,
//! on the bar and in the inbox (a notification when the window isn't in front): one of them can
//! be given another. A file isn't, as there's nothing for the person to do (#287).

use super::*;
use crate::clash::{self, Clash, Tab};

/// How often it looks while two or more run: as often as the disk is looked at, near enough.
const EVERY: std::time::Duration = std::time::Duration::from_secs(3);

/// What's been found, and the look under way.
#[derive(Default)]
pub(super) struct Watch {
    looking: Option<std::sync::mpsc::Receiver<Vec<Clash>>>,
    last: Option<std::time::Instant>,
    /// Where tabs meet now, as the last look found.
    pub now: Vec<Clash>,
}

impl App {
    /// The tabs to look at, each by the name its tab goes by without its branch, and the
    /// process its program runs as. A browser's tab runs nothing of the project's.
    pub(super) fn clash_tabs(&self) -> Vec<Tab> {
        let names = self.dock.session_names();
        (self.dock.sessions.iter().zip(names))
            .filter(|(s, _)| !s.exited && !s.browser)
            .filter_map(|(s, (name, _))| {
                let name = match &s.branch {
                    Some(branch) => name
                        .strip_suffix(&format!(" \u{b7} {branch}"))
                        .map_or(name.clone(), str::to_string),
                    None => name,
                };
                Some(Tab {
                    name,
                    key: s.tab_key(),
                    pid: s.program_pid()?,
                })
            })
            .collect()
    }

    /// Takes in a finished look, and starts the next once it's due. Says whether anything
    /// changed.
    pub(super) fn poll_clashes(&mut self) -> bool {
        let mut changed = false;
        if let Some(found) = self
            .clashes
            .looking
            .as_ref()
            .and_then(|r| r.try_recv().ok())
        {
            self.clashes.looking = None;
            changed = self.take_clashes(found);
        }
        let due = self.clashes.last.is_none_or(|at| at.elapsed() >= EVERY);
        if self.clashes.looking.is_none() && due {
            self.clashes.last = Some(std::time::Instant::now());
            let tabs = self.clash_tabs();
            if tabs.len() >= 2 {
                let (sender, receiver) = crate::wake::channel();
                let root = self.workspace.root().to_path_buf();
                std::thread::spawn(move || {
                    let _ = sender.send(clash::look(&tabs, &root));
                });
                self.clashes.looking = Some(receiver);
            } else if !self.clashes.now.is_empty() {
                changed |= self.take_clashes(Vec::new());
            }
        }
        changed
    }

    /// Looks now, whatever the time: for a test, which can't wait on the clock.
    #[cfg(test)]
    pub(crate) fn look_for_clashes_now(&mut self) {
        self.clashes.last = None;
    }

    /// Says what's new of `found` and takes away what's over.
    pub(super) fn take_clashes(&mut self, found: Vec<Clash>) -> bool {
        let keys: Vec<String> = found.iter().map(Clash::key).collect();
        let gone: Vec<String> = (self.clashes.now.iter())
            .map(Clash::key)
            .filter(|key| !keys.contains(key))
            .collect();
        let mut changed = !gone.is_empty();
        for key in &gone {
            self.inbox.drop_key(key);
        }
        for clash in &found {
            // Another tab on the same port, or the same two meeting otherwise, is another clash:
            // it takes the old one's place, though that was let go of, or its row went on to the
            // tab that had let go of the port (codex-review on #365).
            if self.clashes.now.iter().any(|c| c.same(clash)) {
                continue;
            }
            changed = true;
            if matches!(clash, Clash::File { .. }) {
                continue;
            }
            self.inbox.note(Waiting {
                occurrence: 0,
                kind: Waits::Clash,
                key: clash.key(),
                title: clash.title(),
                detail: clash.detail(),
                since: std::time::Instant::now(),
                target: WaitTarget::Session(clash.agents().0.to_string()),
            });
            let tab = clash.tabs().0.to_string();
            self.inbox.remember_tab(&clash.key(), Some(tab));
            self.say(clash.title());
        }
        self.clashes.now = found;
        changed
    }

    /// What an agent's row says of where it meets others, if it does: the first, a port before
    /// a file, and how many more there are; and whether it's a warning, which a port is.
    pub(super) fn clash_line(&self, agent: &str) -> Option<(String, bool)> {
        let mut met: Vec<&Clash> = (self.clashes.now.iter())
            .filter(|c| {
                let (one, other) = c.agents();
                one == agent || other == agent
            })
            .collect();
        met.sort_by_key(|c| matches!(c, Clash::File { .. }));
        let first = met.first()?;
        let line = match met.len() - 1 {
            0 => first.line_for(agent),
            more => format!("{} and {more} more", first.line_for(agent)),
        };
        Some((line, !matches!(first, Clash::File { .. })))
    }
}
