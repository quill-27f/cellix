//! Restart Workspace Server, from Desktop (#116): run on the workspace's machine, the
//! workspace following the new server, here and over SSH; asked first where the server doesn't
//! answer; and, where it can't be done, why and the command that does it.
use super::*;
use crate::bootstrap::{TEST_SSH_PATH, tests::executable};
use std::path::{Path, PathBuf};
use std::time::Instant;

fn cellix() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../target/debug/cellix")
        .canonicalize()
        .unwrap()
}

/// A CLI for the test's machine, with the test's home rather than the person's: `script` after
/// the home is set, or the real CLI.
fn cli(home: &Path, name: &str, script: Option<&str>) -> PathBuf {
    let run = script.map_or_else(
        || format!("exec '{}' \"$@\"", cellix().display()),
        str::to_string,
    );
    executable(
        home,
        name,
        &format!(
            "export HOME='{h}' XDG_CACHE_HOME='{h}' CELLIX_APART=session\n{run}",
            h = home.display()
        ),
    );
    home.join(name)
}

/// A far machine reached over SSH, as Desktop's SSH tests stand one in: `ssh` runs what it's
/// given here, with the test's home, and this build's Cellix is the one installed there.
fn far_machine(home: &Path) {
    let bin = home.join("bin");
    std::fs::create_dir(&bin).unwrap();
    std::os::unix::fs::symlink(cellix(), bin.join("cellix")).unwrap();
    executable(
        &bin,
        "ssh",
        r#"
export HOME="$(dirname "$0")/.." PATH="$PATH:/usr/bin:/bin"
export TMPDIR="$HOME" XDG_CONFIG_HOME="$HOME/.config" XDG_CACHE_HOME="$HOME" CELLIX_APART=session
cd "$HOME" || exit 1
for remote do :; done
exec /bin/sh -c "$remote""#,
    );
    TEST_SSH_PATH.with(|path| {
        *path.borrow_mut() = Some(
            std::env::join_paths([bin.as_path(), Path::new("/usr/bin"), Path::new("/bin")])
                .unwrap(),
        )
    });
}

/// A workspace on `folder`, live on a real server: here, or on the far machine
/// (`far_machine`), whose connection Desktop makes, and makes again, itself. `env` is given to
/// what it starts here.
fn workspace(home: &Path, folder: &Path, remote: bool, env: &[(&str, &str)]) -> Terminal {
    if remote {
        far_machine(home);
        return Terminal::workspace(
            Profile::Ssh {
                alias: "fixture".into(),
                keepalive: 5,
                directory: far_folder(folder),
                theme: "dark".into(),
            },
            None,
            true,
        );
    }
    let mut term = Terminal::pending(
        Profile::Local {
            executable: cellix(),
            directory: folder.to_owned(),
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
        .env("HOME", home)
        .env("XDG_CACHE_HOME", home)
        .env("CELLIX_APART", "session")
        .envs(env.iter().copied());
    term.act(Some(Action::Launch {
        generation,
        command,
    }));
    term
}

/// The folder as it's named on the far machine: under its home.
fn far_folder(folder: &Path) -> String {
    format!("~/{}", folder.file_name().unwrap().to_string_lossy())
}

fn tab(folder: &Path, remote: bool, client: Terminal) -> crate::Tab {
    crate::Tab {
        entry: crate::Bookmark {
            name: "Orchard".into(),
            directory: if remote {
                far_folder(folder)
            } else {
                folder.display().to_string()
            },
            kind: if remote {
                crate::Kind::Ssh
            } else {
                crate::Kind::Local
            },
            host: if remote {
                "fixture".into()
            } else {
                String::new()
            },
            ..Default::default()
        },
        client,
        shell: None,
        in_shell: false,
        shell_focus: false,
        disconnected: false,
    }
}

fn runtime(term: &Terminal) -> Option<String> {
    term.view
        .as_ref()
        .and_then(|v| v.welcome().map(|w| w.runtime.clone()))
}

/// Ticks the app's workspaces and takes its restarts, as its frame does, until `done`.
fn run_until(
    app: &mut crate::Desktop,
    ctx: &Context,
    what: &str,
    done: &dyn Fn(&crate::Desktop) -> bool,
) {
    let end = Instant::now() + Duration::from_secs(90);
    while !done(app) {
        for tab in &mut app.tabs {
            tab.tick(ctx);
        }
        app.take_restarts();
        assert!(
            Instant::now() < end,
            "never {what}: {:?} {:?} {}",
            app.tabs[0].client.restart,
            app.tabs[0].client.connection_state(),
            app.tabs[0].client.diagnostics()
        );
        thread::sleep(Duration::from_millis(20));
    }
}

/// An app with one live workspace on a server of its own, here or over SSH; `env` is given to
/// the server.
fn live(home: &Path, remote: bool, env: &[(&str, &str)]) -> (crate::Desktop, Context, String) {
    let folder = home.join("orchard");
    std::fs::create_dir(&folder).unwrap();
    let ctx = Context::default();
    let mut app = crate::Desktop::load(home.join("desktop.json"), &ctx).unwrap();
    app.tabs
        .push(tab(&folder, remote, workspace(home, &folder, remote, env)));
    run_until(&mut app, &ctx, "opened", &|a| {
        a.tabs[0].client.live() && runtime(&a.tabs[0].client).is_some()
    });
    let first = runtime(&app.tabs[0].client).unwrap();
    (app, ctx, first)
}

fn restarted(app: &mut crate::Desktop, ctx: &Context, first: &str, said: &str) {
    run_until(app, ctx, "followed the new server", &|a| {
        let client = &a.tabs[0].client;
        client.live()
            && runtime(client).is_some_and(|r| r != first)
            && matches!(&client.restart, Some(Restart::Done(done)) if done.contains(said))
    });
}

/// Restart Workspace Server on a live workspace here: `cellix server restart` runs beside
/// Desktop, the server steps down, and the workspace follows the new one by itself.
#[test]
fn desktops_restart_replaces_a_workspaces_server_and_it_follows() {
    let dir = tempfile::tempdir_in("/tmp").unwrap();
    let home = dir.path().canonicalize().unwrap();
    let here = cli(&home, "cellix", None);
    crate::TEST_CLI.with(|c| *c.borrow_mut() = Some(here));
    let (mut app, ctx, first) = live(&home, false, &[]);
    app.restart_workspace_server(0, None);
    assert_eq!(app.tabs[0].client.restart, Some(Restart::Running));
    restarted(&mut app, &ctx, &first, "Workspace server restarted");
    app.tabs[0].client.disconnect();
}

/// The same on a far machine, as over SSH: the restart runs there, over Desktop's own
/// connection to it, and the workspace follows the new server, connecting again through it.
#[test]
fn over_ssh_desktops_restart_replaces_a_workspaces_server_and_it_follows() {
    let dir = tempfile::tempdir_in("/tmp").unwrap();
    let home = dir.path().canonicalize().unwrap();
    let (mut app, ctx, first) = live(&home, true, &[]);
    app.restart_workspace_server(0, None);
    restarted(&mut app, &ctx, &first, "Workspace server restarted");
    app.tabs[0].client.disconnect();
    TEST_SSH_PATH.with(|path| *path.borrow_mut() = None);
}

/// A server that doesn't answer isn't ended unasked: Desktop says that ending it loses what
/// it hadn't saved, and once the person says so it's ended, the workspace follows the new
/// server, and the banner says what was lost.
#[test]
fn desktop_asks_before_ending_a_server_that_doesnt_answer() {
    let dir = tempfile::tempdir_in("/tmp").unwrap();
    let home = dir.path().canonicalize().unwrap();
    let here = cli(&home, "cellix", None);
    crate::TEST_CLI.with(|c| *c.borrow_mut() = Some(here));
    let hang = [("CELLIX_SERVER_HANG_FOR_TEST", "1")];
    let (mut app, ctx, first) = live(&home, false, &hang);
    app.restart_workspace_server(0, None);
    run_until(&mut app, &ctx, "asked", &|a| !a.hung.is_empty());
    let asked = app.hung[0].clone();
    assert_eq!(
        asked.ends,
        "Unsaved edits in Orchard will be lost, and so will any agent’s conversation or \
         terminal that runs in the server itself."
    );
    assert!(asked.expect.split('-').count() == 3, "{}", asked.expect);
    assert_eq!(app.tabs[0].client.restart, None);
    app.answer_hung(asked.id, true);
    assert!(app.hung.is_empty());
    restarted(&mut app, &ctx, &first, "Unsaved edits were lost");
    app.tabs[0].client.disconnect();
}

/// Where the restart can't be done, the banner says why, and gives the command that does it
/// on the workspace's machine; where no server ran, the workspace starts one.
#[test]
fn a_restart_that_fails_says_why_and_the_command_that_does_it() {
    let dir = tempfile::tempdir_in("/tmp").unwrap();
    let home = dir.path().canonicalize().unwrap();
    let folder = home.join("orchard");
    std::fs::create_dir(&folder).unwrap();
    let ctx = Context::default();
    let mut app = crate::Desktop::load(home.join("desktop.json"), &ctx).unwrap();
    // Not connected; once it connects, it does so with the test's home.
    let idle = Terminal::pending(
        Profile::Local {
            executable: cli(&home, "cellix", None),
            directory: folder.clone(),
            theme: "dark".into(),
        },
        None,
        true,
    );
    app.tabs.push(tab(&folder, false, idle));

    let failing = cli(
        &home,
        "failing",
        Some(
            "for f do :; done; echo \"cellix server: the server for $f didn't step down\" >&2; exit 1",
        ),
    );
    crate::TEST_CLI.with(|c| *c.borrow_mut() = Some(failing.clone()));
    app.restart_workspace_server(0, None);
    run_until(&mut app, &ctx, "said why", &|a| {
        matches!(a.tabs[0].client.restart, Some(Restart::Failed { .. }))
    });
    let Some(Restart::Failed {
        reason,
        command,
        on,
    }) = app.tabs[0].client.restart.clone()
    else {
        unreachable!()
    };
    assert_eq!(reason, "The server didn't step down");
    assert_eq!(on, "in a terminal");
    assert_eq!(
        command,
        format!(
            "{} server restart -- {}",
            failing.display(),
            folder.display()
        )
    );

    let none = cli(
        &home,
        "none",
        Some("echo 'cellix server: no workspace server runs' >&2; exit 3"),
    );
    crate::TEST_CLI.with(|c| *c.borrow_mut() = Some(none));
    app.restart_workspace_server(0, None);
    run_until(
        &mut app,
        &ctx,
        "said none ran",
        &|a| matches!(&a.tabs[0].client.restart, Some(Restart::Done(said)) if said.starts_with("No workspace server was running")),
    );
    app.tabs[0].client.disconnect();
}

/// Two workspaces' servers that don't answer are each asked about in turn, with controls of
/// their own: the answer to one leaves the other waiting, and an end goes to the server it
/// was asked about, by the identity its machine gave it, `--force --expect=ID`, which the
/// machine's Cellix refuses if it's another by then (batch 5 review, B1 and B2).
/// The restart goes to the folder the window is connected to, as its server named it, and only
/// while that server is the one this window reached: a bookmark through a link repointed since
/// restarted the other workspace (Codex's restart review, 2).
#[test]
fn a_restart_names_the_connected_folder_and_the_server_it_reached() {
    let dir = tempfile::tempdir_in("/tmp").unwrap();
    let home = dir.path().canonicalize().unwrap();
    let ctx = Context::default();
    let asking = cli(
        &home,
        "asking",
        Some(r#"echo "$*" >> "$HOME/asked"; echo "Restarted"; exit 0"#),
    );
    crate::TEST_CLI.with(|c| *c.borrow_mut() = Some(asking.clone()));
    let mut app = crate::Desktop::load(home.join("desktop.json"), &ctx).unwrap();
    let folder = home.join("orchard");
    std::fs::create_dir(&folder).unwrap();
    let link = home.join("current");
    std::os::unix::fs::symlink(&folder, &link).unwrap();
    let client = Terminal::pending(
        Profile::Local {
            executable: asking.clone(),
            directory: folder.clone(),
            theme: "dark".into(),
        },
        Some("runtime-orchard".into()),
        true,
    );
    let mut tab = tab(&folder, false, client);
    tab.entry.directory = link.display().to_string();
    app.tabs.push(tab);
    app.restart_workspace_server(0, None);
    run_until(&mut app, &ctx, "asked", &|_| home.join("asked").exists());
    let asked = std::fs::read_to_string(home.join("asked")).unwrap();
    assert_eq!(
        asked.trim(),
        format!(
            "server restart --runtime=runtime-orchard -- {}",
            folder.display()
        )
    );
}

#[test]
fn hung_questions_wait_in_turn_and_each_end_names_its_server() {
    let dir = tempfile::tempdir_in("/tmp").unwrap();
    let home = dir.path().canonicalize().unwrap();
    let ctx = Context::default();
    let mut app = crate::Desktop::load(home.join("desktop.json"), &ctx).unwrap();
    let hung = cli(
        &home,
        "hung",
        Some(
            r#"echo "$*" >> "$HOME/asked"
for f do :; done
case "$f" in *orchard) id=11;; *) id=22;; esac
case "$*" in *--expect=*)
  echo "{\"ended\":{\"id\":\"$id-1-2\"}}"
  echo "{\"restarted\":{\"version\":null,\"keeps\":[]}}"
  echo "Restarted $f: its server didn't answer, so it was ended, and the edits it hadn't saved were lost"
  exit 0;;
esac
echo "{\"hung\":{\"pid\":$id,\"started\":1,\"socket\":2,\"id\":\"$id-1-2\"}}"
echo "cellix server: the server for $f (process $id) doesn't answer. Ending it loses the edits it hadn't saved. \`cellix server restart --force $f\` ends it and starts it again" >&2
exit 5"#,
        ),
    );
    crate::TEST_CLI.with(|c| *c.borrow_mut() = Some(hung.clone()));
    let mut folders = Vec::new();
    for name in ["orchard", "grove"] {
        let folder = home.join(name);
        std::fs::create_dir(&folder).unwrap();
        let idle = Terminal::pending(
            Profile::Local {
                executable: hung.clone(),
                directory: folder.clone(),
                theme: "dark".into(),
            },
            Some(format!("runtime-{name}")),
            true,
        );
        let mut tab = tab(&folder, false, idle);
        tab.entry.name = name.into();
        app.tabs.push(tab);
        folders.push(folder);
    }
    app.restart_workspace_server(0, None);
    app.restart_workspace_server(1, None);
    run_until(&mut app, &ctx, "asked about both", &|a| a.hung.len() == 2);
    // Asked in the order their machines answered, which two restarts at once don't fix.
    let asked_about = |name: &str| {
        app.hung
            .iter()
            .find(|hung| hung.entry.name == name)
            .unwrap_or_else(|| panic!("no question about {name}"))
            .clone()
    };
    let (orchard, grove) = (asked_about("orchard"), asked_about("grove"));
    assert_ne!(orchard.id, grove.id);
    assert_eq!(
        (orchard.expect.as_str(), grove.expect.as_str()),
        ("11-1-2", "22-1-2")
    );

    // The later one answered first: the earlier still waits, as it was.
    app.answer_hung(grove.id, true);
    assert_eq!(app.hung.len(), 1);
    assert_eq!(app.hung[0].id, orchard.id);
    run_until(
        &mut app,
        &ctx,
        "ended the one it was asked about",
        &|a| matches!(&a.tabs[1].client.restart, Some(Restart::Done(said)) if said.contains("Unsaved edits were lost")),
    );
    let asked = std::fs::read_to_string(home.join("asked")).unwrap();
    assert_eq!(
        asked.lines().last().unwrap(),
        format!(
            "server restart --force --expect=22-1-2 --runtime=runtime-grove -- {}",
            folders[1].display()
        )
    );
    // An answer to a question that's gone does nothing; Cancel ends nothing.
    app.answer_hung(grove.id, true);
    app.answer_hung(orchard.id, false);
    assert!(app.hung.is_empty());
    assert_eq!(app.tabs[0].client.restart, None);
    let asked = std::fs::read_to_string(home.join("asked")).unwrap();
    assert_eq!(asked.lines().count(), 3, "{asked}");
    // Its forced end is followed on the runtime it ended, and only that one's.
    let followed: Vec<_> = app.following.iter().map(|f| f.runtime.as_str()).collect();
    assert_eq!(followed, ["runtime-grove"]);
}

/// A question, and what comes of the restart it asks about, belong to the workspace tab that
/// asked, on the server it was on then: a bookmark closed and opened again meanwhile is another
/// tab, whose server was never asked about. The answer found its tab by bookmark alone, and
/// ended the server the new one was on by then (restart review, 4).
#[test]
fn a_question_answered_after_its_tab_was_opened_again_ends_nothing() {
    let dir = tempfile::tempdir_in("/tmp").unwrap();
    let home = dir.path().canonicalize().unwrap();
    let ctx = Context::default();
    let mut app = crate::Desktop::load(home.join("desktop.json"), &ctx).unwrap();
    let hung = cli(
        &home,
        "hung",
        Some(
            r#"echo "$*" >> "$HOME/asked"
for f do :; done
echo "{\"hung\":{\"pid\":11,\"started\":1,\"socket\":2,\"id\":\"11-1-2\"}}"
echo "cellix server: the server for $f (process 11) doesn't answer. Ending it loses the edits it hadn't saved. \`cellix server restart --force $f\` ends it and starts it again" >&2
exit 5"#,
        ),
    );
    crate::TEST_CLI.with(|c| *c.borrow_mut() = Some(hung.clone()));
    let folder = home.join("orchard");
    std::fs::create_dir(&folder).unwrap();
    let opened = |runtime: &str| {
        tab(
            &folder,
            false,
            Terminal::pending(
                Profile::Local {
                    executable: hung.clone(),
                    directory: folder.clone(),
                    theme: "dark".into(),
                },
                Some(runtime.into()),
                true,
            ),
        )
    };
    app.tabs.push(opened("runtime-a"));
    app.restart_workspace_server(0, None);
    run_until(&mut app, &ctx, "asked", &|a| a.hung.len() == 1);
    let asked = app.hung[0].clone();
    // Closed and opened again, on another server by now.
    app.tabs[0] = opened("runtime-b");
    app.answer_hung(asked.id, true);
    for _ in 0..20 {
        app.take_restarts();
        thread::sleep(Duration::from_millis(20));
    }
    let said = std::fs::read_to_string(home.join("asked")).unwrap();
    assert_eq!(
        said.lines().count(),
        1,
        "the tab opened again was restarted: {said}"
    );
    assert_eq!(app.tabs[0].client.restart, None);
}

/// A restart that would end what can't move to a new server, as an agent's conversation over
/// ACP or a terminal no host holds, asks first and names them in the person's words. Return is
/// Cancel, which runs nothing more; Restart Anyway runs it again with `--anyway` (Codex's
/// restart review, 3).
#[test]
fn a_restart_that_would_end_what_cant_move_asks_and_return_cancels() {
    let dir = tempfile::tempdir_in("/tmp").unwrap();
    let home = dir.path().canonicalize().unwrap();
    let ctx = Context::default();
    let staying = cli(
        &home,
        "staying",
        Some(
            r#"echo "$*" >> "$HOME/asked"
case "$*" in *--anyway*) echo "Restarted"; exit 0;; esac
echo '{"ending":["Claude Code'"'"'s conversation","the shell in Terminal 2"]}'
echo "cellix server: orchard wasn't restarted: restarting ends what can't move" >&2
exit 6"#,
        ),
    );
    crate::TEST_CLI.with(|c| *c.borrow_mut() = Some(staying.clone()));
    let mut app = crate::Desktop::load(home.join("desktop.json"), &ctx).unwrap();
    let folder = home.join("orchard");
    std::fs::create_dir(&folder).unwrap();
    let client = Terminal::pending(
        Profile::Local {
            executable: staying.clone(),
            directory: folder.clone(),
            theme: "dark".into(),
        },
        Some("runtime-orchard".into()),
        true,
    );
    app.tabs.push(tab(&folder, false, client));
    let asked = || std::fs::read_to_string(home.join("asked")).unwrap_or_default();

    app.restart_workspace_server(0, None);
    run_until(&mut app, &ctx, "asked", &|a| !a.hung.is_empty());
    let question = app.hung[0].clone();
    assert!(question.ending);
    assert_eq!(
        question.ends,
        "Claude Code’s conversation and the shell in Terminal 2 can’t move to the new server, \
         so restarting ends them. Everything else moves."
    );
    assert_eq!(app.tabs[0].client.restart, None);
    // Return answers Cancel.
    let mut input = egui::RawInput::default();
    input.events.push(egui::Event::Key {
        key: egui::Key::Enter,
        modifiers: egui::Modifiers::NONE,
        physical_key: None,
        pressed: true,
        repeat: false,
    });
    let mut out = ctx.run_ui(input, |ui| app.hung_dialog(ui.ctx()));
    out.textures_delta.clear();
    assert!(app.hung.is_empty(), "Return didn't answer the question");
    std::thread::sleep(Duration::from_millis(300));
    app.take_restarts();
    assert_eq!(asked().lines().count(), 1, "{}", asked());

    // Asked again and told to, it restarts, ending them.
    app.restart_workspace_server(0, None);
    run_until(&mut app, &ctx, "asked again", &|a| !a.hung.is_empty());
    let question = app.hung[0].clone();
    app.answer_hung(question.id, true);
    run_until(&mut app, &ctx, "restarted", &|a| {
        matches!(&a.tabs[0].client.restart, Some(Restart::Done(_)))
    });
    let lines: Vec<String> = asked().lines().map(str::to_owned).collect();
    assert_eq!(lines.len(), 3, "{lines:?}");
    assert!(
        lines[2].starts_with("server restart --anyway "),
        "{lines:?}"
    );
}
