//! A test build's process stands in a home of its own, before its `main` runs.
//!
//! Tests ran with the person's own HOME, cache and data folder whenever they were started
//! outside `harness/x`: a PTY test reopening recent folders started debug brokers for the
//! person's own projects and took their routes, overwrote ide.json, state.json, recent.json
//! and slow-frames.log, and a lib test starting a Claude-like agent rewrote the Claude Code
//! plugin the person's Claude Code loads (#166). A rule about how to run tests didn't hold, so
//! every test binary includes this file, and before any test runs, the whole process has a
//! stand-in home: every Cellix, host and broker a test starts, by whatever path, inherits it.
//! `every_test_build_stands_in_a_home_of_its_own` fails on a test binary that leaves it out.
//!
//! What stays the person's: Cargo's and rustup's homes, and Git's identity, for the tests that
//! commit. What goes: the variables that would reach the person's running Cellix or agent, and
//! Git's own, which reach into a test's repository from the runner's: an author's name that
//! overrides the test's, or the index and repository of a hook the tests run under.

#![allow(dead_code)]

use std::path::{Path, PathBuf};

/// The stand-in home, set once the process has one; a test binary a test starts with it, such
/// as itself run again in a child, keeps the environment that test gave it.
pub const HOME_MARK: &str = "CELLIX_TEST_HOME";
/// The home the process was started with, so a test can say it isn't the one in use.
pub const STARTED_HOME: &str = "CELLIX_TEST_STARTED_HOME";

/// What would reach the person's own running Cellix, agent or Claude Code from a test.
const THEIRS: &[&str] = &[
    "CELLIX_AGENT",
    "CELLIX_NAME",
    "CELLIX_HELD",
    "CELLIX_DESKTOP_PIXELS",
    "TERMINAL_BROWSER_TERMINAL_SOCKET",
    "CLAUDE_CONFIG_DIR",
    "CODEX_HOME",
];

// Run by the loader before `main`, while the process has one thread, so setting the
// environment races nothing. The same section the `ctor` crate uses.
#[used]
#[cfg_attr(
    any(target_os = "macos", target_os = "ios"),
    unsafe(link_section = "__DATA,__mod_init_func")
)]
#[cfg_attr(
    any(target_os = "linux", target_os = "android", target_os = "freebsd"),
    unsafe(link_section = ".init_array")
)]
static STAND_IN: extern "C" fn() = stand_in;

extern "C" fn stand_in() {
    let var = |name: &str| std::env::var_os(name).map(PathBuf::from);
    // A test binary run again by its own test, as a host or a helper, keeps what that test
    // gave it: its process stood in a home already, and a test that gives a child a home of
    // its own means it (`a_headless_server_saves_edits_and_says_goodbye_on_sigterm`). What it
    // writes outside /tmp still fails the test (`assert_temporary`).
    if var(HOME_MARK).is_some() {
        return;
    }
    let started = var("HOME");
    // Git's own variables, but where its global settings are: a name set where the run
    // started overrode the one a test's repository gives its commits, and the blame a test
    // reads named the runner (claude-surfaces), and under a hook GIT_DIR and GIT_INDEX_FILE
    // would take a test's git to the repository being committed.
    let gits: Vec<_> = std::env::vars_os()
        .map(|(name, _)| name)
        .filter(|name| from_the_run(name))
        .collect();
    for name in gits {
        // SAFETY: before `main`, the process has one thread.
        unsafe { std::env::remove_var(name) };
    }
    // A run's own cache under /tmp, as harness/x gives one, is kept, with what the run's
    // guard counts as its; anything else, the person's own, is never used. Short, since a
    // socket's path under it has to fit in about a hundred bytes.
    let given = var("XDG_CACHE_HOME").filter(|cache| under_tmp(cache) && cache.is_dir());
    let base = match given {
        Some(cache) => cache,
        None => {
            let base = made();
            unsafe extern "C" {
                fn atexit(run: extern "C" fn()) -> std::ffi::c_int;
            }
            // SAFETY: registers a plain function, once, before `main`.
            unsafe { atexit(remove_made) };
            base
        }
    };
    let home = base.join("home");
    for under in [".config", ".local/share", ".local/state"] {
        if let Err(error) = std::fs::create_dir_all(home.join(under)) {
            refuse(&format!("{}: {error}", home.join(under).display()));
        }
    }
    // zsh, a Mac's own shell, asks a new user's questions in a home with no .zshrc, and they
    // take what a test types.
    let zshrc = home.join(".zshrc");
    // Without a let chain: the crossterm fork's edition has none.
    let there = if zshrc.exists() {
        Ok(())
    } else {
        std::fs::write(&zshrc, "")
    };
    if let Err(error) = there {
        refuse(&format!("{}: {error}", zshrc.display()));
    }
    let set = |name: &str, value: &Path| {
        // SAFETY: before `main`, the process has one thread.
        unsafe { std::env::set_var(name, value) }
    };
    if let Some(started) = &started {
        for (name, under) in [("CARGO_HOME", ".cargo"), ("RUSTUP_HOME", ".rustup")] {
            if var(name).is_none() && started.join(under).is_dir() {
                set(name, &started.join(under));
            }
        }
        let identity = started.join(".gitconfig");
        if var("GIT_CONFIG_GLOBAL").is_none() && identity.is_file() {
            set("GIT_CONFIG_GLOBAL", &identity);
        }
        set(STARTED_HOME, started);
    }
    set("HOME", &home);
    set("XDG_CACHE_HOME", &base);
    set("TMPDIR", &base);
    set("XDG_DATA_HOME", &home.join(".local/share"));
    set("XDG_CONFIG_HOME", &home.join(".config"));
    set("XDG_STATE_HOME", &home.join(".local/state"));
    set(HOME_MARK, &home);
    for name in THEIRS {
        // SAFETY: as above.
        unsafe { std::env::remove_var(name) };
    }
}

/// Whether `name` is one of Git's variables a test build doesn't keep from its run.
fn from_the_run(name: &std::ffi::OsStr) -> bool {
    name.as_encoded_bytes().starts_with(b"GIT_") && name != "GIT_CONFIG_GLOBAL"
}

fn under_tmp(path: &Path) -> bool {
    path.starts_with("/tmp") || path.starts_with("/private/tmp")
}

/// The folder this process made for itself, removed as it exits.
static MADE: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();

fn made() -> PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| since.subsec_nanos());
    for attempt in 0..64u32 {
        let name = format!(
            "/tmp/cxi.{:x}{:x}",
            std::process::id(),
            (nanos ^ attempt) & 0xffff
        );
        let path = PathBuf::from(name);
        match std::fs::create_dir(&path) {
            Ok(()) => return MADE.get_or_init(|| path).clone(),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => refuse(&format!("{}: {error}", path.display())),
        }
    }
    refuse("no folder of its own under /tmp")
}

extern "C" fn remove_made() {
    if let Some(made) = MADE.get() {
        let _ = std::fs::remove_dir_all(made);
    }
}

/// A test build that can't stand in a home doesn't run with the person's.
fn refuse(why: &str) -> ! {
    eprintln!("test build: no home of its own ({why}), so no test runs (#166)");
    std::process::abort()
}

/// Whether `path` is under a temporary folder: where a test build may keep what it writes.
pub fn temporary(path: &Path) -> bool {
    // Not the system's per-user temporary folder: the person's own Cellix keeps its agents'
    // sockets there.
    under_tmp(path)
}

/// Fails the test when a test build would write `path` outside a temporary folder: the
/// person's own folders, reached by a test that set them, or by this file left out.
#[track_caller]
pub fn assert_temporary(path: &Path) {
    assert!(
        temporary(path),
        "a test build would write {} outside a temporary folder: the person's own \
         Cellix, Claude Code or settings read it (#166)",
        path.display()
    );
}

#[cfg(unix)]
#[test]
fn this_test_build_stands_in_a_home_of_its_own() {
    let var = |name: &str| std::env::var_os(name).map(PathBuf::from);
    let home = var("HOME").expect("a test build has a HOME");
    assert_eq!(
        var(HOME_MARK).as_ref(),
        Some(&home),
        "the home isn't the stand-in"
    );
    assert!(temporary(&home), "{} isn't a stand-in", home.display());
    // The guard may have given it one already, under its cache; otherwise never the one it
    // was started with.
    if let Some(started) = var(STARTED_HOME).filter(|started| !temporary(started)) {
        assert_ne!(started, home);
    }
    let base = var("XDG_CACHE_HOME").expect("a cache of its own");
    assert!(
        home.starts_with(&base),
        "{} isn't under {}",
        home.display(),
        base.display()
    );
    assert_eq!(var("TMPDIR"), Some(base.clone()));
    for (name, under) in [
        ("XDG_DATA_HOME", ".local/share"),
        ("XDG_CONFIG_HOME", ".config"),
        ("XDG_STATE_HOME", ".local/state"),
    ] {
        assert_eq!(var(name), Some(home.join(under)), "{name}");
    }
    let gits: Vec<_> = std::env::vars_os()
        .map(|(name, _)| name)
        .filter(|name| from_the_run(name))
        .collect();
    assert!(gits.is_empty(), "Git's from the run: {gits:?}");
    for name in THEIRS {
        assert_eq!(std::env::var_os(name), None, "{name} is still the person's");
    }
}
