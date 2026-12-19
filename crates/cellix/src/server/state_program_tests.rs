//! Programs on the state route (1.23) through the real codec: a window watching a program in
//! the side pane holds its screen as the server's emulator has it, line by number, and is sent
//! only the lines that changed.

use super::state_harness::*;
use super::*;
use cellix_wire::state::{Lines, ObjectId, program};

/// A workspace with a program in the side pane that prints forty lines, waits for the file
/// `go`, then prints two more.
fn with_program() -> (tempfile::TempDir, Core, ObjectId) {
    let (dir, mut core) = two_files();
    let script = "i=1; while [ $i -le 40 ]; do echo \"line $i\"; i=$((i+1)); done; \
                  while [ ! -f go ]; do sleep 0.02; done; echo more one; echo more two; sleep 60";
    core.app_mut().start_stand_in("Codex", script);
    let id = core.app().state_shell().programs[0].id;
    (dir, core, id)
}

/// The screen a window holds of program `id`, as rows, or none until its head came.
fn held_screen(client: &StateClient, id: ObjectId) -> Option<Vec<program::Row>> {
    let prog = client.state.replica.program(id)?;
    let screen = prog.screen();
    Some(
        (screen.start..screen.end)
            .map(|at| prog.line(at).cloned().unwrap_or_default())
            .collect(),
    )
}

fn session(core: &Core, id: ObjectId) -> &crate::dock::Session {
    core.app().state_session(id).unwrap()
}

fn printed(core: &Core, id: ObjectId, words: &str) -> bool {
    (session(core, id).shown_rows().iter()).any(|r| r.text().contains(words))
}

/// The side pane's programs are listed in the shell, and one a window watches comes to it as
/// data: its head as the server's emulator has it and its screen's rows, line by number, the
/// same rows the frame route paints. When it prints two more lines, the lines already held
/// keep their numbers, so the batch carries only the lines that changed, not the screen. A
/// program let go of sends nothing more.
#[test]
fn a_watched_program_comes_to_a_state_window_as_numbered_lines() {
    let (dir, mut core, id) = with_program();
    let mut client = StateClient::attach(&mut core, (100, 30));
    let deadline = Instant::now() + std::time::Duration::from_secs(60);
    while !printed(&core, id, "line 40") {
        assert!(Instant::now() < deadline, "the program never printed");
        settle(&mut core, &mut [&mut client]);
    }
    let tab = &client.state.replica.shell.programs;
    assert_eq!(tab.len(), 1, "{tab:?}");
    assert_eq!((tab[0].id, tab[0].name.as_str()), (id, "Codex"));

    let watch = client
        .state
        .replica
        .watch_program(id, vec![Lines::new(0, 0)]);
    client.send(&ClientMsg::Watch(watch));
    settle_until(&mut core, &mut [&mut client], |c| {
        held_screen(c[0], id).is_some_and(|rows| rows.iter().any(|r| r.text() == "line 40"))
    });
    let held = held_screen(&client, id).unwrap();
    assert_eq!(
        held,
        session(&core, id).shown_rows(),
        "the screen, row for row"
    );
    let head = client.state.replica.program(id).unwrap().head.clone();
    assert_eq!(head, session(&core, id).program_head());
    assert!(head.cursor.is_some(), "{head:?}");

    let before = client.program_lines;
    std::fs::write(dir.path().join("go"), "").unwrap();
    settle_until(&mut core, &mut [&mut client], |c| {
        held_screen(c[0], id).is_some_and(|rows| rows.iter().any(|r| r.text() == "more two"))
    });
    let held = held_screen(&client, id).unwrap();
    assert_eq!(held, session(&core, id).shown_rows());
    let sent = client.program_lines - before;
    assert!(
        (2..=4).contains(&sent),
        "only the new lines and the cursor's go, not the screen of {}: {sent}",
        head.rows
    );
    assert_eq!(core.grid_draws(), 0, "no grid drawn for a state client");

    let watch = client.state.replica.unwatch_program(id);
    client.send(&ClientMsg::Watch(watch));
    settle(&mut core, &mut [&mut client]);
    let before = client.program_lines;
    // Numbered again, as another window's watch would: its head changes.
    core.app_mut().state_count(&[id].into());
    let deadline = Instant::now() + std::time::Duration::from_secs(5);
    while Instant::now() < deadline {
        settle(&mut core, &mut [&mut client]);
        std::thread::sleep(std::time::Duration::from_millis(20));
        if session(&core, id).program_head() != head {
            break;
        }
    }
    assert_eq!(
        client.program_lines, before,
        "a program let go of sends nothing"
    );
}

/// A 1.22 window isn't told of programs: its shell has none and its start names no kind it
/// can't read.
#[test]
fn a_window_from_before_programs_is_not_told_of_them() {
    let (_dir, mut core, _id) = with_program();
    let (server, mut conn) = cellix_wire::Pipe::pair();
    conn.send(&hello(22, cellix_wire::state::VERSION, (100, 30)))
        .unwrap();
    core.connect(server).unwrap();
    let mut said = Vec::new();
    for _ in 0..6 {
        core.step(Instant::now());
        while let Some(msg) = conn.try_recv() {
            said.push(msg);
        }
    }
    let start = said.iter().find_map(|m| match m {
        ServerMsg::StateStart(start) => Some(start.clone()),
        _ => None,
    });
    let start = start.expect("a state start");
    assert!(!start.kinds.iter().any(|k| k == "Program"), "{start:?}");
    let shells: Vec<_> = (said.iter())
        .flat_map(|m| match m {
            ServerMsg::Snapshot(s) => (s.objects.iter())
                .filter_map(|o| match o {
                    cellix_wire::state::Object::Shell(shell) => Some(shell.clone()),
                    _ => None,
                })
                .collect::<Vec<_>>(),
            ServerMsg::Delta(d) => (d.changes.iter())
                .filter_map(|c| match c {
                    cellix_wire::state::Change::Shell(shell) => Some(shell.clone()),
                    _ => None,
                })
                .collect(),
            _ => Vec::new(),
        })
        .collect();
    assert!(!shells.is_empty());
    assert!(shells.iter().all(|s| s.programs.is_empty()), "{shells:?}");
}

/// What a state window types, pastes and presses goes to the program as the frame route's
/// would, the press at its cell where the program takes the mouse; and the window sizes the
/// program once it has acted on it, as the frame window that acted last does, with the size
/// its area asked for before.
#[test]
fn a_state_window_types_pastes_presses_and_sizes_a_program() {
    use cellix_components::state::window::Said;
    use cellix_wire::state::Action;
    use cellix_wire::{Key, Mods, MouseKind};

    let (_dir, mut core) = two_files();
    let script = "printf 'ready\\n'; IFS= read -r a; echo \"got [$a]\"; \
                  IFS= read -r b; echo \"pasted [$b]\"; \
                  printf '\\033[?1000h\\033[?1006h'; echo mice; IFS= read -r c; \
                  case \"$c\" in *'<0;4;2M'*) echo 'pressed at 4,2';; *) echo missed;; esac; \
                  sleep 60";
    core.app_mut().start_stand_in("Codex", script);
    let id = core.app().state_shell().programs[0].id;
    let mut client = StateClient::attach(&mut core, (100, 30));
    let wait = |core: &mut Core, client: &mut StateClient, words: &str| {
        let deadline = Instant::now() + std::time::Duration::from_secs(30);
        while !printed(core, id, words) {
            assert!(Instant::now() < deadline, "never printed {words:?}");
            settle(core, &mut [client]);
        }
    };
    let act = |client: &mut StateClient, actions: Vec<Action>| {
        let said = actions.into_iter().map(Said::Act).collect();
        let out = client.state.window.program_out(id, said);
        client.out(out);
    };
    let key = |key| Action::Key {
        key,
        mods: Mods::default(),
    };
    wait(&mut core, &mut client, "ready");

    // Its area's size, asked before it has acted: not the program's yet.
    let before = session(&core, id).size();
    act(
        &mut client,
        vec![Action::Resize {
            columns: 50,
            rows: 10,
        }],
    );
    settle(&mut core, &mut [&mut client]);
    assert_eq!(session(&core, id).size(), before);

    act(
        &mut client,
        vec![key(Key::Char('h')), key(Key::Char('i')), key(Key::Enter)],
    );
    wait(&mut core, &mut client, "got [hi]");
    assert_eq!(session(&core, id).size(), (50, 10), "sized once it acted");

    act(
        &mut client,
        vec![Action::Paste("pa ste".into()), key(Key::Enter)],
    );
    wait(&mut core, &mut client, "pasted [pa ste]");

    wait(&mut core, &mut client, "mice");
    let press = |kind| Action::Mouse {
        kind,
        column: 3,
        row: 1,
        fine: (3.5, 1.5),
        mods: Mods::default(),
    };
    act(
        &mut client,
        vec![
            press(MouseKind::Left),
            press(MouseKind::Up),
            key(Key::Enter),
        ],
    );
    wait(&mut core, &mut client, "pressed at 4,2");
    assert!(
        client.state.window.said.is_none(),
        "{:?}",
        client.state.window.said
    );

    // A frame window that acts takes the sizing back: its pane's size, not the state
    // window's.
    let (server, mut frames) = cellix_wire::Pipe::pair();
    frames
        .send(&hello(cellix_wire::MINOR, 0, (120, 40)))
        .unwrap();
    core.connect(server).unwrap();
    for _ in 0..6 {
        core.step(Instant::now());
        while frames.try_recv().is_some() {}
    }
    assert_eq!(session(&core, id).size(), (50, 10), "not before it acts");
    frames
        .send(&ClientMsg::Input(cellix_wire::Input::Key {
            key: Key::Esc,
            mods: Mods::default(),
            repeat: false,
        }))
        .unwrap();
    for _ in 0..6 {
        core.step(Instant::now());
        while frames.try_recv().is_some() {}
    }
    assert_ne!(
        session(&core, id).size(),
        (50, 10),
        "the frame window's again"
    );
}

/// Find in a program a state window watches goes through all its numbered lines, history and
/// screen, as the frame route's Find does, and comes back as matches by line number in the
/// numbering it was found in.
#[test]
fn find_in_a_program_comes_back_by_line_number() {
    use cellix_components::state::window::Said;
    use cellix_wire::state::Action;

    let (_dir, mut core, id) = with_program();
    let mut client = StateClient::attach(&mut core, (100, 30));
    let deadline = Instant::now() + std::time::Duration::from_secs(60);
    while !printed(&core, id, "line 40") {
        assert!(Instant::now() < deadline, "the program never printed");
        settle(&mut core, &mut [&mut client]);
    }
    let watch = client
        .state
        .replica
        .watch_program(id, vec![Lines::new(0, 0)]);
    client.send(&ClientMsg::Watch(watch));
    settle_until(&mut core, &mut [&mut client], |c| {
        held_screen(c[0], id).is_some_and(|rows| rows.iter().any(|r| r.text() == "line 40"))
    });
    let out = (client.state.window).program_out(id, vec![Said::Act(Action::Find("line 3".into()))]);
    client.out(out);
    settle_until(&mut core, &mut [&mut client], |c| {
        c[0].state
            .replica
            .program(id)
            .is_some_and(|p| p.found.is_some())
    });
    let prog = client.state.replica.program(id).unwrap();
    let (epoch, found) = prog.found.clone().unwrap();
    assert_eq!(epoch, prog.head.epoch);
    // "line 3" and "line 30" to "line 39".
    assert_eq!(found.len(), 11, "{found:?}");
    for f in &found {
        let row = session(&core, id).row(f.line).expect("a numbered line");
        let text: String = row.text().chars().skip(usize::from(f.column)).collect();
        assert!(
            text.starts_with("line 3"),
            "line {}: {:?}",
            f.line,
            row.text()
        );
        assert_eq!(f.columns, 6);
    }
    assert!(
        client.state.window.said.is_none(),
        "{:?}",
        client.state.window.said
    );
}

/// What a program copies through the terminal's clipboard (OSC 52) just after a state
/// window's key reaches that window's clipboard, as it would a frame window's: the window
/// pressed, so the copy is its.
#[test]
fn a_programs_copy_after_a_state_windows_key_reaches_its_clipboard() {
    use cellix_components::state::window::Said;
    use cellix_wire::state::Action;
    use cellix_wire::{Key, Mods};

    let (_dir, mut core) = two_files();
    let script = "printf 'ready\\n'; IFS= read -r a; \
                  printf '\\033]52;c;Y29waWVkIHRleHQ=\\a'; echo done; sleep 60";
    core.app_mut().start_stand_in("Codex", script);
    let id = core.app().state_shell().programs[0].id;
    let mut client = StateClient::attach(&mut core, (100, 30));
    let deadline = Instant::now() + std::time::Duration::from_secs(30);
    while !printed(&core, id, "ready") {
        assert!(Instant::now() < deadline, "never ready");
        settle(&mut core, &mut [&mut client]);
    }
    let watch = client
        .state
        .replica
        .watch_program(id, vec![Lines::new(0, 0)]);
    client.send(&ClientMsg::Watch(watch));
    let out = client.state.window.program_out(
        id,
        vec![Said::Act(Action::Key {
            key: Key::Enter,
            mods: Mods::default(),
        })],
    );
    client.out(out);
    settle_until(&mut core, &mut [&mut client], |c| !c[0].copied.is_empty());
    assert_eq!(client.copied, ["copied text"]);
}
