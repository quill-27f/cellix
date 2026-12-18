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

/// Whether `target` is gone within `wait`: no process has its number, or another one does.
pub(super) fn gone_within(procs: &impl Processes, target: &Ident, wait: Duration) -> bool {
    const STEP: Duration = Duration::from_millis(50);
    let steps = (wait.as_millis() / STEP.as_millis()).max(1);
    for _ in 0..steps {
        if procs.ident(target.pid).as_ref() != Some(target) {
            return true;
        }
        procs.pause(STEP);
    }
    procs.ident(target.pid).as_ref() != Some(target)
}

/// Ends `target`: asked to with SIGTERM, then made to with SIGKILL, each sent only while it's
/// still that process. Says whether it's gone.
pub(super) fn end(procs: &impl Processes, target: &Ident) -> bool {
    for signal in [libc::SIGTERM, libc::SIGKILL] {
        if !procs.signal(target, signal) {
            // Gone already, or another process has its number now: nothing more is sent.
            return procs.ident(target.pid).as_ref() != Some(target);
        }
        if gone_within(procs, target, Duration::from_secs(5)) {
            return true;
        }
    }
    false
}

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
/// not if it's gone or another process has its number, and gracefully if it answers again.
pub(super) fn end_confirmed(
    procs: &impl Processes,
    target: &Ident,
    answers: impl Fn() -> bool,
    step_down: impl Fn() -> bool,
    step_wait: Duration,
) -> Result<Went, String> {
    // The question can stay open for long: it's looked at again first.
    if procs.ident(target.pid).as_ref() != Some(target) {
        return Ok(Went::Gone);
    }
    if answers() && step_down() && gone_within(procs, target, step_wait) {
        return Ok(Went::SteppedDown);
    }
    if end(procs, target) {
        Ok(Went::Ended)
    } else {
        Err(format!("process {} didn't end", target.pid))
    }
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
    let pid = match cellix_agent::route::listener_pid(folder, wait) {
        Ok(pid) => pid,
        Err(e) if e.kind() == ErrorKind::NotFound => None,
        Err(e) => {
            let socket = cellix_agent::socket_path(folder);
            match holding(&socket)?[..] {
                [pid] => Some(pid),
                [] if e.kind() == ErrorKind::TimedOut => return Err(e.to_string()),
                // Refused, with nothing holding it: a socket left from a server that ended.
                [] => None,
                _ => return Err("more than one process holds its socket".into()),
            }
        }
    };
    Ok(pid.and_then(|pid| procs.ident(pid)))
}

/// The processes holding the Unix socket at `socket` open: what listens on it.
#[cfg(target_os = "macos")]
fn holding(socket: &Path) -> Result<Vec<u32>, String> {
    let listed = std::process::Command::new("/usr/sbin/lsof")
        .arg("-t")
        .arg(socket)
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .output();
    Ok(listed
        .map(|out| {
            String::from_utf8_lossy(&out.stdout)
                .lines()
                .filter_map(|l| l.trim().parse().ok())
                .collect()
        })
        .unwrap_or_default())
}

/// The processes holding the listening socket at `socket`: its inode, from the system's list
/// of sockets, then the processes of this user's with a descriptor on it.
#[cfg(target_os = "linux")]
fn holding(socket: &Path) -> Result<Vec<u32>, String> {
    let Ok(sockets) = std::fs::read_to_string("/proc/net/unix") else {
        return Ok(Vec::new());
    };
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
fn holding(_socket: &Path) -> Result<Vec<u32>, String> {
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
    use std::cell::RefCell;
    use std::collections::HashMap;

    /// A process table that records signals rather than sending them. `on_signal` changes the
    /// table as a signal arrives, as a process that ends or is replaced does.
    #[derive(Default)]
    struct Fake {
        table: RefCell<HashMap<u32, Ident>>,
        sent: RefCell<Vec<(u32, i32)>>,
        on_signal: RefCell<Vec<(i32, Option<Ident>)>>,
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

    /// Replaced while the question was open, by a process that took its number: nothing is
    /// signalled.
    #[test]
    fn a_server_replaced_while_asking_is_not_signalled() {
        let asked = cellix(100, 1);
        let fake = Fake::with(&[cellix(100, 2)]);
        let went = end_confirmed(&fake, &asked, || false, || false, Duration::ZERO);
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
            end_confirmed(&fake, &hung, || false, || false, Duration::ZERO),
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
            end_confirmed(&fake, &hung, || false, || false, Duration::ZERO),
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
            true
        };
        assert_eq!(
            end_confirmed(&fake, &hung, || true, step_down, Duration::from_secs(10)),
            Ok(Went::SteppedDown)
        );
        assert!(fake.sent.borrow().is_empty());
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
}
