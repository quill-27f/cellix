//! Which sessions run in which workspace: what the hosts and servers answered, held against the
//! table of processes. A file that says a number is only what somebody once wrote there.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use super::{Place, ProcId, Reading, Session, Unknown};

/// What a look for workspaces found.
#[derive(Clone, Debug, Default)]
pub struct Found {
    pub places: Vec<Place>,
    /// Whether every folder that may hold sessions was looked at, and is a workspace's.
    pub whole: bool,
    /// Something here couldn't be told by this look alone, so it's no word for the next.
    pub(super) again: bool,
}

/// What Cellix's own processes say of themselves in what they were started with. Unlike a number
/// in a file, that's the process's that has it.
#[derive(Clone, Debug, Default)]
pub(super) struct Says {
    /// The hosts by the socket each serves.
    pub hosts: HashMap<PathBuf, Vec<ProcId>>,
    /// The folders servers run for.
    pub servers: HashSet<PathBuf>,
    /// Whether every one of Cellix's said.
    pub whole: bool,
}

/// Who answers at a socket.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Peer {
    /// This process, as the system says of a connection made to it.
    Is(u32),
    /// Something does, or may, and which process isn't known.
    Unsaid,
    /// Nothing listens there, or nothing that could be reached: it ended, or it's busy.
    Silent,
    /// A server that keeps its sessions in another cache, and so is that one's.
    AnotherCaches,
}

/// What's kept beside a host's socket, which only its files say.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Notes {
    pub name: String,
    pub kind: String,
    pub program: u32,
}

/// A session's entry in a workspace's folder, and what came of asking there.
#[derive(Clone, Debug)]
pub(super) struct Entry {
    pub socket: PathBuf,
    /// What to call it where its notes can't be read.
    pub name: String,
    pub notes: Option<Notes>,
    pub peer: Peer,
}

/// A workspace's folder, and what came of asking all there.
#[derive(Clone, Debug)]
pub(super) struct Asked {
    pub folder: PathBuf,
    pub server: Peer,
    pub entries: Vec<Entry>,
    /// Whether its sessions could all be listed.
    pub whole: bool,
}

/// The workspaces among those `asked` that run anything, by `now`, a reading taken after all had
/// answered, and by what Cellix's processes in it `say`. A session is known where the process
/// that answered for it is one of Cellix's, which answered for no other, and what its notes say it
/// runs is that process's own child. Of any other that runs something, or may, only that is told.
pub(super) fn joined(asked: Vec<Asked>, now: &Reading, says: &Says) -> Found {
    // With any process unread, one that isn't in the table may run still.
    let table_whole = now.whole && now.unread.is_empty();
    let mut again = !table_whole || !says.whole;
    let mut answers: HashMap<u32, usize> = HashMap::new();
    for place in &asked {
        let peers = place.entries.iter().map(|entry| entry.peer);
        for peer in peers.chain([place.server]) {
            if let Peer::Is(pid) = peer {
                *answers.entry(pid).or_default() += 1;
            }
        }
    }
    let cellix = |pid: u32| {
        let proc = now.procs.get(&pid)?;
        proc.name.starts_with("cellix").then_some(proc.id)
    };
    let mut places: Vec<Place> = (asked.into_iter())
        .map(|asked| {
            let mut place = Place {
                folder: asked.folder,
                whole: asked.whole,
                ..Place::default()
            };
            match asked.server {
                Peer::Is(pid) if answers[&pid] > 1 => place.whole = false,
                Peer::Is(pid) => {
                    place.server = now.procs.get(&pid).map(|p| p.id);
                    // One that isn't there any more has ended since it answered.
                    place.whole &= place.server.is_some() || table_whole;
                }
                Peer::Unsaid => place.whole = false,
                // A busy one says it's there.
                Peer::Silent => {
                    place.whole &= says.whole && !says.servers.contains(&place.folder);
                }
                Peer::AnotherCaches => {}
            }
            for entry in asked.entries {
                entry_in(
                    &mut place,
                    entry,
                    (now, table_whole),
                    says,
                    &answers,
                    &cellix,
                );
            }
            again |= !place.whole || !place.unknown.is_empty();
            place
        })
        .filter(|place| {
            let runs = place.server.is_some() || !place.sessions.is_empty();
            runs || !place.unknown.is_empty() || !place.idle.is_empty() || !place.whole
        })
        .collect();
    places.sort_by(|a, b| a.folder.cmp(&b.folder));
    Found {
        places,
        whole: table_whole && says.whole,
        again,
    }
}

/// Puts the session of `entry` in `place`, as what's known of it.
fn entry_in(
    place: &mut Place,
    entry: Entry,
    (now, table_whole): (&Reading, bool),
    says: &Says,
    answers: &HashMap<u32, usize>,
    cellix: &dyn Fn(u32) -> Option<ProcId>,
) {
    let name = (entry.notes.as_ref()).map_or(entry.name, |notes| notes.name.clone());
    let unknown = |host| Unknown {
        socket: entry.socket.clone(),
        name: name.clone(),
        host,
    };
    let claimed = (entry.notes.as_ref()).and_then(|notes| now.procs.get(&notes.program));
    match entry.peer {
        // It has ended since it answered, or it couldn't be read.
        Peer::Is(pid) if !now.procs.contains_key(&pid) => {
            if !table_whole {
                place.unknown.push(unknown(None));
            }
        }
        Peer::Is(pid) => {
            // Whose what's under it is can't be told where it answers for two.
            let host = cellix(pid).filter(|_| answers[&pid] == 1);
            let Some(host) = host else {
                place.unknown.push(unknown(None));
                return;
            };
            let mut own = now.procs.values().filter(|p| {
                let parent = now.parent(p);
                parent.is_some_and(|parent| parent.id == host)
            });
            let program = claimed.filter(|p| now.parent(p).is_some_and(|p| p.id == host));
            match (program, entry.notes) {
                (Some(program), Some(notes)) => place.sessions.push(Session {
                    socket: entry.socket,
                    name: notes.name,
                    kind: notes.kind,
                    host: Some(host),
                    program: program.id,
                }),
                // It runs something, and its notes say another.
                _ if own.next().is_some() || !table_whole => {
                    place.unknown.push(unknown(Some(host)))
                }
                // What it ran has ended, and it waits for somebody to see that.
                _ => place.idle.push(host),
            }
        }
        Peer::Unsaid | Peer::AnotherCaches => place.unknown.push(unknown(None)),
        // A busy one says itself which socket it serves. The number in the file beside it is no
        // word of that: it may be another's, and gave one workspace the other's work. Where no
        // process says so, it's what one that has ended left there.
        Peer::Silent => {
            let own = says.hosts.get(&entry.socket).map_or(&[][..], Vec::as_slice);
            match own {
                [host] if !answers.contains_key(&host.pid) => {
                    place.unknown.push(unknown(Some(*host)));
                }
                [] if table_whole && says.whole => {}
                _ => place.unknown.push(unknown(None)),
            }
        }
    }
}
