//! Which tab an agent's news is taken for where it names none, and when it's known to be of an
//! agent that runs in no tab here (#367). News that's lost is worse than news at the wrong tab:
//! one is only left out on proof.

use cellix_agent::{AgentEvent, AgentState};

use super::App;
use crate::dock::{Doing, Session};

/// More than any real process is deep.
const DEEPEST: usize = 64;

/// Programs that keep a terminal of their own for one shown elsewhere, which may be in a tab
/// here: an agent under one can be the tab's, though nothing of it is under the tab.
const KEEPERS: [&str; 11] = [
    "tmux",
    "screen",
    "zellij",
    "dtach",
    "abduco",
    "shpool",
    "mosh-server",
    "sshd",
    "sshd-session",
    "containerd-shim",
    "conmon",
];

/// What a look at one process says, each where the system does.
#[derive(Clone, Default)]
pub(super) struct Seen {
    pub over: Option<u32>,
    pub name: Option<String>,
    pub terminal: Option<u32>,
}

fn look(pid: u32) -> Seen {
    let (over, name) = crate::hold::over_and_name(pid);
    Seen {
        over,
        name,
        terminal: crate::hold::terminal_of(pid),
    }
}

/// The processes over `pid`, its parent first, as far up as the system says.
pub(super) fn processes_over(pid: u32) -> impl Iterator<Item = u32> {
    let parent = |pid: &u32| crate::hold::over_and_name(*pid).0.filter(|over| *over > 1);
    std::iter::successors(parent(&pid), parent).take(DEEPEST)
}

/// Whether `pid` is proven to run in another terminal than `program`, which a tab holds and which
/// isn't over it: both have one, not the same, and all that's over it is known, up to the first
/// process there is or to Cellix itself (`own`), with nothing that keeps a terminal for one
/// shown elsewhere. A process that can't be looked at, one in no terminal, and one whose parent
/// has ended while it stays in the tab's, prove nothing.
pub(super) fn in_another_terminal(
    pid: u32,
    program: u32,
    own: u32,
    look: impl Fn(u32) -> Seen,
) -> bool {
    let (its, here) = (look(pid).terminal, look(program).terminal);
    if its.is_none() || here.is_none() || its == here {
        return false;
    }
    let mut at = pid;
    for _ in 0..DEEPEST {
        match look(at).over {
            None => return false,
            Some(over) if over <= 1 || over == own => return true,
            Some(over) => at = over,
        }
        let keeps = look(at).name.is_none_or(|name| {
            // As `tmux: server`, `SCREEN` and `containerd-shim-runc-v2` call themselves.
            let name = name.to_lowercase();
            let name = name.split(':').next().unwrap_or_default().trim();
            KEEPERS.contains(&name) || name.starts_with("containerd-shim")
        });
        if keeps {
            return false;
        }
    }
    false
}

/// The agent that spoke last for a tab, and the process it spoke from.
#[derive(Clone, Debug)]
pub struct Spoke {
    pub agent: String,
    pub pid: u32,
    started: Option<u64>,
}

impl Spoke {
    /// What `event` leaves with the tab it's taken for: nothing once its agent has ended.
    pub fn of(event: &AgentEvent) -> Option<Self> {
        let pid = event.pid.filter(|_| event.state != AgentState::Ended)?;
        Some(Self {
            agent: event.agent.clone(),
            pid,
            started: crate::hold::started_of(pid),
        })
    }

    /// Whether it's still that process.
    fn runs(&self) -> bool {
        self.started.is_some() && crate::hold::started_of(self.pid) == self.started
    }
}

/// An agent proven not to be the one in the tab its news would have gone to.
#[derive(Debug)]
pub(super) struct Outsider {
    pub session: String,
    pub pid: u32,
    /// That tab's `local_id`: of any other it proves nothing.
    pub tab: usize,
}

impl App {
    /// The one running tab of the agent whose news says no tab, unless it's proven not to be
    /// of it.
    pub(super) fn tab_guessed(&self, event: &AgentEvent) -> Option<usize> {
        let only = self.only_tab_of(event)?;
        (!self.outside(only, event)).then_some(only)
    }

    /// The one running tab of the agent of `event`; none where the news names a tab, which has
    /// closed then, or where there are more to choose from.
    fn only_tab_of(&self, event: &AgentEvent) -> Option<usize> {
        // One whose conversation Claude Code names is known not to be this one.
        let alike = |s: &&Session| s.name == event.agent && !s.exited && s.registered.is_none();
        let mut found = (self.dock.sessions.iter().enumerate()).filter(|(_, s)| alike(s));
        let first = found.next()?.0;
        (event.name.is_empty() && found.next().is_none()).then_some(first)
    }

    /// Whether the agent `event` is from is proven not to be the one in tab `index`, which it
    /// isn't under. One in the tab's own terminal is in the tab. Otherwise it's outside where
    /// the tab's own has spoken from the tab, and runs, or where its terminal is known to be
    /// another. Of one whose process has gone, whose last word this is, what was proven before
    /// stands; one that runs is judged as it is now, so a number used again inherits nothing.
    fn outside(&self, index: usize, event: &AgentEvent) -> bool {
        let Some(pid) = event.pid else {
            return false;
        };
        let session = &self.dock.sessions[index];
        if crate::hold::started_of(pid).is_none() {
            return (self.outsiders.iter()).any(|known| {
                known.tab == session.local_id && known.pid == pid && known.session == event.session
            });
        }
        let Some(program) = session.program_pid() else {
            return false;
        };
        let terminal = crate::hold::terminal_of(pid);
        if terminal.is_some() && terminal == crate::hold::terminal_of(program) {
            return false;
        }
        let own = session.spoke.as_ref().filter(|spoke| {
            let mut line = std::iter::once(spoke.pid).chain(processes_over(spoke.pid));
            spoke.pid != pid && spoke.runs() && line.any(|over| over == program)
        });
        own.is_some() || in_another_terminal(pid, program, std::process::id(), look)
    }

    /// Keeps that the agent of `event`, left without a tab, is proven not to be of the one it
    /// would have gone to, for its last word. That it couldn't be told which tab is no proof.
    pub(super) fn note_outsider(&mut self, event: &AgentEvent, tab: Option<usize>) {
        let Some(pid) = event.pid else {
            return;
        };
        let proven = (tab.is_none() && event.state != AgentState::Ended)
            .then(|| self.only_tab_of(event))
            .flatten()
            .filter(|index| self.outside(*index, event))
            .map(|index| self.dock.sessions[index].local_id);
        let sessions = &self.dock.sessions;
        self.outsiders.retain(|known| {
            (known.pid != pid || known.session != event.session)
                && sessions.iter().any(|s| s.local_id == known.tab)
        });
        self.outsiders.extend(proven.map(|tab| Outsider {
            session: event.session.clone(),
            pid,
            tab,
        }));
    }

    /// Whether the news in `event` is another agent's than the one tab `index` holds, though it
    /// names the tab or comes from its process: one that the tab's agent runs, or one that
    /// shares its process.
    pub(super) fn is_anothers(&self, index: usize, event: &AgentEvent) -> bool {
        self.beside_a_question(index, event) || self.under_its_agent(index, event)
    }

    /// Whether `event` says what another agent does, by the one session id both have, while the
    /// question of the first stands in a tab: nothing of it may be taken, as all that's kept
    /// goes by that id, and it would end a question that isn't its.
    pub(super) fn would_end_anothers_question(&self, event: &AgentEvent) -> bool {
        (self.dock.sessions.iter().enumerate())
            .filter(|(_, s)| s.conversation() == Some(event.session.as_str()))
            .any(|(index, _)| self.beside_a_question(index, event))
    }

    /// Whether tab `index` asks, and `event` is from another agent of the same process, which
    /// doesn't ask: an agent can load another's hooks and speak by both names. One that asks is
    /// taken. The one that asked ends its question by any news of its own.
    fn beside_a_question(&self, index: usize, event: &AgentEvent) -> bool {
        let session = &self.dock.sessions[index];
        session.doing == Doing::NeedsYou
            && !session.exited
            && event.state != AgentState::NeedsYou
            && session.spoke.as_ref().is_some_and(|own| {
                let runs = own.started.is_none() || own.runs();
                Some(own.pid) == event.pid && own.agent != event.agent && runs
            })
    }
}
