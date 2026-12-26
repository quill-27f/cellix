//! Which jobs may be stopped: each rule both ways, on processes that are made up.

use std::collections::HashMap;

use super::found::Found;
use super::offer::{ends, to_stop};
use super::reader::Wanted;
use super::stop::{Nothing, Plan, Seen};
use super::*;

const HOME: &str = "/Users/you";

fn id(pid: u32, started: u64) -> ProcId {
    ProcId { pid, started }
}

/// A process of a workspace with one session, Claude's: host 20, program 21. `file` is what it
/// really runs, and its name in the table is that file's.
#[derive(Clone)]
struct One {
    pid: u32,
    parent: u32,
    started: u64,
    file: &'static str,
}

const fn one(pid: u32, parent: u32, started: u64, file: &'static str) -> One {
    One {
        pid,
        parent,
        started,
        file,
    }
}

struct Files {
    seen: HashMap<ProcId, Seen>,
    may: Result<(), Why>,
}

impl Clues for Files {
    fn held(&self, _: ProcId) -> Option<PathBuf> {
        None
    }
    fn folder(&self, _: ProcId) -> Option<PathBuf> {
        None
    }
    fn args(&self, _: ProcId) -> Vec<String> {
        Vec::new()
    }
    fn may_stop(&self) -> Result<(), Why> {
        self.may.clone()
    }
    fn seen(&self, id: ProcId) -> Option<Seen> {
        self.seen.get(&id).cloned()
    }
    fn home(&self) -> Option<PathBuf> {
        Some(HOME.into())
    }
    fn offer(&self, plan: &Plan) -> u64 {
        use std::hash::{DefaultHasher, Hash, Hasher};
        let mut hasher = DefaultHasher::new();
        (&plan.agreed, &plan.builds).hash(&mut hasher);
        hasher.finish()
    }
}

/// All a look came to, to be bent by a test.
struct Case {
    now: Reading,
    found: Found,
    files: Files,
}

impl Case {
    fn of(job: &[One]) -> Self {
        let mut all = vec![
            one(20, 1, 2, "/opt/homebrew/bin/cellix"),
            one(21, 20, 3, "/Users/you/.local/bin/claude"),
        ];
        all.extend_from_slice(job);
        let proc = |p: &One| Proc {
            id: id(p.pid, p.started),
            parent: p.parent,
            name: p.file.rsplit('/').next().unwrap().to_string(),
            age: Duration::from_secs(1),
            cost: None,
        };
        let seen = |p: &One| Seen {
            id: id(p.pid, p.started),
            user: 501,
            file: p.file.into(),
            inode: (1, u64::from(p.pid)),
            args: 1,
        };
        let session = Session {
            socket: "/s/claude-1.sock".into(),
            name: "claude-1".into(),
            kind: "claude".into(),
            host: Some(id(20, 2)),
            program: id(21, 3),
            linked: None,
            proven: true,
        };
        Self {
            now: Reading {
                at: Instant::now(),
                procs: all.iter().map(|p| (p.pid, proc(p))).collect(),
                unread: HashSet::new(),
                whole: true,
                listed: true,
            },
            found: Found {
                places: vec![Place {
                    folder: "/w/shop".into(),
                    sessions: vec![session],
                    whole: true,
                    ..Place::default()
                }],
                whole: true,
                ..Found::default()
            },
            files: Files {
                seen: all
                    .iter()
                    .map(|p| (id(p.pid, p.started), seen(p)))
                    .collect(),
                may: Ok(()),
            },
        }
    }

    /// What's said of the first job of the first session.
    fn says(&self) -> Result<Plan, Why> {
        let places = &self.found.places[..];
        let whose = whose(&self.now, places, &[], &mut Ties::default(), &self.files);
        let children = children(&self.now);
        let tops = tops(&self.now, places, &whose, (0, 0), &children);
        let top = tops.first().expect("a job");
        to_stop(
            &self.now,
            &self.found,
            &whose,
            (0, 0),
            top,
            &children,
            &self.files,
        )
    }
}

const ZSH: One = one(50, 21, 5, "/bin/zsh");
const CARGO: One = one(51, 50, 6, "/Users/you/.cargo/bin/cargo");
const RUSTC: One = one(52, 51, 7, "/Users/you/.rustup/toolchains/stable/bin/rustc");

fn pids(seen: &[Seen]) -> Vec<u32> {
    seen.iter().map(|s| s.id.pid).collect()
}

#[test]
fn a_build_is_stopped_whole_and_its_compilers_are_a_group() {
    let case = Case::of(&[ZSH, CARGO, RUSTC]);
    let plan = case.says().unwrap();
    assert_eq!(pids(&plan.ends), [50, 51, 52], "the top first");
    assert_eq!(pids(&plan.agreed), [20, 21, 50, 51]);
    let said = ends(&plan, 7);
    assert_eq!(said.names, ["zsh", "cargo"]);
    assert_eq!((said.processes, said.offer), (3, 7));
    assert_eq!(said.compilers_of, ["cargo"]);

    // Another rustc is no change, and anything else new is.
    let agreed = |job: &[One]| Case::of(job).says().unwrap().agreed;
    let rustc = One { pid: 53, ..RUSTC };
    let next = Case::of(&[ZSH, CARGO, rustc]);
    let next = (next.says().unwrap(), next.files);
    assert_eq!(
        (&next.0.agreed, &next.0.builds),
        (&plan.agreed, &plan.builds)
    );
    assert_eq!(next.1.offer(&next.0), next.1.offer(&plan));
    // The first one is: the question said nothing of compilers.
    let none = Case::of(&[ZSH, CARGO]).says().unwrap();
    assert!(none.builds.is_empty() && ends(&none, 0).compilers_of.is_empty());
    assert_ne!(next.1.offer(&none), next.1.offer(&plan));
    let git = one(53, 51, 8, "/usr/bin/git");
    assert_ne!(agreed(&[ZSH, CARGO, git]), plan.agreed);
    // The shell goes on to a second one just like the first.
    let again = One { pid: 60, ..CARGO };
    assert_ne!(agreed(&[ZSH, again]), agreed(&[ZSH, CARGO]));
}

/// A compiler the person's agent was told to run is the command itself, not a build's.
#[test]
fn a_compiler_that_is_the_command_is_named() {
    for job in [
        vec![ZSH, one(51, 50, 6, "/usr/bin/clang")],
        vec![one(51, 21, 6, "/usr/bin/clang")],
    ] {
        let plan = Case::of(&job).says().unwrap();
        let said = ends(&plan, 0);
        assert!(said.names.contains(&"clang".to_string()), "{said:?}");
        assert!(said.compilers_of.is_empty());
    }
}

/// Only a build's compilers are a group: under anything else one is a command of its own, and so
/// is what that starts.
#[test]
fn a_compiler_under_what_is_no_build_is_named() {
    let find = one(51, 50, 6, "/usr/bin/find");
    let clang = one(52, 51, 7, "/usr/bin/clang");
    let ld = one(53, 52, 8, "/usr/bin/ld");
    let plan = Case::of(&[ZSH, find.clone(), clang, ld.clone()])
        .says()
        .unwrap();
    assert!(plan.builds.is_empty());
    assert_eq!(ends(&plan, 0).names, ["zsh", "find", "clang", "ld"]);
    let before = Case::of(&[ZSH, find]).says().unwrap();
    assert_ne!(before.agreed, plan.agreed);
    // A linker the build's own compiler starts is in the build's group.
    let plan = Case::of(&[ZSH, CARGO, RUSTC, ld]).says().unwrap();
    assert_eq!(ends(&plan, 0).names, ["zsh", "cargo"]);
    assert_eq!(pids(&plan.builds), [51]);
}

#[test]
fn commands_side_by_side_are_all_named() {
    let tail = one(53, 50, 6, "/usr/bin/tail");
    let plan = Case::of(&[ZSH, CARGO, tail]).says().unwrap();
    assert_eq!(ends(&plan, 0).names, ["zsh", "cargo", "tail"]);
    assert_eq!(pids(&plan.agreed), [20, 21, 50, 51, 53]);
}

/// One program that isn't a known tool, anywhere in it, and the whole job has no stop.
#[test]
fn a_job_with_any_other_program_in_it_has_none() {
    let test = "/Users/you/shop/target/debug/deps/app-1f0c";
    for (file, why) in [
        (test, Why::Tests),
        ("/Users/you/shop/target/debug/claude-like", Why::Unknown),
        ("/Users/you/shop/git", Why::Unknown),
        ("/usr/bin/python3.12", Why::Interpreter("python".into())),
        (
            "/opt/homebrew/Cellar/node/25.0/bin/node",
            Why::Interpreter("node".into()),
        ),
        ("/Users/you/.local/bin/codex", Why::Unknown),
        ("/opt/homebrew/bin/cellix", Why::Cellix),
    ] {
        for parent in [21, 50, 51] {
            let other = one(60, parent, 8, file);
            let job = if parent == 21 {
                vec![other]
            } else {
                vec![ZSH, CARGO, other]
            };
            assert_eq!(
                Case::of(&job).says(),
                Err(why.clone()),
                "{file} under {parent}"
            );
        }
    }
    let mut case = Case::of(&[ZSH, CARGO]);
    case.files.seen.remove(&id(51, 6));
    assert_eq!(case.says(), Err(Why::Unknown), "one that can't be read");
}

#[test]
fn only_what_a_proven_host_holds_now_can_be_stopped() {
    let mut case = Case::of(&[ZSH, CARGO]);
    assert!(case.says().is_ok());
    case.found.places[0].sessions[0].proven = false;
    assert_eq!(case.says(), Err(Why::Unconfirmed));

    let mut case = Case::of(&[ZSH, CARGO]);
    case.found.places[0].sessions[0].host = None;
    assert_eq!(case.says(), Err(Why::Unconfirmed));

    // Known by an earlier look alone: what started it has ended since.
    let places = Case::of(&[ZSH]).found.places;
    let mut ties = Ties::default();
    let case = Case::of(&[ZSH, CARGO]);
    whose(&case.now, &places, &[], &mut ties, &case.files);
    let left = Case::of(&[One { parent: 1, ..CARGO }]);
    let owners = whose(&left.now, &places, &[], &mut ties, &left.files);
    let children = children(&left.now);
    let tops = tops(&left.now, &places, &owners, (0, 0), &children);
    assert_eq!(tops[0].id.pid, 51, "it's the session's job still");
    let said = to_stop(
        &left.now,
        &left.found,
        &owners,
        (0, 0),
        tops[0],
        &children,
        &left.files,
    );
    assert_eq!(said, Err(Why::Unconfirmed));
}

#[test]
fn a_session_whose_agent_isnt_told_by_its_name_has_none() {
    let mut case = Case::of(&[ZSH, CARGO]);
    case.found.places[0].sessions[0].kind = "codex".into();
    assert_eq!(case.says(), Err(Why::AgentUnsure));

    // A tab's own shell is told by being one.
    let mut case = Case::of(&[ZSH, CARGO]);
    case.found.places[0].sessions[0].kind = COMMAND.into();
    assert_eq!(case.says(), Err(Why::AgentUnsure), "claude is no shell");
    case.now.procs.get_mut(&21).unwrap().name = "-zsh".into();
    assert!(case.says().is_ok());
}

/// Whatever isn't known anywhere may run under this one.
#[test]
fn one_doubt_anywhere_is_a_doubt_for_all() {
    type Bend = fn(&mut Case);
    let other = |change: fn(&mut Place)| {
        let mut place = Place {
            folder: "/w/other".into(),
            whole: true,
            ..Place::default()
        };
        change(&mut place);
        place
    };
    let bends: [Bend; 4] = [
        |case| case.found.whole = false,
        |case| case.now.whole = false,
        |case| case.now.unread.extend([9]),
        |case| case.found.places[0].whole = false,
    ];
    for (at, bend) in bends.iter().enumerate() {
        let mut case = Case::of(&[ZSH, CARGO]);
        bend(&mut case);
        assert_eq!(case.says(), Err(Why::Doubt), "{at}");
    }
    let places = [
        other(|place| place.whole = false),
        other(|place| {
            place.unknown.push(Unknown {
                socket: "/s/x.sock".into(),
                name: "x".into(),
                host: None,
                linked: None,
            });
        }),
        other(|place| {
            place.sessions = Case::of(&[]).found.places[0].sessions.clone();
            (place.sessions[0].host, place.sessions[0].proven) = (None, false);
            place.sessions[0].program = id(99, 1);
        }),
    ];
    for place in places {
        let mut case = Case::of(&[ZSH, CARGO]);
        case.found.places.push(place.clone());
        assert_eq!(case.says(), Err(Why::Doubt), "{place:?}");
    }
    let mut case = Case::of(&[ZSH, CARGO]);
    case.found.places.push(other(|_| {}));
    assert!(
        case.says().is_ok(),
        "another workspace that's known is none"
    );
}

#[test]
fn where_nothing_can_be_stopped_every_job_says_so() {
    for why in [Why::Elsewhere, Why::System] {
        let mut case = Case::of(&[ZSH, CARGO]);
        case.files.may = Err(why.clone());
        assert_eq!(case.says(), Err(why));
    }
}

/// What the page goes by is the plan itself: a Stop where there is one, else a reason.
#[test]
fn a_row_offers_a_stop_only_where_there_is_a_plan() {
    let test = one(53, 51, 8, "/Users/you/shop/target/debug/deps/app-1f0c");
    let cases = [
        (vec![ZSH, CARGO, RUSTC], Ok(()), None),
        (vec![ZSH, CARGO, test], Ok(()), Some(Why::Tests)),
        (vec![ZSH, CARGO], Err(Why::Elsewhere), Some(Why::Elsewhere)),
    ];
    for (procs, may, why) in cases {
        let mut case = Case::of(&procs);
        case.files.may = may;
        let read = busy(
            Machine::default(),
            MemoryIs::Rss,
            (None, &case.now),
            &case.found,
            &mut Ties::default(),
            &case.files,
        );
        let job = &read.workspaces[0].sessions[0].jobs[0];
        assert_eq!(job.stops, why.is_none(), "{job:?}");
        match (&job.stop, why) {
            (Some(Stop::Ends(_)), None) => {}
            (Some(Stop::Not(said)), Some(why)) => assert_eq!(*said, why),
            other => panic!("{other:?}"),
        }
    }
}

/// What the order finds is what the row was offered by, and what came since says so.
#[test]
fn an_order_finds_the_job_the_row_offered() {
    let case = Case::of(&[ZSH, CARGO, RUSTC]);
    let wanted = Wanted {
        socket: "/s/claude-1.sock".into(),
        id: id(50, 5),
        offer: 0,
    };
    let find = |case: &Case| {
        let ties = &mut Ties::default();
        wanted.plan(&case.now, &case.found, ties, &case.files)
    };
    assert_eq!(find(&case).ok(), case.says().ok());
    let test = one(53, 51, 8, "/Users/you/shop/target/debug/deps/app-1f0c");
    assert_eq!(find(&Case::of(&[ZSH, CARGO, test])), Err(Nothing::Changed));
    assert_eq!(find(&Case::of(&[])), Err(Nothing::Ended));
    // Its number is another's, or it can't be told whether it's there.
    let later = One { started: 9, ..ZSH };
    assert_eq!(find(&Case::of(&[later])), Err(Nothing::Ended));
    let mut part = Case::of(&[]);
    part.now.whole = false;
    assert_eq!(find(&part), Err(Nothing::Changed));
    let mut gone = Case::of(&[ZSH, CARGO]);
    gone.found.places[0].sessions.clear();
    assert_eq!(find(&gone), Err(Nothing::Refused));
}

/// Another workspace's host takes the connection and doesn't say its token, with nothing under it,
/// as one whose program has ended: the sums call it idle, and still nothing is stopped beside it (codex-review
/// on 26eb79aec, 4).
#[test]
fn an_idle_host_that_isnt_proven_is_a_doubt_for_all() {
    use super::found::{Asked, Entry, Look, Notes, Peer, Says, joined};
    for (greets, said) in [(true, None), (false, Some(Why::Doubt))] {
        let mut case = Case::of(&[ZSH, CARGO]);
        let host = Proc {
            id: id(30, 2),
            parent: 1,
            name: "cellix".into(),
            age: Duration::from_secs(1),
            cost: None,
        };
        case.now.procs.insert(30, host);
        let socket = PathBuf::from("/s/other.sock");
        let asked = Asked {
            folder: "/w/other".into(),
            server: Peer::Silent,
            entries: vec![Entry {
                socket: socket.clone(),
                name: "other".into(),
                // Of a program that has ended, the same for both.
                notes: Some(Notes {
                    name: "other".into(),
                    kind: "claude".into(),
                    program: 31,
                }),
                peer: Peer::Is(30),
                greets,
            }],
            whole: true,
        };
        let look = Look {
            now: &case.now,
            says: Says {
                hosts: HashMap::from([(socket, vec![id(30, 2)])]),
                whole: true,
                ..Says::default()
            },
            folders: true,
        };
        let other = joined(vec![asked], &look);
        assert!(other.whole, "the sums have no doubt");
        assert_eq!(other.places[0].idle, [id(30, 2)]);
        assert_eq!(other.places[0].unproven, !greets);
        case.found.places.extend(other.places);
        assert_eq!(case.says().err(), said, "greets: {greets}");
        let wanted = Wanted {
            socket: "/s/claude-1.sock".into(),
            id: id(50, 5),
            offer: 0,
        };
        let ties = &mut Ties::default();
        let found = wanted.plan(&case.now, &case.found, ties, &case.files);
        assert_eq!(found.err(), said.map(|_| Nothing::Refused));
    }
}
