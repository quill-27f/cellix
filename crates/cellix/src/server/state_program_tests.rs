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
