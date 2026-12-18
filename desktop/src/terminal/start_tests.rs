//! A workspace whose server takes a moment to start, as Desktop shows it (#116).
use super::*;
use std::path::Path;
use std::time::Instant;

/// A server slowed past the 5 s a client once gave it: Desktop's connecting pane says the
/// workspace's server is starting, and the workspace opens once it answers, never failing.
#[test]
fn a_slow_server_start_says_the_workspace_server_is_starting_and_opens() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().canonicalize().unwrap();
    let folder = home.join("orchard");
    std::fs::create_dir(&folder).unwrap();
    std::fs::write(folder.join("rows.txt"), "plant the rows\n").unwrap();
    let executable = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../target/debug/cellix")
        .canonicalize()
        .unwrap();
    let mut term = Terminal::pending(
        Profile::Local {
            executable,
            directory: folder.clone(),
            theme: "dark".into(),
        },
        None,
        true,
    );
    term.view = Some(crate::cellix_view::CellixView::new(
        Some("dark".into()),
        false,
    ));
    term.recovery.wire = true;
    let Some(Action::Launch {
        generation,
        mut command,
    }) = term.recovery.connect()
    else {
        panic!("no command")
    };
    command
        .env("HOME", &home)
        .env("XDG_CACHE_HOME", &home)
        .env("CELLIX_APART", "session")
        .env("CELLIX_SERVE_DELAY_FOR_TEST", "7000");
    term.act(Some(Action::Launch {
        generation,
        command,
    }));
    let ctx = Context::default();
    let entry = crate::Bookmark {
        name: "Orchard".into(),
        directory: folder.display().to_string(),
        ..Default::default()
    };
    let began = Instant::now();
    let pane = |term: &Terminal| {
        let mut out = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(900., 600.))),
                ..Default::default()
            },
            |ui| {
                crate::workspace::connecting(ui, term, &entry, "this Mac");
            },
        );
        out.textures_delta.clear();
        out.shapes
            .into_iter()
            .filter_map(|s| match s.shape {
                egui::Shape::Text(t) => Some(t.galley.text().to_owned()),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join("\n")
    };
    let mut said = false;
    while !term.live() {
        term.tick(&ctx);
        if term.server_starting() {
            let words = pane(&term);
            assert!(words.contains("Starting the workspace server…"), "{words}");
            said = true;
        }
        assert!(
            term.connection_state().couldnt_connect().is_none()
                && began.elapsed() < Duration::from_secs(60),
            "the slow start failed: {:?} {}",
            term.connection_state(),
            term.diagnostics()
        );
        thread::sleep(Duration::from_millis(20));
    }
    assert!(said, "the pane said the server was starting");
    assert!(
        began.elapsed() >= Duration::from_secs(7),
        "the start was slowed"
    );
    term.disconnect();
}

/// `cellix server restart` on the folder, from a terminal: Desktop's view follows the server to
/// the one that replaced it by itself, rather than saying the session ended (#116).
#[test]
fn the_view_follows_a_restarted_server_by_itself() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().canonicalize().unwrap();
    let folder = home.join("orchard");
    std::fs::create_dir(&folder).unwrap();
    std::fs::write(folder.join("rows.txt"), "plant the rows\n").unwrap();
    let executable = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../target/debug/cellix")
        .canonicalize()
        .unwrap();
    let mut term = Terminal::pending(
        Profile::Local {
            executable: executable.clone(),
            directory: folder.clone(),
            theme: "dark".into(),
        },
        None,
        true,
    );
    term.view = Some(crate::cellix_view::CellixView::new(
        Some("dark".into()),
        false,
    ));
    term.recovery.wire = true;
    let Some(Action::Launch {
        generation,
        mut command,
    }) = term.recovery.connect()
    else {
        panic!("no command")
    };
    let env = |command: &mut std::process::Command| {
        command
            .env("HOME", &home)
            .env("XDG_CACHE_HOME", &home)
            .env("CELLIX_APART", "session");
    };
    env(&mut command);
    term.act(Some(Action::Launch {
        generation,
        command,
    }));
    let ctx = Context::default();
    let runtime = |term: &Terminal| {
        term.view
            .as_ref()
            .and_then(|v| v.welcome().map(|w| w.runtime.clone()))
    };
    let until = |term: &mut Terminal, what: &str, done: &dyn Fn(&Terminal) -> bool| {
        let end = Instant::now() + Duration::from_secs(60);
        while !done(term) {
            term.tick(&ctx);
            assert!(
                term.connection_state().couldnt_connect().is_none() && Instant::now() < end,
                "never {what}: {:?} {}",
                term.connection_state(),
                term.diagnostics()
            );
            thread::sleep(Duration::from_millis(20));
        }
    };
    until(&mut term, "opened", &|t| t.live() && runtime(t).is_some());
    let first = runtime(&term).unwrap();
    let mut restart = std::process::Command::new(&executable);
    restart.args(["server", "restart"]).arg(&folder);
    env(&mut restart);
    let restarted = restart.output().unwrap();
    assert!(restarted.status.success(), "{restarted:?}");
    until(&mut term, "followed the new server", &|t| {
        t.live() && runtime(t).is_some_and(|r| r != first)
    });
    term.disconnect();
}

/// Body of `terminal::a_test_workspace_keeps_a_cache_of_its_own_and_its_host_ends_with_the_test`,
/// whose wrapper is built everywhere, so Linux's log names it too.
///
/// A test's workspace keeps its sessions in a cache of the test's own, not the run's, and a
/// shell it starts is held by a host named for the test, which ends when the test does: in
/// the run's shared cache such a host outlived its test, holding a shell in a removed folder,
/// until the guard ended it, and the guard's log said only that (18 December 2026). The
/// server starts as slowly as in `a_slow_server_start_…`, and is waited for as Desktop waits.
pub(super) fn a_test_workspace_keeps_its_own_cache() {
    let name = format!("{}::workspace", thread::current().name().unwrap());
    // The test's part on a thread of its own, whose end stands for the test's.
    let inner = name.clone();
    let (cache, socket, program) = thread::Builder::new()
        .name(name.clone())
        .spawn(move || {
            let dir = tempfile::tempdir().unwrap();
            let project = dir.path().canonicalize().unwrap();
            let executable = Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../target/debug/cellix")
                .canonicalize()
                .unwrap();
            let mut term = Terminal::pending(
                Profile::Local {
                    executable,
                    directory: project,
                    theme: "dark".into(),
                },
                None,
                true,
            );
            term.view = Some(crate::cellix_view::CellixView::new(
                Some("dark".into()),
                false,
            ));
            term.recovery.wire = true;
            let Some(Action::Launch {
                generation,
                mut command,
            }) = term.recovery.connect()
            else {
                panic!("no command")
            };
            // The cache stays the one the workspace was given: the test's own.
            command.env("CELLIX_SERVE_DELAY_FOR_TEST", "7000");
            term.act(Some(Action::Launch {
                generation,
                command,
            }));
            let ctx = Context::default();
            let until = |term: &mut Terminal,
                         what: &str,
                         done: &mut dyn FnMut(&Terminal) -> bool| {
                // Up to Desktop's own minute, failing at once if it says it couldn't connect.
                let end = Instant::now() + Duration::from_secs(60);
                while !done(term) {
                    term.tick(&ctx);
                    assert!(
                        term.connection_state().couldnt_connect().is_none() && Instant::now() < end,
                        "never {what}: {:?} {}",
                        term.connection_state(),
                        term.diagnostics()
                    );
                    thread::sleep(Duration::from_millis(20));
                }
            };
            until(&mut term, "opened", &mut |t| t.live());
            let cache = crate::recovery::test_cache::own().expect("the test's own cache");
            // A shell, held by a host, as the ones left running were.
            let view = term.view.as_mut().unwrap();
            assert!(view.send(&cellix_wire::ClientMsg::Command(
                cellix_wire::WireCommand::StartAgent("shell".into())
            )));
            let sessions = cache.join("cellix/sessions");
            // Serving: its socket answers, so it watches the socket and has written its name.
            let serving = || {
                std::fs::read_dir(&sessions)
                    .into_iter()
                    .flatten()
                    .flatten()
                    .flat_map(|d| std::fs::read_dir(d.path()).into_iter().flatten().flatten())
                    .map(|e| e.path())
                    .find(|p| {
                        p.extension().is_some_and(|e| e == "sock")
                            && std::os::unix::net::UnixStream::connect(p).is_ok()
                    })
            };
            let mut socket = None;
            until(&mut term, "held a shell", &mut |_| {
                socket = serving();
                socket.is_some()
            });
            let socket = socket.unwrap();
            let said = std::fs::read_to_string(socket.with_extension("test"));
            assert_eq!(
                said.ok().as_deref(),
                Some(inner.as_str()),
                "the host's name"
            );
            let program: u32 = std::fs::read_to_string(socket.with_extension("pid"))
                .unwrap()
                .trim()
                .parse()
                .unwrap();
            assert!(host_running(&socket), "no host for {}", socket.display());
            assert!(running(program));
            drop(term);
            (cache, socket, program)
        })
        .unwrap()
        .join()
        .unwrap();
    // Not in the run's cache, and gone with the test, its host and its program with it.
    let run = std::env::var_os("XDG_CACHE_HOME").map(std::path::PathBuf::from);
    assert!(run.is_none_or(|run| !socket.starts_with(run.join("cellix"))));
    assert!(!cache.exists(), "{} outlived its test", cache.display());
    // Its name stays beside it, for a host that ran on all the same.
    let mut beside = cache.as_os_str().to_owned();
    beside.push(".test");
    assert_eq!(
        std::fs::read_to_string(&beside).ok().as_deref(),
        Some(name.as_str())
    );
    let deadline = Instant::now() + Duration::from_secs(10);
    while host_running(&socket) {
        assert!(Instant::now() < deadline, "the host ran on after its test");
        thread::sleep(Duration::from_millis(50));
    }
    while running(program) {
        assert!(Instant::now() < deadline, "the shell ran on after its host");
        thread::sleep(Duration::from_millis(50));
    }
}

/// Whether a host serves `socket`: a process whose command names it, which no other can.
fn host_running(socket: &Path) -> bool {
    let listed = std::process::Command::new("ps")
        .args(["-A", "-o", "command="])
        .output()
        .unwrap();
    // By its last two parts, which are unique, since the host may name /tmp as /private/tmp.
    let parts: Vec<_> = socket.iter().rev().take(2).collect();
    let wanted = format!(
        "/{}/{}",
        parts[1].to_string_lossy(),
        parts[0].to_string_lossy()
    );
    String::from_utf8_lossy(&listed.stdout)
        .lines()
        .any(|line| line.contains(" session-host ") && line.trim_end().ends_with(&wanted))
}

/// Whether process `pid` is there, as `ps` lists it.
fn running(pid: u32) -> bool {
    std::process::Command::new("ps")
        .args(["-o", "pid=", "-p", &pid.to_string()])
        .output()
        .is_ok_and(|out| out.status.success())
}
