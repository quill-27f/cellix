//! Signals that reach only what a test still owns. A process's number is its own only until
//! it's reaped: after that, on a machine shared with the person's own programs, it may be one
//! of theirs, so nothing here signals a number the test has already waited for or can't vouch
//! for (codex-106's reading of int-040 d605e3ca).
#![allow(dead_code)]

/// Sends `signal` to a child the test started, only while `try_wait` says, just then, that it
/// runs and hasn't been reaped: exactly `Ok(None)`. Never on `Some`, its number free once
/// reaped, nor on `Err`, where what it is can't be told. Says whether it was sent.
/// portable-pty's own `kill` sends a hang-up to the number before it asks, so it's never used.
pub fn to_child(child: &mut (dyn portable_pty::Child + Send + Sync), signal: i32) -> bool {
    if !matches!(child.try_wait(), Ok(None)) {
        return false;
    }
    let Some(pid) = child.process_id() else {
        return false;
    };
    // SAFETY: a child this test started and no one has reaped, as just asked; only its owner
    // waits on it, so its number is still its own.
    unsafe { libc::kill(pid as i32, signal) == 0 }
}

/// Ends a child the test started, as portable-pty's `kill` meant to: a hang-up, a short while
/// to go by itself, then a kill, and reaps it once it has gone. Each signal goes through
/// `to_child`, so one already ended or reaped gets none.
pub fn end_child(child: &mut (dyn portable_pty::Child + Send + Sync)) {
    if !to_child(child, libc::SIGHUP) {
        return;
    }
    for _ in 0..5 {
        std::thread::sleep(std::time::Duration::from_millis(50));
        if !matches!(child.try_wait(), Ok(None)) {
            return;
        }
    }
    if to_child(child, libc::SIGKILL) {
        // Not waited on for good: one killed while its terminal holds output nobody reads
        // can't finish going until that terminal closes, which its owner does next. Left so,
        // it's never signalled again.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
        while matches!(child.try_wait(), Ok(None)) && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    }
}

/// What `waitpid` says of a child started by `fork`, asked without waiting.
#[derive(Debug)]
pub enum Forked {
    /// Running, and not reaped: its number is still its own.
    Running,
    /// It ended, and is reaped now, with this status.
    Ended(i32),
    /// `waitpid` couldn't say (`ECHILD` or another error): it may not be the test's.
    Unknown(std::io::Error),
}

/// Asks `waitpid` once, without waiting, what has become of a forked child, asking again
/// when a signal interrupts it.
pub fn forked(pid: i32) -> Forked {
    loop {
        let mut status = 0;
        // SAFETY: waits only on that child, and not for long.
        let got = unsafe { libc::waitpid(pid, &mut status, libc::WNOHANG) };
        if got == 0 {
            return Forked::Running;
        }
        if got == pid {
            return Forked::Ended(status);
        }
        let error = std::io::Error::last_os_error();
        if error.raw_os_error() != Some(libc::EINTR) {
            return Forked::Unknown(error);
        }
    }
}

/// Sends `signal` to a forked child only while `waitpid` says, just then, that it runs
/// unreaped. Gives what it said: the signal went only with `Running`.
pub fn to_forked(pid: i32, signal: i32) -> Forked {
    let now = forked(pid);
    if matches!(now, Forked::Running) {
        // SAFETY: the test's own child, running and unreaped as just asked; only the test
        // reaps it.
        unsafe { libc::kill(pid, signal) };
    }
    now
}

/// Kills a forked child that still runs, and reaps it.
pub fn end_forked(pid: i32) {
    if matches!(to_forked(pid, libc::SIGKILL), Forked::Running) {
        // SAFETY: waits only on that child, again where a signal interrupts it.
        while unsafe { libc::waitpid(pid, std::ptr::null_mut(), 0) } == -1
            && std::io::Error::last_os_error().raw_os_error() == Some(libc::EINTR)
        {}
    }
}

/// When a process started and what it runs, as `ps` says them, in C and UTC so that asking
/// twice gives the same line; nothing where it's gone or can't be read (claude-life's).
pub fn started(pid: u32) -> Option<String> {
    let out = std::process::Command::new("ps")
        // Each line whole: without -ww, ps cuts a command to 79 columns where it writes to a
        // pipe.
        .args(["-ww", "-o", "lstart=,command=", "-p", &pid.to_string()])
        .env("LC_ALL", "C")
        .env("TZ", "UTC")
        .output()
        .ok()?;
    let line = String::from_utf8(out.stdout).ok()?.trim().to_string();
    (out.status.success() && !line.is_empty()).then_some(line)
}

/// A process the test made but didn't start as its own child (a server, a host, an agent's
/// program), so it can't be reaped or asked with `try_wait`: kept with when it started and
/// what it runs, taken while the test knows it's its own, and signalled only while it's
/// still that one.
#[derive(Clone, Debug)]
pub struct Kept {
    pub pid: u32,
    started: String,
}

impl Kept {
    /// Kept now, while the test knows `pid` is its own. What it runs must name `runs`, or
    /// the test fails rather than keep another's.
    pub fn new(pid: u32, runs: &str) -> Self {
        let started = started(pid).unwrap_or_else(|| panic!("process {pid} isn't there"));
        assert!(
            started.contains(runs),
            "process {pid} isn't the one: {started}"
        );
        Self { pid, started }
    }

    /// Sends `signal` only if the process is still the one kept: started when it was, running
    /// the same, as asked immediately before. Nothing goes if either differs or can't be
    /// read. Says whether it went. Between `ps`'s answer and the signal is a gap of
    /// moments in which it could end and its number be taken again: accepted, as no signal
    /// sent by number can close it.
    pub fn signal(&self, signal: i32) -> bool {
        Self::signal_all(&[self], signal)[0]
    }

    /// Sends `signal` to each of `all` still the one kept, all asked first and then signalled
    /// back to back, so that the moments `ps` takes come before them all rather than between:
    /// where one's end sets another moving, as a host tidies up once its program ends, they
    /// still go as one. Says, for each, whether it went.
    pub fn signal_all(all: &[&Kept], signal: i32) -> Vec<bool> {
        let still: Vec<bool> = (all.iter())
            .map(|kept| started(kept.pid).as_deref() == Some(kept.started.as_str()))
            .collect();
        (all.iter().zip(still))
            // SAFETY: each the process kept, as `ps` said just now.
            .map(|(kept, still)| still && unsafe { libc::kill(kept.pid as i32, signal) == 0 })
            .collect()
    }
}
