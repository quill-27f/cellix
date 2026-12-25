//! Whose each process is, what it costs and what a stop would end, on made-up tables.

use std::cell::RefCell;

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
            cpu_ns: 0,
            memory: MIB,
        }),
    }
}

fn reading(at: Instant, procs: &[Proc]) -> Reading {
    Reading {
        at,
        procs: procs.iter().map(|p| (p.id.pid, p.clone())).collect(),
    }
}

fn session(name: &str, kind: &str, host: ProcId, program: ProcId) -> Session {
    Session {
        socket: PathBuf::from(format!("/s/{name}.sock")),
        name: name.into(),
        kind: kind.into(),
        host: Some(host),
        program,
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
        },
        Place {
            folder: "/w/shop/inner".into(),
            server: Some(id(40, 1)),
            sessions: Vec::new(),
        },
    ]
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
}

const CLAUDE: Whose = Whose::Session(0, 0);
const TERMINAL: Whose = Whose::Session(0, 1);

fn whose_now(procs: &[Proc], ties: &mut Ties, told: &Told) -> HashMap<ProcId, Whose> {
    whose(&reading(Instant::now(), procs), &places(), ties, told)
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
        &mut Ties::default(),
        &Told::default(),
    );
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
    let found = whose(&now, &places, &mut ties, &told);
    assert_eq!(found[&id(50, 5)], Whose::Server(0));
    // With the workspace gone from the list too, it's nobody's here.
    let found = whose(&now, &places[1..], &mut ties, &told);
    assert_eq!(found[&id(50, 5)], Whose::Elsewhere);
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
fn a_folder_says_the_inner_workspace_and_offers_no_stop() {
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
    let found = whose(&now, &places(), &mut Ties::default(), &told);
    assert_eq!(found[&id(50, 5)], Whose::Folder(0));
    assert_eq!(found[&id(51, 5)], Whose::Folder(1));
    assert_eq!(
        found[&id(52, 5)],
        Whose::Elsewhere,
        "only its name is alike"
    );
    for socket in ["/s/claude-1.sock", "/s/terminal.sock"] {
        let at = (Path::new("/w/shop"), Path::new(socket));
        assert_eq!(to_stop(&now, &places(), &found, at, id(50, 5)), None);
    }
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
        &places(),
        &mut Ties::default(),
        told,
    )
}

fn used(mut proc: Proc, ms: u64, mib: u64) -> Proc {
    proc.cost = Some(Cost {
        cpu_ns: ms * 1_000_000,
        memory: mib * MIB,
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
        used(proc(51, 50, 700, "rustc"), 1_000, 500),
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
            &places(),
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
    // The rest of the machine: its 5 cores less 2, its 3000 MiB less all of Cellix's.
    assert_eq!(found.elsewhere.cpu, Some(3.0));
    assert_eq!(found.elsewhere.memory, Some((3000 - 806) * MIB));
    // One reading alone knows no speed, and says so.
    let first = read(None);
    assert_eq!(first.workspaces[0].load.cpu, None);
    assert_eq!(first.workspaces[0].load.memory, Some(805 * MIB));
    assert_eq!(first.elsewhere.cpu, None);
}

#[test]
fn what_the_system_doesnt_say_is_unknown_and_never_nothing() {
    let start = Instant::now();
    let mut hidden = proc(50, 21, 5, "sudo");
    hidden.cost = None;
    let procs = table(&[hidden.clone(), proc(51, 21, 5, "node")]);
    let before = reading(start, &procs);
    let now = reading(start + Duration::from_secs(1), &procs);
    let all = load(Some(&before), &now, now.procs.values());
    assert_eq!((all.cpu, all.unknown), (Some(0.0), 1), "a part of it");
    let alone = load(Some(&before), &now, [&hidden]);
    assert_eq!((alone.cpu, alone.memory, alone.unknown), (None, None, 1));
    let none = load(Some(&before), &now, []);
    assert_eq!(
        (none.cpu, none.memory),
        (Some(0.0), Some(0)),
        "nothing runs"
    );
}

/// What `at` holds of the jobs: their words, and whether each can be stopped.
fn jobs(found: &Busy, session: usize) -> Vec<(&str, bool)> {
    let jobs = found.workspaces[0].sessions[session].jobs.iter();
    jobs.map(|j| (j.words.as_str(), j.stops)).collect()
}

fn stop(procs: &[Proc], socket: &str, job: ProcId) -> Option<Vec<ProcId>> {
    let now = reading(Instant::now(), procs);
    let found = whose(&now, &places(), &mut Ties::default(), &Told::default());
    let at = (Path::new("/w/shop"), Path::new(socket));
    to_stop(&now, &places(), &found, at, job)
}

#[test]
fn a_job_is_all_that_one_command_started_and_a_stop_ends_no_more() {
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
    assert_eq!(
        jobs(&found, 0),
        [("cargo test", true), ("npm run dev", true)]
    );
    assert_eq!(found.workspaces[0].sessions[0].jobs[0].since.as_secs(), 995);
    let claude = "/s/claude-1.sock";
    let ends = stop(&procs, claude, id(50, 5)).expect("a job");
    assert_eq!(ends, [id(50, 5), id(51, 6), id(52, 7)]);
    // Not by a part of a job, the agent, its host, another's session or a number taken again.
    for (socket, no) in [
        (claude, id(51, 6)),
        (claude, id(21, 3)),
        (claude, id(20, 2)),
        (claude, id(10, 1)),
        ("/s/terminal.sock", id(50, 5)),
        ("/s/gone.sock", id(50, 5)),
        (claude, id(50, 6)),
    ] {
        assert_eq!(stop(&procs, socket, no), None, "{socket} {no:?}");
    }
    let now = reading(Instant::now(), &procs);
    let found = whose(&now, &places(), &mut Ties::default(), &told);
    let elsewhere = (Path::new("/w/shop/inner"), Path::new(claude));
    assert_eq!(to_stop(&now, &places(), &found, elsewhere, id(50, 5)), None);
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
    assert_eq!(jobs(&found, 0), [("cargo", true), ("sleep", true)]);
    for own in [id(21, 3), id(22, 4), id(23, 5)] {
        assert_eq!(stop(&procs, "/s/claude-1.sock", own), None, "{own:?}");
    }
}

/// Where the agent can't be found by its name, any job may be the agent: none can be stopped.
#[test]
fn an_agent_that_isnt_recognised_offers_no_stop() {
    let mut procs = table(&[proc(22, 21, 4, "2.1.3"), proc(50, 22, 6, "cargo")]);
    procs.iter_mut().find(|p| p.id.pid == 21).unwrap().name = "bash".into();
    let found = read_at(&procs, &Told::default());
    assert_eq!(jobs(&found, 0), [("2.1.3", false)]);
    assert_eq!(stop(&procs, "/s/claude-1.sock", id(22, 4)), None);
}

#[test]
fn an_agent_typed_at_a_prompt_isnt_stopped_as_a_job() {
    let procs = table(&[
        proc(50, 31, 5, "codex"),
        proc(51, 50, 6, "cargo"),
        proc(60, 31, 5, "npm"),
    ]);
    let found = read_at(&procs, &Told::default());
    assert_eq!(jobs(&found, 1), [("codex", false), ("npm", true)]);
}

/// A server or a session's host under a job has a stop of its own, which asks and saves.
#[test]
fn a_job_that_holds_a_workspace_offers_no_stop() {
    let mut procs = table(&[proc(50, 21, 4, "zsh")]);
    let server = procs.iter_mut().find(|p| p.id.pid == 40).unwrap();
    (server.parent, server.id.started) = (50, 5);
    let mut places = places();
    places[1].server = Some(id(40, 5));
    let now = reading(Instant::now(), &procs);
    let found = whose(&now, &places, &mut Ties::default(), &Told::default());
    let at = (Path::new("/w/shop"), Path::new("/s/claude-1.sock"));
    assert_eq!(to_stop(&now, &places, &found, at, id(50, 4)), None);
}

#[test]
fn memory_is_short_by_one_rule() {
    use Pressure::*;
    for (free, pressure, wanted) in [
        (Some(35), Some(Warned), false),
        (Some(20), Some(Warned), true),
        (Some(20), Some(Normal), false),
        (Some(20), None, false),
        (Some(10), None, true),
        (Some(35), Some(Critical), true),
        (None, Some(Warned), false),
        (None, None, false),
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
    ] {
        let args: Vec<String> = args.iter().map(|a| a.to_string()).collect();
        assert_eq!(words::of(name, &args), wanted, "{args:?}");
    }
}
