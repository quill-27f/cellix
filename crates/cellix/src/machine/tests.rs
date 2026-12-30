//! Whose each process is and what it costs, on made-up tables.

use std::cell::RefCell;

use super::found::{Asked, Entry, Look, Notes, Peer, Says, Still, joined};
use super::*;

const MIB: u64 = 1024 * 1024;

fn id(pid: u32, started: u64) -> ProcId {
    ProcId { pid, started }
}

/// A process that has used no processor time yet, and holds a MiB. It started at `started`.
fn proc(pid: u32, parent: u32, started: u64, name: &str) -> Proc {
    Proc {
        id: id(pid, started),
        parent,
        name: name.into(),
        age: Duration::from_secs(1000 - started),
        cost: Some(Cost {
            memory: MIB,
            ..Cost::default()
        }),
    }
}

fn reading(at: Instant, procs: &[Proc]) -> Reading {
    Reading {
        at,
        procs: procs.iter().map(|p| (p.id.pid, p.clone())).collect(),
        unread: HashSet::new(),
        whole: true,
        listed: true,
    }
}

fn session(name: &str, kind: &str, host: ProcId, program: ProcId) -> Session {
    Session {
        socket: PathBuf::from(format!("/s/{name}.sock")),
        name: name.into(),
        kind: kind.into(),
        host: Some(host),
        program,
        linked: None,
        proven: true,
    }
}

/// `/w/shop`, whose server is 10, with Claude 1 (host 20, program 21) and a shell's tab (host
/// 30, program 31); and `/w/shop/inner`, whose server is 40, with nothing held.
fn places() -> Vec<Place> {
    vec![
        Place {
            folder: "/w/shop".into(),
            server: Some(id(10, 1)),
            sessions: vec![
                session("claude-1", "claude", id(20, 2), id(21, 3)),
                session("terminal", "command", id(30, 2), id(31, 3)),
            ],
            whole: true,
            ..Place::default()
        },
        Place {
            folder: "/w/shop/inner".into(),
            server: Some(id(40, 1)),
            whole: true,
            ..Place::default()
        },
    ]
}

fn found() -> Found {
    Found {
        places: places(),
        whole: true,
        ..Found::default()
    }
}

/// The processes of `places`, and `more`.
fn table(more: &[Proc]) -> Vec<Proc> {
    let mut all = vec![
        proc(1, 0, 0, "launchd"),
        proc(10, 1, 1, "cellix"),
        proc(20, 1, 2, "cellix"),
        proc(21, 20, 3, "claude"),
        proc(30, 1, 2, "cellix"),
        proc(31, 30, 3, "zsh"),
        proc(40, 1, 1, "cellix"),
    ];
    all.extend_from_slice(more);
    all
}

/// Clues made up by number, with whose environment was asked for.
#[derive(Default)]
struct Told {
    held: HashMap<u32, &'static str>,
    folder: HashMap<u32, &'static str>,
    args: HashMap<u32, &'static [&'static str]>,
    boxes: HashSet<u32>,
    asked: RefCell<Vec<u32>>,
}

impl Clues for Told {
    fn held(&self, id: ProcId) -> Option<PathBuf> {
        self.asked.borrow_mut().push(id.pid);
        self.held.get(&id.pid).map(PathBuf::from)
    }

    fn folder(&self, id: ProcId) -> Option<PathBuf> {
        self.folder.get(&id.pid).map(PathBuf::from)
    }

    fn args(&self, id: ProcId) -> Vec<String> {
        let args = self.args.get(&id.pid).copied().unwrap_or_default();
        args.iter().map(|a| a.to_string()).collect()
    }

    fn boxed(&self, proc: &Proc) -> Option<Boxed> {
        self.boxes.contains(&proc.id.pid).then_some(Boxed {
            kind: BoxKind::Vitrine,
            tie: None,
        })
    }
}

const CLAUDE: Whose = Whose::Session(0, 0);
const TERMINAL: Whose = Whose::Session(0, 1);

fn whose_now(procs: &[Proc], ties: &mut Ties, told: &Told) -> HashMap<ProcId, Whose> {
    whose(&reading(Instant::now(), procs), &places(), &[], ties, told).whose
}

#[test]
fn a_process_is_of_the_nearest_session_or_server_over_it() {
    let procs = table(&[
        proc(50, 21, 5, "zsh"),
        proc(51, 50, 6, "cargo"),
        proc(52, 10, 5, "rust-analyzer"),
        proc(53, 31, 5, "vim"),
        proc(54, 1, 5, "Finder"),
    ]);
    let found = whose_now(&procs, &mut Ties::default(), &Told::default());
    assert_eq!(found[&id(20, 2)], CLAUDE, "its host");
    assert_eq!(found[&id(21, 3)], CLAUDE);
    assert_eq!(found[&id(51, 6)], CLAUDE);
    assert_eq!(found[&id(52, 5)], Whose::Server(0));
    assert_eq!(found[&id(53, 5)], TERMINAL);
    assert_eq!(found[&id(54, 5)], Whose::Elsewhere);
    assert_eq!(found.len(), procs.len(), "each has one answer");
}

/// A workspace opened from an agent's own shell is a workspace, not that agent's job.
#[test]
fn a_server_an_agent_started_is_its_own_workspaces() {
    let mut procs = table(&[proc(50, 40, 5, "gopls")]);
    procs.iter_mut().find(|p| p.id.pid == 40).unwrap().parent = 21;
    procs
        .iter_mut()
        .find(|p| p.id.pid == 40)
        .unwrap()
        .id
        .started = 4;
    let mut places = places();
    places[1].server = Some(id(40, 4));
    let found = whose(
        &reading(Instant::now(), &procs),
        &places,
        &[],
        &mut Ties::default(),
        &Told::default(),
    )
    .whose;
    assert_eq!(found[&id(40, 4)], Whose::Server(1));
    assert_eq!(found[&id(50, 5)], Whose::Server(1));
}

/// A number is taken again once its process has ended: what started after its child isn't its
/// parent.
#[test]
fn a_number_taken_again_is_no_parent() {
    let mut procs = table(&[proc(50, 21, 2, "old")]);
    let found = whose_now(&procs, &mut Ties::default(), &Told::default());
    assert_eq!(found[&id(50, 2)], Whose::Elsewhere, "older than its parent");
    // The server's own number, taken by another since, is no server.
    procs
        .iter_mut()
        .find(|p| p.id.pid == 10)
        .unwrap()
        .id
        .started = 9;
    let found = whose_now(&procs, &mut Ties::default(), &Told::default());
    assert_eq!(found[&id(10, 9)], Whose::Elsewhere);
}

#[test]
fn a_job_seen_under_its_agent_stays_its_after_what_started_it_ended() {
    let mut ties = Ties::default();
    let told = Told::default();
    whose_now(
        &table(&[proc(50, 21, 5, "zsh"), proc(51, 50, 6, "node")]),
        &mut ties,
        &told,
    );
    let left = table(&[proc(51, 1, 6, "node"), proc(52, 51, 7, "esbuild")]);
    let found = whose_now(&left, &mut ties, &told);
    assert_eq!(found[&id(51, 6)], CLAUDE);
    assert_eq!(found[&id(52, 7)], CLAUDE, "and what it starts then");
    // Its number, taken by another, is not.
    let found = whose_now(&table(&[proc(51, 1, 9, "node")]), &mut ties, &told);
    assert_eq!(found[&id(51, 9)], Whose::Elsewhere);
}

/// Every process has one owner, by what's nearest over it and never by its folder first: a host
/// in no workspace that an agent started, its child in another workspace's folder, and a box under
/// that. Each holds a memory of its own, so the sums say which processes are in them.
#[test]
fn every_process_is_in_one_sum() {
    let stray = Stray {
        id: id(60, 5),
        is: StrayIs::Host {
            socket: "/gone/1/a.sock".into(),
            linked: None,
        },
    };
    let told = Told {
        folder: HashMap::from([(61, "/w/shop/inner"), (71, "/w/shop"), (73, "/w/shop")]),
        boxes: HashSet::from([70, 71]),
        ..Told::default()
    };
    let read = |procs: &[Proc], found: &Found, ties: &mut Ties| {
        let mut procs = procs.to_vec();
        for (n, proc) in procs.iter_mut().enumerate() {
            let cost = Cost {
                memory: 1 << n,
                ..Cost::default()
            };
            proc.cost = Some(cost);
        }
        let now = reading(Instant::now(), &procs);
        let machine = Machine::default();
        let seen = busy(
            machine,
            MemoryIs::Footprint,
            (None, &now),
            found,
            ties,
            &told,
        );
        // Whose processes a row's memory is.
        let pids = |load: Load| -> Vec<u32> {
            let memory = load.memory.unwrap();
            let held = procs.iter().enumerate();
            held.filter(|(n, _)| memory & (1 << n) != 0)
                .map(|(_, proc)| proc.id.pid)
                .collect()
        };
        let mut rows: Vec<Vec<u32>> = seen.workspaces.iter().map(|w| pids(w.load)).collect();
        rows.push(seen.unplaced.map_or_else(Vec::new, |row| pids(row.load)));
        rows.push(seen.boxes.iter().flat_map(|one| pids(one.load)).collect());
        rows.push(pids(seen.elsewhere));
        let mut all = rows.concat();
        all.sort_unstable();
        let mut wanted: Vec<u32> = procs.iter().map(|proc| proc.id.pid).collect();
        wanted.sort_unstable();
        assert_eq!(all, wanted, "each once");
        (rows, seen)
    };
    let ties = &mut Ties::default();
    let known = Found {
        strays: vec![stray],
        whole: false,
        ..found()
    };
    let procs = table(&[
        proc(50, 21, 5, "zsh"),
        proc(60, 21, 5, "cellix"),
        proc(61, 60, 6, "node"),
        proc(70, 61, 7, "vitrine"),
        proc(71, 70, 8, "vitrine"),
        proc(72, 1, 5, "Finder"),
        proc(73, 1, 5, "make"),
    ]);
    let (rows, seen) = read(&procs, &known, ties);
    let shop = vec![10, 20, 21, 30, 31, 50, 73];
    assert_eq!(
        rows,
        [shop, vec![40], vec![60, 61], vec![70, 71], vec![1, 72]]
    );
    let row = seen.unplaced.unwrap();
    assert_eq!((row.sessions, row.servers, row.processes), (1, 0, 2));
    assert_eq!(seen.boxes.len(), 1, "one under a box is that box's");

    // The host and the agent have ended, and no workspace is in the list any more: what they
    // left is in none, wherever it runs, and never somebody else's.
    let left = [
        proc(1, 0, 0, "launchd"),
        proc(50, 1, 5, "zsh"),
        proc(61, 1, 6, "node"),
        proc(72, 1, 5, "Finder"),
    ];
    let none = Found {
        whole: true,
        ..Found::default()
    };
    let (rows, _) = read(&left, &none, ties);
    assert_eq!(rows, [vec![50, 61], vec![], vec![1, 72]]);
    let inner = Found {
        places: places().split_off(1),
        ..none
    };
    let (rows, _) = read(&left, &inner, ties);
    assert_eq!(rows, [vec![], vec![50, 61], vec![], vec![1, 72]]);

    // A known host that a box is over is the box's, with all it runs.
    let mut procs = table(&[proc(70, 1, 1, "vitrine")]);
    let host = procs.iter_mut().find(|p| p.id.pid == 20).unwrap();
    host.parent = 70;
    let (rows, _) = read(&procs, &found(), &mut Ties::default());
    let shop = vec![10, 30, 31];
    assert_eq!(rows, [shop, vec![40], vec![], vec![20, 21, 70], vec![1]]);
}

/// What a host started stays its workspace's after the host has gone, also where what the host
/// ran was never known, and also where the host was given its workspace only later. None of that
/// says it's a session's, and another process with the host's number says nothing.
#[test]
fn what_a_host_left_stays_its_workspaces_across_readings() {
    let told = Told::default();
    let silent = |host| Unknown {
        socket: "/s/a.sock".into(),
        name: "a".into(),
        host,
        linked: None,
    };
    let shop = |unknown: Vec<Unknown>| {
        let mut places = places();
        places[0].unknown = unknown;
        places
    };
    let owner = |procs: &[Proc], places: &[Place], strays: &[Stray], ties: &mut Ties| {
        let now = reading(Instant::now(), &table(procs));
        whose(&now, places, strays, ties, &told).whose[&id(61, 6)]
    };
    let with = [proc(60, 1, 5, "cellix"), proc(61, 60, 6, "node")];
    let left = [proc(61, 1, 6, "node")];
    let reused = [proc(60, 1, 9, "Finder"), proc(61, 1, 6, "node")];

    // Under a host that doesn't answer, which then goes, and whose number another gets.
    let ties = &mut Ties::default();
    let known = shop(vec![silent(Some(id(60, 5)))]);
    assert_eq!(owner(&with, &known, &[], ties), Whose::Unknown(Some(0)));
    let still = shop(vec![silent(None)]);
    assert_eq!(owner(&left, &still, &[], ties), Whose::Unknown(Some(0)));
    for procs in [&left[..], &reused] {
        assert_eq!(owner(procs, &places(), &[], ties), Whose::Server(0));
    }
    assert_eq!(owner(&left, &places()[1..], &[], ties), Whose::Unplaced);

    // Under one in no workspace, which it leaves; then that one is given its workspace, and goes.
    let ties = &mut Ties::default();
    let stray = Stray {
        id: id(60, 5),
        is: StrayIs::Server,
    };
    let alone = [proc(60, 1, 5, "cellix"), proc(61, 1, 6, "node")];
    let strays = &[stray][..];
    assert_eq!(owner(&with, &places(), strays, ties), Whose::Unplaced);
    assert_eq!(owner(&alone, &places(), strays, ties), Whose::Unplaced);
    let mut given = places();
    given[1].sessions = vec![session("b", "claude", id(60, 5), id(62, 6))];
    assert_eq!(owner(&alone, &given, &[], ties), Whose::Session(1, 0));
    for procs in [&left[..], &reused] {
        assert_eq!(owner(procs, &places(), &[], ties), Whose::Server(1));
    }
    // Never given one, it stays in none.
    let ties = &mut Ties::default();
    assert_eq!(owner(&with, &places(), strays, ties), Whose::Unplaced);
    assert_eq!(owner(&reused, &places(), &[], ties), Whose::Unplaced);

    // Known by its environment alone, it's kept as well.
    let named = Told {
        held: HashMap::from([(61, "/s/claude-1.sock")]),
        ..Told::default()
    };
    let ties = &mut Ties::default();
    let now = reading(Instant::now(), &table(&left));
    let first = whose(&now, &places(), &[], ties, &named).whose;
    assert_eq!(first[&id(61, 6)], CLAUDE);
    let mut ended = places();
    ended[0].sessions.remove(0);
    let then = whose(&now, &ended, &[], ties, &named).whose;
    assert_eq!(then[&id(61, 6)], Whose::Server(0));
}

/// A name in an environment is no proof of having been under the host that has the socket now:
/// once that one is given its workspace and session, only what's no older than the session is
/// its, and nothing that an older one handed the name on to, also after that one has ended.
#[test]
fn a_name_alone_makes_nothing_an_unplaced_hosts() {
    let named = "/s/b.sock";
    let told = Told {
        held: HashMap::from([(50, named), (51, named), (55, named)]),
        ..Told::default()
    };
    let hosts = |ids: &[ProcId]| -> Vec<Stray> {
        let host = |id: &ProcId| Stray {
            id: *id,
            is: StrayIs::Host {
                socket: named.into(),
                linked: None,
            },
        };
        ids.iter().map(host).collect()
    };
    let over = [
        proc(60, 1, 5, "cellix"),
        proc(62, 60, 6, "claude"),
        proc(65, 1, 5, "cellix"),
    ];
    let work = [
        proc(50, 1, 2, "make"),
        proc(51, 50, 8, "cargo"),
        proc(55, 1, 9, "vite"),
    ];
    let all: Vec<Proc> = over.iter().chain(&work).cloned().collect();
    // The older one ends, and leaves what it started.
    let mut later = all.clone();
    later.retain(|p| p.id.pid != 50);
    later
        .iter_mut()
        .filter(|p| p.id.pid == 51)
        .for_each(|p| p.parent = 1);
    let mut given = places();
    given[1].sessions = vec![session("b", "claude", id(60, 5), id(62, 6))];

    // Two at one socket say no more than one does.
    for strays in [hosts(&[id(60, 5)]), hosts(&[id(65, 5), id(60, 5)])] {
        let ties = &mut Ties::default();
        let mut look = |procs: &[Proc], places: &[Place], strays: &[Stray]| {
            let now = reading(Instant::now(), &table(procs));
            let whose = whose(&now, places, strays, ties, &told).whose;
            [id(50, 2), id(51, 8), id(55, 9)].map(|id| whose.get(&id).copied())
        };
        let none = Some(Whose::Unplaced);
        assert_eq!(look(&all, &places(), &strays), [none; 3]);
        let its = Some(Whose::Session(1, 0));
        assert_eq!(look(&all, &given, &[]), [none, none, its]);
        assert_eq!(look(&later, &given, &[]), [None, none, its]);
        // The session gone, its work is its workspace's, and the others are where they were.
        let server = Some(Whose::Server(1));
        assert_eq!(look(&later, &places(), &[]), [None, none, server]);
    }

    // Without any host to be seen first, the older one's is never the session's either.
    let ties = &mut Ties::default();
    for procs in [&all, &later] {
        let now = reading(Instant::now(), &table(procs));
        let whose = whose(&now, &given, &[], ties, &told).whose;
        assert_eq!(whose[&id(51, 8)], Whose::Elsewhere);
        assert_eq!(whose[&id(55, 9)], Whose::Session(1, 0));
    }
}

/// One that couldn't be read for one reading is still the one it was: what's known of it is kept
/// till it has ended, or its number is another's.
#[test]
fn one_unread_for_a_reading_is_remembered_and_its_numbers_next_is_not() {
    let named = "/s/b.sock";
    let told = Told {
        held: HashMap::from([(50, named), (51, named)]),
        ..Told::default()
    };
    let mut given = places();
    given[1].sessions = vec![session("b", "claude", id(60, 5), id(62, 6))];
    let over = [proc(60, 1, 5, "cellix"), proc(62, 60, 6, "claude")];
    let look = |ties: &mut Ties, more: &[Proc], unread: &[u32], listed: bool| {
        let procs: Vec<Proc> = over.iter().chain(more).cloned().collect();
        let mut now = reading(Instant::now(), &table(&procs));
        now.unread = unread.iter().copied().collect();
        (now.whole, now.listed) = (listed && unread.is_empty(), listed);
        whose(&now, &given, &[], ties, &told).whose
    };
    let its = Whose::Session(1, 0);
    let first = [
        proc(50, 1, 2, "make"),
        proc(51, 50, 8, "cargo"),
        proc(70, 62, 7, "node"),
    ];
    // Then 50 has ended, and what was under the session has left it.
    let back = [proc(51, 1, 8, "cargo"), proc(70, 1, 7, "node")];
    for (unread, listed) in [(&[51, 70][..], true), (&[51, 70], false), (&[], false)] {
        let ties = &mut Ties::default();
        told.asked.borrow_mut().clear();
        let asked = || told.asked.borrow().iter().filter(|pid| **pid == 51).count();
        let whose = look(ties, &first, &[], true);
        assert_eq!(whose[&id(51, 8)], Whose::Elsewhere);
        assert_eq!(whose[&id(70, 7)], its);
        look(ties, &[], unread, listed);
        let whose = look(ties, &back, &[], true);
        assert_eq!(whose[&id(51, 8)], Whose::Elsewhere, "of one from before");
        assert_eq!(whose[&id(70, 7)], its, "seen under it");
        assert_eq!(asked(), 1, "what its environment said is kept too");
        // Others with their numbers are nothing of them.
        let next = [proc(51, 1, 9, "cargo"), proc(70, 1, 9, "Finder")];
        let whose = look(ties, &next, &[], true);
        assert_eq!(whose[&id(51, 9)], its, "by its own name and age");
        assert_eq!(whose[&id(70, 9)], Whose::Elsewhere);
        assert_eq!(asked(), 2, "another is asked for itself");
    }
    // One that a whole reading doesn't have has ended.
    let ties = &mut Ties::default();
    look(ties, &first, &[], true);
    look(ties, &[], &[], true);
    assert!(ties.seen.keys().all(|id| id.pid != 70));
    assert!(ties.said.is_empty());
}

/// One that can never be read keeps nothing of those that come and go beside it: they're gone
/// from the list, which is all it takes.
#[test]
fn one_never_read_keeps_nothing_of_a_thousand_that_come_and_go() {
    let told = Told {
        held: (1000..3000).map(|pid| (pid, "/s/claude-1.sock")).collect(),
        ..Told::default()
    };
    let ties = &mut Ties::default();
    for n in 0..1000 {
        // One known by its name and one seen under the session, new at each reading.
        let come = [proc(1000 + n, 1, 5, "node"), proc(2000 + n, 21, 5, "zsh")];
        let mut now = reading(Instant::now(), &table(&come));
        now.unread.insert(77);
        now.whole = false;
        let whose = whose(&now, &places(), &[], ties, &told).whose;
        assert_eq!(whose[&id(1000 + n, 5)], CLAUDE);
        let all = now.procs.len();
        let kept = [ties.seen.len(), ties.named.len(), ties.said.len()];
        assert!(kept.iter().all(|kept| *kept <= all), "{n}: {kept:?}");
    }
}

/// What a session that doesn't answer is named by is that session's again once it answers.
#[test]
fn a_name_is_asked_anew_once_its_session_is_known() {
    let told = Told {
        held: HashMap::from([(61, "/s/claude-1.sock")]),
        ..Told::default()
    };
    let mut silent = places();
    let claude = silent[0].sessions.remove(0);
    silent[0].unknown.push(Unknown {
        socket: claude.socket,
        name: claude.name,
        host: claude.host,
        linked: None,
    });
    let ties = &mut Ties::default();
    let now = reading(Instant::now(), &table(&[proc(61, 1, 6, "node")]));
    for (places, owner) in [
        (&silent, Whose::Unknown(Some(0))),
        (&places(), CLAUDE),
        (&silent, Whose::Unknown(Some(0))),
    ] {
        let whose = whose(&now, places, &[], ties, &told).whose;
        assert_eq!(whose[&id(61, 6)], owner);
    }
}

/// The rest's processor time is what's left of the machine's: where the two don't fit it isn't
/// known, and never none.
#[test]
fn a_rest_that_doesnt_fit_is_not_known() {
    let start = Instant::now();
    let cargo = |ms| table(&[used(proc(50, 21, 5, "cargo"), ms, 1)]);
    let before = reading(start, &cargo(1000));
    let now = reading(start + Duration::from_secs(2), &cargo(5000));
    let rest = |cpu| {
        let machine = Machine {
            cpu,
            ..Machine::default()
        };
        let (ties, told) = (&mut Ties::default(), Told::default());
        let readings = (Some(&before), &now);
        busy(machine, MemoryIs::Rss, readings, &found(), ties, &told).elsewhere
    };
    assert_eq!(rest(Some(5.0)).cpu, Some(3.0));
    assert_eq!(rest(Some(2.0)).cpu, Some(0.0));
    assert_eq!(rest(Some(1.5)).cpu, None);
    assert_eq!(rest(None).cpu, None);
    assert_eq!(rest(Some(1.5)).memory, Some(MIB), "its own all the same");
}

/// What a session left running when it ended is its workspace's, and nobody else's.
#[test]
fn what_an_ended_session_left_is_its_workspaces_own() {
    let mut ties = Ties::default();
    let told = Told::default();
    whose_now(&table(&[proc(50, 21, 5, "node")]), &mut ties, &told);
    let mut places = places();
    places[0].sessions.remove(0);
    let left = [proc(1, 0, 0, "launchd"), proc(50, 1, 5, "node")];
    let now = reading(Instant::now(), &left);
    let found = whose(&now, &places, &[], &mut ties, &told).whose;
    assert_eq!(found[&id(50, 5)], Whose::Server(0));
    // With the workspace gone from the list too, it's in none, and still nobody else's.
    let found = whose(&now, &places[1..], &[], &mut ties, &told).whose;
    assert_eq!(found[&id(50, 5)], Whose::Unplaced);
}

#[test]
fn one_that_left_before_anybody_looked_is_named_by_its_environment() {
    let told = Told {
        held: HashMap::from([
            (50, "/s/claude-1.sock"),
            (52, "/s/claude-1.sock"),
            (53, "/s/gone.sock"),
        ]),
        ..Told::default()
    };
    let mut ties = Ties::default();
    let procs = table(&[
        proc(50, 1, 5, "node"),
        proc(51, 50, 6, "esbuild"),
        proc(52, 1, 2, "tmux"),
        proc(53, 1, 5, "node"),
    ]);
    let found = whose_now(&procs, &mut ties, &told);
    assert_eq!(found[&id(50, 5)], CLAUDE);
    assert_eq!(found[&id(51, 6)], CLAUDE, "by the one over it");
    assert_eq!(
        found[&id(52, 2)],
        Whose::Elsewhere,
        "older than the session"
    );
    assert_eq!(found[&id(53, 5)], Whose::Elsewhere, "of a session not here");
}

/// The environment is asked for only where nothing else says whose a process is, and once.
#[test]
fn an_environment_is_asked_for_once_and_only_where_its_needed() {
    let told = Told::default();
    let mut ties = Ties::default();
    let procs = table(&[proc(50, 21, 5, "zsh"), proc(60, 1, 5, "Finder")]);
    for _ in 0..3 {
        whose_now(&procs, &mut ties, &told);
    }
    let mut asked = told.asked.borrow().clone();
    asked.sort_unstable();
    assert_eq!(asked, [1, 60]);
}

#[test]
fn a_folder_says_the_inner_workspace() {
    let told = Told {
        folder: HashMap::from([
            (50, "/w/shop/src"),
            (51, "/w/shop/inner/src"),
            (52, "/w/shopping"),
        ]),
        ..Told::default()
    };
    let procs = table(&[
        proc(50, 1, 5, "vite"),
        proc(51, 1, 5, "vite"),
        proc(52, 1, 5, "vite"),
    ]);
    let now = reading(Instant::now(), &procs);
    let found = whose(&now, &places(), &[], &mut Ties::default(), &told).whose;
    assert_eq!(found[&id(50, 5)], Whose::Folder(0));
    assert_eq!(found[&id(51, 5)], Whose::Folder(1));
    assert_eq!(
        found[&id(52, 5)],
        Whose::Elsewhere,
        "only its name is alike"
    );
}

/// A table that says two processes started each other ends all the same.
#[test]
fn a_table_that_goes_round_in_a_circle_ends() {
    let mut procs = table(&[proc(50, 51, 5, "zsh"), proc(51, 50, 5, "zsh")]);
    procs.retain(|p| p.id.pid != 21);
    procs.extend([proc(21, 22, 3, "zsh"), proc(22, 21, 3, "zsh")]);
    procs.push(proc(23, 22, 4, "claude"));
    read_at(&procs, &Told::default());
}

/// All of it, from one reading alone.
fn read_at(procs: &[Proc], told: &Told) -> Busy {
    busy(
        Machine::default(),
        MemoryIs::Rss,
        (None, &reading(Instant::now(), procs)),
        &found(),
        &mut Ties::default(),
        told,
    )
}

fn used(mut proc: Proc, ms: u64, mib: u64) -> Proc {
    proc.cost = Some(Cost {
        cpu_ns: ms * 1_000_000,
        memory: mib * MIB,
        resident: None,
    });
    proc
}

#[test]
fn processor_time_is_of_the_time_between_two_readings() {
    let start = Instant::now();
    let cargo = proc(50, 21, 5, "cargo");
    let before = reading(start, &table(&[used(cargo.clone(), 90_000, 100)]));
    // Two seconds on: 3 s more of cargo's, and 1 s of what has started since.
    let now = table(&[
        used(cargo, 93_000, 300),
        used(proc(51, 50, 999, "rustc"), 1_000, 500),
        used(proc(60, 1, 5, "Finder"), 500, 50),
    ]);
    let now = reading(start + Duration::from_secs(2), &now);
    let machine = Machine {
        cores: 10,
        cpu: Some(5.0),
        memory_total: Some(4000 * MIB),
        memory_free: Some(1000 * MIB),
        ..Machine::default()
    };
    let read = |before| {
        busy(
            machine,
            MemoryIs::Footprint,
            (before, &now),
            &found(),
            &mut Ties::default(),
            &Told::default(),
        )
    };
    let found = read(Some(&before));
    let claude = &found.workspaces[0].sessions[0];
    assert_eq!(claude.jobs.len(), 1);
    assert_eq!(claude.jobs[0].load.cpu, Some(2.0), "in cores");
    assert_eq!(claude.jobs[0].load.memory, Some(800 * MIB));
    assert_eq!(
        claude.load.memory,
        Some(802 * MIB),
        "its host and itself too"
    );
    // The whole workspace: Claude's, the terminal's two and the server.
    assert_eq!(found.workspaces[0].load.memory, Some(805 * MIB));
    assert_eq!(found.workspaces[0].load.cpu, Some(2.0));
    // The rest of the machine: its 5 cores less 2, and what its own two processes hold.
    assert_eq!(found.elsewhere.cpu, Some(3.0));
    assert_eq!(found.elsewhere.memory, Some(51 * MIB));
    // One reading alone knows no speed, and says so.
    let first = read(None);
    assert_eq!(first.workspaces[0].load.cpu, None);
    assert_eq!(first.workspaces[0].load.memory, Some(805 * MIB));
    assert_eq!(first.elsewhere.cpu, None);
}

/// The rest is what its own processes are charged, however much of what's used the workspaces come
/// to: what's compressed or in swap is in theirs. What they have in memory now is added up beside
/// it. Another user's that says nothing makes it a part.
#[test]
fn the_rest_is_known_whatever_the_workspaces_come_to() {
    let start = Instant::now();
    let mut now = reading(start, &table(&[proc(50, 21, 5, "cargo")]));
    for proc in now.procs.values_mut() {
        let resident = Some(MIB / 4);
        proc.cost = proc.cost.map(|cost| Cost { resident, ..cost });
    }
    let read = |used: u64, now: &Reading| {
        busy(
            Machine {
                cores: 10,
                memory_total: Some(used + MIB),
                memory_free: Some(MIB),
                ..Machine::default()
            },
            MemoryIs::Footprint,
            (None, now),
            &found(),
            &mut Ties::default(),
            &Told::default(),
        )
    };
    let much = read(4000 * MIB, &now);
    assert!(!much.partial);
    assert_eq!(much.elsewhere.memory, Some(MIB), "launchd's");
    let ours: u64 = (much.workspaces.iter()).filter_map(|w| w.load.memory).sum();
    for used in [ours + 1, ours, ours - 1, 0] {
        let over = read(used, &now);
        assert_eq!(over.elsewhere, much.elsewhere, "{used} of {ours}");
        assert!(!over.partial && !over.gap && over.unplaced.is_none());
        assert_eq!(over.workspaces, much.workspaces, "theirs stay");
    }
    let mut roots = now.clone();
    let mut hidden = proc(60, 1, 5, "syslogd");
    hidden.cost = None;
    roots.procs.insert(60, hidden);
    let rest = read(ours, &roots).elsewhere;
    assert_eq!((rest.memory, rest.unknown), (Some(MIB), 1));
    assert_eq!(
        rest.ram(),
        Some(MIB / 4),
        "readable RSS stays a lower bound"
    );
    assert_eq!(
        rest.in_memory(),
        None,
        "no exact footprint for a partial row"
    );

    let load = much.workspaces[0].load;
    assert_eq!(load.resident, load.memory.map(|memory| memory / 4));
    assert_eq!(load.in_memory(), load.resident);
    // One that doesn't say makes it a part, which isn't told.
    let of = much.workspaces[0].sessions[0].jobs[0].id;
    let silent = now.procs.values_mut().find(|proc| proc.id == of).unwrap();
    silent.cost = silent.cost.map(|cost| Cost {
        resident: None,
        ..cost
    });
    assert_eq!(read(ours, &now).workspaces[0].load.resident, None);
}

/// What a compiler used that ended between two readings is in neither, and nothing is guessed of
/// it: the one that started it is counted by its own time alone.
#[test]
fn what_ended_between_two_readings_is_put_down_to_nobody() {
    let start = Instant::now();
    let cargo = |ms| used(proc(50, 21, 5, "cargo"), ms, 1);
    let compiler = used(proc(52, 50, 7, "rustc"), 700, 1);
    let before = reading(start, &table(&[cargo(100), compiler]));
    let now = reading(start + Duration::from_secs(1), &table(&[cargo(150)]));
    let found = load(Some(&spent(&before, &now)), now.procs.values());
    assert_eq!((found.cpu, found.cpu_unknown), (Some(0.05), 0));
}

/// What a process used since the last reading is known only where both say, or where it started
/// since: never nothing, and never all it used in its life.
#[test]
fn a_time_that_wasnt_measured_is_not_known() {
    let start = Instant::now();
    let node = used(proc(50, 21, 5, "node"), 90_000, 7);
    let mut hidden = node.clone();
    hidden.cost = None;
    let since = |before: &[Proc], now: Proc| {
        let before = reading(start, &table(before));
        let now = reading(start + Duration::from_secs(2), &table(&[now]));
        load(Some(&spent(&before, &now)), [&now.procs[&50]])
    };
    let wanted = Load {
        cpu: None,
        memory: Some(7 * MIB),
        resident: None,
        unknown: 0,
        cpu_unknown: 1,
    };
    assert_eq!(since(&[hidden], node.clone()), wanted, "hidden before");
    assert_eq!(since(&[], node), wanted, "not seen, though it ran");
    let new = used(proc(50, 21, 999, "node"), 500, 7);
    assert_eq!(since(&[], new).cpu, Some(0.25), "started since");
}

/// What a workspace's processes didn't say isn't shown as anybody else's.
#[test]
fn what_ours_didnt_say_is_not_put_down_to_the_rest() {
    let mut hidden = proc(50, 21, 5, "sudo");
    hidden.cost = None;
    let start = Instant::now();
    let procs = table(&[hidden]);
    let before = reading(start, &procs);
    let now = reading(start + Duration::from_secs(1), &procs);
    let machine = Machine {
        cpu: Some(5.0),
        memory_total: Some(4000 * MIB),
        memory_free: Some(1000 * MIB),
        ..Machine::default()
    };
    let found = busy(
        machine,
        MemoryIs::Rss,
        (Some(&before), &now),
        &found(),
        &mut Ties::default(),
        &Told::default(),
    );
    let rest = Load {
        cpu: None,
        memory: Some(MIB),
        resident: None,
        unknown: 0,
        cpu_unknown: 1,
    };
    assert_eq!(found.elsewhere, rest, "its own memory alone");
    assert_eq!(found.workspaces[0].load.unknown, 1);
}

#[test]
fn the_machines_processors_are_judged_between_two_looks() {
    let look = |busy, all| Totals {
        cores: 10,
        ticks: Some(Ticks { busy, all }),
        ..Totals::default()
    };
    let cpu = |before: Option<Totals>, now: Totals| now.since(before.as_ref(), None).cpu;
    assert_eq!(cpu(Some(look(100, 1000)), look(400, 2000)), Some(3.0));
    assert_eq!(cpu(None, look(400, 2000)), None, "the first look");
    assert_eq!(cpu(Some(look(400, 2000)), look(1, 10)), None, "begun anew");
    assert_eq!(cpu(Some(look(400, 2000)), look(400, 2000)), None);
}

#[test]
fn what_the_system_doesnt_say_is_unknown_and_never_nothing() {
    let start = Instant::now();
    let mut hidden = proc(50, 21, 5, "sudo");
    hidden.cost = None;
    let procs = table(&[hidden.clone(), proc(51, 21, 5, "node")]);
    let before = reading(start, &procs);
    let now = reading(start + Duration::from_secs(1), &procs);
    let spent = spent(&before, &now);
    let all = load(Some(&spent), now.procs.values());
    assert_eq!((all.cpu, all.unknown), (Some(0.0), 1), "a part of it");
    let alone = load(Some(&spent), [&hidden]);
    assert_eq!((alone.cpu, alone.memory, alone.unknown), (None, None, 1));
    let none = load(Some(&spent), []);
    assert_eq!(
        (none.cpu, none.memory),
        (Some(0.0), Some(0)),
        "nothing runs"
    );
    assert_eq!(
        (all.cpu_unknown, alone.cpu_unknown, none.cpu_unknown),
        (1, 1, 0)
    );
}

/// The words of each job of a session of the first workspace.
fn jobs(found: &Busy, session: usize) -> Vec<&str> {
    let jobs = found.workspaces[0].sessions[session].jobs.iter();
    jobs.map(|j| j.words.as_str()).collect()
}

#[test]
fn a_job_is_all_that_one_command_started() {
    let procs = table(&[
        proc(50, 21, 5, "zsh"),
        proc(51, 50, 6, "cargo"),
        proc(52, 51, 7, "rustc"),
        proc(60, 21, 6, "node"),
    ]);
    let told = Told {
        args: HashMap::from([
            (50, &["/bin/zsh", "-c", "cargo test"][..]),
            (51, &["cargo", "test", "-p", "shop"][..]),
            (60, &["npm run dev"][..]),
        ]),
        ..Told::default()
    };
    let found = read_at(&procs, &told);
    assert_eq!(jobs(&found, 0), ["cargo test", "npm run dev"]);
    let jobs = &found.workspaces[0].sessions[0].jobs;
    assert_eq!((jobs[0].id, jobs[0].since.as_secs()), (id(50, 5), 995));
    assert_eq!(jobs[0].load.memory, Some(3 * MIB));
    assert!(
        jobs.iter().all(|job| !job.stops),
        "a reader that can stop nothing offers none"
    );
}

/// Claude Code run by a shell, or by npm's launcher, is the session itself and no job of it.
#[test]
fn an_agent_under_a_wrapper_is_never_a_job() {
    let mut procs = table(&[
        proc(22, 21, 4, "node"),
        proc(23, 22, 5, "claude"),
        proc(50, 23, 6, "cargo"),
        proc(51, 21, 6, "sleep"),
    ]);
    procs.iter_mut().find(|p| p.id.pid == 21).unwrap().name = "bash".into();
    let found = read_at(&procs, &Told::default());
    assert_eq!(jobs(&found, 0), ["cargo", "sleep"]);
}

#[test]
fn an_agent_typed_at_a_prompt_is_a_job_of_its_shell() {
    let procs = table(&[
        proc(50, 31, 5, "codex"),
        proc(51, 50, 6, "cargo"),
        proc(60, 31, 5, "npm"),
    ]);
    let told = Told {
        args: HashMap::from([(60, &["npm", "run", "dev"][..])]),
        ..Told::default()
    };
    assert_eq!(jobs(&read_at(&procs, &told), 1), ["codex", "npm run dev"]);
}

/// A workspace opened from a job is neither in what the job costs nor in what it says.
#[test]
fn a_job_costs_and_says_only_its_own() {
    let mut procs = table(&[proc(50, 21, 4, "zsh")]);
    let server = procs.iter_mut().find(|p| p.id.pid == 40).unwrap();
    (server.parent, server.id.started) = (50, 5);
    let mut places = places();
    places[1].server = Some(id(40, 5));
    procs.push(used(proc(41, 40, 6, "gopls"), 0, 900));
    let told = Told::default();
    let now = reading(Instant::now(), &procs);
    let owners = whose(&now, &places, &[], &mut Ties::default(), &told);
    let found = Found { places, ..found() };
    let shown = workspaces(None, &now, &found, &owners, &told);
    let job = &shown[0].sessions[0].jobs[0];
    assert_eq!((job.words.as_str(), job.load.memory), ("zsh", Some(MIB)));
    assert_eq!(shown[1].load.memory, Some(901 * MIB));
}

/// Another agent held at the same socket since isn't the one a job was seen under: the job is
/// its workspace's own.
#[test]
fn a_job_of_the_agent_before_isnt_the_next_ones() {
    let mut ties = Ties::default();
    let told = Told::default();
    whose_now(&table(&[proc(50, 21, 5, "cargo")]), &mut ties, &told);
    for started in [4, 9] {
        let mut procs = table(&[proc(50, 1, 5, "cargo")]);
        procs.retain(|p| p.id.pid != 21);
        procs.push(proc(22, 20, started, "claude"));
        let mut places = places();
        places[0].sessions[0].program = id(22, started);
        let now = reading(Instant::now(), &procs);
        let owners = whose(&now, &places, &[], &mut ties, &told);
        assert_eq!(owners.whose[&id(50, 5)], Whose::Server(0), "{started}");
    }
}

/// One from before a session hands the name in its environment on to what it starts, which is no
/// more of that session than it is.
#[test]
fn an_environment_from_before_a_session_doesnt_name_it() {
    let claude = "/s/claude-1.sock";
    let told = Told {
        held: HashMap::from([(50, claude), (60, claude), (61, claude)]),
        ..Told::default()
    };
    let procs = table(&[
        proc(50, 1, 5, "cargo"),
        proc(60, 1, 2, "make"),
        proc(61, 60, 8, "cargo"),
    ]);
    let found = whose_now(&procs, &mut Ties::default(), &told);
    assert_eq!(found[&id(50, 5)], CLAUDE);
    assert_eq!(found[&id(60, 2)], Whose::Elsewhere);
    assert_eq!(found[&id(61, 8)], Whose::Elsewhere, "of one from before");
}

/// What was asked of `/w/shop`, whose server is 10: each entry by its name, the program its
/// notes name and who answered.
fn asked(entries: &[(&str, Option<u32>, Peer)]) -> Asked {
    let entry = |(name, program, peer): &(&str, Option<u32>, Peer)| Entry {
        socket: format!("/s/{name}.sock").into(),
        name: name.to_string(),
        notes: program.map(|program| Notes {
            name: name.to_string(),
            kind: "claude".into(),
            program,
        }),
        peer: *peer,
        greets: true,
    };
    Asked {
        folder: "/w/shop".into(),
        server: Peer::Is(10),
        entries: entries.iter().map(entry).collect(),
        whole: true,
    }
}

/// The sessions known in the first place, by name and program, and the names of those not.
fn told_of(places: &[Place]) -> (Vec<(&str, u32)>, Vec<&str>) {
    let known = places[0].sessions.iter();
    let unknown = places[0].unknown.iter();
    (
        known.map(|s| (s.name.as_str(), s.program.pid)).collect(),
        unknown.map(|u| u.name.as_str()).collect(),
    )
}

/// A look that missed nothing but what `now` and `says` did.
fn look_at(now: &Reading, says: Says) -> Look<'_> {
    Look {
        now,
        says,
        folders: true,
    }
}

/// What Cellix's processes say, all of them: hosts by the socket each serves.
fn says(hosts: &[(&str, ProcId)]) -> Says {
    let hosts = hosts.iter();
    Says {
        hosts: hosts.map(|(at, id)| (at.into(), vec![*id])).collect(),
        whole: true,
        ..Says::default()
    }
}

/// What a file says a host runs is only taken where that host answered and it's its own child:
/// a number somebody else has now gave one agent another's work.
#[test]
fn a_session_is_only_what_its_own_host_started() {
    let now = reading(Instant::now(), &table(&[]));
    let read = |entries: &[_]| joined(vec![asked(entries)], &look_at(&now, says(&[]))).places;
    let b = ("b", Some(31), Peer::Is(30));

    let places = read(&[("a", Some(21), Peer::Is(20)), b]);
    assert_eq!(told_of(&places), (vec![("a", 21), ("b", 31)], vec![]));
    assert_eq!(places[0].server, Some(id(10, 1)));
    // Its notes name the other's program, or nothing, and it runs something itself.
    for program in [Some(31), Some(99), None] {
        let places = read(&[("a", program, Peer::Is(20)), b]);
        assert_eq!(told_of(&places), (vec![("b", 31)], vec!["a"]));
        assert_eq!(places[0].unknown[0].host, Some(id(20, 2)));
    }
    // One process can't be the host of two, whoever is listed first.
    for (a, b) in [("a", "b"), ("b", "a")] {
        let both = [(a, Some(21), Peer::Is(20)), (b, Some(21), Peer::Is(20))];
        assert_eq!(told_of(&read(&both)), (vec![], vec![a, b]));
    }
    // One that answers and is no host of Cellix's, and one the system names no process for.
    for peer in [Peer::Is(21), Peer::Unsaid] {
        assert_eq!(told_of(&read(&[("a", Some(21), peer)])).1, ["a"]);
    }
    // It doesn't answer, and no process says it's there: it has ended, whatever its notes name.
    for gone in [Some(21), Some(31), Some(99), None] {
        let places = read(&[("a", gone, Peer::Silent), b]);
        assert_eq!(told_of(&places), (vec![("b", 31)], vec![]));
    }
    // It answers, and what it ran has ended: nothing isn't known.
    let mut ended = table(&[]);
    ended.retain(|p| p.id.pid != 21);
    let now = reading(Instant::now(), &ended);
    let entries = [("a", Some(31), Peer::Is(20)), b];
    let places = joined(vec![asked(&entries)], &look_at(&now, says(&[]))).places;
    assert_eq!(told_of(&places), (vec![("b", 31)], vec![]));
    assert_eq!(places[0].idle, [id(20, 2)]);
}

/// The work of a session that can't be told is its workspace's, said to be nobody's in it, and
/// takes nothing from what's known of the rest.
#[test]
fn work_that_isnt_known_is_said_so_and_given_to_nobody() {
    let machine = Machine {
        cpu: Some(5.0),
        memory_total: Some(4000 * MIB),
        memory_free: Some(1000 * MIB),
        ..Machine::default()
    };
    let procs = table(&[used(proc(50, 21, 5, "cargo"), 0, 100)]);
    let read = |found: &Found, now: &Reading| {
        let told = Told::default();
        let ties = &mut Ties::default();
        busy(machine, MemoryIs::Rss, (None, now), found, ties, &told)
    };
    let now = reading(Instant::now(), &procs);
    let entries = [("a", None, Peer::Is(20)), ("b", Some(31), Peer::Is(30))];
    let unknown = joined(vec![asked(&entries)], &look_at(&now, says(&[])));
    let seen = read(&unknown, &now);
    let shop = &seen.workspaces[0];
    assert_eq!(
        (&shop.unknown[..], shop.partial),
        (&["a".to_string()][..], true)
    );
    assert_eq!(shop.load.memory, Some(105 * MIB), "all of it");
    assert_eq!(shop.sessions.len(), 1);
    assert_eq!(shop.sessions[0].load.memory, Some(2 * MIB));
    assert_eq!(shop.own.memory, Some(MIB));
    // The workspace's own row says it's a part, so nothing is missing from the page.
    assert!(seen.partial && !seen.gap && seen.unplaced.is_none());
    assert!(seen.elsewhere.memory.is_some());

    // What no row stands for is said of the whole, and the rest is still counted.
    let seen = read(&found(), &now);
    let rest = seen.elsewhere;
    assert!(!seen.partial && !seen.gap && rest.memory == Some(MIB));
    let mut part = found();
    (part.whole, part.gap) = (false, true);
    let seen = read(&part, &now);
    assert!(
        seen.partial && seen.gap && seen.elsewhere == rest,
        "folders"
    );
    let mut part = found();
    part.places[1].whole = false;
    let seen = read(&part, &now);
    assert!(seen.partial && !seen.gap && seen.elsewhere == rest);
    assert!(seen.workspaces[1].partial, "one's sessions");
    let mut part = now.clone();
    part.whole = false;
    let seen = read(&found(), &part);
    assert!(seen.partial && seen.gap && seen.elsewhere == rest, "table");
}

/// Two busy hosts, whose files both name what one of them runs: neither workspace gets the
/// other's work, whichever comes first. A busy host's own is known by what it was started as.
#[test]
fn a_busy_hosts_file_gives_no_workspace_anothers_work() {
    let machine = Machine {
        memory_total: Some(4000 * MIB),
        memory_free: Some(1000 * MIB),
        ..Machine::default()
    };
    // Host 30 runs 31, which holds 100 MiB in all with what it started.
    let procs = table(&[used(proc(50, 31, 5, "cargo"), 0, 99)]);
    let now = reading(Instant::now(), &procs);
    let look = |folders: [&str; 2], says: &Says| {
        let entries = |name| [(name, Some(31), Peer::Silent)];
        let places = ["a", "b"].iter().zip(folders).map(|(name, folder)| Asked {
            folder: folder.into(),
            server: Peer::Silent,
            ..asked(&entries(*name))
        });
        let found = joined(places.collect(), &look_at(&now, says.clone()));
        assert!(found.again, "asked again the next time");
        let (ties, told) = (&mut Ties::default(), Told::default());
        let seen = busy(machine, MemoryIs::Rss, (None, &now), &found, ties, &told);
        assert!(seen.partial && !seen.gap);
        // launchd and the two servers, which no look here knows: neither host, nor its work.
        assert_eq!(seen.elsewhere.memory, Some(3 * MIB));
        let shown = seen.workspaces.into_iter();
        shown
            .map(|w| (w.unknown.concat(), w.load.memory))
            .collect::<Vec<_>>()
    };
    let (a, b) = ("a".to_string(), "b".to_string());
    // Each says itself which socket it serves.
    let both = says(&[("/s/a.sock", id(20, 2)), ("/s/b.sock", id(30, 2))]);
    let own = [(a.clone(), Some(2 * MIB)), (b.clone(), Some(101 * MIB))];
    assert_eq!(look(["/w/1", "/w/2"], &both), own);
    assert_eq!(
        look(["/w/2", "/w/1"], &both),
        [own[1].clone(), own[0].clone()]
    );
    // Some of Cellix's didn't say: neither is told to have ended, and neither has a cost.
    let none = Says {
        whole: false,
        unsaid: vec![id(20, 2), id(30, 2)],
        ..says(&[])
    };
    let nothing = [(a, Some(0)), (b, Some(0))];
    assert_eq!(look(["/w/1", "/w/2"], &none), nothing);
    let turned = [nothing[1].clone(), nothing[0].clone()];
    assert_eq!(look(["/w/2", "/w/1"], &none), turned);
}

/// A host or its program that isn't in a table with a part missing hasn't ended by that: it's
/// not known, and asked for again.
#[test]
fn a_session_a_partial_table_lacks_hasnt_ended() {
    let entries = [("a", Some(21), Peer::Is(20)), ("b", Some(31), Peer::Is(30))];
    for (missing, unread) in [(20, true), (21, true), (20, false), (21, false)] {
        let mut now = reading(Instant::now(), &table(&[]));
        now.procs.remove(&missing);
        if unread {
            now.unread.insert(missing);
        } else {
            now.whole = false;
        }
        let found = joined(vec![asked(&entries)], &look_at(&now, says(&[])));
        assert_eq!(told_of(&found.places), (vec![("b", 31)], vec!["a"]));
        assert!(found.again && !found.whole, "{missing}");
        // The table is whole again before it's asked: what's left still isn't known.
        let (ties, told) = (&mut Ties::default(), Told::default());
        let whole = reading(Instant::now(), &table(&[]));
        let machine = Machine::default();
        let seen = busy(machine, MemoryIs::Rss, (None, &whole), &found, ties, &told);
        assert!(seen.partial && seen.gap, "{missing}");
    }
    let now = reading(Instant::now(), &table(&[]));
    let found = joined(vec![asked(&entries)], &look_at(&now, says(&[])));
    assert!(found.whole && !found.again, "all of it known");
    // The server doesn't answer, and a process says it's that folder's: a busy one.
    let mut busy = says(&[]);
    busy.servers.insert("/w/shop".into(), vec![id(10, 1)]);
    let silent = Asked {
        server: Peer::Silent,
        ..asked(&entries)
    };
    let found = joined(vec![silent.clone()], &look_at(&now, busy));
    assert!(!found.places[0].whole && found.again);
    let found = joined(vec![silent], &look_at(&now, says(&[])));
    assert!(found.places[0].whole && !found.again);
}

/// A host or a server is told to say nothing only where it's proven to have ended, or to be
/// another user's. In every other case the look has a part missing, and a silent entry stays.
#[test]
fn one_of_cellixs_that_doesnt_say_leaves_a_doubt() {
    const ME: u32 = 501;
    let now = reading(Instant::now(), &table(&[]));
    let host: &[&str] = &["cellix", "session-host", "/s/a.sock"];
    let runs = Still::Runs(ME);
    // What host 20 gives for its arguments and of itself, whether that's all said, and whether
    // it's known as the socket's host.
    let cases: [(&[&str], Still, bool, bool); 8] = [
        (host, runs, true, true),
        (&[], runs, false, false),
        (&[], Still::Unsure, false, false),
        (host, Still::Unsure, false, false),
        // Another has its number now, whose arguments these are.
        (host, Still::Ended, true, false),
        (&[], Still::Ended, true, false),
        (&[], Still::Runs(0), true, false),
        (host, Still::Runs(0), true, false),
    ];
    for costs in [true, false] {
        let mut now = now.clone();
        if !costs {
            // What it costs may not be said of one's own either: no word of whose it is.
            now.procs.get_mut(&20).unwrap().cost = None;
        }
        for (args, still, whole, known) in cases {
            let args = |id: ProcId| -> Vec<String> {
                let args = if id.pid == 20 {
                    args
                } else {
                    &["cellix", "attach"]
                };
                args.iter().map(|a| a.to_string()).collect()
            };
            let still = |id: ProcId| if id.pid == 20 { still } else { runs };
            let says = Says::of(&now, ME, &args, &still);
            let case = format!("{:?} {:?}", args(id(20, 2)), still(id(20, 2)));
            assert_eq!(says.whole, whole, "{case}");
            assert_eq!(says.hosts.len(), usize::from(known), "{case}");
            let entries = [("a", None, Peer::Silent)];
            let found = joined(vec![asked(&entries)], &look_at(&now, says));
            let gone = whole && !known;
            assert_eq!(found.places[0].unknown.is_empty(), gone, "{case}");
            assert_eq!(found.again, !gone, "{case}");
        }
    }
    let args = |id: ProcId| match id.pid {
        10 => vec!["cellix".into(), "serve".into(), "/w/shop".into()],
        40 => vec![
            "cellix".into(),
            "serve".into(),
            "--after".into(),
            "/w/i".into(),
        ],
        _ => vec!["cellix".to_string()],
    };
    let says = Says::of(&now, ME, &args, &|_| runs);
    let shop = ("/w/shop".into(), vec![id(10, 1)]);
    let inner = ("/w/i".into(), vec![id(40, 1)]);
    assert_eq!(says.servers, HashMap::from([shop, inner]));
}

/// A host or a server that says it runs and is in no list, as where its folder was removed, or a
/// folder that couldn't be read: nothing left over is said to be somebody else's then.
#[test]
fn what_runs_in_no_list_is_missed() {
    let now = reading(Instant::now(), &table(&[]));
    let entries = [("a", Some(21), Peer::Is(20))];
    let whole = |says: Says, folders: bool| {
        let look = Look {
            folders,
            ..look_at(&now, says)
        };
        let found = joined(vec![asked(&entries)], &look);
        assert_eq!(found.places[0].sessions.len(), 1);
        assert_ne!(found.again, found.whole);
        found.whole
    };
    let own = [("/s/a.sock", id(20, 2))];
    assert!(whole(says(&own), true));
    assert!(!whole(says(&own), false), "a folder that couldn't be read");
    let more = [own[0], ("/s/removed.sock", id(30, 2))];
    assert!(!whole(says(&more), true), "a host in no list");
    let mut server = says(&own);
    server.servers.insert("/w/shop".into(), vec![id(10, 1)]);
    assert!(whole(server.clone(), true));
    server.servers.insert("/w/removed".into(), vec![id(40, 1)]);
    assert!(!whole(server, true), "a server in no list");
}

/// A host started after a look is one that look misses, so another is taken at once. The
/// commands an agent gives Cellix aren't, however many there are.
#[test]
fn a_host_started_since_is_missed_by_the_look_before() {
    let before = reading(Instant::now(), &table(&[]));
    let entries = [("a", Some(21), Peer::Is(20)), ("b", Some(31), Peer::Is(30))];
    let found = joined(vec![asked(&entries)], &look_at(&before, says(&[])));
    let misses = |more: &[Proc]| {
        !found
            .misses(&reading(Instant::now(), &table(more)))
            .is_empty()
    };
    assert!(!misses(&[]));
    assert!(!misses(&[proc(50, 1, 5, "Finder"), proc(51, 21, 5, "zsh")]));
    assert!(!misses(&[
        proc(50, 21, 5, "zsh"),
        proc(51, 50, 6, "cellix")
    ]));
    assert!(misses(&[proc(50, 1, 5, "cellix")]));
    assert!(
        misses(&[proc(50, 10, 5, "cellix")]),
        "before the server lets go"
    );
}

/// A process that couldn't be read has its number still, so what it started isn't taken for
/// nobody's: only what else is known of it says whose it is.
#[test]
fn what_an_unread_process_started_isnt_put_down_to_the_rest() {
    let mut now = reading(
        Instant::now(),
        &table(&[
            proc(51, 50, 6, "make"),
            proc(52, 51, 7, "cc"),
            proc(60, 50, 6, "vite"),
            proc(70, 71, 6, "Finder"),
        ]),
    );
    now.unread.insert(50);
    let told = Told {
        folder: HashMap::from([(60, "/w/shop/src")]),
        ..Told::default()
    };
    let owners = whose(&now, &places(), &[], &mut Ties::default(), &told).whose;
    assert_eq!(owners[&id(51, 6)], Whose::Unknown(None));
    assert_eq!(owners[&id(52, 7)], Whose::Unknown(None));
    assert_eq!(owners[&id(60, 6)], Whose::Folder(0));
    assert_eq!(owners[&id(70, 6)], Whose::Elsewhere, "its parent has ended");
    let ties = &mut Ties::default();
    let machine = Machine::default();
    let seen = busy(machine, MemoryIs::Rss, (None, &now), &found(), ties, &told);
    assert!(seen.partial);
    let nobodys = seen.unplaced.expect("a row of its own");
    assert_eq!((nobodys.sessions, nobodys.processes), (0, 2));
    assert_eq!(nobodys.untold, 2, "nothing says they're Cellix's");
    assert!(seen.gap, "the one that couldn't be read is in no row");
}

/// What was seen under a session is the unknown one's while that can't be told, by its socket.
#[test]
fn a_session_that_stops_answering_keeps_its_work_from_the_others() {
    let mut ties = Ties::default();
    let told = Told {
        held: HashMap::from([(60, "/s/claude-1.sock")]),
        ..Told::default()
    };
    whose_now(&table(&[proc(50, 21, 5, "cargo")]), &mut ties, &told);
    let mut places = places();
    let claude = places[0].sessions.remove(0);
    places[0].unknown.push(Unknown {
        socket: claude.socket,
        name: claude.name,
        host: None,
        linked: None,
    });
    let procs = table(&[proc(50, 1, 5, "cargo"), proc(60, 1, 5, "vite")]);
    let now = reading(Instant::now(), &procs);
    let owners = whose(&now, &places, &[], &mut ties, &told).whose;
    assert_eq!(owners[&id(50, 5)], Whose::Unknown(Some(0)), "seen before");
    assert_eq!(owners[&id(60, 5)], Whose::Unknown(Some(0)), "by its name");
}

/// Only two names of an environment say where Cellix keeps its sessions, and nothing is said where
/// neither is there, or what they give is no folder's whole path.
#[test]
fn an_environment_says_only_where_the_sessions_are_kept() {
    let at = |entries: &[&str]| {
        let entries = entries.iter().map(|entry| entry.as_bytes());
        sessions_in(entries).map(|at| at.display().to_string())
    };
    let home = Some("/h/.cache/cellix/sessions".to_string());
    let cache = Some("/c/cellix/sessions".to_string());
    assert_eq!(at(&["TOKEN=secret", "HOME=/h", "PATH=/bin"]), home);
    assert_eq!(at(&["HOME=/h", "XDG_CACHE_HOME=/c"]), cache);
    assert_eq!(at(&["XDG_CACHE_HOME=/c", "XDG_CACHE_HOME=/d"]), cache);
    for unsaid in [
        &[][..],
        &["TOKEN=secret"],
        &["MY_HOME=/h"],
        &["HOME=h"],
        &["HOME=/h", "XDG_CACHE_HOME="],
    ] {
        assert_eq!(at(unsaid), None, "{unsaid:?}");
    }
}

/// A host that starts between a look and the table it's shown with is looked for once more. One
/// that starts between those two as well has a row of its own with what it runs.
#[test]
fn a_host_that_starts_between_a_look_and_its_table_isnt_somebody_elses() {
    let base = table(&[]);
    let one = table(&[proc(50, 1, 5, "cellix"), proc(51, 50, 6, "codex")]);
    let two = table(&[
        proc(50, 1, 5, "cellix"),
        proc(51, 50, 6, "codex"),
        proc(60, 1, 7, "cellix"),
        proc(61, 60, 8, "codex"),
    ]);
    // What a look at each of these finds.
    let look_of = |procs: &[Proc]| {
        let now = reading(Instant::now(), procs);
        let mut entries = vec![("a", Some(21), Peer::Is(20)), ("b", Some(31), Peer::Is(30))];
        for (name, host) in [("c", 50), ("d", 60)] {
            if now.procs.contains_key(&host) {
                entries.push((name, Some(host + 1), Peer::Is(host)));
            }
        }
        joined(vec![asked(&entries)], &look_at(&now, says(&[])))
    };
    let machine = Machine {
        memory_total: Some(4000 * MIB),
        memory_free: Some(1000 * MIB),
        ..Machine::default()
    };
    // What the first look saw, each table after it, what the second look saw, and then how many
    // looks there were, how many sessions are shown, and whether that's all.
    for (first, tables, second, looks, sessions, whole) in [
        (&base, vec![&base], None, 0, 2, true),
        (&base, vec![&one, &one], Some(&one), 1, 3, true),
        (&base, vec![&one, &two], Some(&one), 1, 3, false),
    ] {
        let mut found = look_of(first);
        assert!(found.whole && !found.again);
        let mut looked = 0;
        let count = tables.len();
        let mut tables = tables.into_iter();
        let mut read = 0;
        let now = super::reader::settled(
            &mut found,
            &mut |found| {
                looked += 1;
                *found = look_of(second.expect("no second look"));
            },
            &mut || {
                read += 1;
                Some(reading(Instant::now(), tables.next().expect("no more")))
            },
        );
        assert_eq!((looked, read), (looks, count));
        assert_eq!(found.again, !whole, "asked again the next time");
        let (ties, told) = (&mut Ties::default(), Told::default());
        let now = now.unwrap();
        let seen = busy(machine, MemoryIs::Rss, (None, &now), &found, ties, &told);
        assert_eq!(seen.workspaces[0].sessions.len(), sessions);
        assert_eq!(seen.partial, !whole);
        let new = seen.unplaced.map(|new| new.processes);
        assert_eq!(new, (!whole).then_some(2), "it and its codex");
        assert_eq!(seen.elsewhere.memory, Some(2 * MIB), "never its");
    }
}

/// The sign comes and goes with two readings in a row, a page with what it shows at first.
#[test]
fn one_reading_alone_turns_no_sign_on_or_off() {
    let mut steady = Steady::default();
    let said = [true, false, true, true, false, true, false, false, true];
    let shown = said.map(|so| steady.take(Some(so)));
    let wanted = [false, false, false, true, true, true, true, false, false];
    assert_eq!(shown, wanted);
    let mut page = Steady::begun(true);
    assert_eq!(
        [true, false, false].map(|so| page.take(Some(so))),
        [true, true, false]
    );

    // One that doesn't know turns nothing on or off, and takes nothing from what was said.
    let mut steady = Steady::default();
    let said = [
        Some(true),
        None,
        Some(true),
        None,
        None,
        Some(false),
        None,
        Some(false),
    ];
    let shown = said.map(|so| steady.take(so));
    assert_eq!(shown, [false, false, true, true, true, true, true, false]);

    // As the bar's gauge has it, every 30 seconds.
    let mut gauge = Gauge::by(|| Totals {
        memory_total: Some(100),
        memory_free: Some(5),
        ..Totals::default()
    });
    let start = Instant::now();
    let at = |seconds| start + Duration::from_secs(seconds);
    let short = |gauge: &mut Gauge, seconds| gauge.poll(at(seconds)).map(|m| m.short);
    assert_eq!(short(&mut gauge, 0), Some(false), "at once");
    assert_eq!(short(&mut gauge, 29), None);
    assert_eq!(short(&mut gauge, 30), Some(true));
    assert_eq!(short(&mut gauge, 31), None);
}

#[test]
fn memory_is_short_by_one_rule() {
    use Pressure::*;
    for (free, pressure, wanted) in [
        (Some(35), Some(Warned), Some(false)),
        (Some(20), Some(Warned), Some(true)),
        (Some(20), Some(Normal), Some(false)),
        (Some(20), None, Some(false)),
        (Some(10), None, Some(true)),
        (Some(35), Some(Critical), Some(true)),
        (None, Some(Warned), None),
        (None, Some(Normal), Some(false)),
        (None, None, None),
    ] {
        let short = short(free, Some(100), pressure);
        assert_eq!(short, wanted, "{free:?} {pressure:?}");
    }
}

#[test]
fn a_jobs_words_give_away_nothing_it_was_given() {
    for (name, args, wanted) in [
        (
            "cargo",
            &["cargo", "+nightly", "test", "--", "key"][..],
            "cargo test",
        ),
        ("node", &["npm run test:unit"], "npm run test:unit"),
        ("npm", &["npm", "run", "--token", "abc"], "npm run"),
        ("npm", &["npm", "--token", "abc", "run", "dev"], "npm"),
        ("git", &["git", "-C", "/w/secret", "push"], "git"),
        ("git", &["git", "push", "https://me:pw@host/x"], "git push"),
        ("psql", &["psql", "postgres://me:secret@db/shop"], "psql"),
        (
            "python3.12",
            &["python3.12", "/w/train.py", "--key", "k"],
            "python3.12 train.py",
        ),
        (
            "python3",
            &["python3", "-m", "pytest", "-k", "x"],
            "python3 -m pytest",
        ),
        ("python3", &["python3", "-c", "print('secret')"], "python3"),
        ("node", &["node", "--import", "secret", "a.js"], "node"),
        ("deno", &["deno", "https://me:pw@host/a.ts"], "deno"),
        ("bash", &["bash", "harness/x", "verify"], "bash x"),
        ("env", &["env", "TOKEN=abc", "run"], "env"),
        ("node", &["node", "TOKEN=abc/run"], "node"),
        (
            "rust-analyzer-p",
            &["/opt/rust-analyzer-proc-macro-srv"],
            "rust-analyzer-proc-macro-srv",
        ),
        (
            "postgres",
            &["postgres: me shop 10.0.0.4(5123) idle"],
            "postgres",
        ),
        ("sleep", &[], "sleep"),
        // A name a program gave itself can hold anything.
        ("tool TOKEN=demo", &[], "a program"),
        ("tool", &["toolTOKEN"], "tool"),
        ("python-helper", &["python-helper", "demo"], "python-helper"),
        ("Python", &["python3", "/w/train.py"], "Python train.py"),
    ] {
        let args: Vec<String> = args.iter().map(|a| a.to_string()).collect();
        assert_eq!(words::of(name, &args), wanted, "{args:?}");
    }
}
