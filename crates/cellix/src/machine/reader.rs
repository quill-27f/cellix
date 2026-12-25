//! Reads this machine, and ends a job of it. All that `machine` works out is of these readings.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use super::{Busy, Place, ProcId, Reading, Ties, Totals, system};

/// How long what's known of the workspaces and their sessions stands: each host and server is
/// asked for it, which costs more than a reading does.
const PLACES_STAND: Duration = Duration::from_secs(10);

/// Why a job wasn't told to stop.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NotStopped {
    /// It no longer runs, or what has its number is another.
    Ended,
    /// It may not be stopped from here (`machine::to_stop`), or this machine can't be read.
    Refused,
}

/// What reads the machine again and again, for as long as somebody looks at it: it keeps the
/// reading before, which says how much was used since, and whose each process was.
#[derive(Default)]
pub struct Reader {
    ties: Ties,
    before: Option<(Option<Reading>, Totals)>,
    places: Vec<Place>,
    placed: Option<Instant>,
}

impl Reader {
    /// How busy the machine is now, with what was used since the last time this was asked. It
    /// asks the hosts and servers here, so it's never for the thread that draws.
    pub fn read(&mut self) -> Busy {
        if (self.placed).is_none_or(|placed| placed.elapsed() >= PLACES_STAND) {
            self.places = places().places;
            self.placed = Some(Instant::now());
        }
        let (reading, totals) = (system::reading(), system::totals());
        let (before, earlier) = match &self.before {
            Some((reading, totals)) => (reading.as_ref(), Some(totals)),
            None => (None, None),
        };
        let machine = totals.since(earlier, disk_free());
        let busy = match &reading {
            Some(now) => super::busy(
                machine,
                system::MEMORY_IS,
                (before, now),
                &self.places,
                &mut self.ties,
                &system::Asked,
            ),
            // The machine as a whole can still be told.
            None => Busy {
                machine,
                memory_is: system::MEMORY_IS,
                ..Busy::default()
            },
        };
        self.before = Some((reading, totals));
        busy
    }

    /// Tells the job `id` of the session at `socket`, in the workspace `folder`, to stop, with
    /// all under it: by a reading taken for it, since what was shown can be seconds old. Gives
    /// how many were told. Whether they do end, the next reading says.
    pub fn stop(&mut self, folder: &Path, socket: &Path, id: ProcId) -> Result<usize, NotStopped> {
        // Found anew, never by the list the page was drawn from.
        let Found { places, unsure } = places();
        if unsure.iter().any(|at| at == folder) {
            return Err(NotStopped::Refused);
        }
        let now = system::reading().ok_or(NotStopped::Refused)?;
        if now.get(id).is_none() {
            return Err(NotStopped::Ended);
        }
        let whose = super::whose(&now, &places, &mut self.ties, &system::Asked);
        let ends = super::to_stop(&now, &places, &whose, (folder, socket), id, &system::Asked);
        let ends = ends.ok_or(NotStopped::Refused)?;
        // The top first: a shell whose command was ended before it goes on to its next.
        let told = ends.into_iter().filter(|id| tell(*id)).count();
        if told == 0 {
            return Err(NotStopped::Ended);
        }
        Ok(told)
    }
}

/// Asks the process `id` to end, while it's still that one.
#[cfg(unix)]
pub(super) fn tell(id: ProcId) -> bool {
    let Ok(pid) = libc::pid_t::try_from(id.pid) else {
        return false;
    };
    // 0 and less are whole groups, and 1 is the system.
    if pid <= 1
        || id.pid == std::process::id()
        || crate::hold::started_of(id.pid) != Some(id.started)
    {
        return false;
    }
    // SAFETY: it signals one process, and touches nothing here.
    unsafe { libc::kill(pid, libc::SIGTERM) == 0 }
}

#[cfg(not(unix))]
pub(super) fn tell(_: ProcId) -> bool {
    false
}

/// The room left on the disk that holds the person's own folder.
fn disk_free() -> Option<u64> {
    let home = std::env::var_os("HOME").map(PathBuf::from)?;
    crate::transfer::free_space(&home)
}

/// What a look for workspaces found.
#[derive(Default)]
pub struct Found {
    pub places: Vec<Place>,
    /// The folders of those that couldn't be told whole: something there answers, and what it
    /// runs isn't known. No job there may be stopped by this look. A host that doesn't answer
    /// isn't among them: one under a job is refused by its own name (`machine::ends`).
    pub unsure: Vec<PathBuf>,
}

/// The workspaces of this user's Cellix whose server runs, or that have sessions held, as their
/// files say, and as each host and server answers. Nothing there is changed.
#[cfg(unix)]
pub fn places() -> Found {
    let mut found = Found::default();
    for (kept, project) in crate::hold::sessions_folders().unwrap_or_default() {
        let Some(folder) = project.filter(|project| crate::hold::listable(project)) else {
            continue;
        };
        if !crate::hold::stored(&kept) {
            continue;
        }
        let facts = cellix_agent::route::server_facts(&folder);
        // One that keeps its sessions in another cache is a server of that one's.
        let facts = facts.filter(|facts| {
            let at = facts.kept.as_deref().map(Path::new);
            at.is_none_or(|at| at == kept)
        });
        let look = crate::hold::look_running(&kept);
        let hosts = look.running.len();
        let running = look.running.into_iter();
        let sessions: Vec<super::Session> =
            running.filter_map(|(_, socket)| session(socket)).collect();
        let server = facts.as_ref().and_then(|facts| process(facts.pid));
        if !look.whole || sessions.len() < hosts || server.is_none() != facts.is_none() {
            found.unsure.push(folder.clone());
        }
        if server.is_some() || !sessions.is_empty() {
            found.places.push(Place {
                folder,
                server,
                sessions,
            });
        }
    }
    found.places.sort_by(|a, b| a.folder.cmp(&b.folder));
    found
}

#[cfg(not(unix))]
pub fn places() -> Found {
    Found::default()
}

#[cfg(unix)]
fn process(pid: u32) -> Option<ProcId> {
    let started = crate::hold::started_of(pid)?;
    Some(ProcId { pid, started })
}

/// The session whose host answered at `socket`. None where its program has ended: its number
/// can be another's, so it's only taken with a Cellix over it.
#[cfg(unix)]
fn session(socket: PathBuf) -> Option<super::Session> {
    let (job, pid) = crate::hold::held_program(&socket)?;
    let program = process(pid)?;
    let host = crate::hold::parent_of(pid).filter(|host| {
        let name = crate::hold::program_name(*host);
        name.is_some_and(|name| name.starts_with("cellix"))
    })?;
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
    Some(super::Session {
        name: crate::hold::shown(name),
        kind,
        host: process(host),
        program,
        socket,
    })
}
