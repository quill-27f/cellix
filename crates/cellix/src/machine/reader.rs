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
}

impl Reader {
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
        let busy = match &reading {
            Some(now) => super::busy(
                machine,
                system::MEMORY_IS,
                (before, now),
                &self.found,
                &mut self.ties,
                &system::Asked,
            ),
            // The machine as a whole can still be told.
            None => Busy {
                machine,
                memory_is: system::MEMORY_IS,
                partial: true,
                ..Busy::default()
            },
        };
        self.before = Some((reading, totals));
        busy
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
        Err(_) => (found.whole, found.again) = (false, true),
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
        reading.as_ref().is_some_and(|now| found.misses(now))
    };
    let mut reading = read();
    if misses(found, &reading) {
        look(found);
        reading = read();
        if misses(found, &reading) {
            (found.whole, found.again) = (false, true);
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
                        let (notes, peer) = entry.join().unwrap_or((None, Peer::Unsaid));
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
                        }
                    })
                    .collect()
            })
            .collect();
        (servers.join(), entries)
    });
    let servers = servers.ok().and_then(Result::ok);
    let asked: Vec<Asked> = (folders.into_iter().zip(looks).zip(entries))
        .map(|(((folder, kept), look), entries)| Asked {
            server: (servers.as_ref()).map_or(Peer::Unsaid, |all| server(all, &folder, &kept)),
            folder,
            entries,
            whole: look.whole,
        })
        .collect();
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
    let says = of_cache(says, servers.as_deref(), &sessions, base);
    let look = Look {
        now: &now,
        says,
        folders: whole,
    };
    Some(joined(asked, &look))
}

/// Whether `path` is under `base`, by either's own path or where links lead.
#[cfg(unix)]
fn under(base: &Path, path: &Path) -> bool {
    path.starts_with(base) || base.canonicalize().is_ok_and(|base| path.starts_with(base))
}

/// `says` without what's known to be another cache's, as a test's: a host by its socket, which
/// isn't under `base`, and a server by what it said for itself among `servers`, or by where its
/// environment has it keep its `sessions`. One that says neither stays, since nothing says whose
/// it is: its socket may have been cleaned away, or it started since they were asked.
#[cfg(unix)]
pub(super) fn of_cache(
    mut says: super::found::Says,
    servers: Option<&[cellix_agent::route::Found]>,
    sessions: &dyn Fn(super::ProcId) -> Option<PathBuf>,
    base: &Path,
) -> super::found::Says {
    says.hosts.retain(|socket, _| under(base, socket));
    says.servers.retain(|folder, ids| {
        let socket = cellix_agent::socket_path(folder);
        let mut all = servers.unwrap_or_default().iter();
        let facts = all
            .find(|found| found.socket == socket)
            .and_then(|found| found.facts.as_ref());
        if let Some(kept) = facts.and_then(|facts| facts.kept.as_deref()) {
            return under(base, Path::new(kept));
        }
        ids.retain(|id| sessions(*id).is_none_or(|at| same(base, &at)));
        !ids.is_empty()
    });
    says
}

/// Whether both are one folder, by their own paths or where links lead.
#[cfg(unix)]
fn same(a: &Path, b: &Path) -> bool {
    a == b
        || a.canonicalize()
            .is_ok_and(|a| b.canonicalize().is_ok_and(|b| a == b))
}

/// Which process is `folder`'s server, among `all` that were found.
#[cfg(unix)]
fn server(all: &[cellix_agent::route::Found], folder: &Path, kept: &Path) -> super::found::Peer {
    use super::found::Peer;
    let socket = cellix_agent::socket_path(folder);
    let Some(found) = all.iter().find(|found| found.socket == socket) else {
        return Peer::Silent;
    };
    let facts = found.facts.as_ref();
    let at = facts.and_then(|facts| facts.kept.as_deref());
    if at.is_some_and(|at| Path::new(at) != kept) {
        return Peer::AnotherCaches;
    }
    peer(&found.connected)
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

/// What the notes beside `socket` say, and which process answers there. Notes that changed while
/// it was asked are no word of either.
#[cfg(unix)]
fn entry(socket: &Path, answers: bool) -> (Option<super::found::Notes>, super::found::Peer) {
    use super::found::Peer;
    const WAIT: Duration = Duration::from_millis(500);
    let before = notes(socket);
    let peer = if answers {
        let stream = crate::hold::reach_host(socket, WAIT);
        peer(&stream.map(|stream| cellix_agent::route::stream_peer(&stream)))
    } else {
        Peer::Silent
    };
    (
        before.filter(|said| notes(socket).as_ref() == Some(said)),
        peer,
    )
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
