//! A git this process has reaped is never signalled after: helpers ended at the moment one was
//! reaped don't reach its number, which may be another program's by then (#187). The moment is
//! forced, not hoped for: `AFTER_REAP` ends the helpers from another thread as soon as the git
//! is reaped. Each way a git is reaped runs in a process of its own, as ending the helpers
//! starts no more gits in it.

#![cfg(unix)]

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// Which way the git is reaped, in the process this test starts for it.
const CASE: &str = "CELLIX_TEST_REAP_CASE";

/// Set once helpers ended at the moment a git was reaped had finished, signals sent, before
/// that git had left the list they signal.
static ENDED_IN_BETWEEN: AtomicBool = AtomicBool::new(false);

/// Set once a git has been reaped, so a case that never got there isn't taken as a pass.
static REAPED: AtomicBool = AtomicBool::new(false);

/// At the moment a git has been reaped: the helpers are ended from another thread, given
/// long enough to finish where nothing keeps them from it.
fn end_helpers_now() {
    if REAPED.swap(true, Ordering::SeqCst) {
        return;
    }
    let ended = std::thread::spawn(cellix_review::end_helpers);
    let deadline = Instant::now() + Duration::from_millis(300);
    while !ended.is_finished() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(5));
    }
    if ended.is_finished() {
        ENDED_IN_BETWEEN.store(true, Ordering::SeqCst);
    }
}

#[test]
fn helpers_ended_as_a_git_is_reaped_never_signal_its_number() {
    let mut failed = Vec::new();
    for case in ["untimed", "timed", "late"] {
        let out = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "one_way_of_reaping",
                "--nocapture",
                "--test-threads=1",
            ])
            .env(CASE, case)
            .output()
            .unwrap();
        if !out.status.success() {
            failed.push(format!(
                "{case}: {}{}",
                String::from_utf8_lossy(&out.stdout),
                String::from_utf8_lossy(&out.stderr)
            ));
        }
    }
    assert!(failed.is_empty(), "{}", failed.join("\n"));
}

/// One way of reaping, as `CASE` says; nothing where it isn't set.
#[test]
fn one_way_of_reaping() {
    let Ok(case) = std::env::var(CASE) else {
        return;
    };
    let root = tempfile::tempdir().unwrap();
    let git = |args: &[&str]| {
        let status = std::process::Command::new("git")
            .arg("-C")
            .arg(root.path())
            .args(args)
            .status()
            .unwrap();
        assert!(status.success(), "git {args:?}");
    };
    git(&["init", "-q"]);
    std::fs::write(root.path().join("a.txt"), "a\n").unwrap();
    git(&["add", "a.txt"]);
    git(&[
        "-c",
        "user.name=t",
        "-c",
        "user.email=t@t",
        "commit",
        "-qm",
        "a",
    ]);
    if case == "late" {
        // A git that outlives its time, so it's ended and reaped as it goes: a stand-in that
        // sleeps, first on PATH.
        let fake = Box::leak(Box::new(tempfile::tempdir().unwrap())).path();
        let stand_in = fake.join("git");
        std::fs::write(
            &stand_in,
            "#!/bin/sh\n[ \"$1\" = first ] && exit\nsleep 30\n",
        )
        .unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&stand_in, std::fs::Permissions::from_mode(0o755)).unwrap();
        // Run once before it's timed: macOS looks a new program over at its first start.
        let first = std::process::Command::new(&stand_in).arg("first").status();
        assert!(first.unwrap().success());
        let mut paths = vec![fake.to_path_buf()];
        paths.extend(std::env::split_paths(
            &std::env::var_os("PATH").unwrap_or_default(),
        ));
        // SAFETY: before this process starts a thread of its own.
        unsafe { std::env::set_var("PATH", std::env::join_paths(paths).unwrap()) };
    }
    cellix_review::AFTER_REAP.set(end_helpers_now).unwrap();
    // What each reads isn't the point, and may be nothing once the helpers have ended.
    match case.as_str() {
        // Waited for until it ends.
        "untimed" => {
            let _ = cellix_review::current_branch(root.path());
        }
        // Looked at until it ends, within its time.
        "timed" => {
            let _ = cellix_review::file_history_within(
                root.path(),
                Path::new("a.txt"),
                10,
                Duration::from_secs(20),
            );
        }
        // Ended at its time, and reaped as it goes.
        "late" => {
            let _ = cellix_review::file_history_within(
                root.path(),
                Path::new("a.txt"),
                10,
                Duration::from_millis(500),
            );
        }
        other => panic!("no case {other}"),
    }
    assert!(REAPED.load(Ordering::SeqCst), "{case}: no git was reaped");
    assert!(
        !ENDED_IN_BETWEEN.load(Ordering::SeqCst),
        "{case}: helpers ended as its git was reaped signalled it, its number no longer its own"
    );
}

// Every test build stands in a home of its own (#166).
#[cfg(test)]
#[path = "../../test_env.rs"]
mod test_env;
