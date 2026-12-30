//! How busy this machine is, and whose work it is: which workspace, which agent, which job of
//! it (#381). A reading of every process is joined here with what Cellix knows it started. All
//! of this file is worked out from what it's given, and asks the system nothing: `reader` puts
//! it together with what `macos` and `linux` read.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

#[cfg(target_os = "linux")]
#[path = "linux.rs"]
mod system;
#[cfg(target_os = "macos")]
#[path = "macos.rs"]
mod system;
#[cfg(not(any(target_os = "linux", target_os = "macos")))]
#[path = "other.rs"]
mod system;

#[cfg_attr(not(unix), allow(dead_code))]
mod boxes;
#[cfg_attr(not(unix), allow(dead_code))]
mod found;
mod gauge;
mod lines;
mod offer;
#[cfg(all(test, unix))]
mod offer_tests;
#[cfg(any(target_os = "linux", test))]
mod proc_text;
mod reader;
#[cfg(all(test, unix))]
mod real_tests;
#[cfg(debug_assertions)]
pub mod scene;
#[cfg(all(test, unix))]
mod seen_tests;
#[cfg_attr(not(unix), allow(dead_code))]
mod stop;
#[cfg(all(test, unix))]
mod stop_tests;
#[cfg_attr(not(unix), allow(dead_code))]
mod stopping;
#[cfg(test)]
mod tests;
mod watch;
mod words;

pub use boxes::Boxed;
pub use cellix_components::machine::{
    BoxKind, Busy, Ends, Held, Job, LinuxBox, Load, MacRam, Machine, MemoryIs, ProcId, Stop,
    Unplaced, Why, Workspace,
};
pub use found::Found;
pub use gauge::Gauge;
pub use lines::lines;
#[cfg(unix)]
pub use reader::look;
pub use reader::{Reader, Wanted, places};
#[cfg(test)]
pub(crate) use stop::After;
pub use stop::{Moment, Nothing};
pub use stopping::{Came, Stopping};
pub use watch::Watch;
#[cfg(debug_assertions)]
pub(crate) use watch::leaving_for_test;

/// What a process has cost: the processor time it has used itself since it started, and the
/// memory it holds now.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Cost {
    pub cpu_ns: u64,
    pub memory: u64,
    /// What it has in memory at this moment, where `memory` counts more than that.
    pub resident: Option<u64>,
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
    /// Those that are there and couldn't be read, by number: what one started isn't known to
    /// be anybody's by the table.
    pub unread: HashSet<u32>,
    /// Whether every process of this user's was read.
    pub whole: bool,
    /// Whether every process there is was listed: one in neither `procs` nor `unread` has ended
    /// then, whatever of the others couldn't be read.
    pub listed: bool,
}

impl Reading {
    /// The process `id` is, while it's still that one.
    pub fn get(&self, id: ProcId) -> Option<&Proc> {
        self.procs.get(&id.pid).filter(|p| p.id == id)
    }

    /// Whether the process `id` may run still: it does, or this reading couldn't read it, or
    /// couldn't list them all. One whose number is another's now has ended.
    fn may_run(&self, id: ProcId) -> bool {
        match self.procs.get(&id.pid) {
            Some(p) => p.id == id,
            None => self.unread.contains(&id.pid) || !self.listed,
        }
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
    /// Its socket as its own host was started with it, where that leads there by a link: its
    /// program's environment has it so.
    pub linked: Option<PathBuf>,
    /// Whether its host proved to be the one that serves this very socket: more than it takes to
    /// say whose work something is, and what stopping any of it takes.
    pub proven: bool,
}

/// A session that runs something, where what that is couldn't be told.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unknown {
    pub socket: PathBuf,
    pub name: String,
    pub host: Option<ProcId>,
    /// As `Session::linked`.
    pub linked: Option<PathBuf>,
}

/// A workspace whose server runs, or that has sessions held.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Place {
    /// Its folder, with no link in it.
    pub folder: PathBuf,
    pub server: Option<ProcId>,
    pub sessions: Vec<Session>,
    pub unknown: Vec<Unknown>,
    /// Hosts whose program has ended, which wait for somebody to see that.
    pub idle: Vec<ProcId>,
    /// One of `idle` isn't proven to be the host of its socket. It costs what it costs all the
    /// same, but what it may run elsewhere isn't known, so nothing is stopped beside it.
    pub unproven: bool,
    /// Whether all that runs there could be asked for.
    pub whole: bool,
}

/// A process of Cellix's that's no workspace's as far as can be told: a host or server whose
/// folder is in no list or that isn't the one that answers there, or one that doesn't say what it is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stray {
    pub id: ProcId,
    pub is: StrayIs,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StrayIs {
    /// The host of the session at `socket`, and as `Session::linked`.
    Host {
        socket: PathBuf,
        linked: Option<PathBuf>,
    },
    Server,
    Unsaid,
}

impl Stray {
    fn serves(&self, at: &Path) -> bool {
        match &self.is {
            StrayIs::Host { socket, linked } => socket == at || linked.as_deref() == Some(at),
            StrayIs::Server | StrayIs::Unsaid => false,
        }
    }
}

/// Whose a process is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Whose {
    /// The session at the second index, of the place at the first.
    Session(usize, usize),
    /// Its server, what that started for itself, as a language server, and what a session that
    /// has ended since left running.
    Server(usize),
    /// Only its folder is in the workspace's: other in this folder.
    Folder(usize),
    /// A session's whose work couldn't be told, of the place where that's known: never another
    /// session's, and never said to be none of Cellix's.
    Unknown(Option<usize>),
    /// Cellix's, and in no workspace that's known: a `Stray`, what's under one, and what's left of
    /// a workspace that's in no list any more.
    Unplaced,
    /// A Linux box, by its place in `Owners::boxes`, or what's under it.
    Box(usize),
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
    /// The Linux box `proc` is, if it's one. Asked of each at every reading, so it goes by the
    /// name before anything else.
    fn boxed(&self, _: &Proc) -> Option<Boxed> {
        None
    }
    /// Whether whoever asks could stop anything at all, or why not.
    fn may_stop(&self) -> Result<(), Why> {
        Err(Why::Elsewhere)
    }
    /// All that tells the process from another, and from itself once it runs something else.
    /// None where any of it can't be told.
    fn seen(&self, _: ProcId) -> Option<stop::Seen> {
        None
    }
    /// The person's own folder, where their tools can be installed.
    fn home(&self) -> Option<PathBuf> {
        None
    }
    /// The number of what the question about `plan` asks, by a key nobody else has.
    fn offer(&self, _plan: &stop::Plan) -> u64 {
        0
    }
}

/// Whom a process was seen to be under, kept for when what started it ends before it does.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Tie {
    Place {
        folder: PathBuf,
        /// The session it was under, by its socket and the program held there: another can be held
        /// at the same socket later. None, its server's.
        session: Option<(PathBuf, ProcId)>,
    },
    /// The unknown session's at `socket`, by the host that was over it: no word of what that
    /// session runs, only of whose workspace the work is.
    Unknown {
        folder: PathBuf,
        socket: PathBuf,
        root: ProcId,
    },
    /// This one's, while it was in no workspace.
    Stray(ProcId),
}

/// Whose each process is.
#[derive(Clone, Debug, Default)]
pub struct Owners {
    whose: HashMap<ProcId, Whose>,
    boxes: Vec<(ProcId, Boxed)>,
}

impl Owners {
    fn is(&self, proc: &Proc, whose: Whose) -> bool {
        self.whose.get(&proc.id) == Some(&whose)
    }
}

/// What's remembered from one reading to the next, for as long as the process runs.
#[derive(Debug, Default)]
pub struct Ties {
    seen: HashMap<ProcId, Tie>,
    /// What the environment of each that was asked for it said, asked once: nothing too.
    named: HashMap<ProcId, Option<PathBuf>>,
    /// What's known by such a name alone.
    said: HashMap<ProcId, Said>,
}

/// What a name in an environment has said of a process so far.
#[derive(Debug)]
struct Said {
    socket: PathBuf,
    /// The oldest seen to hand the name on to it, or itself. It may have ended.
    oldest: ProcId,
    was: Was,
}

/// Where a name last put a process.
#[derive(Debug)]
enum Was {
    /// With nobody: no session here is the one it means.
    Nowhere,
    /// In no workspace, as a host that was in none served the socket.
    Unplaced,
    /// In the workspace of this folder.
    In(PathBuf),
}

/// Whose each process of `reading` is, in this order:
///
/// 1. The box it is, or is under.
/// 2. The nearest server or session above it, or that it is itself, one of `strays` too.
/// 3. Whom it, or the nearest above it, was seen to be under at an earlier reading.
/// 4. The session its environment names, or that of the nearest above it.
/// 5. The workspace whose folder it's in, the longest path that holds it.
///
/// Each has one owner, so what's added up of them is disjoint.
/// One that none of these places, started by a process that couldn't be read, isn't known.
pub fn whose(
    reading: &Reading,
    places: &[Place],
    strays: &[Stray],
    ties: &mut Ties,
    clues: &dyn Clues,
) -> Owners {
    let roots = roots(reading, places, strays);
    // One that only couldn't be read this time is the same one at the next.
    ties.seen.retain(|id, _| reading.may_run(*id));
    ties.named.retain(|id, _| reading.may_run(*id));
    ties.said.retain(|id, _| reading.may_run(*id));
    let mut found = Owners::default();
    // Each is asked once, so what's said of one is the same wherever it's looked at.
    let procs = reading.procs.values();
    let boxed: HashMap<ProcId, Boxed> = procs
        .filter_map(|p| Some((p.id, clues.boxed(p)?)))
        .collect();
    // One under another is that one's.
    let outer = |id: &ProcId| {
        let over = reading.get(*id).map(|p| reading.above(p).skip(1));
        !over
            .into_iter()
            .flatten()
            .any(|p| boxed.contains_key(&p.id))
    };
    let outer: Vec<_> = (boxed.iter())
        .filter(|(id, _)| outer(id))
        .map(|(id, info)| (*id, info.clone()))
        .collect();
    found.boxes = outer;
    found.boxes.sort_by_key(|(id, _)| (id.started, id.pid));
    let mut left = Vec::new();
    for proc in reading.procs.values() {
        let mut above = reading.above(proc);
        let boxed = above.find_map(|p| found.boxes.iter().position(|(id, _)| *id == p.id));
        if let Some(at) = boxed {
            found.whose.insert(proc.id, Whose::Box(at));
            continue;
        }
        let root = |p: &Proc| Some((p.id, *roots.get(&p.id)?));
        match reading.above(proc).find_map(root) {
            Some((root, whose)) => {
                if let Some(tie) = tie(places, root, whose) {
                    ties.seen.insert(proc.id, tie);
                }
                found.whose.insert(proc.id, whose);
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
        let (whose, root) = tied(places, &roots, &tie);
        // While what was over it runs, it's remembered as what that has become known to be: a
        // workspace's from then on, also once that has gone.
        let now = root.and_then(|root| self::tie(places, root, whose));
        found.whose.insert(proc.id, whose);
        ties.seen.insert(proc.id, now.unwrap_or(tie));
        false
    });
    for proc in &left {
        (ties.named.entry(proc.id)).or_insert_with(|| clues.held(proc.id));
    }
    for proc in left {
        let named = by_name(reading, places, strays, ties, proc);
        let whose = named.unwrap_or_else(|| {
            let folder = clues.folder(proc.id);
            folder.map_or(Whose::Elsewhere, |folder| place_of(places, &folder))
        });
        let cut = || {
            let top = reading.above(proc).last();
            top.is_some_and(|top| reading.unread.contains(&top.parent))
        };
        let whose = match whose {
            Whose::Elsewhere if cut() => Whose::Unknown(None),
            whose => whose,
        };
        found.whose.insert(proc.id, whose);
    }
    found
}

/// Whose the session that `proc`'s environment names makes it, or that of the nearest above it.
///
/// A name is no proof of having been under a session, as a tie is: another session can have the
/// same socket later. So whom it means is asked anew at each reading, by the oldest that was ever
/// seen to hand the name on, and all that's kept is where that put it, for once nobody has it.
fn by_name(
    reading: &Reading,
    places: &[Place],
    strays: &[Stray],
    ties: &mut Ties,
    proc: &Proc,
) -> Option<Whose> {
    let own = ties.said.get(&proc.id).map(|said| said.socket.clone());
    let socket = own.or_else(|| {
        let mut above = reading.above(proc);
        above.find_map(|p| ties.named.get(&p.id)?.clone())
    })?;
    // One from an earlier session at this socket hands the name on to what it starts: the oldest
    // that says it must be of this one too, also once that has ended.
    let says = |p: &Proc| {
        let itself = ties.named.get(&p.id)?.as_ref() == Some(&socket);
        let said = ties.said.get(&p.id).filter(|said| said.socket == socket);
        let said = said.map(|said| said.oldest);
        said.into_iter()
            .chain(itself.then_some(p.id))
            .min_by_key(|id| id.started)
    };
    let oldest = reading.above(proc).filter_map(says);
    let oldest = oldest.min_by_key(|id| id.started)?;
    let was = ties
        .said
        .remove(&proc.id)
        .map_or(Was::Nowhere, |said| said.was);
    let (whose, was) = match session_named(places, &socket, oldest) {
        Some(whose) => {
            let at = match whose {
                Whose::Session(at, _) | Whose::Unknown(Some(at)) => Some(at),
                _ => None,
            };
            let was = at.map_or(was, |at| Was::In(places[at].folder.clone()));
            (Some(whose), was)
        }
        None => {
            let serves = || strays.iter().any(|stray| stray.serves(&socket));
            let was = match was {
                Was::Nowhere if serves() => Was::Unplaced,
                was => was,
            };
            let whose = match &was {
                Was::Nowhere => None,
                Was::Unplaced => Some(Whose::Unplaced),
                Was::In(folder) => Some(placed(places, folder, None, None)),
            };
            (whose, was)
        }
    };
    let said = Said {
        socket,
        oldest,
        was,
    };
    ties.said.insert(proc.id, said);
    whose
}

/// The servers, hosts and held programs that run now, and whose each is.
fn roots(reading: &Reading, places: &[Place], strays: &[Stray]) -> HashMap<ProcId, Whose> {
    // First, so that what a workspace is known to have is its own whatever else is said of it.
    let there = strays
        .iter()
        .filter(|stray| reading.get(stray.id).is_some());
    let mut roots: HashMap<_, _> = there.map(|stray| (stray.id, Whose::Unplaced)).collect();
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
        for host in place.unknown.iter().filter_map(|unknown| unknown.host) {
            add(host, Whose::Unknown(Some(at)));
        }
        for host in &place.idle {
            add(*host, Whose::Server(at));
        }
    }
    roots
}

/// What's kept of being `whose`, by `root` being over it, by names that outlast the lists it was
/// found in.
fn tie(places: &[Place], root: ProcId, whose: Whose) -> Option<Tie> {
    let (at, session) = match whose {
        Whose::Session(at, n) => {
            let session = &places[at].sessions[n];
            (at, Some((session.socket.clone(), session.program)))
        }
        Whose::Server(at) => (at, None),
        Whose::Unplaced => return Some(Tie::Stray(root)),
        Whose::Unknown(Some(at)) => {
            let mut unknown = places[at].unknown.iter();
            let unknown = unknown.find(|unknown| unknown.host == Some(root))?;
            return Some(Tie::Unknown {
                folder: places[at].folder.clone(),
                socket: unknown.socket.clone(),
                root,
            });
        }
        Whose::Folder(_) | Whose::Unknown(None) | Whose::Box(_) | Whose::Elsewhere => return None,
    };
    Some(Tie::Place {
        folder: places[at].folder.clone(),
        session,
    })
}

/// Whose `tie` makes a process now: its workspace's own where its session has ended since, and in
/// no workspace where that's gone from the list, but never somebody else's. With what was over it,
/// where that runs still and says so.
fn tied(places: &[Place], roots: &HashMap<ProcId, Whose>, tie: &Tie) -> (Whose, Option<ProcId>) {
    let root = match tie {
        Tie::Place { .. } => None,
        Tie::Unknown { root, .. } => Some(*root),
        Tie::Stray(root) => Some(*root),
    };
    // It may have become known since, or been given a workspace.
    if let Some((root, whose)) = root.and_then(|root| Some((root, *roots.get(&root)?))) {
        return (whose, Some(root));
    }
    let (folder, session, at) = match tie {
        Tie::Place { folder, session } => (folder, session.as_ref(), None),
        Tie::Unknown { folder, socket, .. } => (folder, None, Some(socket)),
        Tie::Stray(_) => return (Whose::Unplaced, None),
    };
    (placed(places, folder, session, at), None)
}

/// Whose what's tied to the workspace in `folder` is now, by the session it was under, or by the
/// socket of one that wasn't known.
fn placed(
    places: &[Place],
    folder: &Path,
    session: Option<&(PathBuf, ProcId)>,
    socket: Option<&PathBuf>,
) -> Whose {
    let Some(at) = places.iter().position(|p| p.folder == folder) else {
        return Whose::Unplaced;
    };
    let known = session.and_then(|(socket, program)| {
        let mut sessions = places[at].sessions.iter();
        sessions.position(|s| s.socket == *socket && s.program == *program)
    });
    let socket = socket.or(session.map(|(socket, _)| socket));
    let unknown = |socket: &PathBuf| {
        let mut unknown = places[at].unknown.iter();
        unknown.any(|u| u.socket == *socket || u.linked.as_ref() == Some(socket))
    };
    match known {
        Some(n) => Whose::Session(at, n),
        // It may be the one that can't be told now.
        None if socket.is_some_and(unknown) => Whose::Unknown(Some(at)),
        None => Whose::Server(at),
    }
}

/// The session at `socket`, where process `id` can be of it: none that started before it is. Where
/// what that session runs isn't known, neither is since when, so it's of the workspace alone
/// whatever its age: never of a session or a job, and no proof for a stop.
fn session_named(places: &[Place], socket: &Path, id: ProcId) -> Option<Whose> {
    let names =
        |own: &Path, linked: &Option<PathBuf>| own == socket || linked.as_deref() == Some(socket);
    places.iter().enumerate().find_map(|(at, place)| {
        let mut unknown = place.unknown.iter();
        if unknown.any(|u| names(&u.socket, &u.linked)) {
            return Some(Whose::Unknown(Some(at)));
        }
        let mut sessions = place.sessions.iter();
        let n = sessions
            .position(|s| names(&s.socket, &s.linked) && s.program.started <= id.started)?;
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

/// What each process used of the processor between two readings.
struct Spent {
    took: Duration,
    /// None where it isn't known.
    used: HashMap<ProcId, Option<u64>>,
}

/// What each process of `now` has used itself since `before`. What one used that ended meanwhile
/// is in no reading, so a job of many short programs, as a build is, is counted too low.
fn spent(before: &Reading, now: &Reading) -> Spent {
    /// How far the two clocks an age and the time between are read from can be apart.
    const APART: Duration = Duration::from_millis(100);
    let took = now.at.saturating_duration_since(before.at);
    let used = now.procs.values().map(|proc| {
        let used = proc.cost.and_then(|cost| {
            let then = match before.get(proc.id) {
                Some(then) => then.cost?.cpu_ns,
                // It started since, so all it has used is of this time.
                None if proc.age <= took + APART => 0,
                // It ran before and wasn't seen: what it used since isn't known.
                None => return None,
            };
            Some(cost.cpu_ns.saturating_sub(then))
        });
        (proc.id, used)
    });
    Spent {
        used: used.collect(),
        took,
    }
}

/// What `procs` cost, by what was `spent` since the reading before, if there was one.
fn load<'a>(spent: Option<&Spent>, procs: impl IntoIterator<Item = &'a Proc>) -> Load {
    let (mut all, mut cpu, mut memory) = (0usize, 0u64, 0u64);
    let (mut unknown, mut cpu_unknown) = (0usize, 0usize);
    let mut resident = Some(0u64);
    for proc in procs {
        all += 1;
        match proc.cost {
            Some(cost) => {
                memory += cost.memory;
                resident = resident.zip(cost.resident).map(|(all, now)| all + now);
            }
            // Keep the resident subtotal for the same readable processes.
            // The row marks both figures as partial.
            None => unknown += 1,
        }
        match spent.and_then(|spent| *spent.used.get(&proc.id)?) {
            Some(used) => cpu += used,
            None => cpu_unknown += 1,
        }
    }
    // Of none that runs, nothing is known to be used. Of some that say nothing, it isn't.
    let says = |unknown: usize| unknown < all || all == 0;
    let took = spent.map(|spent| spent.took.as_nanos());
    Load {
        cpu: (took.filter(|took| says(cpu_unknown) && *took > 0))
            .map(|took| cpu as f64 / took as f64),
        memory: says(unknown).then_some(memory),
        resident: resident.filter(|_| unknown < all),
        unknown,
        cpu_unknown,
    }
}

/// How much of the processors' time was spent working, and how much there was, since the
/// machine started, in units of the system's own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ticks {
    pub busy: u64,
    pub all: u64,
}

/// What the system says of the whole machine at one moment.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Totals {
    pub cores: u32,
    pub ticks: Option<Ticks>,
    pub load1: Option<f64>,
    pub memory_total: Option<u64>,
    pub memory_free: Option<u64>,
    pub mac_ram: Option<MacRam>,
    pub swap_used: Option<u64>,
    pub pressure: Option<Pressure>,
}

impl Totals {
    /// Whether memory runs short by this look alone (`short`).
    fn short(&self) -> Option<bool> {
        short(self.memory_free, self.memory_total, self.pressure)
    }

    /// The machine now, with what its processors did since `before`.
    pub fn since(&self, before: Option<&Self>, disk_free: Option<u64>) -> Machine {
        let ticks = before.and_then(|before| before.ticks).zip(self.ticks);
        // Counters that went back began anew: nothing is known of the time between.
        let worked = ticks.and_then(|(then, now)| {
            let all = now.all.checked_sub(then.all).filter(|all| *all > 0)?;
            Some(now.busy.checked_sub(then.busy)? as f64 / all as f64)
        });
        Machine {
            cores: self.cores,
            cpu: worked.map(|share| share.min(1.0) * f64::from(self.cores)),
            load1: self.load1,
            memory_total: self.memory_total,
            memory_free: self.memory_free,
            mac_ram: self.mac_ram,
            swap_used: self.swap_used,
            disk_free,
            short: self.short().unwrap_or_default(),
        }
    }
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
/// isn't enough: macOS gives one with a third of the memory free. None where that isn't known.
pub fn short(free: Option<u64>, total: Option<u64>, pressure: Option<Pressure>) -> Option<bool> {
    let left = |part: u64| Some(free?.saturating_mul(part) <= total?);
    match pressure {
        Some(Pressure::Critical) => Some(true),
        Some(Pressure::Warned) => left(5),
        // Without a number, the system's word that all is well is still one.
        Some(Pressure::Normal) => left(10).or(Some(false)),
        None => left(10),
    }
}

/// Whether something is so, once two readings in a row say it is or isn't: one alone would have a
/// sign come and go.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Steady {
    so: bool,
    last: bool,
}

impl Steady {
    /// One that begins with what its first reading says, for a page that shows that reading.
    fn begun(so: bool) -> Self {
        Self { so, last: so }
    }

    /// Whether it's so with what a reading says of it `now`. One that doesn't know is no word
    /// either way: it changes nothing, and what was said before it still counts with the next.
    fn take(&mut self, now: Option<bool>) -> bool {
        if let Some(now) = now {
            if self.last == now {
                self.so = now;
            }
            self.last = now;
        }
        self.so
    }
}

/// Where a process started with `environment` keeps its sessions, by the two names that say so and
/// as `hold::sessions_base` has it. None where neither is there, as where the system hides it.
/// Nothing else of an environment is looked at, and none of it is kept.
#[cfg_attr(not(any(target_os = "linux", target_os = "macos")), allow(dead_code))]
fn sessions_in<'a>(environment: impl Iterator<Item = &'a [u8]>) -> Option<PathBuf> {
    let (mut cache, mut home) = (None, None);
    for entry in environment {
        let path = |value: &[u8]| std::str::from_utf8(value).ok().map(PathBuf::from);
        // The first of a name is the one a program is given.
        if let Some(value) = entry.strip_prefix(b"XDG_CACHE_HOME=") {
            cache.get_or_insert_with(|| path(value));
        } else if let Some(value) = entry.strip_prefix(b"HOME=") {
            home.get_or_insert_with(|| path(value));
        }
    }
    let cache = match cache {
        Some(cache) => cache?,
        None => home??.join(".cache"),
    };
    cache
        .is_absolute()
        .then(|| cache.join("cellix").join("sessions"))
}

/// Whether what's shown is made up, as the tour's: then nothing here is read beside it.
pub(crate) fn made_up() -> bool {
    cfg!(debug_assertions) && std::env::var_os("CELLIX_SCENE_MACHINE").is_some()
}

/// Every process there is now (`system::reading`).
fn processes() -> Option<Reading> {
    #[cfg(test)]
    READINGS.with(|readings| readings.set(readings.get() + 1));
    system::reading()
}

#[cfg(test)]
thread_local! {
    static READINGS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// How often this thread has read the processes.
#[cfg(test)]
pub(crate) fn process_readings() -> usize {
    READINGS.with(std::cell::Cell::get)
}

/// Everything at `now`, with what was used since `before`.
pub fn busy(
    machine: Machine,
    memory_is: MemoryIs,
    (before, now): (Option<&Reading>, &Reading),
    found: &Found,
    ties: &mut Ties,
    clues: &dyn Clues,
) -> Busy {
    let places = &found.places[..];
    let whose = whose(now, places, &found.strays, ties, clues);
    let spent = before.map(|before| spent(before, now));
    let spent = spent.as_ref();
    let told = (now.procs.values()).filter(|p| !whose.is(p, Whose::Elsewhere));
    let told = load(spent, told);
    let missing = |place: &Place| !place.whole || !place.unknown.is_empty();
    let nobodys = whose.whose.values().any(|w| *w == Whose::Unknown(None));
    let partial = !found.whole || !now.whole || nobodys || places.iter().any(missing);
    // One that couldn't be read may be anybody's, and it's in no row.
    let gap = found.gap || !now.whole || !now.unread.is_empty();
    let of = |wanted: &dyn Fn(Whose) -> bool| -> Vec<&Proc> {
        let procs = now.procs.values();
        let is = |p: &&Proc| whose.whose.get(&p.id).is_some_and(|w| wanted(*w));
        procs.filter(is).collect()
    };
    let unplaced = of(&|w| matches!(w, Whose::Unplaced | Whose::Unknown(None)));
    let strays = |is: &dyn Fn(&StrayIs) -> bool| {
        let strays = found.strays.iter().filter(|stray| is(&stray.is));
        let here = |stray: &&Stray| whose.whose.get(&stray.id) == Some(&Whose::Unplaced);
        strays.filter(here).count()
    };
    let boxes = whose
        .boxes
        .iter()
        .enumerate()
        .map(|(at, (id, info))| LinuxBox {
            id: *id,
            kind: info.kind,
            tie: info.tie.clone(),
            load: load(spent, of(&|w| w == Whose::Box(at))),
        });
    let rest = load(spent, of(&|w| w == Whose::Elsewhere));
    Busy {
        machine,
        memory_is,
        partial,
        gap,
        unplaced: (!unplaced.is_empty()).then(|| Unplaced {
            sessions: strays(&|is| matches!(is, StrayIs::Host { .. })),
            servers: strays(&|is| *is == StrayIs::Server),
            processes: unplaced.len(),
            untold: (unplaced.iter())
                .filter(|p| whose.is(p, Whose::Unknown(None)))
                .count(),
            load: load(spent, unplaced),
        }),
        boxes: boxes.collect(),
        workspaces: workspaces(spent, now, found, &whose, clues),
        // Its memory is added up as each workspace's is. What's used less theirs is no measure of
        // it: macOS charges what's compressed or in swap too, and what's shared is counted in
        // each, so theirs can come to more than that. The processors' time is of one kind, so
        // what's left of it is an estimate of the rest, where all of theirs is known. The two are
        // read a moment apart, so theirs can come out over the whole, which says nothing.
        elsewhere: Load {
            cpu: (machine.cpu.zip(told.cpu))
                .filter(|_| told.cpu_unknown == 0 && !gap)
                .map(|(all, told)| all - told)
                .filter(|left| *left >= 0.0),
            cpu_unknown: told.cpu_unknown,
            ..rest
        },
    }
}

/// Every workspace's cost at `now`, with whose each process is.
fn workspaces(
    spent: Option<&Spent>,
    now: &Reading,
    found: &Found,
    whose: &Owners,
    clues: &dyn Clues,
) -> Vec<Workspace> {
    let places = &found.places[..];
    let of = |wanted: &dyn Fn(Whose) -> bool| {
        let procs = now.procs.values();
        let wanted = procs.filter(|p| whose.whose.get(&p.id).is_some_and(|w| wanted(*w)));
        load(spent, wanted)
    };
    let children = children(now);
    let held = |at: usize, n: usize, session: &Session| Held {
        socket: session.socket.clone(),
        name: session.name.clone(),
        kind: session.kind.clone(),
        load: of(&|w| w == Whose::Session(at, n)),
        jobs: (tops(now, places, whose, (at, n), &children).into_iter())
            .map(|top| {
                let mine = Whose::Session(at, n);
                let (says, args) = says(top, &children, whose, clues);
                let own = under(top, &children)
                    .into_iter()
                    .filter(|p| whose.is(p, mine));
                let plan = offer::to_stop(now, found, whose, (at, n), top, &children, clues);
                Job {
                    id: top.id,
                    words: words::of(&says.name, &args),
                    since: top.age,
                    load: load(spent, own),
                    stops: plan.is_ok(),
                    stop: Some(match plan {
                        Ok(plan) => Stop::Ends(offer::ends(&plan, clues.offer(&plan))),
                        Err(why) => Stop::Not(why),
                    }),
                }
            })
            .collect(),
    };
    (places.iter().enumerate())
        .map(|(at, place)| Workspace {
            folder: place.folder.clone(),
            load: of(&|w| match w {
                Whose::Session(of, _) | Whose::Server(of) | Whose::Folder(of) => of == at,
                Whose::Unknown(of) => of == Some(at),
                Whose::Unplaced | Whose::Box(_) | Whose::Elsewhere => false,
            }),
            sessions: (place.sessions.iter().enumerate())
                .map(|(n, session)| held(at, n, session))
                .collect(),
            unknown: place.unknown.iter().map(|u| u.name.clone()).collect(),
            partial: !place.whole || !place.unknown.is_empty(),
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
/// under a shell, or an interpreter that starts its real program: none of these is a job. The last is the agent only where it has its name.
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
    whose: &Owners,
    (at, n): (usize, usize),
    children: &Children<'a>,
) -> Vec<&'a Proc> {
    let mine = Whose::Session(at, n);
    let line = itself(now, &places[at].sessions[n], children);
    let is_line = |p: &Proc| line.iter().any(|l| l.id == p.id);
    let mut tops: Vec<&Proc> = (now.procs.values())
        .filter(|p| whose.is(p, mine) && !is_line(p))
        .filter(|p| {
            now.parent(p)
                .is_none_or(|parent| is_line(parent) || !whose.is(parent, mine))
        })
        .collect();
    tops.sort_by_key(|p| (p.id.started, p.id.pid));
    tops
}

/// The process under `top` whose command says what it does, and that command: through shells
/// that were given one to run, the first thing each started. One that runs a script says so.
/// Only what's of `top`'s own session says it, never a workspace opened from there.
fn says<'a>(
    top: &'a Proc,
    children: &Children<'a>,
    whose: &Owners,
    clues: &dyn Clues,
) -> (&'a Proc, Vec<String>) {
    let owner = whose.whose.get(&top.id);
    let mut at = top;
    let mut args = clues.args(top.id);
    let mut seen = HashSet::from([top.id]);
    while is_shell(&at.name) && args.get(1).is_none_or(|first| first.starts_with('-')) {
        let mut own = children.get(&at.id).into_iter().flatten();
        let next = own.find(|p| whose.whose.get(&p.id) == owner);
        let Some(next) = next.filter(|next| seen.insert(next.id)) else {
            break;
        };
        at = next;
        args = clues.args(next.id);
    }
    (at, args)
}

/// The kind of a session that holds no agent.
#[cfg_attr(not(unix), allow(dead_code))]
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
