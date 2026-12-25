//! How busy this machine is, and whose work it is: which workspace, which agent, which job of
//! it (#381). A reading of every process is joined here with what Cellix knows it started. All
//! of this file is worked out from what it's given, and asks the system nothing.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

#[cfg(test)]
mod tests;
mod words;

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
    /// How long it had run by this reading.
    pub age: Duration,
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
    /// What it was started with, its program first: read for `words` alone, and kept nowhere.
    fn args(&self, id: ProcId) -> Vec<String>;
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
    /// What it runs, in words that give away nothing it was given (`words`).
    pub words: String,
    pub since: Duration,
    pub load: Load,
    /// Whether it may be offered to be stopped (`to_stop`).
    pub stops: bool,
}

/// A session, all that's its own, and its jobs.
#[derive(Clone, Debug, PartialEq)]
pub struct Held {
    pub socket: PathBuf,
    pub name: String,
    pub kind: String,
    pub load: Load,
    pub jobs: Vec<Job>,
}

/// A workspace and what it costs.
#[derive(Clone, Debug, PartialEq)]
pub struct Workspace {
    pub folder: PathBuf,
    /// All of it: its sessions, its own and the other in its folder.
    pub load: Load,
    pub sessions: Vec<Held>,
    /// Its server's own, and what's left of sessions that have ended.
    pub own: Load,
    /// Other in this folder.
    pub folder_other: Load,
}

/// The machine as a whole. None is what the system doesn't say.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Machine {
    pub cores: u32,
    /// In cores kept busy, since the reading before.
    pub cpu: Option<f64>,
    pub load1: Option<f64>,
    pub memory_total: Option<u64>,
    /// What a new job can have.
    pub memory_free: Option<u64>,
    pub swap_used: Option<u64>,
    pub disk_free: Option<u64>,
    /// Memory is running short (`short`).
    pub short: bool,
}

/// How hard the system says it's pressed for memory, as macOS does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pressure {
    Normal,
    Warned,
    Critical,
}

/// Whether memory is running short, the one rule for all that says so: a tenth or less is left,
/// or the system says it's critical, or it warns with a fifth or less left. A warning alone
/// isn't enough: macOS gives one with a third of the memory free.
pub fn short(free: Option<u64>, total: Option<u64>, pressure: Option<Pressure>) -> bool {
    let left = |part: u64| {
        (free.zip(total)).is_some_and(|(free, total)| free.saturating_mul(part) <= total)
    };
    match pressure {
        Some(Pressure::Critical) => true,
        Some(Pressure::Warned) => left(5),
        Some(Pressure::Normal) | None => left(10),
    }
}

/// What a process's memory is a count of, which differs by system.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MemoryIs {
    /// What macOS charges it with, compressed memory too.
    Footprint,
    /// Its own and its part of what's shared.
    Pss,
    /// All it has in memory, what's shared counted in each.
    #[default]
    Rss,
}

/// How busy the machine is and whose work it is.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Busy {
    pub machine: Machine,
    pub memory_is: MemoryIs,
    pub workspaces: Vec<Workspace>,
    /// What isn't Cellix's: the machine's less the workspaces'. Its memory is only about, since
    /// what processes share doesn't add up.
    pub elsewhere: Load,
}

/// Everything at `now`, with what was used since `before`.
pub fn busy(
    machine: Machine,
    memory_is: MemoryIs,
    (before, now): (Option<&Reading>, &Reading),
    places: &[Place],
    ties: &mut Ties,
    clues: &dyn Clues,
) -> Busy {
    let whose = whose(now, places, ties, clues);
    let ours = now.procs.values().filter(|p| {
        let whose = whose.get(&p.id);
        whose.is_some_and(|whose| *whose != Whose::Elsewhere)
    });
    let ours = load(before, now, ours);
    let used = machine.memory_total.zip(machine.memory_free);
    let used = used.map(|(total, free)| total.saturating_sub(free));
    Busy {
        machine,
        memory_is,
        workspaces: workspaces(before, now, places, &whose, clues),
        elsewhere: Load {
            // The two are read a moment apart, so ours can come out over the whole.
            cpu: (machine.cpu.zip(ours.cpu)).map(|(all, ours)| (all - ours).max(0.0)),
            memory: (used.zip(ours.memory)).map(|(all, ours)| all.saturating_sub(ours)),
            unknown: 0,
        },
    }
}

/// Every workspace's cost at `now`, and since `before`, with whose each process is.
fn workspaces(
    before: Option<&Reading>,
    now: &Reading,
    places: &[Place],
    whose: &HashMap<ProcId, Whose>,
    clues: &dyn Clues,
) -> Vec<Workspace> {
    let of = |wanted: &dyn Fn(Whose) -> bool| {
        let procs = now.procs.values();
        let wanted = procs.filter(|p| whose.get(&p.id).is_some_and(|w| wanted(*w)));
        load(before, now, wanted)
    };
    let children = children(now);
    let roots = roots(now, places);
    let held = |at: usize, n: usize, session: &Session| Held {
        socket: session.socket.clone(),
        name: session.name.clone(),
        kind: session.kind.clone(),
        load: of(&|w| w == Whose::Session(at, n)),
        jobs: (tops(now, places, whose, (at, n), &children).into_iter())
            .map(|top| {
                let (says, args) = says(top, &children, clues);
                Job {
                    id: top.id,
                    words: words::of(&says.name, &args),
                    since: top.age,
                    load: load(before, now, under(top, &children)),
                    stops: ends(now, session, top, &children, &roots).is_some(),
                }
            })
            .collect(),
    };
    (places.iter().enumerate())
        .map(|(at, place)| Workspace {
            folder: place.folder.clone(),
            load: of(&|w| match w {
                Whose::Session(of, _) | Whose::Server(of) | Whose::Folder(of) => of == at,
                Whose::Elsewhere => false,
            }),
            sessions: (place.sessions.iter().enumerate())
                .map(|(n, session)| held(at, n, session))
                .collect(),
            own: of(&|w| w == Whose::Server(at)),
            folder_other: of(&|w| w == Whose::Folder(at)),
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
/// would end it. The last is the agent only where it has its name.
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
            // A table that says two started each other would go round for ever.
            line.iter().all(|l| l.id != p.id)
                && under(p, children).iter().any(|p| p.name == session.kind)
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
            now.parent(p)
                .is_none_or(|parent| is_line(parent) || whose.get(&parent.id) != Some(&mine))
        })
        .collect();
    tops.sort_by_key(|p| (p.id.started, p.id.pid));
    tops
}

/// The process under `top` whose command says what it does, and that command: through shells
/// that were given one to run, the first thing each started. One that runs a script says so.
fn says<'a>(top: &'a Proc, children: &Children<'a>, clues: &dyn Clues) -> (&'a Proc, Vec<String>) {
    let mut at = top;
    let mut args = clues.args(top.id);
    let mut seen = HashSet::from([top.id]);
    while is_shell(&at.name)
        && args.get(1).is_none_or(|first| first.starts_with('-'))
        && let Some(next) = children.get(&at.id).and_then(|own| own.first())
        && seen.insert(next.id)
    {
        at = next;
        args = clues.args(next.id);
    }
    (at, args)
}

/// What a stop of the job `id` of the session at `socket`, in the workspace `folder`, ends by
/// the reading it's given: all under it. To be asked again of a new reading right before
/// anything is ended. None where it's no longer that process or no job of that session, or
/// where it may not be offered (`ends`).
pub fn to_stop(
    now: &Reading,
    places: &[Place],
    whose: &HashMap<ProcId, Whose>,
    (folder, socket): (&Path, &Path),
    id: ProcId,
) -> Option<Vec<ProcId>> {
    let at = places.iter().position(|p| p.folder == folder)?;
    let n = (places[at].sessions.iter()).position(|s| s.socket == socket)?;
    let children = children(now);
    let mut tops = tops(now, places, whose, (at, n), &children).into_iter();
    let top = tops.find(|p| p.id == id)?;
    let session = &places[at].sessions[n];
    ends(now, session, top, &children, &roots(now, places))
}

/// All that ends with the job `top` of `session`. None, where any doubt is left that no agent
/// ends with it:
///
/// - a server, a host or a program Cellix holds is under it, which has a stop of its own that
///   asks and saves;
/// - the session's agent wasn't found by its name, so this may be it;
/// - the session is a shell or a command, and an agent runs in it, as typed at its prompt.
fn ends<'a>(
    now: &'a Reading,
    session: &Session,
    top: &'a Proc,
    children: &Children<'a>,
    roots: &HashMap<ProcId, Whose>,
) -> Option<Vec<ProcId>> {
    let all = under(top, children);
    if all.iter().any(|p| roots.contains_key(&p.id)) {
        return None;
    }
    let safe = if session.kind == COMMAND {
        let agent = |p: &&Proc| crate::agents::named_by_command(&p.name).is_some();
        !all.iter().any(agent)
    } else {
        let line = itself(now, session, children);
        line.last().is_some_and(|p| p.name == session.kind)
    };
    safe.then(|| all.iter().map(|p| p.id).collect())
}

/// The kind of a session that holds no agent.
const COMMAND: &str = "command";

/// Whether a program of this name is a shell, a login one's name begun with `-`.
fn is_shell(name: &str) -> bool {
    let shells = ["sh", "bash", "zsh", "dash", "fish", "ksh"];
    shells.contains(&name.trim_start_matches('-'))
}

/// Whether a program of this name runs an agent's own as its child, as npm's launchers do.
fn starts_agents(name: &str) -> bool {
    ["node", "bun", "deno", "npx", "npm"].contains(&name)
}
