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
            // The cache apart from the stand-in `cellix` beside it, which as its `cellix`
            // folder made every server say its kept tabs can't be read.
            "export HOME='{h}' XDG_CACHE_HOME='{h}/cache' CELLIX_APART=session\n{run}",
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
export TMPDIR="$HOME" XDG_CONFIG_HOME="$HOME/.config" XDG_CACHE_HOME="$HOME/cache" CELLIX_APART=session
# A server started while this is here says it's an older Cellix (#109).
[ -e "$HOME/pose-old" ] && export CELLIX_VERSION_FOR_TEST=0.38.0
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
        .env("XDG_CACHE_HOME", home.join("cache"))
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
    // The shell makes the file before it writes its line.
    let asked = || std::fs::read_to_string(home.join("asked")).unwrap_or_default();
    run_until(&mut app, &ctx, "asked", &|_| asked().ends_with('\n'));
    let asked = asked();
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

/// Frames of Desktop's own with `events`, as it draws the workspace in front.
fn draw(app: &mut crate::Desktop, ctx: &Context, events: Vec<egui::Event>) {
    for tab in &mut app.tabs {
        tab.tick(ctx);
    }
    let input = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(1230., 720.),
        )),
        events,
        ..Default::default()
    };
    crate::tests::headless(ctx, input, |ui| app.draw(ui));
    app.take_offers();
    app.take_restarts();
}

/// The middle of column `x` of row `y` of the workspace's grid, in points.
fn point(view: &crate::cellix_view::CellixView, x: f32, y: u16) -> egui::Pos2 {
    let layout = view.layout().unwrap();
    let px = layout.origin.x + x * layout.cell.width as f32 / layout.scale;
    let rows: Vec<f32> = (0..720 * 4)
        .map(|q| layout.origin.y + q as f32 / 4.)
        .filter(|&py| {
            view.place(egui::pos2(px, py))
                .is_some_and(|(_, r)| r as u16 == y)
        })
        .collect();
    assert!(
        !rows.is_empty(),
        "no row {y}: {:?}, grid {:?}, at the top {:?}, the foot {:?}",
        (
            layout.origin,
            layout.cell,
            layout.rows,
            layout.under,
            layout.scale
        ),
        view.grid().map(|g| (g.width(), g.height(), g.foot)),
        view.place(egui::pos2(px, layout.origin.y + 1.)),
        view.place(egui::pos2(px, layout.origin.y + 700.)),
    );
    egui::pos2(px, (rows[0] + rows[rows.len() - 1]) / 2.)
}

/// A workspace whose server an older Cellix started is offered Desktop's own, on its bar, as a
/// newer Cellix installed is (#116): "Cellix <Desktop's> is ready · Restart Server". A press
/// restarts the server through Restart Workspace Server, the workspace follows the new one,
/// which is Desktop's Cellix, and the bar offers nothing more (#109).
#[test]
fn an_older_servers_bar_offers_desktops_cellix_and_a_press_restarts_into_it() {
    offer_and_restart(false, false);
}

/// The same over SSH, where the Cellix Desktop installs on the machine is the one ready.
#[test]
fn over_ssh_an_older_servers_bar_offers_desktops_cellix_and_a_press_restarts_into_it() {
    offer_and_restart(true, false);
}

/// Once the offer's restart is done, an older server again is one an older Cellix's window
/// started as it reconnected: pressing again would only race it again, so that's said in the
/// offer's place, with nothing to press (#109 review).
#[test]
fn an_older_server_back_after_the_offers_restart_is_said_not_offered_again() {
    offer_and_restart(false, true);
}

fn offer_and_restart(remote: bool, back: bool) {
    let dir = tempfile::tempdir_in("/tmp").unwrap();
    let home = dir.path().canonicalize().unwrap();
    let here = cli(&home, "cellix", None);
    crate::TEST_CLI.with(|c| *c.borrow_mut() = Some(here));
    let pose = home.join("pose-old");
    std::fs::write(&pose, "").unwrap();
    // The first server says it's an older Cellix; the restart starts this build's.
    let (mut app, ctx, first) = live(&home, remote, &[("CELLIX_VERSION_FOR_TEST", "0.38.0")]);
    app.current = 0;
    app.page = crate::Page::Session;
    let mine = crate::cellix_view::CellixView::mine();
    let offered = |app: &crate::Desktop| {
        app.tabs[0]
            .client
            .view
            .as_ref()
            .and_then(|v| v.offer_drawn())
            .map(|(said, y, at, end)| (said.to_string(), y, at, end))
    };
    // Drawn on a grid that fits the pane, as the server sends once it has heard its size.
    let fits = |app: &crate::Desktop| {
        app.tabs[0].client.view.as_ref().is_some_and(|v| {
            v.layout().is_some_and(|l| {
                v.grid()
                    .is_some_and(|g| (g.width(), g.height()) == (l.cols, l.rows))
            })
        })
    };
    let until = Instant::now() + Duration::from_secs(60);
    while offered(&app).is_none() || !fits(&app) {
        assert!(
            Instant::now() < until,
            "never offered: {:?}, wanted to: {:?}, shown: {:?}\n{}",
            app.tabs[0].client.view.as_ref().and_then(|v| v.welcome()),
            app.tabs[0].client.view.as_ref().map(|v| v.offers_newer()),
            app.tabs[0]
                .client
                .view
                .as_ref()
                .map(|v| v.layout().is_some()),
            app.tabs[0]
                .client
                .view
                .as_ref()
                .map(|v| v.offer_explained())
                .unwrap_or_default()
        );
        draw(&mut app, &ctx, Vec::new());
        thread::sleep(Duration::from_millis(20));
    }
    let (said, y, at, end) = offered(&app).unwrap();
    let ready = if remote {
        format!("Cellix {mine} is ready on fixture · ")
    } else {
        format!("Cellix {mine} is ready · ")
    };
    assert_eq!(said, ready);
    std::fs::remove_file(&pose).unwrap();
    // None while the server is being restarted.
    app.tabs[0].client.restart = Some(Restart::Running);
    draw(&mut app, &ctx, Vec::new());
    draw(&mut app, &ctx, Vec::new());
    assert_eq!(offered(&app), None, "offered while its server restarts");
    app.tabs[0].client.restart = None;
    draw(&mut app, &ctx, Vec::new());
    draw(&mut app, &ctx, Vec::new());
    assert_eq!(offered(&app), Some((said, y, at, end)));

    let on = point(
        app.tabs[0].client.view.as_ref().unwrap(),
        (f32::from(at) + f32::from(end)) / 2.,
        y,
    );
    for pressed in [true, false] {
        draw(
            &mut app,
            &ctx,
            vec![
                egui::Event::PointerMoved(on),
                egui::Event::PointerButton {
                    pos: on,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
    }
    assert!(
        app.tabs[0].client.restart.is_some(),
        "the press didn't restart the server"
    );
    restarted(&mut app, &ctx, &first, "Workspace server restarted");
    // The new server is Desktop's own Cellix: nothing more to offer.
    let until = Instant::now() + Duration::from_secs(10);
    loop {
        draw(&mut app, &ctx, Vec::new());
        let version = app.tabs[0]
            .client
            .view
            .as_ref()
            .and_then(|v| v.welcome().map(|w| w.version.clone()));
        if version.as_deref() == Some(mine) {
            break;
        }
        assert!(Instant::now() < until, "the new server says {version:?}");
        thread::sleep(Duration::from_millis(20));
    }
    for _ in 0..5 {
        draw(&mut app, &ctx, Vec::new());
    }
    assert_eq!(offered(&app), None, "offered still once restarted into it");
    if back {
        // An older window gets there first: a restart by an older Cellix, its own server
        // started in the folder's place, as a window of that Cellix reconnecting does.
        let folder = home.join("orchard");
        let older = std::process::Command::new(cellix())
            .args(["server", "restart", "--start"])
            .arg(&folder)
            .env("HOME", &home)
            .env("XDG_CACHE_HOME", home.join("cache"))
            .env("CELLIX_APART", "session")
            .env("CELLIX_VERSION_FOR_TEST", "0.38.0")
            .stdin(std::process::Stdio::null())
            .output()
            .unwrap();
        assert!(older.status.success(), "{older:?}");
        let again = crate::cellix_view::offer::again("0.38.0", None);
        let until = Instant::now() + Duration::from_secs(60);
        loop {
            draw(&mut app, &ctx, Vec::new());
            let shown = offered(&app);
            if shown.as_ref().is_some_and(|(said, ..)| *said == again[0]) {
                break;
            }
            assert!(
                Instant::now() < until,
                "never said an older window started it again: {shown:?}, {:?}",
                app.tabs[0]
                    .client
                    .view
                    .as_ref()
                    .and_then(|v| v.welcome().map(|w| w.version.clone()))
            );
            thread::sleep(Duration::from_millis(20));
        }
        // Nothing to press on it.
        let (_, y, at, end) = offered(&app).unwrap();
        let on = point(
            app.tabs[0].client.view.as_ref().unwrap(),
            (f32::from(at) + f32::from(end)) / 2.,
            y,
        );
        for pressed in [true, false] {
            draw(
                &mut app,
                &ctx,
                vec![
                    egui::Event::PointerMoved(on),
                    egui::Event::PointerButton {
                        pos: on,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
            );
        }
        assert!(
            !matches!(app.tabs[0].client.restart, Some(Restart::Running)),
            "a press on the note restarted the server"
        );
    }
    app.tabs[0].client.disconnect();
    TEST_SSH_PATH.with(|path| *path.borrow_mut() = None);
}

/// Live, over a real SSH link to Linux in Docker: a server an older Cellix release started on
/// the far machine, where Desktop's own Cellix is installed, is offered Desktop's on its bar. A
/// press restarts it through Restart Workspace Server, the edit not yet saved is kept, and the
/// bar offers nothing more (#109).
///
/// Needs the fixture `harness/live/old-server.sh` makes: `CELLIX_RESTART_SSH` names a folder
/// holding `id` (a key), `known` (the host's keys) and `port`; on the machine, `cellix` is this
/// build and an older release serves `~/work`.
#[test]
#[ignore = "needs the Docker sshd fixture (CELLIX_RESTART_SSH)"]
fn live_over_ssh_an_old_release_is_offered_desktops_cellix_and_keeps_an_edit() {
    let fixture = PathBuf::from(std::env::var("CELLIX_RESTART_SSH").expect("CELLIX_RESTART_SSH"));
    let port = std::fs::read_to_string(fixture.join("port")).unwrap();
    let ssh = format!(
        "-F /dev/null -i '{}' -o IdentitiesOnly=yes -o BatchMode=yes -o UserKnownHostsFile='{}' \
         -p {} dev@127.0.0.1",
        fixture.join("id").display(),
        fixture.join("known").display(),
        port.trim()
    );
    let far = |script: &str| {
        let out = Command::new("/bin/sh")
            .arg("-c")
            .arg(format!("/usr/bin/ssh {ssh} \"$0\""))
            .arg(script)
            .output()
            .unwrap();
        assert!(out.status.success(), "{script}: {out:?}");
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    };
    let old = far("/opt/old/cellix --version");
    let mine = crate::cellix_view::CellixView::mine();
    assert_ne!(
        old,
        format!("cellix {mine}"),
        "the far machine's server isn't older"
    );
    let notes = far("cat ~/work/notes.txt");

    let dir = tempfile::tempdir_in("/tmp").unwrap();
    let home = dir.path().canonicalize().unwrap();
    // Desktop's `ssh` reaches the fixture whatever machine it names, as the far machine.
    let bin = home.join("bin");
    std::fs::create_dir(&bin).unwrap();
    executable(
        &bin,
        "ssh",
        &format!("for remote do :; done\nexec /usr/bin/ssh {ssh} \"$remote\""),
    );
    TEST_SSH_PATH.with(|path| {
        *path.borrow_mut() = Some(
            std::env::join_paths([bin.as_path(), Path::new("/usr/bin"), Path::new("/bin")])
                .unwrap(),
        )
    });
    let ctx = Context::default();
    let mut app = crate::Desktop::load(home.join("desktop.json"), &ctx).unwrap();
    let client = Terminal::workspace(
        Profile::Ssh {
            alias: "fixture".into(),
            keepalive: 5,
            directory: "~/work".into(),
            theme: "dark".into(),
        },
        None,
        true,
    );
    app.tabs.push(tab(Path::new("work"), true, client));
    app.current = 0;
    app.page = crate::Page::Session;
    run_until(&mut app, &ctx, "opened", &|a| {
        a.tabs[0].client.live() && runtime(&a.tabs[0].client).is_some()
    });
    let first = runtime(&app.tabs[0].client).unwrap();
    let version = |app: &crate::Desktop| {
        app.tabs[0]
            .client
            .view
            .as_ref()
            .and_then(|v| v.welcome().map(|w| w.version.clone()))
    };
    assert_eq!(
        version(&app).map(|v| format!("cellix {v}")),
        Some(old.clone())
    );

    // An edit, not saved.
    let send = |app: &mut crate::Desktop, msg: cellix_wire::ClientMsg| {
        assert!(app.tabs[0].client.view.as_mut().unwrap().send(&msg));
    };
    send(
        &mut app,
        cellix_wire::ClientMsg::Command(cellix_wire::WireCommand::OpenFile("notes.txt".into())),
    );
    let shows = |app: &crate::Desktop, words: &str| {
        app.tabs[0]
            .client
            .view
            .as_ref()
            .and_then(|v| v.grid())
            .is_some_and(|g| g.text().contains(words))
    };
    run_until(&mut app, &ctx, "opened notes.txt", &|a| shows(a, &notes));
    let edit = "kept across the restart ";
    send(
        &mut app,
        cellix_wire::ClientMsg::Input(cellix_wire::Input::Text(edit.into())),
    );
    run_until(&mut app, &ctx, "showed the edit", &|a| {
        shows(a, edit.trim())
    });

    // The offer, on a grid that fits the pane.
    let offered = |app: &crate::Desktop| {
        app.tabs[0]
            .client
            .view
            .as_ref()
            .and_then(|v| v.offer_drawn())
            .map(|(said, y, at, end)| (said.to_string(), y, at, end))
    };
    let fits = |app: &crate::Desktop| {
        app.tabs[0].client.view.as_ref().is_some_and(|v| {
            v.layout().is_some_and(|l| {
                v.grid()
                    .is_some_and(|g| (g.width(), g.height()) == (l.cols, l.rows))
            })
        })
    };
    let until = Instant::now() + Duration::from_secs(60);
    while offered(&app).is_none() || !fits(&app) {
        assert!(Instant::now() < until, "never offered");
        draw(&mut app, &ctx, Vec::new());
        thread::sleep(Duration::from_millis(20));
    }
    let (said, y, at, end) = offered(&app).unwrap();
    assert_eq!(said, format!("Cellix {mine} is ready on fixture · "));
    let on = point(
        app.tabs[0].client.view.as_ref().unwrap(),
        (f32::from(at) + f32::from(end)) / 2.,
        y,
    );
    for pressed in [true, false] {
        draw(
            &mut app,
            &ctx,
            vec![
                egui::Event::PointerMoved(on),
                egui::Event::PointerButton {
                    pos: on,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
    }
    assert!(
        app.tabs[0].client.restart.is_some(),
        "the press didn't restart the server"
    );
    restarted(&mut app, &ctx, &first, "Workspace server restarted");
    run_until(&mut app, &ctx, "followed Desktop's Cellix", &|a| {
        version(a).as_deref() == Some(mine)
    });
    // The edit is still there, still not saved, and nothing more is offered.
    run_until(&mut app, &ctx, "kept the edit", &|a| shows(a, edit.trim()));
    assert_eq!(far("cat ~/work/notes.txt"), notes);
    for _ in 0..5 {
        draw(&mut app, &ctx, Vec::new());
    }
    assert_eq!(offered(&app), None, "offered still once restarted into it");
    app.tabs[0].client.disconnect();
    TEST_SSH_PATH.with(|path| *path.borrow_mut() = None);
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
