//! Reads this machine. All that `machine` works out is of these readings.

#[cfg(unix)]
use std::path::Path;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use super::{Busy, Found, Reading, Ties, Totals, system};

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
}

impl Reader {
    /// How busy the machine is now, with what was used since the last time this was asked. It
    /// asks the hosts and servers here, so it's never for the thread that draws.
    pub fn read(&mut self) -> Busy {
        if (self.placed).is_none_or(|placed| placed.elapsed() >= PLACES_STAND) {
            match places() {
                Ok(found) => {
                    // What wasn't told whole is asked again the next time.
                    self.placed = (!found.again).then(Instant::now);
                    self.found = found;
                }
                // What was known stands, as a part, and it's asked again the next time.
                Err(_) => self.found.whole = false,
            }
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
    let mut whole = true;
    let mut folders = Vec::new();
    for (kept, project) in crate::hold::sessions_folders()? {
        let project = project.filter(|project| crate::hold::listable(project));
        match project {
            Some(project) if crate::hold::stored(&kept) => folders.push((project, kept)),
            // It's no workspace that can be shown. What runs from there is nobody's here.
            _ => {
                let look = crate::hold::look_running(&kept);
                whole &= look.whole && look.running.is_empty();
            }
        }
    }
    let found = look(folders);
    let unread = || std::io::Error::other("this machine's processes can't be read");
    let mut found = found.ok_or_else(unread)?;
    found.whole &= whole;
    Ok(found)
}

#[cfg(not(unix))]
pub fn places() -> std::io::Result<Found> {
    Ok(Found::default())
}

/// What runs in these workspaces, each by its folder and the one its sessions are kept in. All
/// are asked side by side, each given a moment, so one that hangs holds up none of the others.
/// Nothing there is changed. None where this machine can't be read.
#[cfg(unix)]
pub fn look(folders: Vec<(PathBuf, PathBuf)>) -> Option<Found> {
    use super::found::{Asked, Entry, Peer, joined};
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
    let now = system::reading()?;
    Some(joined(asked, &now, &says(&now)))
}

/// What Cellix's processes in `now` were started as: `cellix session-host <socket>` and
/// `cellix serve <folder>` (`main`).
#[cfg(unix)]
fn says(now: &Reading) -> super::found::Says {
    use super::Clues;
    let mut says = super::found::Says {
        whole: true,
        ..Default::default()
    };
    // One whose cost isn't said is another user's on macOS, which says no more of it, and runs
    // nothing of this user's.
    let ours = |p: &&super::Proc| p.name.starts_with("cellix") && p.cost.is_some();
    for proc in now.procs.values().filter(ours) {
        let args = system::Asked.args(proc.id);
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        match args[..] {
            // It didn't say, unless it has ended since.
            [] => says.whole &= crate::hold::started_of(proc.id.pid) != Some(proc.id.started),
            [_, "session-host", socket] => {
                let hosts = says.hosts.entry(socket.into());
                hosts.or_default().push(proc.id);
            }
            [_, "serve" | "workspace-broker", folder] | [_, "serve", "--after", folder] => {
                says.servers.insert(folder.into());
            }
            _ => {}
        }
    }
    says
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
