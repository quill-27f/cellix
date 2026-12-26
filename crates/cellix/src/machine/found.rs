//! Which sessions run in which workspace: what the hosts and servers answered, held against the
//! table of processes. A file that says a number is only what somebody once wrote there.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use super::{Place, Proc, ProcId, Reading, Session, Stray, StrayIs, Unknown};

/// What a look for workspaces found.
#[derive(Clone, Debug, Default)]
pub struct Found {
    pub places: Vec<Place>,
    /// Whether every folder that may hold sessions was looked at, and is a workspace's.
    pub whole: bool,
    /// Something wasn't read that neither a place nor a stray stands for.
    pub gap: bool,
    /// Those that say they run and are in no place.
    pub strays: Vec<Stray>,
    /// Something here couldn't be told by this look alone, so it's no word for the next.
    pub(super) again: bool,
    /// Cellix's processes this look went by.
    pub(super) known: HashSet<ProcId>,
}

impl Found {
    /// The processes of Cellix's in `now` that this look didn't know, as the host of an
    /// agent started since. What runs under a host it knew, as a command an agent gives, isn't.
    pub(super) fn misses(&self, now: &Reading) -> Vec<ProcId> {
        let hosts = |place: &Place| {
            let sessions = place.sessions.iter().filter_map(|session| session.host);
            let unknown = place.unknown.iter().filter_map(|unknown| unknown.host);
            let hosts = sessions.chain(unknown).chain(place.idle.iter().copied());
            hosts.collect::<Vec<_>>()
        };
        let hosts: HashSet<ProcId> = self.places.iter().flat_map(hosts).collect();
        (now.procs.values())
            .filter(|p| cellixs(p) && !self.known.contains(&p.id))
            .filter(|p| !now.above(p).any(|over| hosts.contains(&over.id)))
            .map(|p| p.id)
            .collect()
    }
}

/// Whether `proc` is a program of Cellix's, by its name.
pub(super) fn cellixs(proc: &Proc) -> bool {
    proc.name.starts_with("cellix")
}

/// What became of a process since a reading found it, asked of it by itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Still {
    /// It runs, as this user.
    Runs(u32),
    /// It has ended, or its number is another's.
    Ended,
    /// It can't be told.
    Unsure,
}

/// What Cellix's own processes say of themselves in what they were started with. Unlike a number
/// in a file, that's the process's that has it.
#[derive(Clone, Debug, Default)]
pub(super) struct Says {
    /// The hosts by the socket each serves.
    pub hosts: HashMap<PathBuf, Vec<ProcId>>,
    /// The socket each host was started with, where that's another path to the one it's under in
    /// `hosts`.
    pub linked: HashMap<ProcId, PathBuf>,
    /// The servers by the folder each runs for.
    pub servers: HashMap<PathBuf, Vec<ProcId>>,
    /// Whether every one of this user's said.
    pub whole: bool,
    /// Those that didn't.
    pub unsaid: Vec<ProcId>,
}

impl Says {
    /// What those in `now` were started as, which is `cellix session-host <socket>` or
    /// `cellix serve <folder>` (`main`), by the arguments `args` gives of each. `still` is asked
    /// after that, so what was said is known to be this very process's. Only one that has ended
    /// or is another user's, both proven, is left out: any other that says nothing is a doubt.
    pub fn of(
        now: &Reading,
        me: u32,
        args: &dyn Fn(ProcId) -> Vec<String>,
        still: &dyn Fn(ProcId) -> Still,
    ) -> Self {
        let mut says = Self {
            whole: true,
            ..Self::default()
        };
        for proc in now.procs.values().filter(|p| cellixs(p)) {
            let args = args(proc.id);
            let args: Vec<&str> = args.iter().map(String::as_str).collect();
            match still(proc.id) {
                Still::Ended => continue,
                Still::Runs(user) if user != me => continue,
                Still::Runs(_) => {}
                Still::Unsure => {
                    says.whole = false;
                    says.unsaid.push(proc.id);
                    continue;
                }
            }
            match args[..] {
                [] => {
                    says.whole = false;
                    says.unsaid.push(proc.id);
                }
                [_, "session-host", socket] => {
                    let hosts = says.hosts.entry(socket.into());
                    hosts.or_default().push(proc.id);
                }
                [_, "serve" | "workspace-broker", folder] | [_, "serve", "--after", folder] => {
                    let servers = says.servers.entry(folder.into());
                    servers.or_default().push(proc.id);
                }
                _ => {}
            }
        }
        says
    }
}

/// All a look goes by beside what was asked: a reading taken after all had answered, and what
/// Cellix's processes in it say.
pub(super) struct Look<'a> {
    pub now: &'a Reading,
    pub says: Says,
    /// Whether every folder that may hold sessions could be read.
    pub folders: bool,
}

impl Look<'_> {
    /// Whether nothing was missed.
    fn whole(&self) -> bool {
        self.folders && self.now.whole && self.now.unread.is_empty() && self.says.whole
    }

    /// Whether something that wasn't seen to run has ended: the one place that says so. Nobody
    /// drops a session, a host or a server but by this, and it's only so where the look was
    /// whole. What isn't seen by one with a part missing isn't known.
    fn ended(&self, seen: bool) -> bool {
        !seen && self.whole()
    }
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
    /// Whether that very process said the token its notes name.
    pub greets: bool,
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

/// The workspaces among those `asked` that run anything, by `look`. A session is known where the
/// process that answered for it is one of Cellix's, which answered for no other, and what its
/// notes say it runs is that process's own child. Of any other that runs something, or may, only
/// that is told.
///
/// It's whole only where every host and server that says it runs is in it too: one whose folder
/// was taken away, or whose socket was, is in no list, and its work must not be said to be
/// somebody else's.
pub(super) fn joined(asked: Vec<Asked>, look: &Look) -> Found {
    let Look { now, says, .. } = look;
    let sockets: HashSet<&PathBuf> = asked
        .iter()
        .flat_map(|place| place.entries.iter().map(|entry| &entry.socket))
        .collect();
    let folders: HashSet<&PathBuf> = asked.iter().map(|place| &place.folder).collect();
    let all_listed = says.hosts.keys().all(|socket| sockets.contains(socket))
        && says.servers.keys().all(|folder| folders.contains(folder));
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
        cellixs(proc).then_some(proc.id)
    };
    let mut places: Vec<Place> = (asked.into_iter())
        .map(|asked| {
            let mut place = Place {
                folder: asked.folder,
                whole: asked.whole,
                ..Place::default()
            };
            // Those that run for it by their own word. All but the one that answers are a doubt:
            // a server that takes over, or one that was let go of.
            let kept = says.servers.get(&place.folder);
            let kept = kept.map_or(&[][..], Vec::as_slice);
            match asked.server {
                Peer::Is(pid) if answers[&pid] > 1 => place.whole = false,
                Peer::Is(pid) => {
                    place.server = now.procs.get(&pid).map(|p| p.id);
                    let others = kept.iter().any(|id| Some(*id) != place.server);
                    place.whole &= match place.server {
                        Some(_) => !others,
                        None => look.ended(others),
                    };
                }
                Peer::Unsaid => place.whole = false,
                // A busy one says it's there.
                Peer::Silent => place.whole &= look.ended(!kept.is_empty()),
            }
            for entry in asked.entries {
                entry_in(&mut place, entry, look, &answers, &cellix);
            }
            place
        })
        .filter(|place| {
            let runs = place.server.is_some() || !place.sessions.is_empty();
            runs || !place.unknown.is_empty() || !place.idle.is_empty() || !place.whole
        })
        .collect();
    places.sort_by(|a, b| a.folder.cmp(&b.folder));
    let whole = look.whole() && all_listed;
    let read = look.folders && now.whole && now.unread.is_empty();
    let told = |place: &Place| place.whole && place.unknown.is_empty();
    Found {
        known: (now.procs.values().filter(|p| cellixs(p)))
            .map(|p| p.id)
            .collect(),
        again: !whole || !places.iter().all(told),
        gap: !read || !says.whole && says.unsaid.is_empty(),
        strays: strays(&places, look),
        places,
        whole,
    }
}

/// Those that say they run, or don't say what they are, and are nowhere in `places`.
fn strays(places: &[Place], look: &Look) -> Vec<Stray> {
    let Look { now, says, .. } = look;
    let placed: HashSet<ProcId> = (places.iter())
        .flat_map(|place| {
            let sessions = place.sessions.iter().filter_map(|session| session.host);
            let unknown = place.unknown.iter().filter_map(|unknown| unknown.host);
            let hosts = sessions.chain(unknown).chain(place.idle.iter().copied());
            hosts.chain(place.server).collect::<Vec<_>>()
        })
        .collect();
    let hosts = says.hosts.iter().flat_map(|(socket, ids)| {
        ids.iter().map(move |id| Stray {
            id: *id,
            is: StrayIs::Host {
                socket: socket.clone(),
                linked: says.linked.get(id).cloned(),
            },
        })
    });
    let of = |ids: &ProcId, is| Stray { id: *ids, is };
    let servers = says.servers.values().flatten();
    let servers = servers.map(|id| of(id, StrayIs::Server));
    let unsaid = says.unsaid.iter().map(|id| of(id, StrayIs::Unsaid));
    hosts
        .chain(servers)
        .chain(unsaid)
        .filter(|stray| !placed.contains(&stray.id) && now.get(stray.id).is_some())
        .collect()
}

/// Puts the session of `entry` in `place`, as what's known of it.
fn entry_in(
    place: &mut Place,
    entry: Entry,
    look: &Look,
    answers: &HashMap<u32, usize>,
    cellix: &dyn Fn(u32) -> Option<ProcId>,
) {
    let Look { now, says, .. } = look;
    let name = (entry.notes.as_ref()).map_or(entry.name, |notes| notes.name.clone());
    let linked = |host: ProcId| says.linked.get(&host).cloned();
    let unknown = |host: Option<ProcId>| Unknown {
        socket: entry.socket.clone(),
        name: name.clone(),
        host,
        linked: host.and_then(linked),
    };
    // Those that serve its socket by their own word.
    let serve = says.hosts.get(&entry.socket);
    let serve = serve.map_or(&[][..], Vec::as_slice);
    let claimed = (entry.notes.as_ref()).and_then(|notes| now.procs.get(&notes.program));
    match entry.peer {
        Peer::Is(pid) if now.procs.contains_key(&pid) => {
            // Whose what's under it is can't be told where it answers for two.
            let host = cellix(pid).filter(|_| answers[&pid] == 1);
            let Some(host) = host else {
                place.unknown.push(unknown(None));
                return;
            };
            // Another that serves the same socket runs something too, and nothing says what.
            for other in serve.iter().filter(|id| **id != host) {
                let own = Some(*other).filter(|id| !answers.contains_key(&id.pid));
                place.unknown.push(unknown(own));
            }
            let mut own = now.procs.values().filter(|p| {
                let parent = now.parent(p);
                parent.is_some_and(|parent| parent.id == host)
            });
            let proven = entry.greets && serve.contains(&host) && linked(host).is_none();
            let program = claimed.filter(|p| now.parent(p).is_some_and(|p| p.id == host));
            match (program, entry.notes) {
                (Some(program), Some(notes)) => place.sessions.push(Session {
                    proven,
                    socket: entry.socket,
                    name: notes.name,
                    kind: notes.kind,
                    host: Some(host),
                    program: program.id,
                    linked: linked(host),
                }),
                // It runs something, and its notes say another.
                _ if !look.ended(own.next().is_some()) => place.unknown.push(unknown(Some(host))),
                // What it ran has ended, and it waits for somebody to see that.
                _ => {
                    place.idle.push(host);
                    place.unproven |= !proven;
                }
            }
        }
        Peer::Unsaid => place.unknown.push(unknown(None)),
        // One that answered and is gone since is as one that doesn't answer: another may be there.
        // A busy one says itself which socket it serves. The number in the file beside it is no
        // word of that: it may be another's, and gave one workspace the other's work. Where no
        // process says so, it's what one that has ended left there.
        Peer::Is(_) | Peer::Silent => match serve {
            [host] if !answers.contains_key(&host.pid) => {
                place.unknown.push(unknown(Some(*host)));
            }
            [] if look.ended(false) => {}
            _ => place.unknown.push(unknown(None)),
        },
    }
}
