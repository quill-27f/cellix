//! The reading of this very machine, with processes the tests start themselves.

use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use super::{Clues, ProcId, found::Still, system};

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

/// What answers at a socket says the token the notes there name, or it isn't taken for its host:
/// not one that says nothing, another token, or something else, nor where the notes name none.
#[test]
fn only_the_token_of_the_notes_is_a_hosts_greeting() {
    use std::io::Write;
    use std::os::unix::net::UnixListener;
    let dir = tempfile::tempdir().unwrap();
    let wait = Duration::from_millis(300);
    let says = |kind: u8, token: &str| {
        let length = u32::try_from(token.len()).unwrap().to_be_bytes();
        [&[kind][..], &length, token.as_bytes()].concat()
    };
    let named = r#"{"id":"abcd"}"#;
    for (at, notes, said, greets) in [
        ("same", named, says(b'n', "abcd"), true),
        ("silent", named, Vec::new(), false),
        ("another", named, says(b'n', "abce"), false),
        ("longer", named, says(b'n', "abcde"), false),
        ("output", named, says(b'o', "abcd"), false),
        ("half", named, says(b'n', "abcd")[..7].to_vec(), false),
        ("before-tokens", "{}", says(b'n', "abcd"), false),
        ("empty", r#"{"id":""}"#, says(b'n', ""), false),
        ("no-notes", "", says(b'n', "abcd"), false),
    ] {
        let socket = dir.path().join(format!("{at}.sock"));
        if !notes.is_empty() {
            std::fs::write(socket.with_extension("json"), notes).unwrap();
        }
        let listener = UnixListener::bind(&socket).unwrap();
        let stream = crate::hold::reach_host(&socket, wait).unwrap();
        let (mut host, _) = listener.accept().unwrap();
        host.write_all(&said).unwrap();
        // Set now: macOS refuses it once the other side has closed.
        host.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        let begun = Instant::now();
        assert_eq!(crate::hold::greets(stream, &socket, wait), greets, "{at}");
        // Far more than the wait, for a busy machine, and far less than for good.
        assert!(begun.elapsed() < Duration::from_secs(10), "{at}");
        // It's closed at once, so nothing the host sends after is kept waiting for a reader.
        let end = std::io::Read::read(&mut host, &mut [0; 1]);
        // Closed with something unread is an error on Linux, and never something it said.
        assert!(!matches!(end, Ok(1)), "{at}: it sent the host something");
        assert!(
            !end.is_err_and(|e| e.kind() == std::io::ErrorKind::WouldBlock),
            "{at}"
        );
    }
}
