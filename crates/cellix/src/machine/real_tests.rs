//! The reading of this very machine, with processes the tests start themselves.

use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use super::{Clues, ProcId, system};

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

/// What a child used goes to its parent as it ends, in the same units.
#[test]
fn an_ended_childs_time_is_its_parents() {
    // It starts a shell that counts, waits for its end, and then waits itself.
    let count = "i=0; while [ $i -lt 200000 ]; do i=$((i + 1)); done";
    let parent = Runs::start("sh", &["-c", &format!("sh -c '{count}'; sleep 60; :")]);
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        let now = system::reading().unwrap();
        let cost = now.get(parent.id()).and_then(|p| p.cost).unwrap();
        let sleeps = now
            .procs
            .values()
            .any(|p| p.parent == parent.id().pid && p.name == "sleep");
        if sleeps {
            let ended = Duration::from_nanos(cost.ended_ns);
            assert!(ended >= Duration::from_millis(20), "{ended:?}");
            assert!(ended < Duration::from_secs(60), "{ended:?}");
            return;
        }
        assert!(
            Instant::now() < deadline,
            "it never went on to its next command"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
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

/// A stop is tied to the process, by its number and when it started: another that has the number
/// is left alone.
#[test]
fn only_the_very_process_is_told_to_stop() {
    let mut child = Runs::start("sleep", &["60"]);
    let id = child.id();
    let other = ProcId {
        started: id.started + 1,
        ..id
    };
    assert!(!super::reader::tell(other));
    for never in [0, 1, std::process::id()] {
        let started = crate::hold::started_of(never).unwrap_or_default();
        let id = ProcId {
            pid: never,
            started,
        };
        assert!(!super::reader::tell(id), "{never}");
    }
    assert!(child.0.try_wait().unwrap().is_none(), "it still runs");
    assert!(super::reader::tell(id));
    let deadline = Instant::now() + Duration::from_secs(20);
    while child.0.try_wait().unwrap().is_none() {
        assert!(Instant::now() < deadline, "it was told, and still runs");
        std::thread::sleep(Duration::from_millis(20));
    }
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
