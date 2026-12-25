//! Ending a workspace server that doesn't answer (`cellix server restart`, #116): only ever the
//! process listening on the folder's socket, as the system says, and only while it's still that
//! process, this user's Cellix, looked at again right before each signal.
use std::path::{Path, PathBuf};
use std::time::Duration;

/// A process as it was when looked at. A number freed and taken by another program since has
/// another start time, so another identity.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Ident {
    pub pid: u32,
    pub uid: u32,
    pub program: PathBuf,
    pub started: u64,
}

/// What ending a server needs of the system: looking at a process and signalling it. A test's
/// stands in for it, and records the signals instead.
pub(super) trait Processes {
    /// Process `pid` as it is now, where the system says.
    fn ident(&self, pid: u32) -> Option<Ident>;
    /// Sends `signal` to `target` only while it's still that process: says whether it was sent.
    fn signal(&self, target: &Ident, signal: i32) -> bool;
    fn pause(&self, wait: Duration);
    /// The user this runs as.
    fn me(&self) -> u32;
    /// Whether any process has number `pid`, where the system says: what tells one that can't
    /// be looked at from one that's gone.
    fn alive(&self, pid: u32) -> Option<bool>;
}

/// The system's own processes.
pub(super) struct System;

impl Processes for System {
    fn ident(&self, pid: u32) -> Option<Ident> {
        Some(Ident {
            pid,
            uid: crate::hold::owner_of(pid)?,
            program: crate::hold::program_of(pid)?,
            started: crate::hold::started_of(pid)?,
        })
    }

    #[cfg(target_os = "linux")]
    fn signal(&self, target: &Ident, signal: i32) -> bool {
        // A handle on the process itself, taken before it's looked at again: a number freed
        // and taken since can't be signalled through it.
        // SAFETY: pidfd_open takes a process number and flags, and gives a descriptor or -1.
        let fd = unsafe { libc::syscall(libc::SYS_pidfd_open, target.pid as libc::pid_t, 0) };
        if fd < 0 {
            // A kernel from before pidfds (5.3): looked at again right before, as elsewhere.
            return std::io::Error::last_os_error().raw_os_error() == Some(libc::ENOSYS)
                && self.ident(target.pid).as_ref() == Some(target)
                // SAFETY: a signal to the process just looked at.
                && unsafe { libc::kill(target.pid as libc::pid_t, signal) } == 0;
        }
        let fd = fd as libc::c_int;
        let sent = self.ident(target.pid).as_ref() == Some(target)
            // SAFETY: a signal through the descriptor just opened, with no extra information.
            && unsafe {
                libc::syscall(
                    libc::SYS_pidfd_send_signal,
                    fd,
                    signal,
                    std::ptr::null::<libc::siginfo_t>(),
                    0,
                )
            } == 0;
        // SAFETY: the descriptor pidfd_open gave, closed once.
        unsafe { libc::close(fd) };
        sent
    }

    #[cfg(not(target_os = "linux"))]
    fn signal(&self, target: &Ident, signal: i32) -> bool {
        // No handle on a process here: it's looked at again right before.
        self.ident(target.pid).as_ref() == Some(target)
            // SAFETY: a signal to the process just looked at.
            && unsafe { libc::kill(target.pid as libc::pid_t, signal) } == 0
    }

    fn pause(&self, wait: Duration) {
        std::thread::sleep(wait);
    }

    fn me(&self) -> u32 {
        // SAFETY: getuid only reads this process's user.
        unsafe { libc::getuid() }
    }

    fn alive(&self, pid: u32) -> Option<bool> {
        // SAFETY: signal 0 only asks whether the process is there.
        if unsafe { libc::kill(pid as libc::pid_t, 0) } == 0 {
            return Some(true);
        }
        match std::io::Error::last_os_error().raw_os_error() {
            Some(libc::ESRCH) => Some(false),
            Some(libc::EPERM) => Some(true),
            _ => None,
        }
    }
}

/// Says why `target` isn't to be signalled as the folder's server: another user's, or not a
/// Cellix.
pub(super) fn not_ours(target: &Ident, me: u32) -> Option<String> {
    if target.uid != me {
        return Some("it's another user's".into());
    }
    let name = target.program.file_name().map(|n| {
        n.to_string_lossy()
            .trim_end_matches(" (deleted)")
            .to_string()
    });
    (name.as_deref() != Some("cellix"))
        .then(|| format!("it runs {}, not Cellix", target.program.display()))
}

/// The process to end, of the two ways the folder's server is known: as the system says of
/// its socket, and as the server said of itself. A server that names another process than the
/// one holding its socket is neither's to end.
pub(super) fn bound(listener: Option<Ident>, said: Option<u32>) -> Result<Option<Ident>, String> {
    match (listener, said) {
        (Some(listener), Some(said)) if listener.pid != said => Err(format!(
            "it says it's process {said}, but process {} holds its socket; neither was signalled",
            listener.pid
        )),
        (listener, _) => Ok(listener),
    }
}

/// Whether `target` is seen gone: another process has its number, or none does. None where
/// that can't be told, as when a process has its number but can't be looked at: it may be
/// `target` still (restart review, 5).
fn seen_gone(procs: &impl Processes, target: &Ident) -> Option<bool> {
    match procs.ident(target.pid) {
        Some(now) => Some(now != *target),
        None => match procs.alive(target.pid) {
            Some(false) => Some(true),
            _ => None,
        },
    }
}

/// Whether `target` is seen gone within `wait`: no process has its number, or another one does.
pub(super) fn gone_within(procs: &impl Processes, target: &Ident, wait: Duration) -> bool {
    const STEP: Duration = Duration::from_millis(50);
    let steps = (wait.as_millis() / STEP.as_millis()).max(1);
    for _ in 0..steps {
        if seen_gone(procs, target) == Some(true) {
            return true;
        }
        procs.pause(STEP);
    }
    seen_gone(procs, target) == Some(true)
}

/// Ends `target`: asked to with SIGTERM, then made to with SIGKILL, each sent only while it's
/// still that process and `still` says it's still the one meant, as its socket's listener:
/// looked at again before the kill, as the socket can be bound again during the grace the
/// term gives. Says whether it's gone, or why nothing more was sent.
pub(super) fn end(
    procs: &impl Processes,
    target: &Ident,
    still: impl Fn() -> Result<(), String>,
) -> Result<bool, String> {
    for signal in [libc::SIGTERM, libc::SIGKILL] {
        still()?;
        if !procs.signal(target, signal) {
            // Gone already, or another process has its number now: nothing more is sent. One
            // that can't be looked at isn't taken for either.
            return seen_gone(procs, target).ok_or_else(|| {
                format!(
                    "process {} can't be looked at, so it can't be told whether it ended; \
                     nothing more was signalled",
                    target.pid
                )
            });
        }
        if gone_within(procs, target, Duration::from_secs(5)) {
            return Ok(true);
        }
    }
    Ok(false)
}

/// What a look at the folder's socket says listens on it: a process, none, or why it can't
/// be told.
pub(super) type Look = Result<Option<u32>, String>;

/// How a hung server went, once it was confirmed.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Went {
    /// It answered again and stepped down, writing what it hadn't saved.
    SteppedDown,
    /// Ended by force: what it hadn't saved is lost.
    Ended,
    /// Gone by itself, or its number is another process's now.
    Gone,
}

/// Ends `target`, the folder's server that doesn't answer, now that ending it is confirmed:
/// not if it's gone or another process has its number, gracefully if it answers again, and
/// only while its socket's listener is still it (`listening`), looked at again before every
/// action: the step-down, the term and the kill. Another process listening, as a server
/// started since does, none, or a look that can't tell, as two listening sockets after a
/// rebind can't, each stops it there (batch 5 review, 5): unknown is never taken for fine.
pub(super) fn end_confirmed(
    procs: &impl Processes,
    target: &Ident,
    listening: impl Fn() -> Look,
    answers: impl Fn() -> bool,
    step_down: impl Fn() -> crate::server::Ending,
    step_wait: Duration,
) -> Result<Went, String> {
    const MOVED: &str = "another process listens on its socket now; nothing was signalled";
    // The question can stay open for long: it's looked at again first.
    match seen_gone(procs, target) {
        Some(true) => return Ok(Went::Gone),
        Some(false) => {}
        None => {
            return Err(format!(
                "process {} can't be looked at, so it was left alone",
                target.pid
            ));
        }
    }
    let still = || match listening() {
        Ok(Some(pid)) if pid == target.pid => Ok(()),
        Ok(Some(_)) => Err(MOVED.to_string()),
        Ok(None) => Err("nothing listens on its socket now; nothing more was signalled".into()),
        Err(why) => Err(format!(
            "it can't be told which process listens on its socket ({why}); nothing more was \
             signalled"
        )),
    };
    still()?;
    if answers() {
        match step_down() {
            crate::server::Ending::Elsewhere => return Err(MOVED.into()),
            crate::server::Ending::Gone if gone_within(procs, target, step_wait) => {
                return Ok(Went::SteppedDown);
            }
            // It answered, and said why it stays: that's never ended by force (Codex's
            // recheck of #107, 14).
            crate::server::Ending::Stays { why, .. } => {
                return Err(format!("it answered again, and stays: {why}"));
            }
            _ => {}
        }
    }
    if end(procs, target, still)? {
        Ok(Went::Ended)
    } else {
        Err(format!("process {} didn't end", target.pid))
    }
}

/// The process a restart may act on: its socket's listener, known for certain, and agreeing
/// with what the server said of itself. None is never taken for the answering server: asking
/// whatever answers to step down could ask another (batch 5 review, 5). Not running where
/// nothing listens and nothing answers.
pub(super) fn target_of(
    listener: Result<Option<Ident>, String>,
    answering: bool,
    said: Option<u32>,
) -> Result<Ident, TargetError> {
    match listener {
        Ok(Some(listener)) => match bound(Some(listener), said) {
            Ok(Some(target)) => Ok(target),
            Ok(None) => Err(TargetError::Unknown(
                "no process could be found listening on its socket".into(),
            )),
            Err(why) => Err(TargetError::Unknown(why)),
        },
        Ok(None) if !answering => Err(TargetError::NotRunning),
        Ok(None) => Err(TargetError::Unknown(
            "it answers, but no process could be found listening on its socket".into(),
        )),
        Err(why) => Err(TargetError::Unknown(why)),
    }
}

/// Why a restart has no process to act on.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum TargetError {
    NotRunning,
    Unknown(String),
}

/// The process listening on the folder's socket, for a server that doesn't answer or says
/// nothing of itself: from a connection to it, known before anything accepts it, or, where none
/// can be made as when a hung server's backlog is full, from what holds the socket. None where
/// nothing does. The reason where it can't be told which process it is.
pub(super) fn listener(
    procs: &impl Processes,
    folder: &Path,
    wait: Duration,
) -> Result<Option<Ident>, String> {
    use std::io::ErrorKind;
    let look = Path::new(LOOK);
    let pid = match cellix_agent::route::listener_pid(folder, wait) {
        Ok(pid) => pid,
        Err(e) if e.kind() == ErrorKind::NotFound => None,
        // In a folder another account could have put it in, who holds the socket says nothing.
        Err(e) if e.kind() == ErrorKind::PermissionDenied => return Err(e.to_string()),
        Err(e) => {
            let socket = cellix_agent::socket_path(folder);
            match holding(&socket, look)?[..] {
                [pid] => Some(pid),
                [] if e.kind() == ErrorKind::TimedOut => return Err(e.to_string()),
                // Refused, with nothing holding it: a socket left from a server that ended.
                [] => None,
                _ => return Err("more than one process holds its socket".into()),
            }
        }
    };
    let Some(pid) = pid else {
        return Ok(None);
    };
    match procs.ident(pid) {
        Some(ident) => Ok(Some(ident)),
        None if procs.alive(pid) == Some(false) => Ok(None),
        // Known to listen, though not all that tells it from another: never taken for none.
        None => Err(format!(
            "process {pid} listens on its socket, and can't be looked at"
        )),
    }
}

/// Where the system says which processes hold which sockets.
#[cfg(target_os = "macos")]
pub(super) const LOOK: &str = "/usr/sbin/lsof";
#[cfg(target_os = "linux")]
pub(super) const LOOK: &str = "/proc/net/unix";
#[cfg(all(unix, not(any(target_os = "linux", target_os = "macos"))))]
pub(super) const LOOK: &str = "";

/// Whether any process holds the socket at `socket`, asked of `look`: whichever it is, and though
/// nothing more could be told of it. Why, where that couldn't be looked up: never no one, as a
/// look that failed was taken for (codex-review on #285).
#[cfg(target_os = "macos")]
pub(super) fn holds(socket: &Path, look: &Path) -> Result<bool, String> {
    holding(socket, look).map(|found| !found.is_empty())
}

#[cfg(target_os = "linux")]
pub(super) fn holds(socket: &Path, look: &Path) -> Result<bool, String> {
    let sockets = std::fs::read_to_string(look).map_err(|e| unlooked(&e))?;
    Ok(!listening(&sockets, socket).is_empty())
}

#[cfg(all(unix, not(any(target_os = "linux", target_os = "macos"))))]
pub(super) fn holds(_socket: &Path, _look: &Path) -> Result<bool, String> {
    Err(unlooked(&"this system doesn't say"))
}

fn unlooked(why: &dyn std::fmt::Display) -> String {
    format!("what holds its socket couldn't be looked up ({why})")
}

/// The processes holding the Unix socket at `socket` open: what listens on it. All of this user's
/// sockets are listed and compared as files, since `lsof` asked for one path finds only a socket
/// bound by that spelling: `/private/tmp` for one bound in `/tmp` found none, though it listened.
#[cfg(target_os = "macos")]
fn holding(socket: &Path, look: &Path) -> Result<Vec<u32>, String> {
    use std::os::unix::fs::MetadataExt as _;
    let file = |path: &Path| std::fs::symlink_metadata(path).map(|m| (m.dev(), m.ino()));
    let wanted = match file(socket) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        wanted => wanted.map_err(|e| unlooked(&e))?,
    };
    // SAFETY: getuid only reads this process's user.
    let me = unsafe { libc::getuid() }.to_string();
    let listed = std::process::Command::new(look)
        .args(["-w", "-n", "-P", "-a", "-U", "-u", &me, "-F", "pn"])
        .stdin(std::process::Stdio::null())
        .output()
        .map_err(|e| unlooked(&e))?;
    // One that failed may have listed a part, whose one holder isn't known to be the only one
    // (codex-review on #285). All well, it exits 0, held or not: 500 times of 500 here. A user
    // always has some socket open, so an empty list says nothing either.
    if !listed.status.success() || listed.stdout.is_empty() {
        return Err(unlooked(&"the system's list of sockets couldn't be read"));
    }
    let mut found = Vec::new();
    let mut pid = None;
    for line in String::from_utf8_lossy(&listed.stdout).lines() {
        if let Some(number) = line.strip_prefix('p') {
            pid = number.parse().ok();
        } else if let (Some(name), Some(pid)) = (line.strip_prefix('n'), pid) {
            let name = Path::new(name);
            let same = name == socket
                || name.is_absolute() && file(name).is_ok_and(|other| other == wanted);
            if same && !found.contains(&pid) {
                found.push(pid);
            }
        }
    }
    Ok(found)
}

/// The processes holding the listening socket at `socket`: its inode, from the system's list
/// of sockets, then the processes of this user's with a descriptor on it.
#[cfg(target_os = "linux")]
fn holding(socket: &Path, look: &Path) -> Result<Vec<u32>, String> {
    let sockets = std::fs::read_to_string(look).map_err(|e| unlooked(&e))?;
    let inode = match listening(&sockets, socket)[..] {
        [] => return Ok(Vec::new()),
        [ref inode] => inode.clone(),
        _ => return Err("more than one socket listens at its path".into()),
    };
    let want = format!("socket:[{inode}]");
    let mut found = Vec::new();
    for process in std::fs::read_dir("/proc").into_iter().flatten().flatten() {
        let Some(pid) = process.file_name().to_str().and_then(|n| n.parse().ok()) else {
            continue;
        };
        let fds = std::fs::read_dir(process.path().join("fd"));
        let holds = fds.into_iter().flatten().flatten().any(|fd| {
            std::fs::read_link(fd.path()).is_ok_and(|to| to.as_os_str() == want.as_str())
        });
        if holds {
            found.push(pid);
        }
    }
    Ok(found)
}

#[cfg(all(unix, not(any(target_os = "linux", target_os = "macos"))))]
fn holding(_socket: &Path, _look: &Path) -> Result<Vec<u32>, String> {
    Ok(Vec::new())
}

/// The inodes of the listening stream sockets bound at `socket`, from the system's list of
/// sockets (`/proc/net/unix`): `Num RefCount Protocol Flags Type St Inode Path`, the path last
/// and free to hold spaces. A connection accepted from it shows the same path, and isn't one.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn listening(list: &str, socket: &Path) -> Vec<String> {
    /// `__SO_ACCEPTCON`: the socket listens.
    const ACCEPTS: u32 = 1 << 16;
    /// `SOCK_STREAM`.
    const STREAM: &str = "0001";
    let mut found = Vec::new();
    for line in list.lines().skip(1) {
        // Seven fields, the inode padded with spaces, then one space and the path as bound.
        let mut rest = line;
        let mut fields = Vec::with_capacity(7);
        for _ in 0..7 {
            rest = rest.trim_start();
            let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
            fields.push(&rest[..end]);
            rest = &rest[end..];
        }
        let path = rest.strip_prefix(' ').unwrap_or(rest);
        let [_, _, _, flags, kind, _, inode] = fields[..] else {
            continue;
        };
        let listens = u32::from_str_radix(flags, 16).is_ok_and(|f| f & ACCEPTS != 0);
        if listens && kind == STREAM && !path.is_empty() && Path::new(path) == socket {
            found.push(inode.to_string());
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::server::Ending;
    use std::cell::RefCell;

    /// A step-down that isn't taken.
    fn not() -> Ending {
        Ending::NotTaken
    }
    use std::collections::HashMap;

    /// A process table that records signals rather than sending them. `on_signal` changes the
    /// table as a signal arrives, as a process that ends or is replaced does.
    #[derive(Default)]
    struct Fake {
        table: RefCell<HashMap<u32, Ident>>,
        sent: RefCell<Vec<(u32, i32)>>,
        on_signal: RefCell<Vec<(i32, Option<Ident>)>>,
        /// Processes that run but can't be looked at.
        unseen: RefCell<std::collections::HashSet<u32>>,
    }

    impl Fake {
        fn with(processes: &[Ident]) -> Self {
            let fake = Self::default();
            for p in processes {
                fake.table.borrow_mut().insert(p.pid, p.clone());
            }
            fake
        }

        /// As `signal` arrives, process `pid` becomes `then`: None ends it.
        fn when(&self, signal: i32, then: Option<Ident>) {
            self.on_signal.borrow_mut().push((signal, then));
        }
    }

    impl Processes for Fake {
        fn ident(&self, pid: u32) -> Option<Ident> {
            self.table.borrow().get(&pid).cloned()
        }

        fn signal(&self, target: &Ident, signal: i32) -> bool {
            if self.ident(target.pid).as_ref() != Some(target) {
                return false;
            }
            self.sent.borrow_mut().push((target.pid, signal));
            let change = self
                .on_signal
                .borrow()
                .iter()
                .find(|(on, _)| *on == signal)
                .map(|(_, then)| then.clone());
            match change {
                Some(Some(then)) => {
                    self.table.borrow_mut().insert(target.pid, then);
                }
                Some(None) => {
                    self.table.borrow_mut().remove(&target.pid);
                }
                None => {}
            }
            true
        }

        fn pause(&self, _wait: Duration) {}

        fn me(&self) -> u32 {
            501
        }

        fn alive(&self, pid: u32) -> Option<bool> {
            Some(self.table.borrow().contains_key(&pid) || self.unseen.borrow().contains(&pid))
        }
    }

    fn cellix(pid: u32, started: u64) -> Ident {
        Ident {
            pid,
            uid: 501,
            program: PathBuf::from("/opt/homebrew/bin/cellix"),
            started,
        }
    }

    /// The server's socket is held by process A, and what answered the facts request names B,
    /// as another workspace's Cellix: neither is the one to end, and nothing is signalled.
    #[test]
    fn a_server_that_names_another_process_than_its_socket_holder_is_left_alone() {
        let a = cellix(100, 1);
        let b = cellix(200, 1);
        let fake = Fake::with(&[a.clone(), b.clone()]);
        let refused = bound(Some(a.clone()), Some(b.pid)).unwrap_err();
        assert!(
            refused.contains("process 200") && refused.contains("process 100"),
            "{refused}"
        );
        assert!(fake.sent.borrow().is_empty());
        assert_eq!(bound(Some(a.clone()), Some(a.pid)), Ok(Some(a.clone())));
        assert_eq!(bound(Some(a.clone()), None), Ok(Some(a)));
        assert_eq!(bound(None, Some(b.pid)), Ok(None));
    }

    /// A server that can't be looked at any more is never taken for ended: a signal that couldn't
    /// be sent, then a look that couldn't say, read as its having ended, and its edits as lost
    /// (restart review, 5).
    #[test]
    fn a_server_that_cant_be_looked_at_is_never_taken_for_ended() {
        let hung = cellix(100, 1);
        let fake = Fake::with(std::slice::from_ref(&hung));
        fake.table.borrow_mut().remove(&100);
        fake.unseen.borrow_mut().insert(100);
        let went = end(&fake, &hung, || Ok(()));
        assert!(went.is_err(), "{went:?}");
        assert!(fake.sent.borrow().is_empty());
        let went = end_confirmed(
            &fake,
            &hung,
            || Ok(Some(100)),
            || false,
            not,
            Duration::ZERO,
        );
        assert!(went.is_err(), "{went:?}");
    }

    /// Replaced while the question was open, by a process that took its number: nothing is
    /// signalled.
    #[test]
    fn a_server_replaced_while_asking_is_not_signalled() {
        let asked = cellix(100, 1);
        let fake = Fake::with(&[cellix(100, 2)]);
        let went = end_confirmed(&fake, &asked, || Ok(None), || false, not, Duration::ZERO);
        assert_eq!(went, Ok(Went::Gone));
        assert!(fake.sent.borrow().is_empty());
    }

    /// Asked to end, it went, and another process took its number before the kill: that one
    /// gets nothing.
    #[test]
    fn a_number_taken_between_term_and_kill_gets_no_kill() {
        let hung = cellix(100, 1);
        let fake = Fake::with(std::slice::from_ref(&hung));
        fake.when(libc::SIGTERM, Some(cellix(100, 2)));
        assert_eq!(
            end_confirmed(
                &fake,
                &hung,
                || Ok(Some(100)),
                || false,
                not,
                Duration::ZERO
            ),
            Ok(Went::Ended)
        );
        assert_eq!(*fake.sent.borrow(), [(100, libc::SIGTERM)]);
    }

    /// One that takes no notice of SIGTERM is made to end with SIGKILL, still that process.
    #[test]
    fn one_that_takes_no_notice_of_term_is_killed() {
        let hung = cellix(100, 1);
        let fake = Fake::with(std::slice::from_ref(&hung));
        fake.when(libc::SIGKILL, None);
        assert_eq!(
            end_confirmed(
                &fake,
                &hung,
                || Ok(Some(100)),
                || false,
                not,
                Duration::ZERO
            ),
            Ok(Went::Ended)
        );
        assert_eq!(
            *fake.sent.borrow(),
            [(100, libc::SIGTERM), (100, libc::SIGKILL)]
        );
    }

    /// It answered again while the question was open: it's asked to step down, writing what it
    /// hadn't saved, and not signalled.
    #[test]
    fn a_server_that_answers_again_steps_down_and_is_not_signalled() {
        let hung = cellix(100, 1);
        let fake = Fake::with(std::slice::from_ref(&hung));
        let step_down = || {
            fake.table.borrow_mut().remove(&100);
            crate::server::Ending::Gone
        };
        assert_eq!(
            end_confirmed(
                &fake,
                &hung,
                || Ok(Some(100)),
                || true,
                step_down,
                Duration::from_secs(10)
            ),
            Ok(Went::SteppedDown)
        );
        assert!(fake.sent.borrow().is_empty());
    }

    /// One that answers again and says why it stays isn't ended by force: what it couldn't
    /// keep would be lost (Codex's recheck of #107, 14).
    #[test]
    fn a_server_that_answers_and_stays_is_not_ended() {
        let hung = cellix(100, 1);
        let fake = Fake::with(std::slice::from_ref(&hung));
        let step_down = || crate::server::Ending::Stays {
            changed: false,
            why: "its unsaved edits couldn't be kept on disk".into(),
        };
        let went = end_confirmed(
            &fake,
            &hung,
            || Ok(Some(100)),
            || true,
            step_down,
            Duration::from_secs(10),
        );
        assert!(went.is_err_and(|why| why.contains("couldn't be kept")));
        assert!(fake.sent.borrow().is_empty(), "nothing signalled");
    }

    /// The socket was bound again by server B while the question was open, A still hung: B
    /// isn't asked to step down, and A isn't signalled (batch 3 review, 3.5).
    #[test]
    fn a_socket_bound_again_while_asking_leaves_both_servers_alone() {
        let hung = cellix(100, 1);
        let fake = Fake::with(&[hung.clone(), cellix(200, 1)]);
        let asked = std::cell::Cell::new(0);
        let step_down = || {
            asked.set(asked.get() + 1);
            Ending::Gone
        };
        let went = end_confirmed(
            &fake,
            &hung,
            || Ok(Some(200)),
            || true,
            step_down,
            Duration::ZERO,
        );
        assert!(went.unwrap_err().contains("another process listens"));
        assert_eq!(asked.get(), 0, "B was asked to step down");
        assert!(fake.sent.borrow().is_empty(), "A was signalled");
        // Bound again between the look and the step-down: the step-down's own connection
        // says so, and A still isn't signalled.
        let went = end_confirmed(
            &fake,
            &hung,
            || Ok(Some(100)),
            || true,
            || Ending::Elsewhere,
            Duration::ZERO,
        );
        assert!(went.unwrap_err().contains("another process listens"));
        assert!(fake.sent.borrow().is_empty(), "A was signalled");
    }

    /// Only this user's Cellix is ended as a folder's server.
    #[test]
    fn only_this_users_cellix_is_ended() {
        assert_eq!(not_ours(&cellix(100, 1), 501), None);
        assert!(
            not_ours(&cellix(100, 1), 502)
                .unwrap()
                .contains("another user's")
        );
        let other = Ident {
            program: PathBuf::from("/usr/bin/python3"),
            ..cellix(100, 1)
        };
        assert!(not_ours(&other, 501).unwrap().contains("not Cellix"));
        let upgraded = Ident {
            program: PathBuf::from("/home/u/.cargo/bin/cellix (deleted)"),
            ..cellix(100, 1)
        };
        assert_eq!(not_ours(&upgraded, 501), None);
    }

    /// The socket's listener among the system's list: not a connection accepted from it, which
    /// shows the same path, in either order; its path whole, spaces and all; and every listener
    /// at the path, so the caller can refuse more than one.
    #[test]
    fn the_listener_is_the_listening_stream_socket_at_its_path() {
        let path = Path::new("/tmp/cellix-501/my work.sock");
        let head = "Num       RefCount Protocol Flags    Type St Inode Path\n";
        let connected = "0000000000000000: 00000003 00000000 00000000 0001 03 51234 /tmp/cellix-501/my work.sock\n";
        let listening_line = "0000000000000000: 00000002 00000000 00010000 0001 01 51200 /tmp/cellix-501/my work.sock\n";
        let datagram = "0000000000000000: 00000002 00000000 00010000 0002 01 51300 /tmp/cellix-501/my work.sock\n";
        let other = "0000000000000000: 00000002 00000000 00010000 0001 01 51400 /tmp/cellix-501/my work.sock.old\n";
        for list in [
            format!("{head}{connected}{listening_line}{datagram}{other}"),
            format!("{head}{other}{datagram}{listening_line}{connected}"),
        ] {
            assert_eq!(listening(&list, path), ["51200"], "{list}");
        }
        let second = "0000000000000000: 00000002 00000000 00010000 0001 01  9999 /tmp/cellix-501/my work.sock\n";
        let list = format!("{head}{listening_line}{connected}{second}");
        assert_eq!(listening(&list, path), ["51200", "9999"]);
        let unbound = "0000000000000000: 00000002 00000000 00010000 0001 01 51500\n";
        assert!(listening(&format!("{head}{unbound}"), path).is_empty());
    }

    /// A second look at its socket that can't tell who listens, as two listening sockets after
    /// a rebind with a full backlog can't, signals nothing; nor does one that finds none.
    #[test]
    fn a_look_that_cant_tell_who_listens_signals_nothing() {
        let hung = cellix(100, 1);
        let fake = Fake::with(std::slice::from_ref(&hung));
        let looks = std::cell::Cell::new(0);
        let listening = || {
            looks.set(looks.get() + 1);
            if looks.get() == 1 {
                Ok(Some(100))
            } else {
                Err("two processes hold its socket".to_string())
            }
        };
        // Answering again, it's asked to step down first; then the look before the term.
        let went = end_confirmed(&fake, &hung, listening, || true, not, Duration::ZERO);
        assert!(went.unwrap_err().contains("two processes"));
        assert!(fake.sent.borrow().is_empty(), "{:?}", fake.sent.borrow());
        let went = end_confirmed(&fake, &hung, || Ok(None), || false, not, Duration::ZERO);
        assert!(went.unwrap_err().contains("nothing listens"));
        assert!(fake.sent.borrow().is_empty());
    }

    /// Its socket bound again by another server during the grace the term gives: no kill.
    #[test]
    fn a_socket_bound_again_during_the_terms_grace_gets_no_kill() {
        let hung = cellix(100, 1);
        let fake = Fake::with(&[hung.clone(), cellix(200, 1)]);
        let listening = || {
            if fake.sent.borrow().is_empty() {
                Ok(Some(100))
            } else {
                Ok(Some(200))
            }
        };
        let went = end_confirmed(&fake, &hung, listening, || false, not, Duration::ZERO);
        assert!(went.unwrap_err().contains("another process listens"));
        assert_eq!(*fake.sent.borrow(), [(100, libc::SIGTERM)]);
    }

    /// Without its listener known for certain, a restart acts on nothing: an answering server
    /// isn't asked to step down by whatever answers, which could be another.
    #[test]
    fn a_restart_acts_only_on_a_listener_known_for_certain() {
        let a = cellix(100, 1);
        assert_eq!(
            target_of(Err("two processes hold its socket".into()), true, None),
            Err(TargetError::Unknown("two processes hold its socket".into()))
        );
        assert!(matches!(
            target_of(Ok(None), true, Some(100)),
            Err(TargetError::Unknown(_))
        ));
        assert_eq!(
            target_of(Ok(None), false, None),
            Err(TargetError::NotRunning)
        );
        assert!(matches!(
            target_of(Ok(Some(a.clone())), true, Some(200)),
            Err(TargetError::Unknown(_))
        ));
        assert_eq!(
            target_of(Ok(Some(a.clone())), true, Some(100)),
            Ok(a.clone())
        );
        assert_eq!(target_of(Ok(Some(a.clone())), false, None), Ok(a));
    }
}
