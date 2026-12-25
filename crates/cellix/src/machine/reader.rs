//! Reads this machine. All that `machine` works out is of these readings.

#[cfg(unix)]
use std::path::Path;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use super::{Busy, Found, Reading, Steady, Ties, Totals, system};

/// How long what's known of the workspaces and their sessions stands: each host and server is
/// asked for it, which costs more than a reading does.
const PLACES_STAND: Duration = Duration::from_secs(10);

/// What reads the machine again and again, for as long as somebody looks at it: it keeps the
/// reading before, which says how much was used since, and whose each process was.
#[derive(Default)]
pub struct Reader {
    ties: Ties,
    before: Option<(Option<Reading>, Totals)>,
    found: Found,
    placed: Option<Instant>,
    /// None before the first reading.
    steady: Option<Steady>,
    /// For a window that may stop what it shows. Without it no job is said to have a stop.
    #[cfg(unix)]
    stops: Option<std::sync::Arc<Stops>>,
}

impl Reader {
    /// One for a window that may stop what it shows, by `stops`.
    #[cfg(unix)]
    pub(super) fn that_stops(stops: std::sync::Arc<Stops>) -> Self {
        Self {
            stops: Some(stops),
            ..Self::default()
        }
    }

    /// How busy the machine is now, with what was used since the last time this was asked. It
    /// asks the hosts and servers here, so it's never for the thread that draws.
    pub fn read(&mut self) -> Busy {
        if (self.placed).is_none_or(|placed| placed.elapsed() >= PLACES_STAND) {
            look_anew(&mut self.found);
            self.placed = Some(Instant::now());
        }
        let reading = settled(&mut self.found, &mut look_anew, &mut super::processes);
        if self.found.again {
            // What wasn't told whole is asked again the next time.
            self.placed = None;
        }
        let totals = system::totals();
        let (before, earlier) = match &self.before {
            Some((reading, totals)) => (reading.as_ref(), Some(totals)),
            None => (None, None),
        };
        let mut machine = totals.since(earlier, disk_free());
        machine.short = match (&mut self.steady, totals.short()) {
            (Some(steady), now) => steady.take(now),
            (steady, Some(first)) => steady.insert(Steady::begun(first)).so,
            (None, None) => false,
        };
        #[cfg(unix)]
        let clues: &dyn super::Clues = match &self.stops {
            Some(stops) => &**stops,
            None => &system::Asked,
        };
        #[cfg(not(unix))]
        let clues: &dyn super::Clues = &system::Asked;
        let busy = match &reading {
            Some(now) => super::busy(
                machine,
                system::MEMORY_IS,
                (before, now),
                &self.found,
                &mut self.ties,
                clues,
            ),
            // The machine as a whole can still be told.
            None => Busy {
                machine,
                memory_is: system::MEMORY_IS,
                partial: true,
                gap: true,
                ..Busy::default()
            },
        };
        self.before = Some((reading, totals));
        busy
    }

    /// Begins the stop the person has just said yes to, on a thread of its own, where no other of
    /// this window's is under way.
    #[cfg(unix)]
    pub(super) fn begin_stop(
        stops: std::sync::Arc<Stops>,
        wanted: Wanted,
    ) -> Result<super::stopping::Stopping, super::stop::Nothing> {
        let (one, looks) = (stops.clone(), stops.clone());
        one.one.begin(
            super::stop::Moment::now(),
            move |order| Self::default().stop(&stops, order, &wanted),
            move |asked| super::stop::after(&looks.system, asked, super::stopping::LOOKS),
        )
    }

    /// Asks the job the person agreed to end to do so: found anew, never by what the page was drawn
    /// from, which can be seconds old, and only while it's what `wanted` says was agreed to.
    #[cfg(unix)]
    pub(super) fn stop(
        &mut self,
        stops: &Stops,
        order: &super::stop::Order,
        wanted: &Wanted,
    ) -> Result<super::stop::Sent, super::stop::Nothing> {
        use super::stop::Nothing;
        let ties = &mut self.ties;
        let mut plan = || {
            let mut found = Found::default();
            look_anew(&mut found);
            let now = settled(&mut found, &mut look_anew, &mut super::processes);
            let now = now.ok_or(Nothing::Refused)?;
            wanted.plan(&now, &found, ties, stops)
        };
        let number = |plan: &super::stop::Plan| super::Clues::offer(stops, plan);
        super::stop::send_offered(&stops.system, order, wanted.offer, &number, &mut plan)
    }

    /// Lets go of the reading before: the next would be measured over all the time since.
    pub fn forget(&mut self) {
        self.before = None;
        self.steady = None;
    }
}

/// Finds the workspaces and their sessions anew. Where they can't be listed, what was known
/// stands, as a part.
fn look_anew(found: &mut Found) {
    match places() {
        Ok(new) => *found = new,
        Err(_) => (found.whole, found.gap, found.again) = (false, true, true),
    }
}

/// The table that's shown, with `found` as the look it goes by. An agent is started just as the
/// page is opened, or while it's up: where the table has a host the look didn't know, there's one
/// look more and one table after it. Where even that has another, what's found is a part and is
/// asked for again the next time, and the new one's work isn't said to be somebody else's.
pub(super) fn settled(
    found: &mut Found,
    look: &mut dyn FnMut(&mut Found),
    read: &mut dyn FnMut() -> Option<Reading>,
) -> Option<Reading> {
    let misses = |found: &Found, reading: &Option<Reading>| {
        (reading.as_ref()).map_or_else(Vec::new, |now| found.misses(now))
    };
    let mut reading = read();
    if !misses(found, &reading).is_empty() {
        look(found);
        reading = read();
        let new = misses(found, &reading);
        if !new.is_empty() {
            (found.whole, found.again) = (false, true);
            found.strays.extend(new.into_iter().map(|id| super::Stray {
                id,
                is: super::StrayIs::Unsaid,
            }));
        }
    }
    reading
}

/// The room left on the disk that holds the person's own folder.
fn disk_free() -> Option<u64> {
    let home = std::env::var_os("HOME").map(PathBuf::from)?;
    crate::transfer::free_space(&home)
}

/// The workspaces of this user's Cellix whose server runs, or that have sessions held. An error
/// where they can't be listed, which is never none.
#[cfg(unix)]
pub fn places() -> std::io::Result<Found> {
    let folders = crate::hold::sessions_folders()?;
    let unread = || std::io::Error::other("this machine's processes can't be read");
    look(folders, &crate::hold::sessions_base()).ok_or_else(unread)
}

#[cfg(not(unix))]
pub fn places() -> std::io::Result<Found> {
    Ok(Found::default())
}

/// What runs in the workspaces of these folders, as `hold::sessions_folders` lists them: where the
/// sessions are kept, all under `base`, and whose they are. All are asked side by side, each
/// given a moment, so one that hangs holds up none of the others. Nothing there is changed. None
/// where this machine can't be read.
#[cfg(unix)]
pub fn look(folders: Vec<(PathBuf, Option<PathBuf>)>, base: &Path) -> Option<Found> {
    use super::found::{Asked, Entry, Look, Peer, Says, joined};
    let mut whole = true;
    let mut listed = Vec::new();
    for (kept, project) in folders {
        match project.filter(|project| crate::hold::listable(project)) {
            Some(project) => listed.push((project, kept)),
            // No workspace that can be shown. What runs from there says so itself, and is in no
            // row then (`joined`).
            None => whole &= crate::hold::look_running(&kept).whole,
        }
    }
    let folders = listed;
    let looks: Vec<_> = (folders.iter())
        .map(|(_, kept)| crate::hold::look_running(kept))
        .collect();
    let (servers, entries) = std::thread::scope(|scope| {
        let servers = scope.spawn(cellix_agent::route::every_server);
        let asked: Vec<Vec<_>> = (looks.iter())
            .map(|look| {
                let running = look.running.iter().map(|(name, at)| (name, at, true));
                let silent = look.silent.iter().map(|(name, at)| (name, at, false));
                (running.chain(silent))
                    .map(|(name, at, answers)| {
                        let entry = scope.spawn(move || entry(at, answers));
                        (name, at, entry)
                    })
                    .collect()
            })
            .collect();
        let entries: Vec<Vec<Entry>> = (asked.into_iter())
            .map(|entries| {
                let entries = entries.into_iter();
                entries
                    .map(|(name, at, entry)| {
                        // One whose look failed runs, for all that's known.
                        let (notes, peer, greets) =
                            entry.join().unwrap_or((None, Peer::Unsaid, false));
                        let file = at.file_stem().map(|s| s.to_string_lossy());
                        let name = match file {
                            Some(file) if name == crate::hold::UNREAD => file.into_owned(),
                            _ => name.clone(),
                        };
                        Entry {
                            socket: at.clone(),
                            name,
                            notes,
                            peer,
                            greets,
                        }
                    })
                    .collect()
            })
            .collect();
        (servers.join(), entries)
    });
    let servers = servers.ok().and_then(Result::ok);
    // Read after all have answered, so each that did is in it while it runs.
    let now = super::processes()?;
    let args = |id| super::Clues::args(&system::Asked, id);
    // SAFETY: it only reads this process's user.
    let me = unsafe { libc::geteuid() };
    let says = Says::of(&now, me, &args, &system::still);
    // Asked again who it is after that, so it's this very process's.
    let sessions = |id| {
        let at = system::sessions(id)?;
        (system::still(id) == super::found::Still::Runs(me)).then_some(at)
    };
    let caches = Caches::new(servers.as_deref(), &sessions, base);
    let says = caches.named(says);
    let asked: Vec<Asked> = (folders.into_iter().zip(looks).zip(entries))
        .map(|(((folder, _), look), entries)| Asked {
            server: caches.server(&folder, &now, &says),
            folder,
            entries,
            whole: look.whole,
        })
        .collect();
    let says = caches.ours(says);
    let look = Look {
        now: &now,
        says,
        folders: whole,
    };
    Some(joined(asked, &look))
}

/// Whose cache a server keeps its sessions in.
#[cfg(unix)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Cache {
    Ours,
    Another,
    Unknown,
}

/// What tells whose cache each server has: the one place that says so, for the process that
/// answers for a folder as for those the table shows.
#[cfg(unix)]
pub(super) struct Caches<'a> {
    /// The servers' sockets, and what each said. None where they couldn't be listed.
    servers: Option<&'a [cellix_agent::route::Found]>,
    /// Where a process keeps its sessions by its own environment.
    sessions: &'a dyn Fn(super::ProcId) -> Option<PathBuf>,
    /// Where this cache's are kept.
    base: &'a Path,
    /// What was said of each process, once for a look: a link can change while it runs.
    told: std::cell::RefCell<std::collections::HashMap<super::ProcId, Cache>>,
}

#[cfg(unix)]
impl<'a> Caches<'a> {
    pub fn new(
        servers: Option<&'a [cellix_agent::route::Found]>,
        sessions: &'a dyn Fn(super::ProcId) -> Option<PathBuf>,
        base: &'a Path,
    ) -> Self {
        Self {
            servers,
            sessions,
            base,
            told: std::cell::RefCell::default(),
        }
    }

    fn of(&self, id: super::ProcId) -> Cache {
        if let Some(told) = self.told.borrow().get(&id) {
            return *told;
        }
        let cache = self.asked(id);
        self.told.borrow_mut().insert(id, cache);
        cache
    }

    /// By what that very process said, else by its environment. A folder's old server and the
    /// one that takes over run side by side for a while, so what one says is no word of the other.
    fn asked(&self, id: super::ProcId) -> Cache {
        let mut all = self.servers.unwrap_or_default().iter();
        let kept = all.find_map(|found| {
            let facts = found.facts.as_ref().filter(|facts| facts.pid == id.pid)?;
            facts.kept.as_deref().map(PathBuf::from)
        });
        let at = match kept {
            // One project's folder, which is in the base.
            Some(kept) => kept.parent().unwrap_or(&kept).to_path_buf(),
            None => match (self.sessions)(id) {
                Some(base) => base,
                None => return Cache::Unknown,
            },
        };
        self.at(&at)
    }

    /// Whose cache keeps its sessions at `at`.
    fn at(&self, at: &Path) -> Cache {
        if at == self.base {
            return Cache::Ours;
        }
        // Another path can lead to the same folder: where either can't be followed, that's not
        // known.
        match (at.canonicalize(), self.base.canonicalize()) {
            (Ok(at), Ok(base)) if at == base => Cache::Ours,
            (Ok(_), Ok(_)) => Cache::Another,
            _ => Cache::Unknown,
        }
    }

    /// Which process is this cache's server for `folder`. Another cache's is none here, and
    /// where whose it is can't be told, that it runs is all that's known.
    pub fn server(
        &self,
        folder: &Path,
        now: &Reading,
        says: &super::found::Says,
    ) -> super::found::Peer {
        use super::found::Peer;
        let Some(all) = self.servers else {
            return Peer::Unsaid;
        };
        let socket = cellix_agent::socket_path(folder);
        let Some(found) = all.iter().find(|found| found.socket == socket) else {
            return Peer::Silent;
        };
        match peer(&found.connected) {
            Peer::Is(pid) => match now.procs.get(&pid).map(|proc| self.of(proc.id)) {
                Some(Cache::Another) => Peer::Silent,
                Some(Cache::Unknown) => Peer::Unsaid,
                Some(Cache::Ours) | None => Peer::Is(pid),
            },
            // All that say they run for it are another cache's, so the one that's there is.
            Peer::Unsaid => {
                let ids = says.servers.get(folder);
                let anothers = |ids: &Vec<_>| ids.iter().all(|id| self.of(*id) == Cache::Another);
                if says.whole && ids.is_some_and(anothers) {
                    Peer::Silent
                } else {
                    Peer::Unsaid
                }
            }
            Peer::Silent => Peer::Silent,
        }
    }

    /// `says` with each folder and socket by the path this cache has for it, where a process was
    /// started with one that leads there by a link.
    pub fn named(&self, says: super::found::Says) -> super::found::Says {
        let mut named = super::found::Says {
            whole: says.whole,
            unsaid: says.unsaid,
            ..Default::default()
        };
        for (folder, ids) in says.servers {
            let folder = folder.canonicalize().unwrap_or(folder);
            named.servers.entry(folder).or_default().extend(ids);
        }
        for (socket, ids) in says.hosts {
            let own = match kept_at(&socket) {
                Some((at, rest)) if self.at(at) == Cache::Ours => self.base.join(rest),
                _ => socket.clone(),
            };
            if own != socket {
                let linked = ids.iter().map(|id| (*id, socket.clone()));
                named.linked.extend(linked);
            }
            named.hosts.entry(own).or_default().extend(ids);
        }
        named
    }

    /// `says` without what's known to be another cache's, as a test's: a host by its socket,
    /// and a server by `of`. Any other stays, since nothing says whose it is: its socket may
    /// have been cleaned away, or it started since they were asked.
    pub fn ours(&self, mut says: super::found::Says) -> super::found::Says {
        says.hosts.retain(|socket, _| {
            kept_at(socket).is_none_or(|(at, _)| self.at(at) != Cache::Another)
        });
        says.servers.retain(|_, ids| {
            ids.retain(|id| self.of(*id) != Cache::Another);
            !ids.is_empty()
        });
        says
    }
}

/// Where the sessions `socket` is one of are kept, and its path from there: its project's folder
/// and its own name.
#[cfg(unix)]
fn kept_at(socket: &Path) -> Option<(&Path, &Path)> {
    let at = socket.parent()?.parent()?;
    Some((at, socket.strip_prefix(at).ok()?))
}

/// Who answered, by what connecting came to.
#[cfg(unix)]
fn peer(connected: &std::io::Result<Option<u32>>) -> super::found::Peer {
    use super::found::Peer;
    use std::io::ErrorKind::{ConnectionRefused, NotFound};
    match connected {
        Ok(Some(pid)) => Peer::Is(*pid),
        Err(e) if matches!(e.kind(), ConnectionRefused | NotFound) => Peer::Silent,
        Ok(None) | Err(_) => Peer::Unsaid,
    }
}

/// What the notes beside `socket` say, which process answers there, and whether that one says the
/// token they name. Notes that changed while it was asked are no word of any of it.
#[cfg(unix)]
fn entry(socket: &Path, answers: bool) -> (Option<super::found::Notes>, super::found::Peer, bool) {
    use super::found::Peer;
    const WAIT: Duration = Duration::from_millis(500);
    let before = notes(socket);
    let (mut who, mut greets) = (Peer::Silent, false);
    if answers {
        let stream = crate::hold::reach_host(socket, WAIT);
        who = peer(&(stream.as_ref()).map_or_else(
            |e| Err(e.kind().into()),
            |stream| Ok(cellix_agent::route::stream_peer(stream)),
        ));
        greets = stream.is_ok_and(|stream| crate::hold::greets(stream, socket, WAIT));
    }
    let said = before.filter(|said| notes(socket).as_ref() == Some(said));
    let greets = greets && said.is_some();
    (said, who, greets)
}

#[cfg(unix)]
fn notes(socket: &Path) -> Option<super::found::Notes> {
    let (job, program) = crate::hold::held_program(socket)?;
    let kind = match &job.member {
        Some(member) => member.kind.clone(),
        // From before an agent's tab was a member, or a tab of the person's own.
        None => {
            let started = job.argv.first().map(Path::new);
            let name = started
                .and_then(Path::file_name)
                .map(|n| n.to_string_lossy());
            name.filter(|name| crate::agents::named_by_command(name).is_some())
                .map_or_else(|| super::COMMAND.to_string(), |name| name.into_owned())
        }
    };
    let name = job.member.as_ref().map_or(&job.name, |member| &member.name);
    Some(super::found::Notes {
        name: crate::hold::shown(name),
        kind,
        program,
    })
}

/// The job the person said to stop, as its question named it.
#[cfg_attr(not(unix), allow(dead_code))]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Wanted {
    /// Its session's socket.
    pub socket: PathBuf,
    pub id: super::ProcId,
    /// What was agreed to (`Ends::offer`).
    pub offer: u64,
}

#[cfg_attr(not(unix), allow(dead_code))]
impl Wanted {
    /// The job as it is in `now`, where it may be stopped still.
    pub(super) fn plan(
        &self,
        now: &Reading,
        found: &Found,
        ties: &mut Ties,
        clues: &dyn super::Clues,
    ) -> Result<super::stop::Plan, super::stop::Nothing> {
        use super::{Why, stop::Nothing};
        let whose = super::whose(now, &found.places, &found.strays, ties, clues);
        let sessions = (found.places.iter().enumerate())
            .flat_map(|(at, place)| (0..place.sessions.len()).map(move |n| (at, n)));
        let at = sessions
            .into_iter()
            .find(|(at, n)| found.places[*at].sessions[*n].socket == self.socket)
            .ok_or(Nothing::Refused)?;
        let children = super::children(now);
        let tops = super::tops(now, &found.places, &whose, at, &children);
        let Some(top) = tops.into_iter().find(|top| top.id == self.id) else {
            let there = now.get(self.id).is_some() || !now.whole;
            return Err(if there {
                Nothing::Changed
            } else {
                Nothing::Ended
            });
        };
        super::offer::to_stop(now, found, &whose, at, top, &children, clues).map_err(|why| {
            match why {
                // It was offered before, so that came since.
                Why::Tests | Why::Interpreter(_) | Why::Unknown | Why::Cellix => Nothing::Changed,
                Why::Doubt | Why::Unconfirmed | Why::AgentUnsure => Nothing::Refused,
                Why::System | Why::Elsewhere => Nothing::Refused,
            }
        })
    }
}

/// What a process says when it's asked, for a window that may stop what it shows.
#[cfg(unix)]
pub(super) struct Stops {
    asked: system::Asked,
    system: super::stop::System,
    one: super::stopping::One,
}

#[cfg(unix)]
impl Stops {
    pub fn new() -> Self {
        Self {
            asked: system::Asked,
            system: super::stop::System::new(),
            one: super::stopping::One::default(),
        }
    }
}

#[cfg(unix)]
impl super::Clues for Stops {
    fn held(&self, id: super::ProcId) -> Option<PathBuf> {
        self.asked.held(id)
    }

    fn folder(&self, id: super::ProcId) -> Option<PathBuf> {
        self.asked.folder(id)
    }

    fn args(&self, id: super::ProcId) -> Vec<String> {
        self.asked.args(id)
    }

    fn boxed(&self, proc: &super::Proc) -> Option<super::Boxed> {
        self.asked.boxed(proc)
    }

    fn may_stop(&self) -> Result<(), super::Why> {
        self.system.can().then_some(()).ok_or(super::Why::System)
    }

    fn seen(&self, id: super::ProcId) -> Option<super::stop::Seen> {
        use super::stop::{Looked, Processes};
        match self.system.look(id) {
            Looked::Is(seen) if seen.user == self.system.me() => Some(seen),
            _ => None,
        }
    }

    fn home(&self) -> Option<PathBuf> {
        std::env::var_os("HOME").map(PathBuf::from)
    }

    fn offer(&self, plan: &super::stop::Plan) -> u64 {
        self.system.offer(plan)
    }
}
