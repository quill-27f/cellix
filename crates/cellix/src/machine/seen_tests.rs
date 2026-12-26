//! Every way a server or a host can be seen, and what the page says for each: DESIGN's table, a
//! test a row, by the very code a look uses from the sockets' list to the page.

use std::collections::HashMap;
use std::io::ErrorKind::{ConnectionRefused, TimedOut};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use super::found::{Asked, Entry, Look, Notes, Peer, Says, joined};
use super::reader::Caches;
use super::*;

const MIB: u64 = 1024 * 1024;
const SHOP: &str = "/w/shop";

/// Clues that say nothing: the processes are made up.
struct Mute;

impl Clues for Mute {
    fn held(&self, _: ProcId) -> Option<PathBuf> {
        None
    }

    fn folder(&self, _: ProcId) -> Option<PathBuf> {
        None
    }

    fn args(&self, _: ProcId) -> Vec<String> {
        Vec::new()
    }
}

fn id(pid: u32) -> ProcId {
    ProcId { pid, started: 1 }
}

/// The processes `runs` names, each a Cellix that holds a MiB, with what it started, numbered
/// one more, which holds another.
fn table(runs: &[u32]) -> Reading {
    let proc = |pid, parent, name: &str| Proc {
        id: id(pid),
        parent,
        name: name.into(),
        age: Duration::from_secs(60),
        cost: Some(Cost {
            memory: MIB,
            ..Cost::default()
        }),
    };
    let both = |pid: &u32| [proc(*pid, 1, "cellix"), proc(pid + 1, *pid, "node")];
    let all = runs.iter().flat_map(both).chain([proc(1, 0, "launchd")]);
    Reading {
        at: Instant::now(),
        procs: all.map(|proc| (proc.id.pid, proc)).collect(),
        unread: HashSet::new(),
        whole: true,
        listed: true,
    }
}

/// The page for `asked` by `look`: whether it says all, which it does everywhere or nowhere.
fn page(asked: Vec<Asked>, look: &Look, row: &str) -> (Found, Busy, bool) {
    let found = joined(asked, look);
    let machine = Machine {
        memory_total: Some(100 * MIB),
        memory_free: Some(0),
        ..Machine::default()
    };
    let ties = &mut Ties::default();
    let busy = busy(
        machine,
        MemoryIs::Rss,
        (None, look.now),
        &found,
        ties,
        &Mute,
    );
    assert_eq!(
        found.again, busy.partial,
        "{row}: asked again where it's a part"
    );
    // Each process is counted once, in one row, whatever isn't known of it.
    let unplaced = busy.unplaced.map(|unplaced| unplaced.load);
    let rows = busy.workspaces.iter().map(|w| w.load);
    let rows = rows.chain(unplaced).chain([busy.elsewhere]);
    let counted: u64 = rows.filter_map(|load| load.memory).sum();
    let all = look.now.procs.values().filter_map(|p| p.cost);
    let all: u64 = all.map(|cost| cost.memory).sum();
    assert_eq!(counted, all, "{row}: counted once");
    // Where it's a part, a row says so, or the page does.
    let parts = busy.workspaces.iter().any(|w| w.partial);
    let said = busy.gap || unplaced.is_some() || parts;
    assert_eq!(said, busy.partial, "{row}: who says it's a part");
    let whole = !busy.partial;
    (found, busy, whole)
}

/// Where a server keeps its sessions.
#[derive(Clone, Copy)]
enum In {
    Ours,
    /// This cache, by a link to it.
    Link,
    Another,
    /// A folder that isn't there any more.
    Lost,
    /// It can't be told.
    Hidden,
}

/// What comes of connecting to the folder's socket.
#[derive(Clone, Copy)]
enum At {
    /// There's none.
    None,
    Is(u32),
    Hangs,
    Refuses,
}

/// A way servers can be seen. 10 and 20 are servers, each with one process it started.
#[derive(Clone, Copy)]
struct Server {
    /// Those in the table, and where each keeps its sessions by its environment.
    runs: &'static [(u32, In)],
    at: At,
    /// Who says where its sessions are, asked over the socket, and what it says.
    says: Option<(u32, Option<In>)>,
    /// Whether the sockets could be listed, and whether the workspace is in the list.
    sockets: bool,
    listed: bool,
    /// Whether every Cellix process said what it is.
    told: bool,
}

const SERVER: Server = Server {
    runs: &[],
    at: At::None,
    says: None,
    sockets: true,
    listed: true,
    told: true,
};

/// Checks that `case` shows `server` as the workspace's, if any, and says all or not.
fn server_row(row: &str, case: Server, server: Option<u32>, whole: bool) {
    let dir = tempfile::tempdir().unwrap();
    let kept = |name: &str| dir.path().join(name).join("cellix/sessions");
    let base = kept("ours");
    for name in ["ours", "other"] {
        std::fs::create_dir_all(kept(name)).unwrap();
    }
    std::os::unix::fs::symlink(dir.path().join("ours"), dir.path().join("link")).unwrap();
    let path = |of: In| match of {
        In::Ours => Some(kept("ours")),
        In::Link => Some(kept("link")),
        In::Another => Some(kept("other")),
        In::Lost => Some(kept("lost")),
        In::Hidden => None,
    };
    let folder = PathBuf::from(SHOP);
    let connected = match case.at {
        At::None => None,
        At::Is(pid) => Some(Ok(Some(pid))),
        At::Hangs => Some(Err(TimedOut.into())),
        At::Refuses => Some(Err(ConnectionRefused.into())),
    };
    let facts = |(pid, kept): (u32, Option<In>)| {
        let kept = kept.and_then(path).map(|kept| kept.join("1"));
        serde_json::from_value(serde_json::json!({
            "pid": pid, "version": "0", "started": 0, "desktop": 0, "terminal": 0, "kept": kept,
        }))
        .unwrap()
    };
    let list: Vec<_> = (connected.into_iter())
        .map(|connected| cellix_agent::route::Found {
            socket: cellix_agent::socket_path(&folder),
            facts: case.says.map(facts),
            connected,
        })
        .collect();
    let environment = |id: ProcId| {
        let mut runs = case.runs.iter();
        path(runs.find(|(pid, _)| *pid == id.pid)?.1)
    };
    let pids: Vec<u32> = case.runs.iter().map(|(pid, _)| *pid).collect();
    let now = table(&pids);
    let mut says = Says {
        whole: case.told,
        ..Says::default()
    };
    if !pids.is_empty() {
        let ids = pids.iter().map(|pid| id(*pid)).collect();
        says.servers.insert(folder.clone(), ids);
    }
    let caches = Caches::new(case.sockets.then_some(&list[..]), &environment, &base);
    let says = caches.named(says);
    let asked = Asked {
        server: caches.server(&folder, &now, &says),
        folder,
        entries: Vec::new(),
        whole: true,
    };
    let look = Look {
        now: &now,
        says: caches.ours(says),
        folders: true,
    };
    let asked = if case.listed { vec![asked] } else { Vec::new() };
    let (found, busy, said) = page(asked, &look, row);
    assert_eq!(said, whole, "{row}: whether that's all");
    let shown = found.places.first().and_then(|place| place.server);
    assert_eq!(shown, server.map(id), "{row}: the server");
    let there = case.listed && (server.is_some() || !whole);
    assert_eq!(
        busy.workspaces.len(),
        usize::from(there),
        "{row}: the workspace"
    );
    // It costs what its server does with what that started, and no other's.
    if let Some(workspace) = busy.workspaces.first() {
        let cost = if server.is_some() { 2 * MIB } else { 0 };
        assert_eq!(workspace.load.memory, Some(cost), "{row}: its cost");
        assert_eq!(workspace.partial, !whole, "{row}: its own word");
    }
}

macro_rules! servers {
    ($($row:ident: $case:expr => $server:expr, $whole:expr;)*) => {$(
        #[test]
        fn $row() {
            server_row(stringify!($row), $case, $server, $whole);
        }
    )*};
}

const TEN: &[(u32, In)] = &[(10, In::Ours)];
const ANOTHERS: &[(u32, In)] = &[(10, In::Another)];
const HIDDEN: &[(u32, In)] = &[(10, In::Hidden)];
const BOTH_OURS: &[(u32, In)] = &[(10, In::Ours), (20, In::Ours)];
const ONE_HIDDEN: &[(u32, In)] = &[(10, In::Ours), (20, In::Hidden)];
const ONE_ANOTHERS: &[(u32, In)] = &[(10, In::Ours), (20, In::Another)];

servers! {
    // One answers.
    server_answers: Server { runs: TEN, at: At::Is(10), ..SERVER } => Some(10), true;
    server_answers_by_a_link:
        Server { runs: &[(10, In::Link)], at: At::Is(10), ..SERVER } => Some(10), true;
    server_answers_and_says_its_cache: Server {
        runs: HIDDEN, at: At::Is(10), says: Some((10, Some(In::Ours))), ..SERVER
    } => Some(10), true;
    server_answers_from_another_cache:
        Server { runs: ANOTHERS, at: At::Is(10), ..SERVER } => None, true;
    server_answers_from_another_cache_and_leaves_it_out: Server {
        runs: ANOTHERS, at: At::Is(10), says: Some((10, None)), ..SERVER
    } => None, true;
    server_answers_and_says_another_cache: Server {
        runs: HIDDEN, at: At::Is(10), says: Some((10, Some(In::Another))), ..SERVER
    } => None, true;
    server_answers_and_its_cache_is_hidden:
        Server { runs: HIDDEN, at: At::Is(10), ..SERVER } => None, false;
    server_answers_and_its_cache_is_gone:
        Server { runs: &[(10, In::Lost)], at: At::Is(10), ..SERVER } => None, false;
    // It answered, and isn't in the table.
    server_answered_and_ended: Server { at: At::Is(10), ..SERVER } => None, true;
    server_answered_and_ended_beside_another:
        Server { runs: &[(20, In::Ours)], at: At::Is(10), ..SERVER } => None, false;
    server_answered_and_isnt_in_a_partial_table:
        Server { at: At::Is(10), told: false, ..SERVER } => None, false;
    // Two run for one folder.
    server_answers_beside_another_of_this_cache:
        Server { runs: BOTH_OURS, at: At::Is(10), ..SERVER } => Some(10), false;
    server_answers_beside_one_whose_cache_is_hidden:
        Server { runs: ONE_HIDDEN, at: At::Is(10), ..SERVER } => Some(10), false;
    server_answers_beside_another_caches: Server {
        runs: ONE_ANOTHERS, at: At::Is(10), says: Some((10, Some(In::Ours))), ..SERVER
    } => Some(10), true;
    server_of_another_cache_answers_beside_ours: Server {
        runs: ONE_ANOTHERS, at: At::Is(20), says: Some((20, Some(In::Another))), ..SERVER
    } => None, false;
    // Something is at the socket, and who isn't known.
    server_hangs: Server { runs: TEN, at: At::Hangs, ..SERVER } => None, false;
    server_hangs_and_is_another_caches:
        Server { runs: ANOTHERS, at: At::Hangs, ..SERVER } => None, true;
    server_hangs_beside_another_caches:
        Server { runs: ONE_ANOTHERS, at: At::Hangs, ..SERVER } => None, false;
    server_hangs_and_isnt_in_the_table: Server { at: At::Hangs, ..SERVER } => None, false;
    // It refuses, as a busy one does.
    server_refuses: Server { runs: TEN, at: At::Refuses, ..SERVER } => None, false;
    server_refuses_and_is_another_caches:
        Server { runs: ANOTHERS, at: At::Refuses, ..SERVER } => None, true;
    server_left_its_socket: Server { at: At::Refuses, ..SERVER } => None, true;
    // Only the table has it.
    server_has_no_socket: Server { runs: TEN, ..SERVER } => None, false;
    server_has_no_socket_and_its_cache_is_hidden: Server { runs: HIDDEN, ..SERVER } => None, false;
    server_has_no_socket_and_is_another_caches: Server { runs: ANOTHERS, ..SERVER } => None, true;
    server_is_in_no_list: Server { runs: TEN, listed: false, ..SERVER } => None, false;
    server_is_in_no_list_and_its_cache_is_hidden:
        Server { runs: HIDDEN, listed: false, ..SERVER } => None, false;
    server_is_in_no_list_and_is_another_caches:
        Server { runs: ANOTHERS, listed: false, ..SERVER } => None, true;
    // Nothing of it is seen.
    server_isnt_there: SERVER => None, true;
    server_isnt_in_a_partial_table: Server { told: false, ..SERVER } => None, false;
    // The sockets couldn't be listed.
    servers_sockets_arent_known: Server { runs: TEN, sockets: false, ..SERVER } => None, false;
    servers_sockets_arent_known_and_none_runs: Server { sockets: false, ..SERVER } => None, false;
    servers_sockets_arent_known_and_its_in_no_list:
        Server { runs: TEN, sockets: false, listed: false, ..SERVER } => None, false;
}

/// One process that answers for two folders is neither's.
#[test]
fn server_answers_for_two_folders() {
    let now = table(&[10]);
    let asked = |folder: &str| Asked {
        folder: folder.into(),
        server: Peer::Is(10),
        entries: Vec::new(),
        whole: true,
    };
    let look = Look {
        now: &now,
        says: Says {
            servers: HashMap::from([(SHOP.into(), vec![id(10)])]),
            whole: true,
            ..Says::default()
        },
        folders: true,
    };
    let (found, _, whole) = page(vec![asked(SHOP), asked("/w/other")], &look, "two folders");
    assert!(!whole);
    assert_eq!(found.places.len(), 2);
    assert!(
        found
            .places
            .iter()
            .all(|place| place.server.is_none() && !place.whole)
    );
}

/// A way hosts can be seen. 30 and 40 are hosts, 31 and 41 what each runs.
#[derive(Clone, Copy)]
struct Host {
    /// Those in the table, and the socket each serves by its own word.
    runs: &'static [(u32, &'static str)],
    /// The sessions in the workspace's list: the name, the program its notes say, who answers.
    list: &'static [(&'static str, Option<u32>, Peer)],
    told: bool,
}

/// What the page has: the sessions known, those named as not known, the workspace's cost in
/// MiB, and whether that's all.
type Page<'a> = (&'a [&'a str], &'a [&'a str], Option<u64>, bool);

/// The sockets of this cache begin with `ours/`, those of another with `other/`, those of one
/// that's gone with `lost/`, and `link/` leads to this one's.
fn host_row(row: &str, case: Host, (sessions, unknown, cost, whole): Page) {
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path().join("ours");
    std::fs::create_dir_all(&base).unwrap();
    std::fs::create_dir_all(dir.path().join("other")).unwrap();
    std::os::unix::fs::symlink(&base, dir.path().join("link")).unwrap();
    let socket = |at: &str| {
        let (cache, name) = at.split_once('/').unwrap();
        dir.path()
            .join(cache)
            .join("1")
            .join(format!("{name}.sock"))
    };
    let pids: Vec<u32> = case.runs.iter().map(|(pid, _)| *pid).collect();
    let now = table(&pids);
    let mut says = Says {
        whole: case.told,
        ..Says::default()
    };
    for (pid, at) in case.runs {
        says.hosts.entry(socket(at)).or_default().push(id(*pid));
    }
    let hidden = |_: ProcId| None;
    let caches = Caches::new(Some(&[]), &hidden, &base);
    let entries = case.list.iter().map(|(name, program, peer)| Entry {
        socket: socket(&format!("ours/{name}")),
        name: name.to_string(),
        notes: program.map(|program| Notes {
            name: name.to_string(),
            kind: "claude".into(),
            program,
        }),
        peer: *peer,
        greets: true,
    });
    let asked = Asked {
        folder: SHOP.into(),
        server: Peer::Silent,
        entries: entries.collect(),
        whole: true,
    };
    let look = Look {
        now: &now,
        says: caches.ours(caches.named(says)),
        folders: true,
    };
    let (_, busy, said) = page(vec![asked], &look, row);
    assert_eq!(said, whole, "{row}: whether that's all");
    let workspace = busy.workspaces.first();
    let held = workspace.map_or(&[][..], |workspace| &workspace.sessions);
    let names: Vec<_> = held.iter().map(|held| held.name.as_str()).collect();
    assert_eq!(names, sessions, "{row}: the sessions");
    // A session costs what its host does with what that runs, and no other's.
    assert!(
        held.iter().all(|held| held.load.memory == Some(2 * MIB)),
        "{row}"
    );
    let named = workspace.map_or(&[][..], |workspace| &workspace.unknown);
    assert_eq!(named, unknown, "{row}: those not known");
    let memory = workspace.and_then(|workspace| workspace.load.memory);
    assert_eq!(
        memory,
        cost.map(|cost| cost * MIB),
        "{row}: the workspace's cost"
    );
}

macro_rules! hosts {
    ($($row:ident: $runs:expr, $list:expr, $told:expr => $page:expr;)*) => {$(
        #[test]
        fn $row() {
            let case = Host { runs: &$runs, list: &$list, told: $told };
            host_row(stringify!($row), case, $page);
        }
    )*};
}

const A: (u32, &str) = (30, "ours/a");
const NONE: &[&str] = &[];

hosts! {
    // One answers.
    host_answers: [A], [("a", Some(31), Peer::Is(30))], true => (&["a"], NONE, Some(2), true);
    host_answers_and_runs_what_its_notes_dont_say:
        [A], [("a", Some(9), Peer::Is(30))], true => (NONE, &["a"], Some(2), false);
    host_answers_and_its_notes_cant_be_read:
        [A], [("a", None, Peer::Is(30))], true => (NONE, &["a"], Some(2), false);
    host_answers_for_two_sockets:
        [A], [("a", Some(31), Peer::Is(30)), ("b", Some(31), Peer::Is(30))], true
        => (NONE, &["a", "b"], Some(0), false);
    host_answers_and_isnt_cellixs:
        [A], [("a", Some(31), Peer::Is(31))], true => (NONE, &["a"], Some(0), false);
    // It answered, and isn't in the table.
    host_answered_and_ended: [], [("a", Some(31), Peer::Is(30))], true => (NONE, NONE, None, true);
    host_answered_and_ended_beside_another:
        [(40, "ours/a")], [("a", Some(31), Peer::Is(30))], true
        => (NONE, &["a"], Some(2), false);
    host_answered_and_isnt_in_a_partial_table:
        [], [("a", Some(31), Peer::Is(30))], false => (NONE, &["a"], Some(0), false);
    // Two serve one socket.
    host_answers_beside_another_at_its_socket:
        [A, (40, "ours/a")], [("a", Some(31), Peer::Is(30))], true
        => (&["a"], &["a"], Some(4), false);
    host_is_one_of_two_and_neither_answers:
        [A, (40, "ours/a")], [("a", Some(31), Peer::Silent)], true
        => (NONE, &["a"], Some(0), false);
    // Something is at the socket, and who isn't known.
    host_hangs: [A], [("a", Some(31), Peer::Unsaid)], true => (NONE, &["a"], Some(0), false);
    // It refuses, as a busy one does.
    host_refuses: [A], [("a", Some(31), Peer::Silent)], true => (NONE, &["a"], Some(2), false);
    host_refuses_and_answers_elsewhere:
        [A], [("a", Some(31), Peer::Silent), ("b", Some(31), Peer::Is(30))], true
        => (&["b"], &["a"], Some(2), false);
    host_left_its_socket: [], [("a", Some(31), Peer::Silent)], true => (NONE, NONE, None, true);
    host_doesnt_answer_and_isnt_in_a_partial_table:
        [], [("a", Some(31), Peer::Silent)], false => (NONE, &["a"], Some(0), false);
    // Only the table has it.
    host_is_in_no_list: [A], [], true => (NONE, NONE, None, false);
    host_is_in_no_list_and_is_another_caches:
        [(30, "other/a")], [], true => (NONE, NONE, None, true);
    host_is_in_no_list_and_its_cache_is_gone:
        [(30, "lost/a")], [], true => (NONE, NONE, None, false);
    host_was_started_by_a_link:
        [(30, "link/a")], [("a", Some(31), Peer::Is(30))], true
        => (&["a"], NONE, Some(2), true);
    host_was_started_by_a_link_and_refuses:
        [(30, "link/a")], [("a", Some(31), Peer::Silent)], true
        => (NONE, &["a"], Some(2), false);
}

/// What a session started that was let go of before anybody looked says whose it is by its
/// environment, which has the socket as its host was started with it. By a link too, where that very
/// host was: not by another spelling, and not one that started before the session did.
#[test]
fn what_a_host_started_by_a_link_left_is_its_sessions() {
    struct Held(PathBuf);

    impl Clues for Held {
        fn held(&self, id: ProcId) -> Option<PathBuf> {
            (id.pid == 50).then(|| self.0.clone())
        }

        fn folder(&self, _: ProcId) -> Option<PathBuf> {
            Some("/elsewhere".into())
        }

        fn args(&self, _: ProcId) -> Vec<String> {
            Vec::new()
        }
    }

    let dir = tempfile::tempdir().unwrap();
    let at = |cache: &str| dir.path().join(cache).join("1/a.sock");
    let base = dir.path().join("ours");
    std::fs::create_dir_all(&base).unwrap();
    for link in ["link", "other-link"] {
        std::os::unix::fs::symlink(&base, dir.path().join(link)).unwrap();
    }
    let hidden = |_: ProcId| None;
    let caches = Caches::new(Some(&[]), &hidden, &base);
    // How its host was started, what the environment says, when it started, whether the session
    // is known, and whose it is then.
    let known = Whose::Session(0, 0);
    let unknown = Whose::Unknown(Some(0));
    for (started_with, says_it_is, started, notes, wanted) in [
        ("link", "link", 6, true, known),
        ("link", "link", 6, false, unknown),
        ("link", "ours", 6, true, known),
        ("ours", "ours", 6, true, known),
        ("link", "link", 4, true, Whose::Elsewhere),
        // Since when that session runs isn't known: its workspace's, and no session's.
        ("link", "link", 4, false, unknown),
        ("link", "other-link", 6, true, Whose::Elsewhere),
        ("ours", "link", 6, true, Whose::Elsewhere),
    ] {
        let mut now = table(&[30]);
        // The session's began at 5.
        now.procs.get_mut(&31).unwrap().id.started = 5;
        let mut left = now.procs[&31].clone();
        left.id = ProcId { pid: 50, started };
        left.parent = 1;
        now.procs.insert(50, left);
        let says = Says {
            hosts: HashMap::from([(at(started_with), vec![id(30)])]),
            whole: true,
            ..Says::default()
        };
        let entry = Entry {
            socket: at("ours"),
            name: "a".into(),
            notes: notes.then(|| Notes {
                name: "a".into(),
                kind: "claude".into(),
                program: 31,
            }),
            peer: Peer::Is(30),
            greets: true,
        };
        let asked = Asked {
            folder: SHOP.into(),
            server: Peer::Silent,
            entries: vec![entry],
            whole: true,
        };
        let look = Look {
            now: &now,
            says: caches.ours(caches.named(says)),
            folders: true,
        };
        let found = joined(vec![asked], &look);
        let clues = Held(at(says_it_is));
        let owners = whose(
            &now,
            &found.places,
            &found.strays,
            &mut Ties::default(),
            &clues,
        );
        let row = (started_with, says_it_is, started, notes);
        assert_eq!(
            owners.whose[&ProcId { pid: 50, started }],
            wanted,
            "{row:?}"
        );
    }
}

/// Hosts whose sessions folder was taken away, as tests leave them, are in no workspace. They
/// have a row of their own with all they run, by its environment too, never somebody else's.
#[test]
fn hosts_in_no_workspace_have_their_own_row() {
    let gone = Path::new("/gone/1/a.sock");
    let mut now = table(&[30, 40]);
    let mut left = now.procs[&31].clone();
    left.id = id(50);
    left.parent = 1;
    now.procs.insert(50, left);
    let look = Look {
        now: &now,
        says: Says {
            hosts: HashMap::from([
                (gone.into(), vec![id(30)]),
                ("/gone/1/b.sock".into(), vec![id(40)]),
            ]),
            whole: true,
            ..Says::default()
        },
        folders: true,
    };
    struct Held;
    impl Clues for Held {
        fn held(&self, of: ProcId) -> Option<PathBuf> {
            (of == id(50)).then(|| "/gone/1/a.sock".into())
        }
        fn folder(&self, _: ProcId) -> Option<PathBuf> {
            None
        }
        fn args(&self, _: ProcId) -> Vec<String> {
            Vec::new()
        }
    }
    let found = joined(Vec::new(), &look);
    assert!(!found.whole && !found.gap, "no stop, and nothing unsaid");
    let (machine, ties) = (Machine::default(), &mut Ties::default());
    let busy = busy(machine, MemoryIs::Rss, (None, &now), &found, ties, &Held);
    let row = busy.unplaced.unwrap();
    assert_eq!((row.sessions, row.servers, row.processes), (2, 0, 5));
    assert_eq!(row.load.memory, Some(5 * MIB));
    assert_eq!(busy.elsewhere.memory, Some(MIB), "launchd's");
}

/// One whose program has ended waits for somebody to see that, and is the workspace's own.
#[test]
fn host_answers_and_what_it_ran_has_ended() {
    let mut now = table(&[30]);
    now.procs.remove(&31);
    let entry = Entry {
        socket: "/c/1/a.sock".into(),
        name: "a".into(),
        notes: None,
        peer: Peer::Is(30),
        greets: true,
    };
    let asked = Asked {
        folder: SHOP.into(),
        server: Peer::Silent,
        entries: vec![entry],
        whole: true,
    };
    let look = Look {
        now: &now,
        says: Says {
            hosts: HashMap::from([("/c/1/a.sock".into(), vec![id(30)])]),
            whole: true,
            ..Says::default()
        },
        folders: true,
    };
    let (found, busy, whole) = page(vec![asked], &look, "idle");
    assert!(whole);
    assert_eq!(found.places[0].idle, [id(30)]);
    assert_eq!(busy.workspaces[0].own.memory, Some(MIB));
}

/// Whose cache a process has is asked once in a look, however often it's needed.
#[test]
fn whose_cache_it_is_is_told_once() {
    let asked = std::cell::Cell::new(0);
    // Another answer the second time, as where a link was changed meanwhile.
    let environment = |_: ProcId| {
        asked.set(asked.get() + 1);
        let at = ["/c/sessions", "/"][usize::from(asked.get() > 1)];
        Some(PathBuf::from(at))
    };
    let folder = PathBuf::from(SHOP);
    let list = [cellix_agent::route::Found {
        socket: cellix_agent::socket_path(&folder),
        facts: None,
        connected: Ok(Some(10)),
    }];
    let caches = Caches::new(Some(&list), &environment, Path::new("/c/sessions"));
    let says = Says {
        servers: HashMap::from([(folder.clone(), vec![id(10)])]),
        whole: true,
        ..Says::default()
    };
    let now = table(&[10]);
    assert_eq!(caches.server(&folder, &now, &says), Peer::Is(10));
    assert_eq!(caches.ours(says).servers.len(), 1);
    assert_eq!(asked.get(), 1);
}

/// Whose a session's work is can be said by who answers for it. That its host is the one that
/// serves this very socket takes its token too, and its own word for that path.
#[test]
fn a_host_is_proven_by_its_token_and_the_path_it_serves() {
    for (greets, serves, proven) in [
        (true, Some("/c/1/a.sock"), true),
        (false, Some("/c/1/a.sock"), false),
        (true, Some("/c/1/b.sock"), false),
        (true, None, false),
    ] {
        let now = table(&[30]);
        let entry = Entry {
            socket: "/c/1/a.sock".into(),
            name: "a".into(),
            notes: Some(Notes {
                name: "a".into(),
                kind: "claude".into(),
                program: 31,
            }),
            peer: Peer::Is(30),
            greets,
        };
        let asked = Asked {
            folder: SHOP.into(),
            server: Peer::Silent,
            entries: vec![entry],
            whole: true,
        };
        let serves = serves.map(|at| (PathBuf::from(at), vec![id(30)]));
        let look = Look {
            now: &now,
            says: Says {
                hosts: serves.into_iter().collect(),
                whole: true,
                ..Says::default()
            },
            folders: true,
        };
        let found = joined(vec![asked], &look);
        let session = &found.places[0].sessions[0];
        assert_eq!(session.proven, proven, "{greets} {:?}", look.says.hosts);
        assert_eq!(
            session.host,
            Some(id(30)),
            "its work is its own all the same"
        );
    }
}
