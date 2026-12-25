//! The reading of this very machine, with processes the tests start themselves.

use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use super::{Clues, Cost, Proc, ProcId, found::Still, system};

/// A process a test started, ended with it.
struct Runs(Child);

impl Runs {
    fn start(program: &str, args: &[&str]) -> Self {
        let mut command = Command::new(program);
        command
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::null());
        Self(command.spawn().unwrap())
    }

    fn id(&self) -> ProcId {
        let pid = self.0.id();
        let started = crate::hold::started_of(pid).unwrap();
        ProcId { pid, started }
    }
}

impl Drop for Runs {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Works for `long` of this thread's own processor time, however busy the machine is.
fn work(long: Duration) {
    let used = || {
        // SAFETY: an all-zero timespec is a valid value of it, and the call writes one.
        let mut time: libc::timespec = unsafe { std::mem::zeroed() };
        unsafe { libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, &raw mut time) };
        Duration::new(time.tv_sec as u64, time.tv_nsec as u32)
    };
    let start = used();
    while used() - start < long {
        std::hint::black_box((0..1000u64).sum::<u64>());
    }
}

#[test]
fn this_process_and_its_child_are_read_as_they_are() {
    let child = Runs::start("sleep", &["60"]);
    let now = system::reading().expect("this machine's processes");
    let own = &now.procs[&std::process::id()];
    let cost = own.cost.expect("its own cost");
    assert!(cost.memory > 1 << 20, "{cost:?}");
    let read = now.get(child.id()).expect("its child, by number and start");
    assert_eq!(read.parent, std::process::id());
    assert_eq!(read.name, "sleep");
    assert!(read.age < Duration::from_secs(60), "{:?}", read.age);
}

/// Processor time is in units of the system's own, which taken for nanoseconds say a fortieth
/// on Apple silicon. It's this whole process's, so other tests beside this one only add to it.
#[test]
fn processor_time_is_read_in_its_own_units() {
    let used = || {
        let now = system::reading().unwrap();
        now.procs[&std::process::id()].cost.unwrap().cpu_ns
    };
    let before = used();
    work(Duration::from_millis(300));
    let took = Duration::from_nanos(used() - before);
    assert!(took >= Duration::from_millis(280), "{took:?}");
    assert!(took < Duration::from_secs(30), "{took:?}");
}

#[test]
fn a_process_says_its_arguments_and_its_folder() {
    let child = Runs::start("sleep", &["61"]);
    let folder = std::env::current_dir().unwrap().canonicalize().unwrap();
    assert_eq!(system::Asked.folder(child.id()), Some(folder));
    // Its arguments are its own only once it has become its program.
    let deadline = Instant::now() + Duration::from_secs(20);
    while system::Asked.args(child.id()) != ["sleep", "61"] {
        assert!(
            Instant::now() < deadline,
            "{:?}",
            system::Asked.args(child.id())
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Clues that say nothing, where the processes are made up and their numbers may be somebody's.
struct Mute;

impl Clues for Mute {
    fn held(&self, _: ProcId) -> Option<std::path::PathBuf> {
        None
    }

    fn folder(&self, _: ProcId) -> Option<std::path::PathBuf> {
        None
    }

    fn args(&self, _: ProcId) -> Vec<String> {
        Vec::new()
    }
}

/// Whose cache a server has is told by process, and once: what's known to be another cache's is
/// neither this workspace's cost nor a doubt, and what isn't known is a doubt and no cost. By the
/// very code a look uses, from the sockets' list to the places.
#[test]
fn a_server_is_a_workspaces_only_where_its_cache_is_this_one() {
    use std::path::{Path, PathBuf};

    use super::found::{Asked, Look, Says, joined};
    use super::reader::Caches;
    let dir = tempfile::tempdir().unwrap();
    let at = |name: &str| dir.path().join(name).join("cellix/sessions");
    let (base, other) = (at("ours"), at("other"));
    std::fs::create_dir_all(&base).unwrap();
    std::fs::create_dir_all(&other).unwrap();
    std::os::unix::fs::symlink(dir.path().join("ours"), dir.path().join("link")).unwrap();
    let folder = PathBuf::from("/w/shop");
    let id = |pid| ProcId { pid, started: 1 };
    let mut now = system::reading().unwrap();
    now.procs.clear();
    for (pid, parent, name) in [(10, 1, "cellix"), (11, 10, "gopls"), (20, 1, "cellix")] {
        let proc = Proc {
            id: id(pid),
            parent,
            name: name.into(),
            age: Duration::from_secs(60),
            cost: Some(Cost::default()),
        };
        now.procs.insert(pid, proc);
    }
    now.unread.clear();
    now.whole = true;
    // What listens at the folder's socket: who, and what it says of its sessions if it speaks.
    type Said<'a> = Option<(
        std::io::Result<Option<u32>>,
        Option<(u32, Option<&'a Path>)>,
    )>;
    let list = |said: Said| -> Vec<cellix_agent::route::Found> {
        let found = said.map(|(connected, facts)| cellix_agent::route::Found {
            socket: cellix_agent::socket_path(&folder),
            facts: facts.map(|(pid, kept)| {
                let kept = kept.map(|kept| kept.join("1"));
                serde_json::from_value(serde_json::json!({
                    "pid": pid, "version": "0", "started": 0,
                    "desktop": 0, "terminal": 0, "kept": kept,
                }))
                .unwrap()
            }),
            connected,
        });
        found.into_iter().collect()
    };
    let hangs = || Err(std::io::ErrorKind::TimedOut.into());
    let refuses = || Err(std::io::ErrorKind::ConnectionRefused.into());
    let link = at("link");
    let gone = at("gone");
    // Which servers the table shows for the folder, what's at its socket, where each process's
    // environment has its sessions; then the server that's shown, and whether that's all.
    type Env<'a> = &'a dyn Fn(u32) -> Option<&'a Path>;
    let ours: Env = &|_| Some(&base);
    let another: Env = &|_| Some(&other);
    let old_ours: Env = &|pid| Some(if pid == 10 { &base } else { &other });
    let aliased: Env = &|_| Some(&link);
    let lost: Env = &|_| Some(&gone);
    let nothing: Env = &|_| None;
    let cases: Vec<(&[u32], Said, Env, Option<u32>, bool)> = vec![
        // It answers, and says nothing of where it keeps them.
        (&[10], Some((Ok(Some(10)), None)), ours, Some(10), true),
        (&[10], Some((Ok(Some(10)), None)), aliased, Some(10), true),
        (&[10], Some((Ok(Some(10)), None)), another, None, true),
        (&[10], Some((Ok(Some(10)), None)), nothing, None, false),
        (&[10], Some((Ok(Some(10)), None)), lost, None, false),
        (
            &[10],
            Some((Ok(Some(10)), Some((10, None)))),
            another,
            None,
            true,
        ),
        // It says so itself, which counts before its environment.
        (
            &[10],
            Some((Ok(Some(10)), Some((10, Some(&base))))),
            nothing,
            Some(10),
            true,
        ),
        (
            &[10],
            Some((Ok(Some(10)), Some((10, Some(&other))))),
            nothing,
            None,
            true,
        ),
        // It hangs, or refuses as a busy one does.
        (&[10], Some((hangs(), None)), another, None, true),
        (&[10], Some((hangs(), None)), ours, None, false),
        (&[10], Some((refuses(), None)), another, None, true),
        (&[10], Some((refuses(), None)), ours, None, false),
        // It's in no list.
        (&[10], None, another, None, true),
        (&[10], None, ours, None, false),
        (&[10], None, nothing, None, false),
        (&[], None, nothing, None, true),
        // The old one answers and is another cache's, beside this cache's, and turned round.
        (
            &[10, 20],
            Some((Ok(Some(20)), Some((20, Some(&other))))),
            old_ours,
            None,
            false,
        ),
        (
            &[10, 20],
            Some((Ok(Some(10)), Some((10, Some(&base))))),
            old_ours,
            Some(10),
            true,
        ),
        (&[10, 20], Some((hangs(), None)), old_ours, None, false),
    ];
    for (n, (runs, said, environment, server, whole)) in cases.into_iter().enumerate() {
        let list = list(said);
        let sessions = |id: ProcId| environment(id.pid).map(Path::to_path_buf);
        let caches = Caches {
            servers: Some(&list),
            sessions: &sessions,
            base: &base,
        };
        let mut says = Says {
            whole: true,
            ..Says::default()
        };
        if !runs.is_empty() {
            let ids = runs.iter().map(|pid| id(*pid)).collect();
            says.servers.insert(folder.clone(), ids);
        }
        let asked = Asked {
            folder: folder.clone(),
            server: caches.server(&folder, &now, &says),
            entries: Vec::new(),
            whole: true,
        };
        let look = Look {
            now: &now,
            says: caches.ours(says),
            folders: true,
        };
        let found = joined(vec![asked], &look);
        let shown = found.places.first().and_then(|place| place.server);
        assert_eq!(shown, server.map(id), "{n}");
        assert_eq!(found.again, !whole, "{n}");
        // What it started is the workspace's only with it.
        let owners = super::whose(&now, &found.places, &mut super::Ties::default(), &Mute);
        let own = owners.whose[&id(11)] == super::Whose::Server(0);
        assert_eq!(own, server == Some(10), "{n}");
    }
}

/// Stands for a program of this user's while another test looks at it.
#[test]
#[ignore = "only started by the test below"]
fn naps() {
    std::thread::sleep(Duration::from_secs(60));
}

/// The system gives the environment of this user's own programs, by which a server is told.
#[test]
fn a_program_of_ones_own_says_where_it_keeps_its_sessions() {
    let mut command = Command::new(std::env::current_exe().unwrap());
    command
        .args(["--exact", "machine::real_tests::naps", "--ignored"])
        .env("XDG_CACHE_HOME", "/tmp/another's cache")
        .stdin(Stdio::null())
        .stdout(Stdio::null());
    let child = Runs(command.spawn().unwrap());
    let wanted = std::path::PathBuf::from("/tmp/another's cache/cellix/sessions");
    let deadline = Instant::now() + Duration::from_secs(20);
    while system::sessions(child.id()).as_ref() != Some(&wanted) {
        assert!(
            Instant::now() < deadline,
            "{:?}",
            system::sessions(child.id())
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Only what's proven to have ended is said to have: not another start's number, nor a child that
/// has ended and wasn't collected. Another user's process is told to be theirs.
#[test]
fn what_became_of_a_process_is_told() {
    // SAFETY: it only reads this process's user.
    let me = unsafe { libc::geteuid() };
    let mut child = Runs::start("sleep", &["60"]);
    let id = child.id();
    assert_eq!(system::still(id), Still::Runs(me));
    let earlier = ProcId {
        started: id.started - 1,
        ..id
    };
    assert_eq!(
        system::still(earlier),
        Still::Ended,
        "another has its number"
    );
    if let Some(started) = system::reading()
        .unwrap()
        .procs
        .get(&1)
        .map(|p| p.id.started)
    {
        let first = ProcId { pid: 1, started };
        assert!(matches!(system::still(first), Still::Runs(_)));
        #[cfg(target_os = "macos")]
        assert_eq!(system::still(first), Still::Runs(0));
    }
    child.0.kill().unwrap();
    let deadline = Instant::now() + Duration::from_secs(20);
    while system::still(id) != Still::Ended {
        assert!(Instant::now() < deadline, "{:?}", system::still(id));
        std::thread::sleep(Duration::from_millis(5));
    }
    child.0.wait().unwrap();
    assert_eq!(system::still(id), Still::Ended, "and once it's collected");
}

#[test]
fn this_machines_totals_make_sense() {
    let totals = system::totals();
    assert!(totals.cores > 0);
    let ticks = totals.ticks.expect("its processors' time");
    assert!(ticks.busy > 0 && ticks.busy <= ticks.all, "{ticks:?}");
    let (total, free) = (totals.memory_total.unwrap(), totals.memory_free.unwrap());
    assert!(free > 0 && free < total, "{free} of {total}");
    assert!(totals.load1.is_some());
}

/// What a reading costs with 1,000 processes more than there are, said for a person to read.
#[test]
#[ignore = "starts 1,000 processes, to be asked for by name"]
fn a_reading_of_a_thousand_processes_is_quick() {
    let many: Vec<Runs> = (0..1000).map(|_| Runs::start("sleep", &["120"])).collect();
    let mut took: Vec<Duration> = (0..21)
        .map(|_| {
            let start = Instant::now();
            assert!(system::reading().unwrap().procs.len() > many.len());
            start.elapsed()
        })
        .collect();
    took.sort();
    println!(
        "a reading: {:?} in the middle, {:?} at most",
        took[10], took[20]
    );
    assert!(took[10] < Duration::from_millis(100), "{took:?}");
}
