//! The checkpoint a prompt's hook takes, in a process of its own that the hook starts: `ask` is
//! the hook's end and `serve` that process's.
//!
//! A checkpoint is of the tree before the agent begins, and the agent begins as its hook comes
//! back. So one that isn't done by then is never made: made late, it held the agent's own first
//! changes as if they had been there before, and Undo left them in (#398). Both go by one moment
//! on the machine's clock, which the hook sets as it begins. The process looks at it before each
//! git it starts, so one that was started late, or was stopped and carried on, makes nothing. It
//! needs its hook too: the hook holds the pipe it was asked through, and once that's closed the
//! hook is gone.
//!
//! It isn't the hook that takes the checkpoint, as the git has to be ended when the time is up,
//! with a moment to clear its lock away, and somebody has to stay for that.

use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::{RecvTimeoutError, Sender, channel};
use std::time::Duration;

use cellix_review::{Saved, Stop, Turn};
use serde::{Deserialize, Serialize};

/// What starts `serve`: no label a person or a prompt can give `cellix checkpoint`.
pub const SERVE: &str = "--checkpoint-for-hook";
/// How long a checkpoint may take, from when the hook began. An agent gives a hook a fixed time,
/// 10 s for some, and drops what it says after that, comments included.
const MOST: Duration = Duration::from_secs(3);
/// How long the hook then waits to hear what came of it, as its git is ended.
const ENDING: Duration = Duration::from_secs(2);

/// What's asked. The project is the folder the process is started in, since a path that isn't
/// text can't be written here.
#[derive(Serialize, Deserialize)]
struct Asked {
    label: String,
    /// The moment it's too late, in milliseconds of `clock`.
    until: u64,
}

/// What the process says, a line for each.
#[derive(Serialize, Deserialize)]
enum Told {
    /// Git is about to name this one. Unheard of after that, it may be there.
    Naming(Turn),
    Saved(Turn),
    Unsure(Turn),
    None,
}

/// The time on a clock every process here reads alike and nobody sets.
#[cfg(unix)]
pub fn clock() -> Duration {
    // SAFETY: a zeroed timespec is valid for clock_gettime to fill.
    let mut now: libc::timespec = unsafe { std::mem::zeroed() };
    // SAFETY: `now` outlives the call, and every Unix here has this clock.
    unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut now) };
    Duration::new(now.tv_sec as u64, now.tv_nsec as u32)
}

/// The day's time there: std has no clock that two processes can compare.
#[cfg(not(unix))]
pub fn clock() -> Duration {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
}

fn millis(moment: Duration) -> u64 {
    u64::try_from(moment.as_millis()).unwrap_or(u64::MAX)
}

/// Takes a checkpoint of `root` for a hook that began at `began`, by `clock`. It's back within
/// `MOST` and `ENDING` of that, whatever hangs. What it doesn't say was saved isn't made later.
pub(crate) fn ask(root: &Path, label: &str, began: Duration) -> Saved {
    let until = began + MOST;
    // This crate's own tests aren't a program that could be started for it.
    #[cfg(test)]
    if !cfg!(doctest) {
        return cellix_review::checkpoint_told(root, label, |_| ());
    }
    // Whatever it's called: a copy under another name took it here, with no limit (codex-review).
    let Ok(exe) = std::env::current_exe() else {
        return Saved::No;
    };
    let asked = Asked {
        label: label.to_string(),
        until: millis(until),
    };
    let (tell, told) = channel();
    let root = root.to_path_buf();
    // Starting it is waited for no longer than the rest: a program can hang there too.
    let started = std::thread::Builder::new()
        .name("checkpoint".into())
        .spawn(move || relay(&exe, &root, &asked, &tell));
    if started.is_err() {
        return Saved::No;
    }
    let mut naming = None;
    loop {
        let left = (until + ENDING).saturating_sub(clock());
        match told.recv_timeout(left) {
            Ok(Told::Naming(turn)) => naming = Some(turn),
            Ok(Told::Saved(turn)) => return Saved::Yes(turn),
            Ok(Told::Unsure(turn)) => return Saved::Unsure(turn),
            Ok(Told::None) => return Saved::No,
            Err(RecvTimeoutError::Timeout | RecvTimeoutError::Disconnected) => {
                return naming.map_or(Saved::No, Saved::Unsure);
            }
        }
    }
}

/// Starts the process, asks it, and passes on what it says. The pipe it's asked through stays
/// open as long as this does, which is till it's done or the hook is gone.
fn relay(exe: &Path, root: &Path, asked: &Asked, tell: &Sender<Told>) {
    let mut command = Command::new(exe);
    command
        .arg(SERVE)
        .current_dir(root)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    // Its own group, so it isn't ended with the hook that started it: it ends its git first.
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    let Ok(mut child) = command.spawn() else {
        return;
    };
    let (asking, said) = (child.stdin.take(), child.stdout.take());
    if let (Some(mut asking), Some(said)) = (asking, said)
        && let Ok(mut line) = serde_json::to_string(asked)
    {
        line.push('\n');
        if asking.write_all(line.as_bytes()).is_ok() {
            for line in std::io::BufReader::new(said).lines().map_while(Result::ok) {
                let Ok(word) = serde_json::from_str(&line) else {
                    break;
                };
                if tell.send(word).is_err() {
                    break;
                }
            }
        }
        drop(asking);
    }
    let _ = child.wait();
}

/// `cellix --checkpoint-for-hook`: takes the checkpoint a hook asks for on standard input, and
/// says on standard output what came of it. `root` finds the project, once it's known that
/// there's time.
pub fn serve(root: impl FnOnce() -> Option<PathBuf>) {
    let mut line = String::new();
    if std::io::stdin().read_line(&mut line).is_err() {
        return;
    }
    let Ok(asked) = serde_json::from_str::<Asked>(&line) else {
        return;
    };
    let gone = hook_gone();
    // Which of the two it was: for a hook that's gone nothing more is done.
    let late = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let ran_out = late.clone();
    let stop = Stop::when(move || {
        // Asked first: a hook that's gone by its last moment waits for no next prompt either.
        if gone() {
            return true;
        }
        let over = millis(clock()) >= asked.until;
        if over {
            late.store(true, std::sync::atomic::Ordering::SeqCst);
        }
        over
    });
    let root = root();
    let saved = stop.over(|| {
        root.as_ref().map_or(Saved::No, |root| {
            cellix_review::checkpoint_told(root, &asked.label, |turn| {
                say(&Told::Naming(turn.clone()));
            })
        })
    });
    // One that's gone by now, as while git was being ended, waits for no next prompt either.
    let none = saved == Saved::No && !hook_gone()();
    let heard = say(&match saved {
        Saved::Yes(turn) => Told::Saved(turn),
        Saved::Unsure(turn) => Told::Unsure(turn),
        Saved::No => Told::None,
    });
    // The agent works by now. What's read here is for its next prompt.
    if none
        && heard
        && ran_out.load(std::sync::atomic::Ordering::SeqCst)
        && let Some(root) = root
    {
        cellix_review::fill_cache(&root);
    }
}

/// Says it to the hook, and whether it could be said: one that's gone hears nothing.
fn say(told: &Told) -> bool {
    let Ok(line) = serde_json::to_string(told) else {
        return false;
    };
    let mut out = std::io::stdout().lock();
    writeln!(out, "{line}").and_then(|()| out.flush()).is_ok()
}

/// Looks whether the hook still holds the pipe. It says nothing more there after it has asked, so
/// anything to read is its end. The look is made where it's asked for and not on a thread of its
/// own, which might not have run yet when a process that was stopped carries on.
#[cfg(unix)]
fn hook_gone() -> impl Fn() -> bool + Send + Sync + 'static {
    || {
        let mut pipe = libc::pollfd {
            fd: libc::STDIN_FILENO,
            events: libc::POLLIN,
            revents: 0,
        };
        // SAFETY: one pollfd, which outlives the call; with no time to wait it only looks.
        let ready = unsafe { libc::poll(&mut pipe, 1, 0) };
        ready > 0 && pipe.revents != 0
    }
}

#[cfg(not(unix))]
fn hook_gone() -> impl Fn() -> bool + Send + Sync + 'static {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    let gone = Arc::new(AtomicBool::new(false));
    let seen = gone.clone();
    std::thread::spawn(move || {
        let _ = std::io::stdin().read_line(&mut String::new());
        seen.store(true, Ordering::SeqCst);
    });
    move || gone.load(Ordering::SeqCst)
}
