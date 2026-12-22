//! A git this process started never outlives what asked for it: a history read past its time
//! is ended, and `end_helpers`, as a server stops, ends every one still running and starts no
//! more. Desktop's `Served` test found a `git log --follow` running 30 s after its server
//! said it had stopped (claude-2, 0.39). Alone in its binary, as it changes PATH and ends
//! every git the process runs.

#![cfg(unix)]

use std::path::Path;
use std::time::{Duration, Instant};

/// The pids the stand-in git wrote, one per run.
fn pids(file: &Path) -> Vec<i32> {
    (std::fs::read_to_string(file).unwrap_or_default().lines())
        .filter_map(|line| line.trim().parse().ok())
        .collect()
}

fn alive(pid: i32) -> bool {
    // SAFETY: signal 0 only asks whether the process is there.
    unsafe { libc::kill(pid, 0) == 0 }
}

/// Waits up to `most` for `until`.
fn within(most: Duration, until: impl Fn() -> bool) -> bool {
    let deadline = Instant::now() + most;
    while Instant::now() < deadline {
        if until() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    until()
}

#[test]
fn a_git_never_outlives_what_asked_for_it() {
    let fake = tempfile::tempdir().unwrap();
    let root = tempfile::tempdir().unwrap();
    let file = fake.path().join("pids");
    let git = fake.path().join("git");
    // A git that hangs, as one on a loaded machine with a long history did: it says its pid
    // and sleeps in a child, as git's own helpers would run, so its group must go too.
    std::fs::write(
        &git,
        "#!/bin/sh\n[ \"$1\" = first ] && exit\necho $$ >> \"$CELLIX_TEST_GIT_PIDS\"\nsleep 30\n",
    )
    .unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&git, std::fs::Permissions::from_mode(0o755)).unwrap();
    // Run once before it's timed: macOS looks a new program over at its first start, which took
    // longer than the second the read below has, and the stand-in never said its pid.
    let first = std::process::Command::new(&git).arg("first").status();
    assert!(first.unwrap().success());
    let path = std::env::var_os("PATH").unwrap_or_default();
    let mut paths = vec![fake.path().to_path_buf()];
    paths.extend(std::env::split_paths(&path));
    // SAFETY: the only test in this binary, before it starts a thread.
    unsafe {
        std::env::set_var("PATH", std::env::join_paths(paths).unwrap());
        std::env::set_var("CELLIX_TEST_GIT_PIDS", &file);
    }

    // A history read past its time is ended, its git with it.
    let began = Instant::now();
    let read = cellix_review::file_history_within(
        root.path(),
        Path::new("a.txt"),
        10,
        Duration::from_secs(1),
    );
    assert!(read.is_empty());
    assert!(
        began.elapsed() < Duration::from_secs(5),
        "{:?}",
        began.elapsed()
    );
    let first = pids(&file);
    assert_eq!(first.len(), 1, "{first:?}");
    assert!(
        within(Duration::from_secs(2), || !alive(first[0])),
        "the slow git still runs"
    );

    // One still running as the server stops is ended, and the read returns at once.
    let reading = {
        let root = root.path().to_path_buf();
        std::thread::spawn(move || cellix_review::file_history(&root, Path::new("a.txt"), 10))
    };
    assert!(within(Duration::from_secs(5), || pids(&file).len() == 2));
    let second = pids(&file)[1];
    let ended = Instant::now();
    cellix_review::end_helpers();
    assert!(
        within(Duration::from_secs(3), || reading.is_finished()),
        "the read waits on"
    );
    assert!(reading.join().unwrap().is_empty());
    assert!(ended.elapsed() < Duration::from_secs(3));
    assert!(
        within(Duration::from_secs(2), || !alive(second)),
        "its git still runs"
    );

    // And none starts after.
    assert!(cellix_review::file_history(root.path(), Path::new("a.txt"), 10).is_empty());
    assert_eq!(pids(&file).len(), 2, "a git started after the end");
}

// Every test build stands in a home of its own (#166).
#[cfg(test)]
#[path = "../../test_env.rs"]
mod test_env;
