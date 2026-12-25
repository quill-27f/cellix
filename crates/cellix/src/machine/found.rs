//! Which sessions run in which workspace: what the hosts and servers answered, held against the
//! table of processes. A file that says a number is only what somebody once wrote there.

use std::collections::HashMap;
use std::path::PathBuf;

use super::{Place, ProcId, Reading, Session, Unknown};

/// What a look for workspaces found.
#[derive(Clone, Debug, Default)]
pub struct Found {
    pub places: Vec<Place>,
    /// Whether every folder that may hold sessions was looked at, and is a workspace's.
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
/// answered. A session is known where the process that answered for it is one of Cellix's, which
/// answered for no other, and what its notes say it runs is that process's own child. Of any
/// other that runs something, only that is told.
pub(super) fn joined(asked: Vec<Asked>, now: &Reading) -> Vec<Place> {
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
                // One that isn't there any more has ended since it answered.
                Peer::Is(pid) => place.server = now.procs.get(&pid).map(|p| p.id),
                Peer::Unsaid => place.whole = false,
                Peer::Silent => {}
            }
            for entry in asked.entries {
                entry_in(&mut place, entry, now, &answers, &cellix);
            }
            place
        })
        .filter(|place| {
            let runs = place.server.is_some() || !place.sessions.is_empty();
            runs || !place.unknown.is_empty() || !place.idle.is_empty() || !place.whole
        })
        .collect();
    places.sort_by(|a, b| a.folder.cmp(&b.folder));
    places
}

/// Puts the session of `entry` in `place`, as what's known of it.
fn entry_in(
    place: &mut Place,
    entry: Entry,
    now: &Reading,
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
        Peer::Is(pid) if !now.procs.contains_key(&pid) => {}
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
                _ if own.next().is_some() => place.unknown.push(unknown(Some(host))),
                // What it ran has ended, and it waits for somebody to see that.
                _ => place.idle.push(host),
            }
        }
        Peer::Unsaid => place.unknown.push(unknown(None)),
        // It's a session's still where what its notes name runs, under a host that answers for
        // no other: a busy one. Else it's what one that ended left there.
        Peer::Silent => {
            let host = claimed.and_then(|p| cellix(now.parent(p)?.id.pid));
            if let Some(host) = host.filter(|host| !answers.contains_key(&host.pid)) {
                place.unknown.push(unknown(Some(host)));
            }
        }
    }
}
