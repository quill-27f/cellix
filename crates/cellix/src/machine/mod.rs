//! How busy this machine is, and whose work it is: which workspace, which agent, which job of
//! it (#381). A reading of every process is joined here with what Cellix knows it started. All
//! of this file is worked out from what it's given, and asks the system nothing.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::Instant;

#[cfg(test)]
mod tests;

/// One process, told from any that has its number after it: when it started is in the units of
/// `hold::started_of`, which only compare on one machine since it started.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ProcId {
    pub pid: u32,
    pub started: u64,
}

/// What a process has cost: the processor time it has used since it started, and the memory it
/// holds now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cost {
    pub cpu_ns: u64,
    pub memory: u64,
}

/// A process as one reading found it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Proc {
    pub id: ProcId,
    pub parent: u32,
    /// Its program's own name, as the system keeps it, which may be cut short.
    pub name: String,
    /// None where the system doesn't say, as macOS of another user's: unknown, never nothing.
    pub cost: Option<Cost>,
}

/// Every process at one moment, by number.
#[derive(Clone, Debug)]
pub struct Reading {
    pub at: Instant,
    pub procs: HashMap<u32, Proc>,
}

impl Reading {
    /// The process `id` is, while it's still that one.
    pub fn get(&self, id: ProcId) -> Option<&Proc> {
        self.procs.get(&id.pid).filter(|p| p.id == id)
    }

    /// What started `proc`, while that runs: a process that started after it only has the number.
    fn parent(&self, proc: &Proc) -> Option<&Proc> {
        let parent = self.procs.get(&proc.parent)?;
        (parent.id.pid != proc.id.pid && parent.id.started <= proc.id.started).then_some(parent)
    }

    /// `proc`, then what started it, and so on up.
    fn above<'a>(&'a self, proc: &'a Proc) -> impl Iterator<Item = &'a Proc> {
        // No longer than there are processes, whatever a table says of who started whom.
        std::iter::successors(Some(proc), |p| self.parent(p)).take(self.procs.len())
    }
}

/// A session Cellix holds: an agent's, or a shell's or a command's in a tab.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Session {
    /// Its host's socket, which names it, and which the host puts in its program's environment
    /// (`hook::HELD_VAR`).
    pub socket: PathBuf,
    /// The name its tab and other agents know it by.
    pub name: String,
    /// `claude`, `codex`, `gemini`, or `command` for anything else.
    pub kind: String,
    pub host: Option<ProcId>,
    /// The program held, which may be a shell or an interpreter with the agent under it.
    pub program: ProcId,
}

/// A workspace whose server runs, or that has sessions held.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Place {
    /// Its folder, with no link in it.
    pub folder: PathBuf,
    pub server: Option<ProcId>,
    pub sessions: Vec<Session>,
}

/// Whose a process is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Whose {
    /// The session at the second index, of the place at the first.
    Session(usize, usize),
    /// Its server, what that started for itself, as a language server, and what a session that
    /// has ended since left running.
    Server(usize),
    /// Only its folder is in the workspace's: other in this folder. It's no word of who started
    /// it, so it's never offered to be stopped.
    Folder(usize),
    /// None of Cellix's, as far as can be known.
    Elsewhere,
}

/// What can be asked of a process beside its row in the table, each only where it's needed.
pub trait Clues {
    /// The session its environment says it runs in, where the system tells: macOS hides the
    /// environment of its own programs. Nothing else of the environment is kept.
    fn held(&self, id: ProcId) -> Option<PathBuf>;
    /// The folder it's in now.
    fn folder(&self, id: ProcId) -> Option<PathBuf>;
}

/// Whom a process was seen to be under, kept for when what started it ends before it does.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Tie {
    folder: PathBuf,
    /// The socket of the session it was under; None, its server's.
    session: Option<PathBuf>,
}

/// What's remembered from one reading to the next, for as long as the process runs.
#[derive(Debug, Default)]
pub struct Ties {
    seen: HashMap<ProcId, Tie>,
    /// What the environment of each that was asked for it said, asked once: nothing too.
    named: HashMap<ProcId, Option<PathBuf>>,
}

/// Whose each process of `reading` is, in this order:
///
/// 1. The nearest server or session above it, or that it is itself.
/// 2. Whom it, or the nearest above it, was seen to be under at an earlier reading.
/// 3. The session its environment names, or that of the nearest above it.
/// 4. The workspace whose folder it's in, the longest path that holds it.
///
/// The first two and the third are proof; the fourth is only where it is.
pub fn whose(
    reading: &Reading,
    places: &[Place],
    ties: &mut Ties,
    clues: &dyn Clues,
) -> HashMap<ProcId, Whose> {
    let roots = roots(reading, places);
    ties.seen.retain(|id, _| reading.get(*id).is_some());
    ties.named.retain(|id, _| reading.get(*id).is_some());
    let mut found = HashMap::new();
    let mut left = Vec::new();
    for proc in reading.procs.values() {
        match reading.above(proc).find_map(|p| roots.get(&p.id)) {
            Some(whose) => {
                if let Some(tie) = tie(places, *whose) {
                    ties.seen.insert(proc.id, tie);
                }
                found.insert(proc.id, *whose);
            }
            None => left.push(proc),
        }
    }
    // What was seen under a session or a server, for all before any environment is asked for.
    left.retain(|proc| {
        let seen = reading.above(proc).find_map(|p| ties.seen.get(&p.id));
        let Some(tie) = seen.cloned() else {
            return true;
        };
        let whose = tied(places, &tie);
        if whose != Whose::Elsewhere {
            found.insert(proc.id, whose);
            ties.seen.insert(proc.id, tie);
        }
        whose == Whose::Elsewhere
    });
    for proc in &left {
        (ties.named.entry(proc.id)).or_insert_with(|| clues.held(proc.id));
    }
    for proc in left {
        let named = reading.above(proc).find_map(|p| {
            let socket = ties.named.get(&p.id)?.as_deref()?;
            session_named(places, socket, p.id)
        });
        let whose = named.unwrap_or_else(|| {
            let folder = clues.folder(proc.id);
            folder.map_or(Whose::Elsewhere, |folder| place_of(places, &folder))
        });
        found.insert(proc.id, whose);
    }
    found
}

/// The servers, hosts and held programs that run now, and whose each is.
fn roots(reading: &Reading, places: &[Place]) -> HashMap<ProcId, Whose> {
    let mut roots = HashMap::new();
    for (at, place) in places.iter().enumerate() {
        let mut add = |id: ProcId, whose| {
            if reading.get(id).is_some() {
                roots.insert(id, whose);
            }
        };
        if let Some(server) = place.server {
            add(server, Whose::Server(at));
        }
        for (n, session) in place.sessions.iter().enumerate() {
            for id in session.host.into_iter().chain([session.program]) {
                add(id, Whose::Session(at, n));
            }
        }
    }
    roots
}

/// What's kept of being `whose`, by names that outlast the lists it was found in.
fn tie(places: &[Place], whose: Whose) -> Option<Tie> {
    let (at, session) = match whose {
        Whose::Session(at, n) => (at, Some(places[at].sessions[n].socket.clone())),
        Whose::Server(at) => (at, None),
        Whose::Folder(_) | Whose::Elsewhere => return None,
    };
    Some(Tie {
        folder: places[at].folder.clone(),
        session,
    })
}

/// Whose `tie` makes a process now: its workspace's own where its session has ended since.
fn tied(places: &[Place], tie: &Tie) -> Whose {
    let Some(at) = places.iter().position(|p| p.folder == tie.folder) else {
        return Whose::Elsewhere;
    };
    let session = (tie.session.as_ref())
        .and_then(|socket| (places[at].sessions.iter()).position(|s| s.socket == *socket));
    session.map_or(Whose::Server(at), |n| Whose::Session(at, n))
}

/// The session at `socket`, where process `id` can be of it: none that started before it is.
fn session_named(places: &[Place], socket: &Path, id: ProcId) -> Option<Whose> {
    places.iter().enumerate().find_map(|(at, place)| {
        let mut sessions = place.sessions.iter();
        let n = sessions.position(|s| s.socket == socket && s.program.started <= id.started)?;
        Some(Whose::Session(at, n))
    })
}

/// The workspace `folder` is in: of one inside another, the inner.
fn place_of(places: &[Place], folder: &Path) -> Whose {
    (places.iter().enumerate())
        .filter(|(_, place)| folder.starts_with(&place.folder))
        .max_by_key(|(_, place)| place.folder.components().count())
        .map_or(Whose::Elsewhere, |(at, _)| Whose::Folder(at))
}

/// What some processes cost together.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Load {
    /// In cores, over the time between two readings: 1.0 is one core kept busy. None with one
    /// reading alone, or where none of them says.
    pub cpu: Option<f64>,
    pub memory: Option<u64>,
    /// How many of them the system didn't say the cost of: with any, the rest is a part.
    pub unknown: usize,
}

/// What `procs` cost at `now`, and since `before`.
fn load<'a>(
    before: Option<&Reading>,
    now: &Reading,
    procs: impl IntoIterator<Item = &'a Proc>,
) -> Load {
    let (mut cpu, mut memory, mut known, mut unknown) = (0u64, 0u64, 0usize, 0usize);
    for proc in procs {
        let Some(cost) = proc.cost else {
            unknown += 1;
            continue;
        };
        known += 1;
        memory += cost.memory;
        let Some(before) = before else {
            continue;
        };
        // One that wasn't there started since, so all it has used is of this time.
        let used = match before.get(proc.id) {
            None => Some(0),
            Some(then) => then.cost.map(|c| c.cpu_ns),
        };
        match used {
            Some(used) => cpu += cost.cpu_ns.saturating_sub(used),
            None => unknown += 1,
        }
    }
    let says = known > 0 || unknown == 0;
    let took = before.map(|b| now.at.saturating_duration_since(b.at).as_nanos());
    Load {
        cpu: (took.filter(|took| says && *took > 0)).map(|took| cpu as f64 / took as f64),
        memory: says.then_some(memory),
        unknown,
    }
}

/// One thing a session does: the top of what it started, with all under it.
#[derive(Clone, Debug, PartialEq)]
pub struct Job {
    /// What a stop is tied to.
    pub id: ProcId,
    /// The process whose command says what it is: a shell's own says nothing.
    pub says: ProcId,
    pub load: Load,
    /// Whether it may be offered to be stopped (`to_stop`).
    pub stops: bool,
}

/// A session, all that's its own, and its jobs.
#[derive(Clone, Debug, PartialEq)]
pub struct Held {
    pub socket: PathBuf,
    pub name: String,
    pub load: Load,
    pub jobs: Vec<Job>,
}

/// A workspace and what it costs.
#[derive(Clone, Debug, PartialEq)]
pub struct Workspace {
    pub folder: PathBuf,
    pub sessions: Vec<Held>,
    /// Its server's own, and what's left of sessions that have ended.
    pub own: Load,
    /// Other in this folder.
    pub folder_other: Load,
}

/// Every workspace's cost at `now`, and since `before`, with whose each process is.
pub fn workspaces(
    before: Option<&Reading>,
    now: &Reading,
    places: &[Place],
    whose: &HashMap<ProcId, Whose>,
) -> Vec<Workspace> {
    let of = |wanted: Whose| {
        let procs = now.procs.values();
        load(
            before,
            now,
            procs.filter(move |p| whose.get(&p.id) == Some(&wanted)),
        )
    };
    let children = children(now);
    (places.iter().enumerate())
        .map(|(at, place)| Workspace {
            folder: place.folder.clone(),
            sessions: (place.sessions.iter().enumerate())
                .map(|(n, session)| Held {
                    socket: session.socket.clone(),
                    name: session.name.clone(),
                    load: of(Whose::Session(at, n)),
                    jobs: (tops(now, places, whose, (at, n), &children).into_iter())
                        .map(|top| Job {
                            id: top.id,
                            says: says(top, &children).id,
                            load: load(before, now, under(top, &children)),
                            stops: to_stop(now, places, whose, top.id).is_some(),
                        })
                        .collect(),
                })
                .collect(),
            own: of(Whose::Server(at)),
            folder_other: of(Whose::Folder(at)),
        })
        .collect()
}

type Children<'a> = HashMap<ProcId, Vec<&'a Proc>>;

/// What each process started that still runs under it, the first started first.
fn children(reading: &Reading) -> Children<'_> {
    let mut children: Children = HashMap::new();
    for proc in reading.procs.values() {
        if let Some(parent) = reading.parent(proc) {
            children.entry(parent.id).or_default().push(proc);
        }
    }
    for own in children.values_mut() {
        own.sort_by_key(|p| (p.id.started, p.id.pid));
    }
    children
}

/// `top` and all under it.
fn under<'a>(top: &'a Proc, children: &Children<'a>) -> Vec<&'a Proc> {
    let mut found = vec![top];
    let mut have = HashSet::from([top.id]);
    let mut at = 0;
    while let Some(proc) = found.get(at) {
        let own = children.get(&proc.id).into_iter().flatten();
        let new: Vec<&Proc> = own.filter(|p| have.insert(p.id)).copied().collect();
        found.extend(new);
        at += 1;
    }
    found
}

/// The processes that are the session itself, from its host down to the agent: an agent may run
/// under a shell, or an interpreter that starts its real program, and stopping any of these
/// would end it.
fn itself<'a>(now: &'a Reading, session: &Session, children: &Children<'a>) -> Vec<&'a Proc> {
    let mut line: Vec<&Proc> = (session.host.into_iter().chain([session.program]))
        .filter_map(|id| now.get(id))
        .collect();
    let Some(mut at) = now.get(session.program) else {
        return line;
    };
    // The agent by its name, under nothing but what may stand between: one its own command
    // started has the agent over it, whose line has ended by then.
    while at.name != session.kind && (is_shell(&at.name) || starts_agents(&at.name)) {
        let own = children.get(&at.id).map_or(&[][..], Vec::as_slice);
        let Some(next) = own.iter().find(|p| {
            under(p, children).iter().any(|p| p.name == session.kind)
        }) else {
            break;
        };
        line.push(next);
        at = next;
    }
    line
}

/// The top of each job of the session at `(at, n)`: what the session itself started, and what
/// of its own has nothing of its own over it any more.
fn tops<'a>(
    now: &'a Reading,
    places: &[Place],
    whose: &HashMap<ProcId, Whose>,
    (at, n): (usize, usize),
    children: &Children<'a>,
) -> Vec<&'a Proc> {
    let mine = Whose::Session(at, n);
    let line = itself(now, &places[at].sessions[n], children);
    let is_line = |p: &Proc| line.iter().any(|l| l.id == p.id);
    let mut tops: Vec<&Proc> = (now.procs.values())
        .filter(|p| whose.get(&p.id) == Some(&mine) && !is_line(p))
        .filter(|p| {
            now.parent(p).is_none_or(|parent| {
                is_line(parent) || whose.get(&parent.id) != Some(&mine)
            })
        })
        .collect();
    tops.sort_by_key(|p| (p.id.started, p.id.pid));
    tops
}

/// The process under `top` whose command says what it does: through shells, the first thing each
/// started.
fn says<'a>(top: &'a Proc, children: &Children<'a>) -> &'a Proc {
    let mut at = top;
    let mut seen = HashSet::from([top.id]);
    while is_shell(&at.name)
        && let Some(next) = children.get(&at.id).and_then(|own| own.first())
        && seen.insert(next.id)
    {
        at = next;
    }
    at
}

/// What a stop of the job `id` ends, by the reading it's given: all under it. None where it's no
/// longer that process or no job of a session's, or where a server, a host or a program Cellix
/// holds is under it: that's ended by its own stop, which asks and saves.
pub fn to_stop(
    now: &Reading,
    places: &[Place],
    whose: &HashMap<ProcId, Whose>,
    id: ProcId,
) -> Option<Vec<ProcId>> {
    let Some(Whose::Session(at, n)) = whose.get(&id).copied() else {
        return None;
    };
    let children = children(now);
    let top = (tops(now, places, whose, (at, n), &children).into_iter()).find(|p| p.id == id)?;
    let ends: Vec<ProcId> = under(top, &children).iter().map(|p| p.id).collect();
    let roots = roots(now, places);
    (!ends.iter().any(|id| roots.contains_key(id))).then_some(ends)
}

/// Whether a program of this name is a shell, a login one's name begun with `-`.
fn is_shell(name: &str) -> bool {
    let shells = ["sh", "bash", "zsh", "dash", "fish", "ksh"];
    shells.contains(&name.trim_start_matches('-'))
}

/// Whether a program of this name runs an agent's own as its child, as npm's launchers do.
fn starts_agents(name: &str) -> bool {
    ["node", "bun", "deno", "npx", "npm"].contains(&name)
}
