//! Kill only the transport, keeping the real workspace servers and agents.
use super::*;
use crate::bootstrap::{TEST_SSH_PATH, tests::executable};
use cellix_wire::{ClientMsg, Input, Key, Mods};
use std::fs;
use std::time::Instant;

fn wait(t: &mut Terminal, ctx: &Context, word: &str) -> String {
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

#[test]
#[cfg_attr(not(feature = "cli-smoke"), ignore = "needs the built CLI")]
fn dropped_ssh_views_restore_git_plain_and_alias_folders_and_their_agents() {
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
