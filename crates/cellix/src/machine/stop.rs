//! Asks a job to end (#381): what's known to be a tool, the order the person gave, and sending it.
//! In any doubt nothing is sent. Which processes a job is, and whether it may be offered, is
//! worked out elsewhere: here it's given as a `Plan`, taken anew each time it's asked for.

use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU8, Ordering};
use std::time::{Duration, Instant, SystemTime};

use super::{ProcId, is_shell};

/// How long an order has from the person's answer to its first signal.
pub(super) const IN_TIME: Duration = Duration::from_secs(5);
/// And to its last one: what isn't asked by then is left out, and counted.
const REST_IN: Duration = Duration::from_secs(10);

/// Tools that do their own work, or start others as processes of their own, which are looked at
/// by themselves. It's a list of what may be stopped and never of what may not, so a program
/// nobody thought of is left alone. No interpreter is on it: what one runs can be an agent.
const TOOLS: [&str; 42] = [
    "awk",
    "cargo",
    "cargo-clippy",
    "cargo-fmt",
    "cargo-nextest",
    "cat",
    "cmake",
    "cp",
    "curl",
    "docker",
    "du",
    "ffmpeg",
    "find",
    "git",
    "git-remote-http",
    "gmake",
    "go",
    "gofmt",
    "grep",
    "gzip",
    "head",
    "less",
    "ls",
    "make",
    "mv",
    "ninja",
    "podman",
    "rg",
    "rm",
    "rsync",
    "rustfmt",
    "sed",
    "sleep",
    "sort",
    "sqlite3",
    "tail",
    "tar",
    "tee",
    "wc",
    "wget",
    "xcodebuild",
    "xz",
];

/// Those a build starts one after another, which its question names as a group that changes.
const COMPILERS: [&str; 22] = [
    "ar",
    "as",
    "c++",
    "cc",
    "cc1",
    "cc1plus",
    "clang",
    "clang++",
    "clippy-driver",
    "collect2",
    "dsymutil",
    "g++",
    "gcc",
    "ld",
    "ld.bfd",
    "ld.lld",
    "lld",
    "mold",
    "rust-lld",
    "rustc",
    "rustdoc",
    "swiftc",
];

/// Those that start compilers of their own accord. Whatever else has one under it was told to.
const BUILDS: [&str; 9] = [
    "cargo",
    "cargo-clippy",
    "cargo-nextest",
    "cmake",
    "gmake",
    "go",
    "make",
    "ninja",
    "xcodebuild",
];

/// Whether `file`, which is a known tool's, is one that builds.
pub(super) fn builds(file: &Path) -> bool {
    let name = file.file_name().and_then(|name| name.to_str());
    name.is_some_and(|name| BUILDS.contains(&name))
}

/// Where the system and Homebrew keep what they installed.
const INSTALLED: [&str; 14] = [
    "/bin",
    "/sbin",
    "/usr/bin",
    "/usr/sbin",
    "/usr/lib",
    "/usr/libexec",
    "/Library/Developer/CommandLineTools/usr",
    "/Applications/Xcode.app/Contents/Developer",
    "/opt/homebrew/Cellar",
    "/usr/local/Cellar",
    "/home/linuxbrew/.linuxbrew/Cellar",
    "/usr/lib64",
    "/lib",
    "/lib64",
];

/// What a known program is to a job.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Tool {
    Shell,
    Compiler,
    Other,
}

/// The tool in `file`, the file a process really runs: by its name, and only where such tools are
/// installed. A `git` in any other folder can be anything.
pub(super) fn tool(file: &Path, home: Option<&Path>) -> Option<Tool> {
    // Nothing that goes back up, so it is where it says.
    let plain = |part| matches!(part, Component::RootDir | Component::Normal(_));
    if !file.is_absolute() || !file.components().all(plain) {
        return None;
    }
    let system = INSTALLED.iter().any(|at| file.starts_with(at));
    let of_rust = home.filter(|home| home.is_absolute()).is_some_and(|home| {
        file.starts_with(home.join(".rustup/toolchains"))
            || file.parent() == Some(&home.join(".cargo/bin"))
    });
    if !system && !of_rust {
        return None;
    }
    let name = file.file_name()?.to_str()?;
    if is_shell(name) {
        Some(Tool::Shell)
    } else if COMPILERS.contains(&name) || system && COMPILERS.contains(&for_target(name)) {
        Some(Tool::Compiler)
    } else {
        TOOLS.contains(&name).then_some(Tool::Other)
    }
}

/// The compiler's name in one as Linux installs it, for a target and with its version:
/// `x86_64-linux-gnu-gcc-13` is `gcc`.
fn for_target(name: &str) -> &str {
    let name = name.split_once("-linux-gnu-").map_or(name, |(_, own)| own);
    match name.rsplit_once('-') {
        Some((own, version)) if version.parse::<u16>().is_ok() => own,
        _ => name,
    }
}

/// A process as it was looked at: all that has to be the same for it to be the one meant.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Seen {
    pub id: ProcId,
    pub user: u32,
    /// The file it runs, and which file that is: its device and number.
    pub file: PathBuf,
    pub inode: (u64, u64),
    /// What its arguments, whole, came to under this window's own key. They are kept nowhere.
    pub args: u64,
}

/// What a look at one process came to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Looked {
    Is(Seen),
    /// It ended, or its number is another's: proven.
    Gone,
    /// It can't be told, which is never that it ended.
    Unsure,
}

/// What stopping needs of the system. A test's stands in for it and records what's sent.
pub(super) trait Processes {
    /// A hold on one process, where the system has such a thing.
    type Handle;
    fn look(&self, id: ProcId) -> Looked;
    /// None where it can't be had: nothing may be sent to that process then.
    fn open(&self, id: ProcId) -> Option<Self::Handle>;
    /// Asks it to end, with SIGTERM: whether that was sent.
    fn ask(&self, handle: &Self::Handle, id: ProcId) -> bool;
    /// The user this runs as.
    fn me(&self) -> u32;
    fn now(&self) -> Moment;
    fn pause(&self, wait: Duration);
}

/// A moment by both clocks: the one that only goes forward may stand still while the machine
/// sleeps, and an answer given before that is an old one.
#[derive(Clone, Copy, Debug)]
pub struct Moment {
    pub steady: Instant,
    pub wall: SystemTime,
}

impl Moment {
    pub fn now() -> Self {
        Self {
            steady: Instant::now(),
            wall: SystemTime::now(),
        }
    }
}

const WAITS: u8 = 0;
const SENDS: u8 = 1;
const EXPIRED: u8 = 2;
const DONE: u8 = 3;
/// Some were asked, and none is being asked right now: a look goes on, which can hang.
const BETWEEN: u8 = 4;
/// The first signal failed, so nothing went and nothing will.
const FAILED: u8 = 5;

/// The person's yes to one stop. The thread that sends and the window that waits both have it,
/// and only one of them can take it out of waiting. The sender has it to itself for each signal and
/// no longer: between two it looks at processes, which can hang, and the window can end it there.
#[derive(Debug)]
pub(super) struct Order {
    given: Moment,
    state: AtomicU8,
}

impl Order {
    pub fn given(at: Moment) -> Self {
        Self {
            given: at,
            state: AtomicU8::new(WAITS),
        }
    }

    /// Whether its time is over at `now`. A wall clock set back says nothing of how long it was,
    /// so that's too late as well.
    pub fn late(&self, now: Moment) -> bool {
        self.over(now, IN_TIME)
    }

    fn over(&self, now: Moment, most: Duration) -> bool {
        let steady = now.steady.saturating_duration_since(self.given.steady);
        let wall = now.wall.duration_since(self.given.wall);
        steady >= most || wall.map_or(true, |wall| wall >= most)
    }

    /// Ends it before anything was sent: the time is over, or the window goes. False where sending
    /// has begun, and what comes of that is still to be told.
    pub fn expire(&self) -> bool {
        self.leaves(EXPIRED) || self.state.load(Ordering::SeqCst) == EXPIRED
    }

    /// Takes it for sending, once, and only in time by the sender's own look at the clock.
    pub fn claim(&self, now: Moment) -> bool {
        if self.late(now) {
            self.expire();
            return false;
        }
        self.leaves(SENDS)
    }

    /// The signal it was taken for has gone, or failed: another needs it taken again.
    fn between(&self) {
        self.moves(SENDS, BETWEEN);
    }

    /// Whether the rest may still be looked at and asked, at `now`.
    fn goes_on(&self, now: Moment) -> bool {
        self.retire(now);
        self.state.load(Ordering::SeqCst) == BETWEEN
    }

    /// Takes it for one signal more, right beside it. Not once its time is over, nor once the
    /// window retired it.
    fn claim_next(&self, now: Moment) -> bool {
        self.goes_on(now) && self.moves(BETWEEN, SENDS)
    }

    /// Ends it where its time is over at `now`, however long its sender hangs in a look: no signal
    /// goes by it after that. One that's being sent this moment isn't touched.
    pub fn retire(&self, now: Moment) {
        if self.late(now) {
            self.leaves(EXPIRED);
        }
        if self.over(now, REST_IN) {
            self.moves(BETWEEN, DONE);
        }
    }

    /// Its sender is through with it, whatever came of it: no signal goes by it after this.
    pub fn finish(&self) {
        self.leaves(EXPIRED);
        // That the first one failed stands: it's all that says nothing went.
        self.moves(SENDS, DONE);
        self.moves(BETWEEN, DONE);
    }

    /// The first signal, which it was taken for, wasn't sent: it's over.
    fn fail(&self) {
        self.moves(SENDS, FAILED);
    }

    /// Whether its first signal is known to have failed.
    pub fn failed(&self) -> bool {
        self.state.load(Ordering::SeqCst) == FAILED
    }

    /// Whether a signal may still go by it.
    pub fn active(&self) -> bool {
        matches!(self.state.load(Ordering::SeqCst), WAITS | SENDS | BETWEEN)
    }

    fn leaves(&self, to: u8) -> bool {
        self.moves(WAITS, to)
    }

    fn moves(&self, from: u8, to: u8) -> bool {
        (self.state)
            .compare_exchange(from, to, Ordering::SeqCst, Ordering::SeqCst)
            .is_ok()
    }
}

/// A job as one look at the whole machine found it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plan {
    /// What the person agreed to: the session's host and program, the job's top and each command
    /// the question named.
    pub agreed: Vec<Seen>,
    /// Those of `agreed` that build and have compilers under them, which come and go: the
    /// question names each such group, and a compiler of any other build isn't agreed to.
    pub builds: Vec<Seen>,
    /// All that would be asked to end, the top first.
    pub ends: Vec<Seen>,
}

impl Plan {
    /// Whether this one, looked at anew, asks nothing to end that a yes to `agreed` didn't cover.
    /// A build that has no compiler just now is covered: less ends then.
    fn within(&self, agreed: &Self) -> bool {
        let announced = self.builds.iter().all(|one| agreed.builds.contains(one));
        let unnamed = self.ends.iter().any(|one| !self.agreed.contains(one));
        self.agreed == agreed.agreed && announced && (!unnamed || !self.builds.is_empty())
    }
}

/// Why nothing was sent. Only ever said where no signal went.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Nothing {
    /// The top had ended already.
    Ended,
    /// It runs something else than what was agreed to.
    Changed,
    /// It can't be told for sure what would end, or the top couldn't be asked.
    Refused,
    /// Its time was over.
    Late,
    /// Another stop of this window's is under way.
    Busy,
}

/// What was sent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Sent {
    pub asked: Vec<ProcId>,
    /// Those of the job that weren't asked after the top was, as they had changed or couldn't be.
    pub skipped: Vec<ProcId>,
    /// Those of the job that were seen to have ended before they could be asked.
    pub gone: Vec<ProcId>,
}

/// How those that were asked are, some time after: each is in one of these.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct After {
    pub ended: Vec<ProcId>,
    pub runs: Vec<ProcId>,
    pub unknown: Vec<ProcId>,
}

/// Sends what the person said yes to in a question with the number `offer`, by what `number` gives
/// of a job: the first look must come to the same one, and the second is held against the first.
pub(super) fn send_offered<P: Processes>(
    procs: &P,
    order: &Order,
    offer: u64,
    number: &dyn Fn(&Plan) -> u64,
    plan: &mut dyn FnMut() -> Result<Plan, Nothing>,
) -> Result<Sent, Nothing> {
    let agreed = plan()?;
    if number(&agreed) != offer {
        return Err(Nothing::Changed);
    }
    let mut first = Some(agreed.clone());
    send(procs, order, &agreed, &mut || match first.take() {
        Some(first) => Ok(first),
        None => plan(),
    })
}

/// Sends what the person agreed to. `plan` looks at the whole machine anew each time it's called,
/// and gives the job only where it may be stopped: it's asked twice, so what appears while the
/// handles are had is seen too. The top is asked first: where that fails, nothing goes to the rest.
pub(super) fn send<P: Processes>(
    procs: &P,
    order: &Order,
    wanted: &Plan,
    plan: &mut dyn FnMut() -> Result<Plan, Nothing>,
) -> Result<Sent, Nothing> {
    let agreed = &wanted.agreed[..];
    let mut handles: Vec<(ProcId, P::Handle)> = Vec::new();
    let (mut ends, mut gone) = (Vec::new(), Vec::new());
    for _ in 0..2 {
        if order.late(procs.now()) {
            order.expire();
            return Err(Nothing::Late);
        }
        let job = plan()?;
        if !job.within(wanted) {
            return Err(Nothing::Changed);
        }
        if job.ends.first().is_none_or(|top| !agreed.contains(top)) {
            return Err(Nothing::Refused);
        }
        ends = held(procs, agreed, job.ends, (&mut handles, &mut gone))?;
    }
    let (top, rest) = ends.split_first().ok_or(Nothing::Refused)?;
    let handle = |one: &Seen| handles.iter().find(|(id, _)| *id == one.id);
    let (_, hold) = handle(top).ok_or(Nothing::Refused)?;
    for one in agreed.iter().filter(|one| one.id != top.id) {
        same(procs, one).map_err(|why| match why {
            // Only of the top is it said that the job had ended.
            Nothing::Ended => Nothing::Changed,
            why => why,
        })?;
    }
    // The last look, and any can hang: it's before the order is taken, so till then the window
    // can take it back. Between that and the signal nothing is read.
    same(procs, top)?;
    if !order.claim(procs.now()) {
        return Err(Nothing::Late);
    }
    if !procs.ask(hold, top.id) {
        // Nothing more is sent, and the look for why can hang.
        order.fail();
        return Err(match procs.look(top.id) {
            Looked::Gone => Nothing::Ended,
            _ => Nothing::Refused,
        });
    }
    order.between();
    let mut sent = Sent {
        asked: vec![top.id],
        skipped: Vec::new(),
        gone,
    };
    for one in rest {
        // Neither asked nor looked at any more.
        if !order.goes_on(procs.now()) {
            sent.skipped.push(one.id);
            continue;
        }
        match (same(procs, one), handle(one)) {
            // The look may have hung, and the window given it up: it's taken anew for each.
            (Ok(()), Some((_, hold))) if order.claim_next(procs.now()) => {
                let went = procs.ask(hold, one.id);
                order.between();
                if went {
                    sent.asked.push(one.id);
                } else {
                    sent.skipped.push(one.id);
                }
            }
            // It ended by itself, or with its parent: there was nobody to ask.
            (Err(Nothing::Ended), _) => sent.gone.push(one.id),
            _ => sent.skipped.push(one.id),
        }
    }
    Ok(sent)
}

/// Has a handle on each of `ends`, had before it's looked at, so that what was looked at is what
/// the handle is on. Gives those that are there. One that ended meanwhile is left out, as a
/// compiler does all the time, and is among the `gone`, unless it was agreed to; any other doubt is
/// a no to all.
fn held<P: Processes>(
    procs: &P,
    agreed: &[Seen],
    ends: Vec<Seen>,
    (handles, gone): (&mut Vec<(ProcId, P::Handle)>, &mut Vec<ProcId>),
) -> Result<Vec<Seen>, Nothing> {
    let mut there = Vec::new();
    for (at, one) in ends.into_iter().enumerate() {
        let had = handles.iter().any(|(id, _)| *id == one.id);
        let new = if had { None } else { procs.open(one.id) };
        match same(procs, &one) {
            Ok(()) if had || new.is_some() => {}
            Ok(()) => return Err(Nothing::Refused),
            Err(Nothing::Ended) if at > 0 && !agreed.contains(&one) => {
                gone.push(one.id);
                continue;
            }
            Err(Nothing::Ended) if at > 0 => return Err(Nothing::Changed),
            Err(why) => return Err(why),
        }
        handles.extend(new.map(|new| (one.id, new)));
        there.push(one);
    }
    Ok(there)
}

/// Whether `one` is as it was seen, and this user's.
fn same(procs: &impl Processes, one: &Seen) -> Result<(), Nothing> {
    match procs.look(one.id) {
        Looked::Is(now) if now.user != procs.me() => Err(Nothing::Refused),
        Looked::Is(now) if now == *one => Ok(()),
        Looked::Is(_) => Err(Nothing::Changed),
        Looked::Gone => Err(Nothing::Ended),
        Looked::Unsure => Err(Nothing::Refused),
    }
}

/// How those `asked` are, once all have ended or `wait` is over by the clock, whatever of it the
/// looks themselves took. Only one proven gone has ended, and one there was no time to look at
/// isn't known.
pub(super) fn after(procs: &impl Processes, asked: &[ProcId], wait: Duration) -> After {
    const STEP: Duration = Duration::from_millis(50);
    let begun = procs.now().steady;
    let left = || wait.saturating_sub(procs.now().steady.saturating_duration_since(begun));
    let mut gone = vec![false; asked.len()];
    loop {
        let mut after = After::default();
        for (id, gone) in asked.iter().zip(&mut gone) {
            if *gone {
                after.ended.push(*id);
                continue;
            }
            if left().is_zero() {
                after.unknown.push(*id);
                continue;
            }
            match procs.look(*id) {
                Looked::Gone => {
                    *gone = true;
                    after.ended.push(*id);
                }
                // Another program since is the same process, and runs.
                Looked::Is(_) => after.runs.push(*id),
                Looked::Unsure => after.unknown.push(*id),
            }
        }
        // With no time for another round, this one is the last word.
        if after.ended.len() == asked.len() || left() <= STEP {
            return after;
        }
        procs.pause(STEP);
    }
}

/// The system's own processes.
#[cfg(unix)]
pub(super) struct System {
    /// Made up for each window, so what's kept of arguments says nothing outside it.
    key: std::hash::RandomState,
}

#[cfg(unix)]
impl System {
    pub fn new() -> Self {
        Self {
            key: std::hash::RandomState::new(),
        }
    }

    /// Whether this system has what stopping takes: on Linux a handle on one process, which a
    /// kernel from before 5.3 doesn't give.
    pub fn can(&self) -> bool {
        #[cfg(target_os = "linux")]
        {
            use std::os::fd::FromRawFd;
            // SAFETY: as `open`'s, of this very process.
            let fd = unsafe { libc::syscall(libc::SYS_pidfd_open, libc::getpid(), 0) };
            let fd = libc::c_int::try_from(fd).ok().filter(|fd| *fd >= 0);
            // SAFETY: the descriptor just given, closed here.
            fd.map(|fd| unsafe { std::os::fd::OwnedFd::from_raw_fd(fd) })
                .is_some()
        }
        // Any other system can't be asked about its processes at all.
        #[cfg(not(target_os = "linux"))]
        cfg!(target_os = "macos")
    }

    /// The number of what `plan`'s question asks, by this window's own key.
    pub fn offer(&self, plan: &Plan) -> u64 {
        use std::hash::BuildHasher;
        self.key.hash_one((&plan.agreed, &plan.builds))
    }

    fn about(&self, id: ProcId) -> Option<Seen> {
        use std::hash::BuildHasher;
        use std::os::unix::fs::MetadataExt;
        let file = crate::hold::program_of(id.pid)?;
        // On Linux the file it runs, though another has its path by now. macOS only has the path.
        #[cfg(target_os = "linux")]
        let about = std::fs::metadata(format!("/proc/{}/exe", id.pid)).ok()?;
        #[cfg(not(target_os = "linux"))]
        let about = std::fs::metadata(&file).ok()?;
        Some(Seen {
            id,
            user: 0,
            file,
            inode: (about.dev(), about.ino()),
            args: self.key.hash_one(super::system::whole_args(id)?),
        })
    }
}

/// The process number `id` has, where a signal to it reaches one process that isn't this one:
/// 0 and less are whole groups, and 1 is the system.
#[cfg(unix)]
fn one(id: ProcId) -> Option<libc::pid_t> {
    let pid = libc::pid_t::try_from(id.pid).ok()?;
    (pid > 1 && id.pid != std::process::id()).then_some(pid)
}

#[cfg(unix)]
impl Processes for System {
    #[cfg(target_os = "linux")]
    type Handle = std::os::fd::OwnedFd;
    /// macOS has none.
    #[cfg(not(target_os = "linux"))]
    type Handle = ();

    fn look(&self, id: ProcId) -> Looked {
        use super::found::Still;
        let seen = self.about(id);
        // Asked after all else, so what was read is this very process's.
        match (super::system::still(id), seen) {
            (Still::Ended, _) => Looked::Gone,
            (Still::Runs(user), Some(seen)) => Looked::Is(Seen { user, ..seen }),
            (Still::Runs(_), None) | (Still::Unsure, _) => Looked::Unsure,
        }
    }

    #[cfg(target_os = "linux")]
    fn open(&self, id: ProcId) -> Option<Self::Handle> {
        use std::os::fd::FromRawFd;
        let pid = one(id)?;
        // SAFETY: pidfd_open takes a process number and flags, and gives a descriptor or -1.
        let fd = unsafe { libc::syscall(libc::SYS_pidfd_open, pid, 0) };
        let fd = libc::c_int::try_from(fd).ok().filter(|fd| *fd >= 0)?;
        // SAFETY: the descriptor just given, which nothing else has.
        Some(unsafe { std::os::fd::OwnedFd::from_raw_fd(fd) })
    }

    #[cfg(not(target_os = "linux"))]
    fn open(&self, id: ProcId) -> Option<Self::Handle> {
        one(id).map(|_| ())
    }

    #[cfg(target_os = "linux")]
    fn ask(&self, handle: &Self::Handle, _: ProcId) -> bool {
        use std::os::fd::AsRawFd;
        let info = std::ptr::null::<libc::siginfo_t>();
        let fd = handle.as_raw_fd();
        // SAFETY: a signal through a descriptor that's held, with no extra information.
        unsafe { libc::syscall(libc::SYS_pidfd_send_signal, fd, libc::SIGTERM, info, 0) == 0 }
    }

    #[cfg(not(target_os = "linux"))]
    fn ask(&self, (): &Self::Handle, id: ProcId) -> bool {
        // SAFETY: a signal to one process, which was looked at right before.
        one(id).is_some_and(|pid| unsafe { libc::kill(pid, libc::SIGTERM) } == 0)
    }

    fn me(&self) -> u32 {
        // SAFETY: it only reads this process's user.
        unsafe { libc::geteuid() }
    }

    fn now(&self) -> Moment {
        Moment::now()
    }

    fn pause(&self, wait: Duration) {
        std::thread::sleep(wait);
    }
}
