//! Kill only the transport, keeping the real workspace servers and agents.
use super::*;
use crate::bootstrap::{TEST_SSH_PATH, tests::executable};
use cellix_wire::{ClientMsg, Input, Key, Mods};
use std::fs;
use std::time::Instant;

pub(super) fn wait(t: &mut Terminal, ctx: &Context, word: &str) -> String {
    let end = Instant::now() + Duration::from_secs(18);
    loop {
        t.tick(ctx);
        let text = t
            .view
            .as_ref()
            .unwrap()
            .grid()
            .map(|g| g.text())
            .unwrap_or_default();
        if t.live() && t.client_state().is_some() && text.contains(word) {
            return text;
        }
        assert!(
            Instant::now() < end && !matches!(t.recovery.state(), State::Blocked(_)),
            "waiting for {word:?} in {}: {text}",
            t.diagnostics()
        );
        thread::sleep(Duration::from_millis(10));
    }
}

fn agent(t: &mut Terminal, ctx: &Context) -> String {
    let send = |t: &mut Terminal, i| assert!(t.view.as_mut().unwrap().send(&ClientMsg::Input(i)));
    send(
        t,
        Input::Key {
            key: Key::Char('p'),
            mods: Mods {
                ctrl: true,
                shift: true,
                ..Default::default()
            },
            repeat: false,
        },
    );
    wait(t, ctx, "Type to search");
    send(t, Input::Text("Open Codex".into()));
    wait(t, ctx, "Open Codex");
    send(
        t,
        Input::Key {
            key: Key::Enter,
            mods: Mods::default(),
            repeat: false,
        },
    );
    let text = wait(t, ctx, "still-running-");
    let pid: String = text
        .split_once("still-running-")
        .unwrap()
        .1
        .chars()
        .take_while(char::is_ascii_digit)
        .collect();
    assert!(!pid.is_empty());
    format!("still-running-{pid}")
}

fn ssh_fixture() -> (tempfile::TempDir, std::path::PathBuf) {
    let dir = tempfile::tempdir_in("/tmp").unwrap();
    let home = dir.path().canonicalize().unwrap();
    let bin = home.join("bin");
    for name in ["bin", "repo", "plain", "physical", "idle"] {
        fs::create_dir(home.join(name)).unwrap();
    }
    assert!(
        std::process::Command::new("git")
            .args(["init", "-q"])
            .current_dir(home.join("repo"))
            .env("HOME", &home)
            .status()
            .unwrap()
            .success()
    );
    std::os::unix::fs::symlink("physical", home.join("alias")).unwrap();
    let cli = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../target/debug/cellix")
        .canonicalize()
        .unwrap();
    std::os::unix::fs::symlink(cli, bin.join("cellix")).unwrap();
    executable(
        &bin,
        "codex",
        r#"
echo "still-running-$$"
while [ -d "$HOME" ] && [ ! -e "$HOME/done" ]; do sleep 0.1; done"#,
    );
    executable(
        &bin,
        "ssh",
        r#"
export HOME="$(dirname "$0")/.." PATH="$PATH:/usr/bin:/bin"
export TMPDIR="$HOME" XDG_CONFIG_HOME="$HOME/.config" XDG_CACHE_HOME="$HOME/cache" CELLIX_SHELL_PATH=read CELLIX_APART=session
if test -f "$HOME/offline"; then
    echo 'ssh: connect to host fixture port 22: Network is unreachable' >&2
    exit 255
fi
cd "$HOME" || exit 1
for remote do :; done
exec /bin/sh -c "$remote""#,
    );
    TEST_SSH_PATH.with(|path| {
        *path.borrow_mut() = Some(
            std::env::join_paths([
                bin.as_path(),
                std::path::Path::new("/usr/bin"),
                std::path::Path::new("/bin"),
            ])
            .unwrap(),
        )
    });
    (dir, home)
}

#[test]
#[cfg_attr(not(feature = "cli-smoke"), ignore = "needs the built CLI")]
fn dropped_ssh_views_restore_git_plain_and_alias_folders_and_their_agents() {
    let (_dir, home) = ssh_fixture();
    let ctx = Context::default();
    let mut tabs = ["repo", "plain", "alias", "idle"].map(|folder| {
        let mut term = Terminal::workspace(
            Profile::Ssh {
                alias: "fixture".into(),
                keepalive: 5,
                directory: format!("~/{folder}"),
                theme: "dark".into(),
            },
            None,
            true,
        );
        wait(&mut term, &ctx, "");
        let marker = if folder == "idle" {
            String::new()
        } else {
            agent(&mut term, &ctx)
        };
        let id = term.identity().unwrap().to_owned();
        (term, id, marker)
    });
    fs::remove_file(home.join("alias")).unwrap();
    fs::write(home.join("offline"), "").unwrap();
    for (term, _, _) in &mut tabs {
        term.view.as_mut().unwrap().cut_transport();
    }
    // A sleeping laptop may stop pumping frames while the network goes
    // away. Even the server without an agent must survive the idle reap.
    thread::sleep(Duration::from_secs(4));
    let end = Instant::now() + Duration::from_secs(2);
    while Instant::now() < end {
        for (term, _, _) in &mut tabs {
            term.tick(&ctx);
            assert!(!term.can_reopen_folder(), "{}", term.diagnostics());
        }
        thread::sleep(Duration::from_millis(20));
    }
    fs::remove_file(home.join("offline")).unwrap();
    for (term, id, marker) in &mut tabs {
        wait(term, &ctx, marker);
        assert_eq!(term.identity(), Some(id.as_str()));
        assert_eq!(term.recovery.state(), State::Restored);
        eprintln!("Restored {marker} {}", term.diagnostics());
    }
    fs::write(home.join("done"), "").unwrap();
    for (term, _, _) in &mut tabs {
        term.view
            .as_mut()
            .unwrap()
            .send(&ClientMsg::Command(cellix_wire::WireCommand::Detach));
    }
    let end = Instant::now() + Duration::from_secs(8);
    for (term, _, _) in &mut tabs {
        while term.live() {
            term.tick(&ctx);
            assert!(Instant::now() < end, "{}", term.diagnostics());
            thread::sleep(Duration::from_millis(10));
        }
    }
    TEST_SSH_PATH.with(|path| *path.borrow_mut() = None);
}

#[test]
#[cfg_attr(not(feature = "cli-smoke"), ignore = "needs the built CLI")]
fn retry_on_a_gone_ssh_server_offers_start_again_and_recovers_the_edit() {
    use crate::tests::{painted, press};
    use crate::{Bookmark, Desktop, Kind};
    use cellix_wire::WireCommand;
    let (_dir, home) = ssh_fixture();
    let file = home.join("physical/note.txt");
    fs::write(&file, "original\n").unwrap();
    let ctx = Context::default();
    let mut app = Desktop::load(home.join("profiles.json"), &ctx).unwrap();
    let entry = Bookmark {
        name: "Orchard".into(),
        directory: "alias".into(),
        host: "fixture".into(),
        kind: Kind::Ssh,
        space: app.space.clone(),
        ..Default::default()
    };
    let mut term = Terminal::workspace(
        Profile::Ssh {
            alias: entry.host.clone(),
            keepalive: 5,
            directory: entry.directory.clone(),
            theme: "dark".into(),
        },
        None,
        true,
    );
    wait(&mut term, &ctx, "");
    let id = term.identity().unwrap().to_owned();
    assert!(
        term.view
            .as_mut()
            .unwrap()
            .send(&ClientMsg::Command(WireCommand::OpenFile(
                "note.txt".into()
            )))
    );
    wait(&mut term, &ctx, "original");
    assert!(
        term.view
            .as_mut()
            .unwrap()
            .send(&ClientMsg::Input(Input::Text("draft".into())))
    );
    wait(&mut term, &ctx, "draft");
    // The server's socket (`cellix_agent::socket_path`, with the fixture's TMPDIR).
    let route = home
        .join("physical")
        .to_string_lossy()
        .bytes()
        .fold(0xcbf29ce484222325u64, |h, b| {
            (h ^ u64::from(b)).wrapping_mul(0x100000001b3)
        });
    // SAFETY: getuid has no preconditions and cannot fail.
    let uid = unsafe { libc::getuid() };
    let socket = home.join(format!("cellix-{uid}/{route:016x}.sock"));
    assert!(socket.exists(), "no server socket at {socket:?}");
    fs::remove_file(home.join("alias")).unwrap();
    // The server stops during a network outage. Wait for its bridge to
    // exit but deliver only a transport failure to the recovery logic.
    assert!(term.view.as_mut().unwrap().send(&ClientMsg::Shutdown {
        keep_sessions: true,
        end_unheld: true,
        expect: None,
    }));
    let end = Instant::now() + Duration::from_secs(10);
    while !term
        .view
        .as_mut()
        .unwrap()
        .poll(&ctx)
        .iter()
        .any(|message| matches!(message, crate::cellix_view::Heard::Ended { .. }))
    {
        assert!(Instant::now() < end, "server did not stop");
        thread::sleep(Duration::from_millis(10));
    }
    // Its bridge ends as the server says goodbye, while the server is still on its way out:
    // its route lets the socket go up to a quarter of a second later. Under load a retry in
    // between met that server, not a gone one. The outage this means outlasts the server, so
    // wait for its socket to go.
    let end = Instant::now() + Duration::from_secs(10);
    while socket.exists() {
        assert!(
            Instant::now() < end,
            "the server's socket stayed: {socket:?}"
        );
        thread::sleep(Duration::from_millis(10));
    }
    let g = term.recovery.generation();
    term.recovery.exited(g, Failure::Network);
    term.retry();
    app.open_client(entry, term);
    let click = |app: &mut Desktop, word: &str| {
        let until = Instant::now() + Duration::from_secs(12);
        loop {
            let frame = painted(app, &ctx, vec![]);
            if let Some((_, pos)) = frame.iter().find(|(s, _)| s == word) {
                let t = &app.tabs[0].client;
                assert_eq!(
                    t.connection_state(),
                    State::Blocked(Failure::Mismatch),
                    "{}",
                    t.diagnostics()
                );
                assert_eq!(t.identity(), Some(id.as_str()));
                assert!(!t.writable());
                if word == "Start again" {
                    assert!(
                        !frame.iter().any(|(s, _)| s == "Retry"),
                        "Retry must not loop"
                    );
                }
                assert!(
                    frame
                        .iter()
                        .any(|(s, _)| s.contains("server stopped while disconnected"))
                );
                press(app, &ctx, *pos);
                break;
            }
            assert!(
                Instant::now() < until,
                "missing {word}: {} {frame:?}",
                app.tabs[0].client.diagnostics()
            );
            thread::sleep(Duration::from_millis(20));
        }
    };
    click(&mut app, "Retry");
    assert_eq!(app.tabs[0].client.connection_state(), State::Reattaching);
    click(&mut app, "Start again");
    let t = &mut app.tabs[0].client;
    wait(t, &ctx, "draft");
    assert_ne!(t.identity().unwrap(), id);
    assert!(t.client_state().unwrap().dirty);
    assert_eq!(fs::read_to_string(file).unwrap(), "original\n");
    assert!(
        t.view
            .as_mut()
            .unwrap()
            .send(&ClientMsg::Input(Input::Text("working".into())))
    );
    wait(t, &ctx, "working");
    eprintln!("Restored dirty note in a new server: {}", t.diagnostics());
    t.view
        .as_mut()
        .unwrap()
        .send(&ClientMsg::Command(WireCommand::Detach));
    TEST_SSH_PATH.with(|path| *path.borrow_mut() = None);
}
