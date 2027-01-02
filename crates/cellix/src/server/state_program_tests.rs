//! Programs on the state route (1.30) through the real codec: a window watching a program in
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

/// A window from before 1.30 (1.29, the last 0.39 may reach) isn't told of programs: its shell has none and its start names no kind it
/// can't read.
#[test]
fn a_window_from_before_programs_is_not_told_of_them() {
    let (_dir, mut core, _id) = with_program();
    let (server, mut conn) = cellix_wire::Pipe::pair();
    conn.send(&hello(29, cellix_wire::state::VERSION, (100, 30)))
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
                    cellix_wire::state::Object::Shell(shell) => Some(shell.as_ref().clone()),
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

/// A project opened again with its agent still running starts with the keyboard in the agent,
/// as on frames: what was typed first went into the file in front. A file named at the command
/// line keeps the keyboard, and a terminal in front doesn't take it.
#[test]
#[cfg(unix)]
fn a_state_windows_first_keys_go_to_the_agent_in_front() {
    use cellix_wire::WireCommand;
    for (program, named, file) in [
        ("Claude Code", false, "one\n"),
        ("Claude Code", true, "go onone\n"),
        ("Terminal", false, "go onone\n"),
    ] {
        let (_dir, mut core) = core_with(&[("a.txt", "one\n")]);
        core.app_mut().start_stand_in(program, "exec cat");
        let mut a = StateClient::attach(&mut core, (140, 40));
        if named {
            a.send(&ClientMsg::Command(WireCommand::OpenFile("a.txt".into())));
        }
        settle(&mut core, &mut [&mut a]);
        a.typed("go on");
        let id = core.app().state_shell().tabs[0].id;
        settle_until(&mut core, &mut [&mut a], |c| {
            c[0].grid.text().contains("go on")
        });
        settle(&mut core, &mut [&mut a]);
        let text = core.app().state_buffer(id).unwrap().text();
        assert_eq!(text, file, "{program}, named: {named}");
    }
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

/// A picture a watched program shows comes to the window by line number, its bytes once as a
/// bitmap through the frame route's ledger once it's in the window's view, within the
/// window's budget for pictures; one
/// bigger than that budget comes as a placement saying why, without its bytes; and a window
/// that doesn't watch the program is sent none of it.
#[test]
fn a_watched_programs_pictures_come_by_number_within_a_budget() {
    use base64::Engine;
    let b64 = |bytes: &[u8]| base64::engine::general_purpose::STANDARD.encode(bytes);
    let mut stream = b"top\n".to_vec();
    stream.extend(format!("\x1b_Ga=T,f=24,s=1,v=1,i=1,q=2;{}\x1b\\\n", b64(&[1, 2, 3])).bytes());
    // 150 × 150 × 4 bytes: past the test budget of 64 KiB.
    let big = vec![7u8; 150 * 150 * 4];
    stream.extend(format!("\x1b_Ga=T,f=32,s=150,v=150,i=2,q=2;{}\x1b\\\n", b64(&big)).bytes());
    stream.extend(b"end\n");
    let (dir, mut core) = two_files();
    std::fs::write(dir.path().join("stream"), &stream).unwrap();
    // Watched by hand, not as the side pane shows it: put away before the program starts.
    let mut watcher = StateClient::attach(&mut core, (100, 30));
    let mut other = StateClient::attach(&mut core, (100, 30));
    settle(&mut core, &mut [&mut watcher, &mut other]);
    watcher.side_away();
    other.side_away();
    core.app_mut()
        .start_stand_in("Codex", "cat stream; sleep 60");
    let id = core.app().state_shell().programs[0].id;
    let deadline = Instant::now() + std::time::Duration::from_secs(30);
    while !printed(&core, id, "end") {
        assert!(Instant::now() < deadline, "never printed");
        settle(&mut core, &mut [&mut watcher, &mut other]);
    }
    let watch = watcher
        .state
        .replica
        .watch_program(id, vec![Lines::new(0, 0)]);
    watcher.send(&ClientMsg::Watch(watch));
    settle_until(&mut core, &mut [&mut watcher, &mut other], |c| {
        c[0].state
            .replica
            .program(id)
            .is_some_and(|p| p.placed.len() == 2)
    });
    let prog = watcher.state.replica.program(id).unwrap();
    let (small, large) = (prog.placed[0].clone(), prog.placed[1].clone());
    // The big picture moved the cursor down its rows, so the screen has scrolled past both.
    let above = session(&core, id).row(small.line - 1).map(|r| r.text());
    assert_eq!(above.as_deref(), Some("top"), "on the line after it");
    assert!(small.withheld.is_none(), "{small:?}");
    let why = large.withheld.clone().unwrap_or_default();
    assert!(why.contains("too big"), "{why:?}");
    let bitmaps = |c: &StateClient| -> Vec<u64> {
        (c.said.iter())
            .filter_map(|m| match m {
                ServerMsg::Bitmap(head) => Some(head.id),
                _ => None,
            })
            .collect()
    };
    assert!(
        bitmaps(&watcher).is_empty(),
        "the screen is past it: no bytes yet"
    );
    // Scrolled back to it: its bitmap comes, and not the big one's.
    let watch = (watcher.state.replica).watch_program(id, vec![Lines::new(0, 5)]);
    watcher.send(&ClientMsg::Watch(watch));
    settle_until(&mut core, &mut [&mut watcher, &mut other], |c| {
        c[0].said.iter().any(|m| matches!(m, ServerMsg::Bitmap(_)))
    });
    assert_eq!(
        bitmaps(&watcher),
        [small.bitmap],
        "once, and not the big one"
    );
    assert!(
        bitmaps(&other).is_empty(),
        "nothing to a window not watching"
    );
    assert!(
        (other.state.replica.program(id)).is_none_or(|p| p.placed.is_empty()),
        "no placements either"
    );
    // A second batch for the watcher doesn't send it again.
    std::fs::write(dir.path().join("x"), "").unwrap();
    settle(&mut core, &mut [&mut watcher, &mut other]);
    assert_eq!(bitmaps(&watcher), [small.bitmap]);
}

/// Past the window's budget for pictures the one shown longest ago is let go of, and sent
/// again when it's shown again: two pictures of 40 KB under a budget of 64 KiB, each scrolled
/// to in turn.
#[test]
fn a_state_window_lets_go_of_the_picture_shown_longest_ago_and_gets_it_again() {
    use base64::Engine;
    let b64 = |bytes: &[u8]| base64::engine::general_purpose::STANDARD.encode(bytes);
    let picture = |i: u8| {
        let pixels = vec![i; 100 * 100 * 4];
        format!(
            "\x1b_Ga=T,f=32,s=100,v=100,c=4,r=2,i={i},q=2;{}\x1b\\\n",
            b64(&pixels)
        )
    };
    // Each scrolls past the screen of 30 rows before the next.
    let filler = "-\n".repeat(40);
    let stream = format!("a\n{}{filler}{}{filler}end\n", picture(1), picture(2));
    let (dir, mut core) = two_files();
    std::fs::write(dir.path().join("stream"), stream).unwrap();
    // Watched by hand, not as the side pane shows it: put away before the program starts.
    let mut client = StateClient::attach(&mut core, (100, 30));
    settle(&mut core, &mut [&mut client]);
    client.side_away();
    core.app_mut()
        .start_stand_in("Codex", "cat stream; sleep 60");
    let id = core.app().state_shell().programs[0].id;
    let deadline = Instant::now() + std::time::Duration::from_secs(30);
    while !printed(&core, id, "end") {
        assert!(Instant::now() < deadline, "never printed");
        settle(&mut core, &mut [&mut client]);
    }
    let look = |client: &mut StateClient, core: &mut Core, at: u32| {
        let watch = (client.state.replica).watch_program(id, vec![Lines::new(at, at + 5)]);
        client.send(&ClientMsg::Watch(watch));
        client.said.clear();
        settle_until(core, &mut [&mut *client], |c| {
            c[0].said.iter().any(|m| matches!(m, ServerMsg::Bitmap(_)))
        });
        settle(core, &mut [&mut *client]);
        client.said.clone()
    };
    // The first watch learns how its lines are numbered, and the pictures' places.
    let watch = (client.state.replica).watch_program(id, vec![]);
    client.send(&ClientMsg::Watch(watch));
    settle_until(&mut core, &mut [&mut client], |c| {
        c[0].state
            .replica
            .program(id)
            .is_some_and(|p| p.placed.len() == 2)
    });
    let placed = |client: &StateClient| client.state.replica.program(id).unwrap().placed.clone();
    let first = look(&mut client, &mut core, 0);
    let (a, b) = {
        let placed = placed(&client);
        (placed[0].clone(), placed[1].clone())
    };
    let sent = |said: &[ServerMsg]| -> (Vec<u64>, Vec<u64>) {
        let mut bitmaps = Vec::new();
        let mut forgot = Vec::new();
        for m in said {
            match m {
                ServerMsg::Bitmap(head) => bitmaps.push(head.id),
                ServerMsg::ForgetBitmaps(ids) => forgot.extend(ids),
                _ => {}
            }
        }
        (bitmaps, forgot)
    };
    assert_eq!(sent(&first), (vec![a.bitmap], vec![]), "{a:?} {b:?}");
    let second = look(&mut client, &mut core, b.line);
    assert_eq!(
        sent(&second),
        (vec![b.bitmap], vec![a.bitmap]),
        "the first let go of"
    );
    let third = look(&mut client, &mut core, a.line);
    assert_eq!(
        sent(&third),
        (vec![a.bitmap], vec![b.bitmap]),
        "and sent again"
    );
}

/// The side pane shown with nothing in it has the agents there are to start and says how they
/// work, from its button and its command; it starts nothing, and goes away again.
#[test]
fn an_empty_side_pane_shows_the_agents_to_start_in_a_state_window() {
    let (_dir, mut core) = core_with(&[("a.txt", "one\n")]);
    let mut a = StateClient::attach(&mut core, (150, 40));
    settle(&mut core, &mut [&mut a]);
    for command in [Command::ShowAgents, Command::TogglePanel] {
        let window = &mut a.state.window;
        let out = window.command(&mut a.state.replica, command, &*a.measure);
        a.out(out.unwrap());
        settle_until(&mut core, &mut [&mut a], |c| {
            c[0].grid.text().contains("HOW IT WORKS")
        });
        assert!(a.state.replica.shell.programs.is_empty(), "nothing started");
        let window = &mut a.state.window;
        let out = window.command(&mut a.state.replica, command, &*a.measure);
        a.out(out.unwrap());
        settle(&mut core, &mut [&mut a]);
        assert!(!a.grid.text().contains("HOW IT WORKS"));
        // Put away, it's still held: closed, the next command finds the pane empty.
        let window = &mut a.state.window;
        let out = window.command(&mut a.state.replica, Command::ListAgents, &*a.measure);
        a.out(out.unwrap());
        let window = &mut a.state.window;
        if window.layout().side.is_some() {
            let out = window.command(&mut a.state.replica, Command::ListAgents, &*a.measure);
            a.out(out.unwrap());
        }
        settle(&mut core, &mut [&mut a]);
    }
}

/// Ctrl+J in a state window with no program starts a terminal on the server, as the frame
/// route's key does, and the window shows it in its side pane with the keyboard: what's
/// typed then goes to the shell, not into the file.
#[test]
fn ctrl_j_starts_a_terminal_a_state_window_shows_in_its_side_pane() {
    let (_dir, mut core) = two_files();
    let mut client = StateClient::attach(&mut core, (120, 30));
    settle(&mut core, &mut [&mut client]);
    let before = buffer_text(&core, "notes.txt");
    client.key(Key::Char('j'), true);
    settle_until(&mut core, &mut [&mut client], |c| {
        c[0].state.window.layout().side.is_some()
    });
    assert!(!core.app().state_shell().programs.is_empty());
    assert!(client.state.window.side.focused);
    client.typed("x");
    settle(&mut core, &mut [&mut client]);
    assert_eq!(
        buffer_text(&core, "notes.txt"),
        before,
        "nothing typed into the file"
    );
}

/// A Ctrl+press on a path in a program's output (1.33) opens the file the server finds from
/// the program's folder, and the window that pressed puts it in front with its caret on the
/// line named. A name that is no file here is refused and said. A window from before 1.33
/// never sends it; one that did is refused.
#[test]
fn open_from_a_program_puts_the_file_it_names_in_front_at_its_line() {
    use cellix_components::state::window::Said;
    use cellix_wire::state::Action;

    let (dir, mut core, id) = with_program();
    let root = dunce::canonicalize(dir.path()).unwrap();
    std::fs::create_dir(root.join("src")).unwrap();
    std::fs::write(root.join("src/c.txt"), "one\ntwo\nthree\n").unwrap();
    let mut client = StateClient::attach(&mut core, (100, 30));
    settle(&mut core, &mut [&mut client]);
    let open = |client: &mut StateClient, name: &str, line| {
        let action = Action::OpenFrom {
            name: name.into(),
            line,
        };
        let out = (client.state.window).program_out(id, vec![Said::Act(action)]);
        client.out(out);
    };

    open(&mut client, "src/c.txt", Some(2));
    settle_until(&mut core, &mut [&mut client], |c| {
        c[0].label_of_active().as_deref() == Some("c.txt")
    });
    assert_eq!(client.state.window.panes[0].view().caret, (1, 0));
    assert!(
        client.state.window.said.is_none(),
        "{:?}",
        client.state.window.said
    );

    open(&mut client, "src/nope.rs", Some(4));
    settle_until(&mut core, &mut [&mut client], |c| {
        c[0].state.window.said.is_some()
    });
    assert_eq!(
        client.state.window.said.as_deref(),
        Some("No file called src/nope.rs here")
    );
    assert_eq!(client.label_of_active().as_deref(), Some("c.txt"));

    let mut old = StateClient::attach_at(&mut core, (100, 30), state::OPEN_FROM_MINOR - 1);
    settle(&mut core, &mut [&mut client, &mut old]);
    assert_eq!(
        old.state.replica.minor,
        cellix_wire::MINOR,
        "it's told the server's"
    );
    open(&mut old, "src/c.txt", Some(3));
    settle_until(&mut core, &mut [&mut client, &mut old], |c| {
        c[1].state.window.said.is_some()
    });
    assert_eq!(
        old.state.window.said.as_deref(),
        Some("Not something this server does")
    );
}

/// In a window with no file open, the palette offers the agents and the terminal, as a frame
/// window's does, and New Terminal starts a terminal on the server, which the window shows in
/// its side pane: they work on the workspace, so they go to the shell, not to a file (Desktop's
/// restart and reconnect tests typed "Open Codex" and found no match).
#[test]
fn the_palette_starts_a_terminal_in_a_window_with_no_file() {
    let (_dir, mut core) = core_with(&[]);
    let mut client = StateClient::attach(&mut core, (120, 30));
    settle(&mut core, &mut [&mut client]);
    assert!(core.app().state_shell().tabs.is_empty(), "no file open");
    let palette = |client: &mut StateClient| {
        client.input(Input::Key {
            key: Key::Char('p'),
            mods: Mods {
                ctrl: true,
                shift: true,
                ..Default::default()
            },
            repeat: false,
        })
    };
    palette(&mut client);
    client.typed("Open Codex");
    settle(&mut core, &mut [&mut client]);
    let shown = text_of(&client.grid);
    assert!(shown.contains("Agent: Open Codex"), "{shown}");
    assert!(!shown.contains("No matches"), "{shown}");
    client.key(Key::Esc, false);

    palette(&mut client);
    client.typed("New Terminal");
    client.key(Key::Enter, false);
    settle_until(&mut core, &mut [&mut client], |c| {
        c[0].state.window.layout().side.is_some()
    });
    assert_eq!(core.app().state_shell().programs.len(), 1);
}

/// A plain secondary press on a web address a program printed opens the link's menu under the
/// pointer, Open Link and Copy Link, as on frames (Desktop's pointer tests on the state route
/// waited for it). Copy Link puts the address on the clipboard; Open Link has the server open
/// it, as a Ctrl+press does.
#[test]
fn a_secondary_press_on_a_programs_link_opens_its_menu() {
    use cellix_wire::{Input, Mods, MouseKind};

    let (_dir, mut core) = two_files();
    core.app_mut().link_opener_for_test("true");
    core.app_mut().start_stand_in(
        "Codex",
        "echo 'see https://example.com/term/a now'; sleep 60",
    );
    // Wide enough for the side pane to show the whole line.
    let mut client = StateClient::attach(&mut core, (160, 30));
    let address = "https://example.com/term/a";
    settle_until(&mut core, &mut [&mut client], |c| {
        text_of(&c[0].grid).contains(address)
    });
    let shown = text_of(&client.grid);
    let (y, row) = (shown.lines().enumerate())
        .find(|(_, row)| row.contains(address))
        .unwrap();
    let x = row[..row.find(address).unwrap()].chars().count() + 4;
    let mouse = |client: &mut StateClient, kind, (x, y): (usize, usize)| {
        client.input(Input::Mouse {
            kind,
            steps: 1,
            x: x as f32 + 0.5,
            y: y as f32 + 0.5,
            mods: Mods::default(),
        });
    };

    mouse(&mut client, MouseKind::Right, (x, y));
    settle(&mut core, &mut [&mut client]);
    let shown = text_of(&client.grid);
    assert!(
        shown.contains("Open Link") && shown.contains("Copy Link"),
        "{shown}"
    );
    let menu = client.state.window.menu.as_ref().unwrap().area();
    mouse(
        &mut client,
        MouseKind::Left,
        (usize::from(menu.x) + 2, usize::from(menu.y) + 1),
    );
    assert_eq!(client.copied.last().map(String::as_str), Some(address));
    assert!(client.state.window.menu.is_none());

    mouse(&mut client, MouseKind::Right, (x, y));
    let menu = client.state.window.menu.as_ref().unwrap().area();
    mouse(
        &mut client,
        MouseKind::Left,
        (usize::from(menu.x) + 2, usize::from(menu.y)),
    );
    settle(&mut core, &mut [&mut client]);
    // The opener runs beside the server, and may have answered by now.
    let said = client.state.window.said.as_deref();
    assert!(
        said.is_none_or(|said| said == "Opened a in the browser"),
        "{said:?}"
    );
}

/// The agent list, an agent's own link and a waiting notification all have
/// to open the helper in the window that asked. Only frame windows draw peek.
#[test]
fn a_state_window_opens_a_helper_in_its_own_terminal_and_leaves_peek_alone() {
    use cellix_wire::WireCommand;
    let key = "permission:reviewer";
    for command in [
        WireCommand::LookAtAgent("review-session".into()),
        WireCommand::ShowAgent {
            agent: "Codex".into(),
            session: "review-session".into(),
        },
        WireCommand::Attend(key.into()),
    ] {
        let (_dir, mut core) = two_files();
        core.app_mut()
            .start_stand_in("Lead", "echo LEAD_SCREEN; exec cat");
        core.app_mut()
            .start_stand_in("Codex", "echo HELPER_SCREEN; exec cat");
        let lead = &mut core.app_mut().dock_for_test().sessions[0];
        lead.member = Some(crate::hold::Member {
            name: "lead".into(),
            kind: "claude".into(),
            ..Default::default()
        });
        let parent_key = Some(lead.tab_key());
        let helper = &mut core.app_mut().dock_for_test().sessions[1];
        helper.member = Some(crate::hold::Member {
            name: "reviewer".into(),
            kind: "codex".into(),
            parent: Some("lead".into()),
            parent_key,
            ..Default::default()
        });
        helper.agent_session = Some("review-session".into());
        helper.tabbed = false;
        let (id, tab) = (helper.object, helper.tab_key());
        core.app_mut().inbox.note(crate::inbox::Waiting {
            kind: crate::inbox::Kind::Permission,
            key: key.into(),
            title: "Reviewer asks".into(),
            detail: "Codex".into(),
            since: Instant::now(),
            target: crate::inbox::Target::Session("Codex".into()),
            occurrence: 0,
        });
        core.app_mut().inbox.remember_tab(key, Some(tab));
        let mut a = StateClient::attach(&mut core, (120, 35));
        let mut b = StateClient::attach(&mut core, (120, 35));
        settle_until(&mut core, &mut [&mut a, &mut b], |clients| {
            clients
                .iter()
                .all(|c| text_of(&c.grid).contains("LEAD_SCREEN"))
        });
        a.state.window.side.put_away();
        assert!(
            !session(&core, id).tabbed,
            "the helper must still be in the background"
        );
        a.send(&ClientMsg::Command(command.clone()));
        settle(&mut core, &mut [&mut a, &mut b]);
        assert_eq!(
            core.app().peek_for_test(),
            None,
            "{command:?} opened a frame-only peek"
        );
        assert_eq!(a.state.window.side.active, Some(id), "{command:?}");
        assert!(a.state.window.side.focused && a.state.window.side.open);
        settle_until(&mut core, &mut [&mut a, &mut b], |clients| {
            text_of(&clients[0].grid).contains("HELPER_SCREEN")
        });
        a.input(cellix_wire::Input::Text("to-reviewer".into()));
        settle_until(&mut core, &mut [&mut a, &mut b], |clients| {
            text_of(&clients[0].grid).contains("to-reviewer")
        });
        assert!(text_of(&b.grid).contains("LEAD_SCREEN"));
        assert!(!text_of(&b.grid).contains("to-reviewer"));
        assert!(!session(&core, id).tabbed);

        // A 1.48 client would wait for a file with the program's ID. It
        // gets a reason instead, and a frame can still open the helper.
        let mut old = StateClient::attach_at(&mut core, (120, 35), 48);
        settle(&mut core, &mut [&mut old]);
        old.send(&ClientMsg::Command(command.clone()));
        settle(&mut core, &mut [&mut old]);
        assert!(
            old.state
                .window
                .said
                .as_deref()
                .is_some_and(|s| s.contains("Update this window")),
            "{command:?}: {:?}",
            old.state.window.said
        );
        assert_ne!(old.state.window.side.active, Some(id));
        assert_eq!(core.app().peek_for_test(), None);
        let mut frame = FrameClient::attach(&mut core, (120, 35));
        frame.conn.send(&ClientMsg::Command(command)).unwrap();
        frame.settle(&mut core);
        assert_eq!(core.app().peek_for_test(), Some("reviewer"));
    }
}

/// A window too short to stand the side pane under the file hides it until it
/// has the keyboard, and a taller one has both in view. A new program should come to the front only in the window that asked for it.
#[cfg(unix)]
#[test]
fn opening_an_agent_brings_its_terminal_to_the_requesting_window_even_at_64_columns() {
    for rows in [16, 40] {
        opening_an_agent_at_64_columns(rows);
    }
}

#[cfg(unix)]
fn opening_an_agent_at_64_columns(rows: u16) {
    let (dir, mut core) = two_files();
    let stand_in = dir.path().join("test-agent");
    crate::test_program::write_program(&stand_in, "#!/bin/sh\necho NEW_AGENT_SCREEN\nexec cat\n")
        .unwrap();
    core.app_mut()
        .stand_in_for_agents(&stand_in.display().to_string());
    core.app_mut()
        .start_stand_in("Lead", "echo FIRST_AGENT_SCREEN; exec cat");
    let mut a = StateClient::attach(&mut core, (64, rows));
    let mut b = StateClient::attach(&mut core, (140, 40));
    settle_until(&mut core, &mut [&mut a, &mut b], |c| {
        text_of(&c[1].grid).contains("FIRST_AGENT_SCREEN")
    });
    let first = b.state.window.side.active;
    a.state.window.side.focused = false;
    a.draw();
    assert_eq!(a.state.window.layout().side.is_none(), rows == 16);
    let notes = buffer_text(&core, "notes.txt");
    for name in ["Open Claude Code", "Open Codex"] {
        a.input(Input::Key {
            key: Key::Char('p'),
            mods: Mods {
                ctrl: true,
                shift: true,
                ..Default::default()
            },
            repeat: false,
        });
        a.typed(name);
        a.key(Key::Enter, false);
        settle(&mut core, &mut [&mut a, &mut b]);
        let programs = core.app().state_shell().programs;
        let newest = programs.last().unwrap().id;
        assert_ne!(Some(newest), first);
        assert!(a.state.window.side.focused, "{}", a.grid.text());
        assert_eq!(a.state.window.side.active, Some(newest));
        settle_until(&mut core, &mut [&mut a, &mut b], |c| {
            text_of(&c[0].grid).contains("NEW_AGENT_SCREEN")
        });
        a.typed("to-new-agent");
        a.key(Key::Enter, false);
        settle_until(&mut core, &mut [&mut a, &mut b], |c| {
            text_of(&c[0].grid).contains("to-new-agent")
        });
        // The file's facts stay at the foot while a program has the keyboard, as on frames,
        // once the first start's word on the way back has gone.
        assert!(
            text_of(&a.grid).contains("Ln 1, Col 1"),
            "{}",
            a.grid.text()
        );
        assert_eq!(buffer_text(&core, "notes.txt"), notes);
        assert_eq!(b.state.window.side.active, first);
        assert!(text_of(&b.grid).contains("FIRST_AGENT_SCREEN"));
        assert!(!text_of(&b.grid).contains("to-new-agent"));
        // Ctrl+J is the agent's, so the pane is put away by its own command.
        let out = a.state.window.command(
            &mut a.state.replica,
            cellix_input::Command::CloseDock,
            &*a.measure,
        );
        a.out(out.unwrap());
        settle(&mut core, &mut [&mut a, &mut b]);
        assert!(a.state.window.layout().side.is_none());
        assert!(
            text_of(&a.grid).contains("Ln 1, Col 1"),
            "{}",
            a.grid.text()
        );
    }
}

/// Don't turn a fast first sentence into an edit of the file behind the
/// palette, or hand it to an older terminal that happens to be listed.
#[cfg(unix)]
#[test]
fn typing_before_an_agent_launch_reply_only_reaches_the_program_that_started() {
    for succeeds in [true, false] {
        let (dir, mut core) = two_files();
        let program = dir.path().join("delayed-agent");
        if succeeds {
            crate::test_program::write_program(&program, "#!/bin/sh\necho READY_AGENT\nexec cat\n")
                .unwrap();
        }
        core.app_mut()
            .stand_in_for_agents(&program.display().to_string());
        core.app_mut()
            .start_stand_in("First", "echo FIRST_AGENT; exec cat");
        let mut a = StateClient::attach(&mut core, (124, 40));
        settle_until(&mut core, &mut [&mut a], |c| {
            text_of(&c[0].grid).contains("FIRST_AGENT")
        });
        let old = a.state.window.side.active.unwrap();
        // The keyboard is in the file, not where it starts.
        a.state.window.side.focused = false;
        let notes = buffer_text(&core, "notes.txt");
        a.input(Input::Key {
            key: Key::Char('p'),
            mods: Mods {
                ctrl: true,
                shift: true,
                ..Default::default()
            },
            repeat: false,
        });
        a.typed("Open Claude Code");
        a.key(Key::Enter, false);
        // No server step or reply at all until after the paste.
        a.typed("early-");
        let out = a.state.paste("words", &cellix_render::CellMeasure);
        a.out(out);
        a.key(Key::Enter, false);
        settle(&mut core, &mut [&mut a]);
        assert_eq!(buffer_text(&core, "notes.txt"), notes);
        assert!(!printed(&core, old, "early-"));
        if succeeds {
            settle_until(&mut core, &mut [&mut a], |c| {
                text_of(&c[0].grid).contains("early-words")
            });
            assert_ne!(a.state.window.side.active, Some(old));
        } else {
            assert_eq!(a.state.window.side.active, Some(old));
            a.typed("editor");
            settle(&mut core, &mut [&mut a]);
            assert!(buffer_text(&core, "notes.txt").contains("editor"));
        }
        assert!(!printed(&core, old, "early-"));
    }
}

fn starter_button(client: &StateClient) -> Option<(u16, u16)> {
    let win = &client.state.window;
    let tabs = win.layout().side?.tabs;
    (tabs.x..tabs.right())
        .find(|&x| win.hit(x, tabs.y) == Some(cellix_components::state::window::Hit::StartProgram))
        .map(|x| (x + 1, tabs.y))
}

fn press_starter(client: &mut StateClient) {
    use cellix_wire::MouseKind;
    let (x, y) =
        starter_button(client).unwrap_or_else(|| panic!("no +: {}", text_of(&client.grid)));
    for kind in [MouseKind::Left, MouseKind::Up] {
        client.input(Input::Mouse {
            kind,
            steps: 1,
            x: x as f32 + 0.5,
            y: y as f32 + 0.5,
            mods: Mods::default(),
        });
    }
}

fn starter_pick(client: &StateClient, name: &str) -> (u64, u32) {
    use cellix_components::state::window::LinkPick;
    let menu = client
        .state
        .window
        .menu
        .as_ref()
        .unwrap_or_else(|| panic!("no menu: {}", text_of(&client.grid)));
    let row = menu
        .labels()
        .iter()
        .position(|l| l == name)
        .unwrap_or_else(|| panic!("no {name}: {:?}", menu.labels()));
    let Some(LinkPick::StartProgram { serial, index, .. }) = menu.action(row) else {
        panic!("no pick for {name}")
    };
    (*serial, *index)
}

fn send_starter(client: &mut StateClient, (serial, index): (u64, u32)) {
    use cellix_wire::state::{Action, SHELL, StartPress};
    let out = client.state.window.act_on(
        &client.state.replica,
        SHELL,
        Action::StartProgram(StartPress::Pick { serial, index }),
    );
    client.out(out);
}

/// A delayed list cannot take focus back. A changed list cannot start a
/// different runner at the same index, even if its old contents return.
#[test]
fn state_start_menu_drops_late_lists_and_stale_or_replayed_rows() {
    let (_dir, mut core, old) = with_program();
    core.app_mut().review_test_agents(&[]);
    let size = (140, 38);
    let mut a = StateClient::attach(&mut core, size);
    let minor = cellix_wire::state::STARTERS_SINCE - 1;
    let mut legacy = StateClient::attach_at(&mut core, size, minor);
    settle(&mut core, &mut [&mut a, &mut legacy]);
    // Start announces today's version. Simulate an older server after it arrives.
    legacy.state.replica.minor = minor;
    settle(&mut core, &mut [&mut a, &mut legacy]);
    assert!(legacy.state.window.layout().side.is_some());
    assert_eq!(starter_button(&legacy), None);
    press_starter(&mut a);
    a.key(Key::Esc, false);
    settle(&mut core, &mut [&mut a, &mut legacy]);
    assert!(a.state.window.menu.is_none());
    press_starter(&mut a);
    settle(&mut core, &mut [&mut a, &mut legacy]);
    let pick = starter_pick(&a, "Codex");
    core.app_mut().review_test_agents(&["codex"]);
    a.key(Key::Char('1'), false);
    settle(&mut core, &mut [&mut a, &mut legacy]);
    assert_eq!(a.state.replica.shell.programs.len(), 1);
    assert!(a.state.replica.shell.disabled_starters.codex);
    assert!(legacy.state.replica.shell.disabled_starters.is_empty());
    assert_eq!(a.state.window.side.active, Some(old));
    core.app_mut().review_test_agents(&[]);
    send_starter(&mut a, pick);
    settle(&mut core, &mut [&mut a, &mut legacy]);
    assert_eq!(a.state.replica.shell.programs.len(), 1);
}

/// The window that asked gets the tab and the keys typed before the
/// server could answer. Nobody else can spend that window's menu pick.
#[cfg_attr(not(unix), ignore = "the stand-in agent is a shell script")]
#[test]
fn state_start_menu_launches_once_for_its_window_and_holds_early_keys() {
    #[cfg(unix)]
    {
        let (dir, mut core, old) = with_program();
        let program = dir.path().join("menu-agent");
        crate::test_program::write_program(&program, "#!/bin/sh\necho MENU_AGENT\nexec cat\n")
            .unwrap();
        core.app_mut()
            .stand_in_for_agents(&program.display().to_string());
        core.app_mut().review_test_agents(&[]);
        let mut a = StateClient::attach(&mut core, (140, 38));
        let mut b = StateClient::attach(&mut core, (140, 38));
        settle(&mut core, &mut [&mut a, &mut b]);
        press_starter(&mut a);
        settle(&mut core, &mut [&mut a, &mut b]);
        let pick = starter_pick(&a, "Codex");
        let text = text_of(&a.grid);
        for name in ["Terminal", "Gemini CLI", "ROLES", "New Worktree"] {
            assert!(text.contains(name), "{name}: {text}");
        }
        assert!(b.state.window.menu.is_none());
        send_starter(&mut b, pick);
        settle(&mut core, &mut [&mut a, &mut b]);
        assert_eq!(b.state.replica.shell.programs.len(), 1);
        let notes = buffer_text(&core, "notes.txt");
        a.key(Key::Char('1'), false);
        a.typed("early-menu");
        a.key(Key::Enter, false);
        settle(&mut core, &mut [&mut a, &mut b]);
        assert_eq!(
            a.state.replica.shell.programs.len(),
            2,
            "{}",
            text_of(&a.grid)
        );
        assert_ne!(a.state.window.side.active, Some(old));
        assert_eq!(b.state.window.side.active, Some(old));
        settle_until(&mut core, &mut [&mut a, &mut b], |c| {
            let text = text_of(&c[0].grid);
            text.contains("MENU_AGENT") && text.contains("early-menu")
        });
        assert!(!printed(&core, old, "early-menu"));
        assert_eq!(buffer_text(&core, "notes.txt"), notes);
        send_starter(&mut a, pick);
        settle(&mut core, &mut [&mut a, &mut b]);
        assert_eq!(a.state.replica.shell.programs.len(), 2);
    }
}

#[cfg(unix)]
fn choose_starter(client: &mut StateClient, name: &str) {
    let menu = client.state.window.menu.as_ref().unwrap();
    let row = menu
        .labels()
        .iter()
        .position(|l| l == name)
        .unwrap_or_else(|| panic!("no {name}: {:?}", menu.labels()));
    let area = menu.area();
    let x = area.x + 2;
    let y = (area.y..area.bottom())
        .find(|&y| menu.row_at(x, y as f32 + 0.5) == Some(row))
        .unwrap();
    for kind in [cellix_wire::MouseKind::Left, cellix_wire::MouseKind::Up] {
        client.input(Input::Mouse {
            kind,
            steps: 1,
            x: x as f32 + 0.5,
            y: y as f32 + 0.5,
            mods: Mods::default(),
        });
    }
}

#[cfg_attr(not(unix), ignore = "the stand-in agent is a shell script")]
#[test]
fn state_start_menu_opens_the_branch_form_and_starts_a_role_or_terminal() {
    #[cfg(unix)]
    {
        let (dir, mut core) = super::state_worktree_tests::project();
        let program = dir.path().join("role-agent");
        let roles = dir.path().join("queue/.cellix/roles");
        std::fs::create_dir_all(&roles).unwrap();
        std::fs::write(
            roles.join("docs-keeper.md"),
            "---\nagent: gemini\ndescription: keeps the docs true\n---\n- Check each chapter.\n",
        )
        .unwrap();
        crate::test_program::write_program(&program, "#!/bin/sh\necho \"$@\"\nexec cat\n").unwrap();
        core.app_mut()
            .stand_in_for_agents(&program.display().to_string());
        core.app_mut().start_stand_in("First", "exec cat");
        let mut a = StateClient::attach(&mut core, (150, 40));
        settle(&mut core, &mut [&mut a]);
        press_starter(&mut a);
        settle(&mut core, &mut [&mut a]);
        choose_starter(&mut a, "New Worktree…");
        settle(&mut core, &mut [&mut a]);
        let text = text_of(&a.grid);
        assert!(text.contains("Start in it"), "{text}");
        a.key(Key::Esc, false);
        settle(&mut core, &mut [&mut a]);
        press_starter(&mut a);
        settle(&mut core, &mut [&mut a]);
        choose_starter(&mut a, "Docs keeper");
        settle(&mut core, &mut [&mut a]);
        assert_eq!(
            a.state.replica.shell.programs.len(),
            2,
            "{}",
            text_of(&a.grid)
        );
        settle_until(&mut core, &mut [&mut a], |c| {
            text_of(&c[0].grid).contains("--prompt-interactive=- Check each chapter.")
        });
        press_starter(&mut a);
        settle(&mut core, &mut [&mut a]);
        a.key(Key::Char('t'), false);
        settle(&mut core, &mut [&mut a]);
        let tabs = &a.state.replica.shell.programs;
        assert_eq!(tabs.len(), 3);
        assert_eq!(tabs[2].name, "Terminal");
        assert_eq!(a.state.window.side.active, Some(tabs[2].id));
    }
}

#[test]
fn state_start_menu_stands_out_on_a_light_cell_screen() {
    let (_dir, mut core, _) = with_program();
    let mut a = StateClient::attach(&mut core, (140, 38));
    settle(&mut core, &mut [&mut a]);
    let theme = crate::theme::Theme::named(Some("light"));
    a.state.window.theme = theme;
    press_starter(&mut a);
    settle(&mut core, &mut [&mut a]);
    let menu = a.state.window.menu.as_ref().unwrap().area();
    let paper = a.grid.cell(menu.x, menu.y + 1).style.bg;
    assert_ne!(paper, theme.text.bg);
    assert_eq!(paper, crate::theme::mix(theme.text.bg, theme.accent, 0.13));
    let (x, y) = starter_button(&a).unwrap();
    assert_eq!(a.grid.cell(x, y).style.bg, theme.row_hover);
}

/// A tab has one draft across its windows. Old peers must not receive it and a
/// large paste must not turn every keystroke into a transfer of the entire draft.
#[test]
#[cfg_attr(not(unix), ignore = "the stand-in agent runs under python3")]
fn a_watched_acp_draft_tracks_the_caret_only_on_windows_that_speak_conversations() {
    use cellix_components::state::window::Said;
    use cellix_wire::state::{ACP_CONVERSATION_SINCE, Action};
    let (_dir, mut core) = two_files();
    core.app_mut().start_acp(
        "Fake ACP",
        concat!(
            "python3 -I ",
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/fake_acp.py"
        ),
    );
    let id = core.app().state_shell().programs[0].id;
    let size = (112, 36);
    let mut current = StateClient::attach(&mut core, size);
    let mut old = StateClient::attach_at(&mut core, size, ACP_CONVERSATION_SINCE - 1);
    for window in [&mut current, &mut old] {
        let watch = window
            .state
            .replica
            .watch_program(id, vec![Lines::new(0, 0)]);
        window.send(&ClientMsg::Watch(watch));
    }
    settle_until(&mut core, &mut [&mut current, &mut old], |c| {
        c.iter().all(|w| w.state.replica.program(id).is_some())
            && c[0].grid.text().contains("Enter to send")
    });
    let text = format!("{}abc", "界".repeat(5000));
    let out = current
        .state
        .window
        .program_out(id, vec![Said::Act(Action::Paste(text.clone()))]);
    current.out(out);
    settle_until(&mut core, &mut [&mut current, &mut old], |c| {
        c[0].state
            .replica
            .program(id)
            .unwrap()
            .head
            .conversation
            .as_ref()
            .is_some_and(|chat| chat.draft.ends_with("abc"))
    });
    let chat = current
        .state
        .replica
        .program(id)
        .unwrap()
        .head
        .conversation
        .as_ref()
        .unwrap();
    assert!(chat.partial_draft && chat.draft.len() <= 8192);
    assert_eq!(chat.anchor, chat.caret);
    assert_eq!(chat.caret as usize, chat.draft.len());
    assert!(text.ends_with(&chat.draft));
    assert_eq!(session(&core, id).acp.as_ref().unwrap().input.text(), text);
    assert!(
        old.state
            .replica
            .program(id)
            .unwrap()
            .head
            .conversation
            .is_none()
    );
    assert_eq!(core.grid_draws(), 0);
}

#[test]
#[cfg_attr(not(unix), ignore = "the stand-in agent runs under python3")]
fn a_state_window_can_stop_a_working_acp_agent_from_the_conversation() {
    let (_dir, mut core) = two_files();
    let mut window = StateClient::attach(&mut core, (130, 34));
    settle(&mut core, &mut [&mut window]);
    // One started elsewhere opens no pane by itself: it's open already, the keyboard in the file.
    window.state.window.side.bring();
    window.state.window.side.focused = false;
    core.app_mut().start_acp(
        "Fake ACP",
        concat!(
            "python3 -I ",
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/fake_acp.py"
        ),
    );
    settle_until(&mut core, &mut [&mut window], |c| {
        c[0].grid.text().contains("Enter to send")
    });
    assert!(
        !window.state.window.side.focused,
        "a program that appeared while editing cannot take the keyboard"
    );
    press_word(&mut window, "Message Fake ACP");
    window.typed("a slow one");
    window.key(cellix_wire::Key::Enter, false);
    settle_until(&mut core, &mut [&mut window], |c| {
        c[0].grid.text().contains("Think for a long while")
    });
    press_word(&mut window, "Stop");
    settle_until(&mut core, &mut [&mut window], |c| {
        c[0].grid.text().contains("Stopped.")
    });
    assert_eq!(core.grid_draws(), 0);
}

#[test]
#[cfg_attr(not(unix), ignore = "the stand-in agent runs under python3")]
fn starting_an_acp_conversation_from_plus_brings_it_forward_only_in_the_requesting_window() {
    #[cfg(unix)]
    {
        let (dir, mut core, old) = with_program();
        let program = dir.path().join("fake-acp");
        crate::test_program::write_program(
            &program,
            concat!(
                "#!/bin/sh\nexec python3 -I \"",
                env!("CARGO_MANIFEST_DIR"),
                "/tests/fixtures/fake_acp.py\"\n"
            ),
        )
        .unwrap();
        let mut a = StateClient::attach(&mut core, (140, 38));
        let mut b = StateClient::attach(&mut core, (140, 38));
        settle(&mut core, &mut [&mut a, &mut b]);
        core.app_mut().settings.agents = vec![crate::settings::CustomAgent {
            name: "Fake ACP".into(),
            command: program.display().to_string(),
            like: crate::agents::ACP.1.into(),
        }];
        press_starter(&mut a);
        settle(&mut core, &mut [&mut a, &mut b]);
        press_word(&mut a, "Fake ACP");
        a.typed("early draft");
        settle(&mut core, &mut [&mut a, &mut b]);
        assert_ne!(a.state.window.side.active, Some(old), "{}", a.grid.text());
        assert_eq!(b.state.window.side.active, Some(old));
        settle_until(&mut core, &mut [&mut a, &mut b], |c| {
            let text = c[0].grid.text();
            text.contains("Enter to send") && text.contains("early draft")
        });
        assert!(!b.grid.text().contains("early draft"));
        a.key(Key::Char('`'), true);
        assert!(!a.state.window.side.focused);
        a.key(Key::Char('`'), true);
        assert!(a.state.window.side.focused);
        a.typed(" here");
        settle_until(&mut core, &mut [&mut a, &mut b], |c| {
            c[0].grid.text().contains("early draft here")
        });
        assert_eq!(core.grid_draws(), 0);
    }
}

fn acp_window(sign_in: bool) -> (tempfile::TempDir, Core, StateClient, ObjectId) {
    let (dir, mut core) = two_files();
    let command = concat!(
        "python3 -I ",
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/fake_acp.py notes.txt"
    );
    core.app_mut().start_acp(
        "Fake ACP",
        &format!("{command}{}", if sign_in { " --sign-in" } else { "" }),
    );
    let id = core.app().state_shell().programs[0].id;
    let mut client = StateClient::attach(&mut core, (150, 42));
    let ready = if sign_in {
        "Use test account"
    } else {
        "Enter to send"
    };
    settle_until(&mut core, &mut [&mut client], |c| {
        c[0].grid.text().contains(ready)
    });
    (dir, core, client, id)
}

fn acp_press(client: &mut StateClient, id: ObjectId, generation: u64, press: program::AcpPress) {
    let out = client.state.window.act_on(
        &client.state.replica,
        id,
        cellix_wire::state::Action::Acp { generation, press },
    );
    client.out(out);
}

#[test]
#[cfg_attr(not(unix), ignore = "the stand-in agent runs under python3")]
fn a_state_window_signs_in_with_the_offered_method_and_restarts_only_the_ended_agent() {
    let (_dir, mut core, mut client, id) = acp_window(true);
    acp_press(
        &mut client,
        id,
        0,
        program::AcpPress::SignIn {
            index: 0,
            label: "Different method".into(),
        },
    );
    settle(&mut core, &mut [&mut client]);
    assert!(client.grid.text().contains("Use test account"));
    press_word(&mut client, "Use test account");
    settle_until(&mut core, &mut [&mut client], |c| {
        c[0].grid.text().contains("Enter to send")
    });
    acp_press(&mut client, id, 0, program::AcpPress::Restart);
    settle(&mut core, &mut [&mut client]);
    assert_eq!(session(&core, id).restarts, 0);
    client.typed("die now");
    client.key(cellix_wire::Key::Enter, false);
    settle_until(&mut core, &mut [&mut client], |c| {
        c[0].grid.text().contains("Start Again")
    });
    press_word(&mut client, "Start Again");
    settle_until(&mut core, &mut [&mut client], |c| {
        c[0].grid.text().contains("Use test account")
    });
    assert_eq!(session(&core, id).restarts, 1);
    acp_press(
        &mut client,
        id,
        0,
        program::AcpPress::SignIn {
            index: 0,
            label: "Use test account".into(),
        },
    );
    settle(&mut core, &mut [&mut client]);
    assert!(client.grid.text().contains("Use test account"));
    press_word(&mut client, "Use test account");
    settle_until(&mut core, &mut [&mut client], |c| {
        c[0].grid.text().contains("Enter to send")
    });
    assert_eq!(core.grid_draws(), 0);
}

#[test]
#[cfg_attr(not(unix), ignore = "the stand-in agent runs under python3")]
fn a_state_window_attaches_its_own_open_document_to_the_next_acp_message() {
    let (_dir, mut core, mut client, id) = acp_window(false);
    let doc = client.state.window.active().unwrap();
    let mut other = StateClient::attach(&mut core, (150, 42));
    settle(&mut core, &mut [&mut client, &mut other]);
    acp_press(
        &mut client,
        id,
        0,
        program::AcpPress::Attach {
            document: doc,
            path: "other.txt".into(),
        },
    );
    settle(&mut core, &mut [&mut client, &mut other]);
    assert!(session(&core, id).acp.as_ref().unwrap().context.is_empty());
    press_word(&mut client, "+ File");
    settle(&mut core, &mut [&mut client, &mut other]);
    assert!(
        client.grid.text().contains("notes.txt ×"),
        "{}",
        client.grid.text()
    );
    assert_eq!(
        session(&core, id).acp.as_ref().unwrap().context,
        vec![std::path::PathBuf::from("notes.txt")]
    );
    other.press_tab("other.txt");
    settle(&mut core, &mut [&mut client, &mut other]);
    press_word(&mut other, "+ File");
    settle(&mut core, &mut [&mut client, &mut other]);
    assert_eq!(session(&core, id).acp.as_ref().unwrap().context.len(), 2);
    // The title strip has the file too. Press the removable reference below it.
    let y = (2..client.grid.height())
        .find(|y| client.grid.row_text(*y).contains("other.txt ×"))
        .unwrap();
    let row = client.grid.row_text(y);
    let x = row[..row.find("other.txt ×").unwrap()].chars().count();
    for kind in [cellix_wire::MouseKind::Left, cellix_wire::MouseKind::Up] {
        client.input(cellix_wire::Input::Mouse {
            kind,
            x: x as f32 + 0.5,
            y: y as f32 + 0.5,
            steps: 1,
            mods: Default::default(),
        });
    }
    settle(&mut core, &mut [&mut client, &mut other]);
    assert_eq!(session(&core, id).acp.as_ref().unwrap().context.len(), 1);
    client.typed("read it");
    client.key(cellix_wire::Key::Enter, false);
    settle_until(&mut core, &mut [&mut client, &mut other], |c| {
        c[0].grid.text().contains("Done.")
    });
    assert!(
        client.grid.text().contains("@notes.txt"),
        "{}",
        client.grid.text()
    );
    assert!(session(&core, id).acp.as_ref().unwrap().context.is_empty());
    assert_eq!(core.grid_draws(), 0);
}

fn acp_request(client: &StateClient, id: ObjectId) -> &program::Permission {
    client
        .state
        .replica
        .program(id)
        .unwrap()
        .head
        .conversation
        .as_ref()
        .unwrap()
        .permission
        .as_deref()
        .unwrap()
}

fn ask_to_edit(core: &mut Core, client: &mut StateClient) {
    press_word(client, "Message Fake ACP");
    client.typed("please edit");
    client.key(cellix_wire::Key::Enter, false);
    settle_until(core, &mut [client], |c| {
        c[0].grid.text().contains("Always Allow")
    });
}

#[test]
#[cfg_attr(not(unix), ignore = "the stand-in agent runs under python3")]
fn a_state_acp_permission_refuses_an_old_request_an_unread_grant_and_an_unoffered_choice() {
    use program::Choice::{Allow, AlwaysDeny};
    let (dir, mut core, mut client, id) = acp_window(false);
    let mut old = StateClient::attach_at(
        &mut core,
        (150, 42),
        cellix_wire::state::ACP_PERMISSION_SINCE - 1,
    );
    let clock = core.app_mut().stop_clock();
    core.app_mut().arm_dialogs();
    ask_to_edit(&mut core, &mut client);
    settle(&mut core, &mut [&mut client, &mut old]);
    assert!(
        old.state
            .replica
            .program(id)
            .unwrap()
            .head
            .conversation
            .as_ref()
            .unwrap()
            .permission
            .is_none()
    );
    let ask = acp_request(&client, id).clone();
    let answer = |request: &str, choice, read, ms| program::AcpPress::Answer {
        request: request.into(),
        choice,
        read,
        ms,
    };
    // Even an exaggerated client timer cannot grant an ask that just arrived.
    acp_press(
        &mut client,
        id,
        0,
        answer(&ask.request, Allow, ask.required, 5000),
    );
    settle(&mut core, &mut [&mut client]);
    assert_eq!(acp_request(&client, id), &ask);
    clock.advance(std::time::Duration::from_secs(1));
    acp_press(
        &mut old,
        id,
        0,
        answer(&ask.request, Allow, ask.required, 5000),
    );
    settle(&mut core, &mut [&mut old, &mut client]);
    // A hidden window cannot answer, and a state window never sends
    // a frame acknowledgement to restart its timer after uncovering.
    for covered in [true, false] {
        client.send(&ClientMsg::Covered(covered));
        settle(&mut core, &mut [&mut client]);
        acp_press(
            &mut client,
            id,
            0,
            answer(&ask.request, Allow, ask.required, 5000),
        );
        settle(&mut core, &mut [&mut client]);
        assert_eq!(acp_request(&client, id), &ask);
        clock.advance(std::time::Duration::from_secs(1));
    }
    for press in [
        answer("0.stale", Allow, ask.required, 500),
        answer(&ask.request, Allow, 0, 500),
        answer(&ask.request, Allow, ask.required, 1),
        answer(&ask.request, AlwaysDeny, 0, 500),
    ] {
        acp_press(&mut client, id, 0, press);
        settle(&mut core, &mut [&mut client]);
        assert_eq!(acp_request(&client, id), &ask);
    }
    press_word(&mut client, "[Deny]");
    settle_until(&mut core, &mut [&mut client], |c| {
        c[0].grid.text().contains("Not allowed")
    });
    assert_eq!(
        std::fs::read_to_string(dir.path().join("notes.txt")).unwrap(),
        "one\ntwo\nthree\n"
    );
    assert_eq!(core.grid_draws(), 0);
}

#[test]
#[cfg_attr(not(unix), ignore = "the stand-in agent runs under python3")]
fn a_state_acp_card_reads_a_changed_command_again_and_approves_only_the_new_call() {
    let (dir, mut core, mut client, id) = acp_window(false);
    std::fs::write(dir.path().join("fake_acp_plan.json"),r#"{
        "call":{"kind":"execute","title":"Check the project","locations":[],"rawInput":{"command":"echo first"}},
        "later":[{"rawInput":{"command":"echo second"}}]
    }"#).unwrap();
    ask_to_edit(&mut core, &mut client);
    let before = acp_request(&client, id).clone();
    assert!(client.grid.text().contains("echo first"));
    std::fs::write(dir.path().join("fake_acp_go"), "").unwrap();
    settle_until(&mut core, &mut [&mut client], |c| {
        c[0].grid.text().contains("echo second")
    });
    assert_ne!(before.request, acp_request(&client, id).request);
    acp_press(
        &mut client,
        id,
        0,
        program::AcpPress::Answer {
            request: before.request,
            choice: program::Choice::Allow,
            read: before.required,
            ms: 600,
        },
    );
    settle(&mut core, &mut [&mut client]);
    assert!(client.grid.text().contains("echo second"));
    press_word(&mut client, "[Allow]");
    settle_until(&mut core, &mut [&mut client], |c| {
        c[0].grid.text().contains("Done.")
    });
    assert!(
        std::fs::read_to_string(dir.path().join("notes.txt"))
            .unwrap()
            .ends_with("edited by the fake agent\n")
    );
    assert_eq!(core.grid_draws(), 0);
}

#[test]
#[cfg_attr(not(unix), ignore = "the stand-in agent runs under python3")]
fn a_state_acp_grant_waits_for_every_page_and_a_visible_lit_button_in_that_window() {
    let (dir, mut core, mut client, id) = acp_window(false);
    let command = (1..=16)
        .map(|i| format!("echo step {i:02}"))
        .collect::<Vec<_>>()
        .join("\n");
    let plan = serde_json::json!({"call":{"kind":"execute","title":"Run the setup",
        "locations":[], "rawInput":{"command":command}}});
    std::fs::write(dir.path().join("fake_acp_plan.json"), plan.to_string()).unwrap();
    client.hold_picture = true;
    ask_to_edit(&mut core, &mut client);
    let request = acp_request(&client, id).clone();
    assert!(client.grid.text().contains("echo step 01"));
    press_word(&mut client, "[Allow]");
    settle(&mut core, &mut [&mut client]);
    assert_eq!(acp_request(&client, id), &request);
    client.hold_picture = false;
    settle(&mut core, &mut [&mut client]);
    // Reading the beginning must not clear a command with hidden rows.
    press_word(&mut client, "[Allow]");
    settle(&mut core, &mut [&mut client]);
    assert_eq!(acp_request(&client, id), &request);
    assert!(
        client.grid.text().contains("Show less"),
        "{}",
        client.grid.text()
    );
    for _ in 0..4 {
        if !client.grid.text().contains(" to allow") {
            break;
        }
        client.key(cellix_wire::Key::PageDown, false);
        settle(&mut core, &mut [&mut client]);
    }
    assert!(
        client.grid.text().contains("echo step 16"),
        "{}",
        client.grid.text()
    );
    assert!(
        !client.grid.text().contains(" to allow"),
        "{}",
        client.grid.text()
    );
    client.state.unseen();
    client.hold_picture = true;
    press_word(&mut client, "[Allow]");
    settle(&mut core, &mut [&mut client]);
    assert_eq!(acp_request(&client, id), &request);
    client.hold_picture = false;
    settle(&mut core, &mut [&mut client]);
    press_word(&mut client, "[Allow]");
    settle_until(&mut core, &mut [&mut client], |c| {
        c[0].grid.text().contains("Done.")
    });
    assert!(
        std::fs::read_to_string(dir.path().join("notes.txt"))
            .unwrap()
            .ends_with("edited by the fake agent\n")
    );
    assert_eq!(core.grid_draws(), 0);
}

fn pending_review(client: &StateClient, id: ObjectId) -> &[program::Edit] {
    &client
        .state
        .replica
        .program(id)
        .unwrap()
        .head
        .conversation
        .as_ref()
        .unwrap()
        .edits
}

#[test]
#[cfg_attr(not(unix), ignore = "the stand-in agent runs under python3")]
fn a_state_acp_review_rejects_an_unseen_early_or_already_kept_discard() {
    let (dir, mut core, mut client, id) = acp_window(false);
    let mut old = StateClient::attach_at(
        &mut core,
        (150, 42),
        cellix_wire::state::ACP_EDITS_SINCE - 1,
    );
    let clock = core.app_mut().stop_clock();
    core.app_mut().arm_dialogs();
    ask_to_edit(&mut core, &mut client);
    settle(&mut core, &mut [&mut client, &mut old]);
    clock.advance(std::time::Duration::from_secs(1));
    press_word(&mut client, "[Allow]");
    settle_until(&mut core, &mut [&mut client, &mut old], |c| {
        c[0].grid.text().contains("[Discard]")
    });
    assert!(pending_review(&old, id).is_empty());
    let (x, y) = (0..client.grid.height())
        .find_map(|y| {
            let row = client.grid.row_text(y);
            row.find("[Keep]")
                .map(|i| (row[..i].chars().count() as u16, y))
        })
        .expect("Keep in the cell tier");
    let style = client.grid.cell(x, y).style;
    assert_eq!(style.bg, client.state.window.theme.button);
    assert_eq!(style.fg, client.state.window.theme.button_text);
    let change = &pending_review(&client, id)[0];
    assert_eq!(change.path, "notes.txt");
    let discard = program::AcpPress::Review {
        edit: change.id,
        keep: false,
        ms: 5000,
    };
    acp_press(&mut client, id, 0, discard.clone());
    settle(&mut core, &mut [&mut client]);
    clock.advance(std::time::Duration::from_secs(1));
    acp_press(&mut old, id, 0, discard.clone());
    settle(&mut core, &mut [&mut old, &mut client]);
    client.state.unseen();
    client.hold_picture = true;
    press_word(&mut client, "[Discard]");
    settle(&mut core, &mut [&mut client]);
    assert!(pending_review(&client, id)[0].decision.is_none());
    client.hold_picture = false;
    settle(&mut core, &mut [&mut client]);
    press_word(&mut client, "[Keep]");
    settle(&mut core, &mut [&mut client]);
    assert_eq!(
        pending_review(&client, id)[0].decision.as_deref(),
        Some("Kept"),
        "{} {:?}",
        client.grid.text(),
        client.state.window.said
    );
    acp_press(&mut client, id, 0, discard);
    settle(&mut core, &mut [&mut client]);
    assert_eq!(
        pending_review(&client, id)[0].decision.as_deref(),
        Some("Kept")
    );
    assert!(
        std::fs::read_to_string(dir.path().join("notes.txt"))
            .unwrap()
            .ends_with("edited by the fake agent\n")
    );
    assert_eq!(core.grid_draws(), 0);
}

#[test]
#[cfg_attr(not(unix), ignore = "the stand-in agent runs under python3")]
fn a_state_acp_review_only_restores_the_write_it_showed() {
    for changed in [true, false] {
        let (dir, mut core, mut client, id) = acp_window(false);
        let path = dir.path().join("notes.txt");
        let before = std::fs::read(&path).unwrap();
        ask_to_edit(&mut core, &mut client);
        settle(&mut core, &mut [&mut client]);
        press_word(&mut client, "[Allow]");
        settle_until(&mut core, &mut [&mut client], |c| {
            c[0].grid.text().contains("[Discard]")
        });
        assert!(client.grid.text().contains("+ edited by the fake agent"));
        assert_ne!(std::fs::read(&path).unwrap(), before);
        let later = b"later work\n";
        if changed {
            std::fs::write(&path, later).unwrap();
        }
        press_word(&mut client, "[Discard]");
        settle(&mut core, &mut [&mut client]);
        let decision = pending_review(&client, id)[0].decision.as_deref();
        if changed {
            assert_eq!(std::fs::read(&path).unwrap(), later);
            assert!(decision.is_none());
        } else {
            assert_eq!(std::fs::read(&path).unwrap(), before);
            assert_eq!(decision, Some("Discarded"));
        }
        assert_eq!(core.grid_draws(), 0);
    }
}

/// What lies over a card takes its standing: Allow counts again only once the whole card has
/// been on the screen since. A tab row's tip covers a row of it, the palette the most.
#[test]
#[cfg_attr(not(unix), ignore = "the stand-in agent runs under python3")]
fn a_state_acp_card_covered_by_a_tip_or_the_palette_grants_nothing_until_seen_again() {
    let (dir, mut core, mut client, id) = acp_window(false);
    let plan = serde_json::json!({"call":{"kind":"execute","title":"Run the setup",
        "locations":[], "rawInput":{"command":"echo verify"}}});
    std::fs::write(dir.path().join("fake_acp_plan.json"), plan.to_string()).unwrap();
    ask_to_edit(&mut core, &mut client);
    let request = acp_request(&client, id).clone();
    let point = |client: &mut StateClient, (x, y): (u16, u16)| {
        client.input(cellix_wire::Input::Mouse {
            kind: cellix_wire::MouseKind::Move,
            x: f32::from(x) + 0.5,
            y: f32::from(y) + 0.5,
            steps: 1,
            mods: Default::default(),
        });
    };
    let title = "Fake ACP asks";
    let row_of = |client: &StateClient, words: &str| {
        (0..client.grid.height()).find(|&y| client.grid.row_text(y).contains(words))
    };
    // The card's rows, from the empty one over its title to its buttons'.
    let card = |client: &StateClient| {
        Some(row_of(client, title)?.checked_sub(1)?..=row_of(client, "[Allow]")?)
    };
    // A height at which the tip of the pane's button stands on one of them.
    let mut seen = String::new();
    let found = (8..30).find(|&h| {
        let out = client.state.resize((100, h));
        client.out(out);
        point(&mut client, (0, h - 1));
        settle(&mut core, &mut [&mut client]);
        // All read, its Allow lit: the tip alone is what refuses the press below.
        let read = !client.grid.text().contains(" to allow");
        let Some(rows) = card(&client).filter(|_| read) else {
            return false;
        };
        let tabs = client.state.window.layout().side.unwrap().tabs;
        let row = client.grid.row_text(tabs.y);
        let Some(at) = row.find('⤢') else {
            return false;
        };
        let x = row[..at].chars().count() as u16;
        point(&mut client, (x, tabs.y));
        settle(&mut core, &mut [&mut client]);
        seen += &format!("\n--- {h} rows, card {rows:?}\n{}", client.grid.text());
        row_of(&client, "Maximize or").is_some_and(|tip| rows.contains(&tip))
    });
    assert!(
        found.is_some(),
        "no height puts the tip on the card: {seen}"
    );
    client.hold_picture = true;
    press_word(&mut client, "[Allow]");
    settle(&mut core, &mut [&mut client]);
    assert_eq!(acp_request(&client, id), &request, "under the tip");
    client.hold_picture = false;

    let out = client.state.resize((100, 26));
    client.out(out);
    settle(&mut core, &mut [&mut client]);
    assert!(client.grid.text().contains(title));
    let palette = cellix_wire::Input::Key {
        key: cellix_wire::Key::Char('p'),
        mods: cellix_wire::Mods {
            ctrl: true,
            shift: true,
            ..Default::default()
        },
        repeat: false,
    };
    client.input(palette);
    settle(&mut core, &mut [&mut client]);
    // Closed again, but not on the screen yet.
    client.hold_picture = true;
    client.key(cellix_wire::Key::Esc, false);
    press_word(&mut client, "[Allow]");
    settle(&mut core, &mut [&mut client]);
    assert_eq!(acp_request(&client, id), &request, "since the palette");
    client.hold_picture = false;
    settle(&mut core, &mut [&mut client]);
    press_word(&mut client, "[Allow]");
    settle_until(&mut core, &mut [&mut client], |c| {
        c[0].grid.text().contains("Done.")
    });
    assert_eq!(core.grid_draws(), 0);
}

#[test]
#[cfg_attr(not(unix), ignore = "the stand-in agent runs under python3")]
fn a_state_acp_card_makes_room_and_restores_the_original_pane_without_answering() {
    let (dir, mut core, mut client, id) = acp_window(false);
    // Too long a claim for a row of its own over the command at any width here.
    let title =
        "Run the setup of every package here, then its tests, then the setup once more ".repeat(2);
    let plan = serde_json::json!({"call":{"kind":"execute","title":title,
        "locations":[], "rawInput":{"command":"echo verify"}}});
    std::fs::write(dir.path().join("fake_acp_plan.json"), plan.to_string()).unwrap();
    ask_to_edit(&mut core, &mut client);
    let request = acp_request(&client, id).clone();
    let size = |core: &mut Core, client: &mut StateClient, to: (u16, u16)| {
        let out = client.state.resize(to);
        client.out(out);
        settle(core, &mut [client]);
    };
    // Too short at any width: it asks for a taller window at once, and a press does nothing.
    size(&mut core, &mut client, (100, 8));
    let area = client.state.window.layout().side.unwrap().body;
    assert!(!client.grid.text().contains("[Allow]"));
    press_word(&mut client, "Make the window taller to read the command");
    settle(&mut core, &mut [&mut client]);
    assert_eq!(client.state.window.layout().side.unwrap().body, area);
    // Where the heading wraps, in a pane dragged narrow, width is worth a row, and one press
    // shows what it asks.
    client.state.window.side.width = Some(24);
    let found = (84..100)
        .flat_map(|w| (8..24).map(move |h| (w, h)))
        .find(|to| {
            size(&mut core, &mut client, *to);
            client.grid.text().contains("Make this pane taller to read")
        });
    assert!(found.is_some(), "no size where the window's room helps");
    let area = client.state.window.layout().side.unwrap().body;
    assert!(!client.grid.text().contains("[Allow]"));
    press_word(&mut client, "Make this pane taller");
    settle(&mut core, &mut [&mut client]);
    let given = client.state.window.layout().side.unwrap().body;
    assert!(given.w > area.w || given.h > area.h);
    let text = client.grid.text();
    // The first row of what it asks, and that there's more to read before Allow.
    assert!(
        text.contains("It says: Run the setup") && text.contains(" to allow"),
        "{found:?}: {text}"
    );
    press_word(&mut client, "⤡");
    settle(&mut core, &mut [&mut client]);
    assert_eq!(client.state.window.layout().side.unwrap().body, area);
    press_word(&mut client, "⤢");
    settle(&mut core, &mut [&mut client]);
    let out = client.state.resize((100, 26));
    client.out(out);
    settle(&mut core, &mut [&mut client]);
    assert!(
        client.grid.text().contains("echo verify"),
        "{}",
        client.grid.text()
    );
    assert_eq!(acp_request(&client, id), &request);
    assert_eq!(core.grid_draws(), 0);
}

#[test]
#[cfg_attr(not(unix), ignore = "the stand-in agent runs under python3")]
fn a_state_acp_card_in_a_short_pane_counts_only_presented_command_rows() {
    let (dir, mut core, mut client, id) = acp_window(false);
    let command = (1..=8)
        .map(|i| format!("echo step {i:02}"))
        .collect::<Vec<_>>()
        .join("\n");
    let plan = serde_json::json!({"call":{"kind":"execute","title":"Run the setup",
        "locations":[], "rawInput":{"command":command}}});
    std::fs::write(dir.path().join("fake_acp_plan.json"), plan.to_string()).unwrap();
    ask_to_edit(&mut core, &mut client);
    let request = acp_request(&client, id).clone();
    let out = client.state.resize((100, 11));
    client.out(out);
    settle(&mut core, &mut [&mut client]);
    let first = client.grid.text();
    assert!(
        first.contains("echo step 01") && !first.contains("echo step 02"),
        "{first}"
    );
    assert!(
        first.contains(" to allow") && first.contains("[Allow]"),
        "{first}"
    );
    client.hold_picture = true;
    for _ in 0..12 {
        client.key(cellix_wire::Key::PageDown, false);
    }
    client.hold_picture = false;
    settle(&mut core, &mut [&mut client]);
    press_word(&mut client, "[Allow]");
    settle(&mut core, &mut [&mut client]);
    assert_eq!(acp_request(&client, id), &request);
    assert!(
        client.grid.text().contains("echo step 02"),
        "{}",
        client.grid.text()
    );
    for _ in 0..12 {
        client.key(cellix_wire::Key::PageDown, false);
        settle(&mut core, &mut [&mut client]);
    }
    press_word(&mut client, "[Allow]");
    settle_until(&mut core, &mut [&mut client], |c| {
        c[0].grid.text().contains("Done.")
    });
    assert_eq!(core.grid_draws(), 0);
}

#[test]
#[cfg_attr(not(unix), ignore = "the stand-in agent runs under python3")]
fn a_state_acp_checkpoint_offer_only_releases_the_prompt_it_named() {
    #[cfg(unix)]
    {
        use super::state_review_tests::git;
        let (dir, mut core, mut client, id) = acp_window(false);
        let root = dir.path();
        git(root, &["init", "-q"]);
        git(root, &["add", "notes.txt", "other.txt"]);
        git(
            root,
            &[
                "-c",
                "user.name=test",
                "-c",
                "user.email=test@example.com",
                "commit",
                "-qm",
                "notes",
            ],
        );
        crate::app::acp_tests::hang_checkpoints(root);
        let mut old = StateClient::attach_at(
            &mut core,
            (150, 42),
            cellix_wire::state::ACP_CHECKPOINT_SINCE - 1,
        );
        let offer = |c: &StateClient| {
            c.state
                .replica
                .program(id)
                .unwrap()
                .head
                .conversation
                .as_ref()
                .unwrap()
                .send_without
        };
        press_word(&mut client, "Message Fake ACP");
        let wait =
            |core: &mut Core, client: &mut StateClient, old: &mut StateClient, text: &str| {
                client.typed(text);
                client.key(cellix_wire::Key::Enter, false);
                settle_until(core, &mut [client, old], |c| {
                    c[0].grid.text().contains("Send Without It")
                });
                assert!(offer(old).is_none());
                offer(client).unwrap()
            };
        let first = wait(&mut core, &mut client, &mut old, "one");
        client.key(cellix_wire::Key::Esc, false);
        settle_until(&mut core, &mut [&mut client, &mut old], |c| {
            offer(c[0]).is_none()
        });
        let next = wait(&mut core, &mut client, &mut old, "two");
        assert_ne!(first, next);
        for (window, hold) in [(&mut old, next), (&mut client, first)] {
            acp_press(
                window,
                id,
                0,
                program::AcpPress::SendWithout { hold, ms: 5000 },
            );
            settle(&mut core, &mut [window]);
        }
        settle(&mut core, &mut [&mut client, &mut old]);
        assert_eq!(offer(&client), Some(next));
        assert!(!client.grid.text().contains("Looking at it."));
        press_word(&mut client, "Send Without It");
        settle_until(&mut core, &mut [&mut client], |c| {
            c[0].grid.text().contains("Done.")
        });
        assert!(client.grid.text().contains("This turn has no checkpoint"));
        assert!(offer(&client).is_none());
        assert_eq!(core.grid_draws(), 0);
    }
}

#[test]
#[cfg_attr(not(unix), ignore = "the stand-in agent runs under python3")]
fn a_state_explorer_drop_names_the_file_once_in_the_agent_draft() {
    use cellix_wire::state::{Action, DROP_FILE_SINCE};
    let (dir, mut core, mut client, id) = acp_window(false);
    let drag = |client: &mut StateClient| {
        let find = |word: &str| {
            (0..client.grid.height())
                .rev()
                .find_map(|y| {
                    let row = client.grid.row_text(y);
                    row.find(word)
                        .map(|i| (row[..i].chars().count() as f32 + 0.5, y as f32 + 0.5))
                })
                .unwrap_or_else(|| panic!("missing {word} in {}", client.grid.text()))
        };
        let from = find("other.txt");
        let to = find("Message Fake ACP");
        for (kind, (x, y)) in [
            (MouseKind::Left, from),
            (MouseKind::Drag, to),
            (MouseKind::Up, to),
        ] {
            client.input(Input::Mouse {
                kind,
                x,
                y,
                steps: 1,
                mods: Default::default(),
            });
        }
    };
    let mut old = StateClient::attach_at(&mut core, (150, 42), DROP_FILE_SINCE - 1);
    settle(&mut core, &mut [&mut client, &mut old]);
    // The test server still advertises its real version. Model the
    // other end of the negotiation too, as for older launchers.
    old.state.replica.minor = DROP_FILE_SINCE - 1;
    drag(&mut old);
    settle(&mut core, &mut [&mut client, &mut old]);
    assert!(
        old.grid.text().contains("Update the server"),
        "{}",
        old.grid.text()
    );
    drag(&mut client);
    settle(&mut core, &mut [&mut client]);
    assert!(client.state.window.side.focused);
    let draft = |client: &StateClient| {
        client
            .state
            .replica
            .program(id)
            .unwrap()
            .head
            .conversation
            .as_ref()
            .unwrap()
            .draft
            .clone()
    };
    assert_eq!(draft(&client), "@other.txt ");
    assert!(
        client.grid.text().contains("Added other.txt to the draft"),
        "{}",
        client.grid.text()
    );
    std::fs::write(dir.path().join("two words.txt"), "").unwrap();
    for path in [
        "missing.txt".into(),
        dir.path().join("notes.txt").display().to_string(),
        "sub/../notes.txt".into(),
        "two words.txt".into(),
    ] {
        let out = client
            .state
            .window
            .act_on(&client.state.replica, id, Action::DropFile(path));
        client.out(out);
        settle(&mut core, &mut [&mut client]);
    }
    assert_eq!(draft(&client), r#"@other.txt @"two words.txt" "#);
    assert_eq!(core.grid_draws(), 0);
}

/// A pane cut in two shows two programs at once, each kept up to date; a press in one gives it
/// the keyboard, the + of the other starts a terminal there, and a tab's × closes its program.
#[test]
fn a_state_window_shows_programs_side_by_side_and_types_in_the_one_pressed() {
    let (_dir, mut core) = two_files();
    for name in ["Upper", "Lower"] {
        let script = format!("echo {name} ready; while read l; do echo {name} got $l; done");
        core.app_mut().start_stand_in(name, &script);
    }
    let ids: Vec<ObjectId> = (core.app().state_shell().programs.iter())
        .map(|p| p.id)
        .collect();
    let mut client = StateClient::attach(&mut core, (150, 40));
    settle(&mut core, &mut [&mut client]);
    let out = (client.state.window)
        .command(
            &mut client.state.replica,
            Command::Layout(1),
            &*client.measure,
        )
        .unwrap();
    client.out(out);
    let both = |c: &[&mut StateClient]| {
        let text = c[0].grid.text();
        text.contains("Upper ready") && text.contains("Lower ready")
    };
    settle_until(&mut core, &mut [&mut client], both);

    // The one pressed takes what's typed; the other goes on showing.
    press_word(&mut client, "Lower ready");
    client.typed("hello");
    client.key(Key::Enter, false);
    settle_until(&mut core, &mut [&mut client], |c| {
        let text = c[0].grid.text();
        text.contains("Lower got hello") && text.contains("Upper ready")
    });
    assert!(!client.grid.text().contains("Upper got"));
    press_word(&mut client, "Upper ready");
    client.typed("again");
    client.key(Key::Enter, false);
    settle_until(&mut core, &mut [&mut client], |c| {
        c[0].grid.text().contains("Upper got again")
    });
    assert!(client.grid.text().contains("Lower got hello"));

    // The × asks before it stops a program at work, as on frames.
    // Nothing of the pane's own strip is there, drawn or pressed.
    let top: Vec<_> = (0..150u16)
        .filter_map(|x| client.state.window.hit(x, 0))
        .collect();
    assert!(!top.contains(&cellix_components::state::window::Hit::StartProgram));
    assert!(!top.contains(&cellix_components::state::window::Hit::Program(ids[1])));
    assert!(!top.contains(&cellix_components::state::window::Hit::MaximizeSide));
    let row = client.grid.row_text(0);
    assert_eq!(row.matches("Upper").count(), 1, "{row}");
    assert!(!row.contains("Lower"), "{row}");
    let close = cellix_components::state::window::Hit::CloseProgram(ids[0]);
    let (x, y) = (0..40u16)
        .flat_map(|y| (0..150u16).map(move |x| (x, y)))
        .find(|(x, y)| client.state.window.hit(*x, *y) == Some(close))
        .expect("the × of the tab in front");
    for kind in [MouseKind::Left, MouseKind::Up] {
        client.input(Input::Mouse {
            kind,
            x: f32::from(x) + 0.5,
            y: f32::from(y) + 0.5,
            steps: 1,
            mods: Default::default(),
        });
    }
    settle_until(&mut core, &mut [&mut client], |c| {
        c[0].grid.text().contains("Stop Upper?")
    });
    assert_eq!(core.app().state_shell().programs.len(), 2);
    press_word(&mut client, "[Stop]");
    settle_until(&mut core, &mut [&mut client], |c| {
        c[0].state.replica.shell.programs.len() == 1
    });
    let text = client.grid.text();
    assert!(text.contains("Lower got hello"), "{text}");
    // A chosen layout keeps the group it left, and offers to start something in it.
    assert!(text.contains("Start session"), "{text}");
}

/// Runs `command` in the window, as its key or its row in the palette does.
fn run(client: &mut StateClient, command: Command) {
    let window = &mut client.state.window;
    let out = window.command(&mut client.state.replica, command, &*client.measure);
    client.out(out.unwrap());
}

/// The layout button's menu, saving the layout in use, and choosing it in another window, which
/// starts what it starts only in the groups that window has empty.
#[test]
fn a_state_window_saves_a_layout_and_another_opens_it_with_its_sessions() {
    let (_dir, mut core) = two_files();
    for name in ["left", "right"] {
        (core.app_mut()).start_stand_in("Terminal", &format!("echo {name} ready; cat"));
    }
    let mut first = StateClient::attach(&mut core, (170, 44));
    let mut second = StateClient::attach(&mut core, (170, 44));
    settle(&mut core, &mut [&mut first, &mut second]);

    // From the button at the top right.
    let button = cellix_components::state::window::Hit::Corner(4);
    let x = (0..170u16)
        .find(|x| first.state.window.hit(*x, 0) == Some(button))
        .expect("the layout button");
    for kind in [MouseKind::Left, MouseKind::Up] {
        first.input(Input::Mouse {
            kind,
            x: f32::from(x) + 0.5,
            y: 0.5,
            steps: 1,
            mods: Default::default(),
        });
    }
    settle_until(&mut core, &mut [&mut first], |c| {
        c[0].grid.text().contains("LAYOUTS")
    });
    let text = first.grid.text();
    assert!(
        text.contains("2 splits") && !text.contains("YOURS"),
        "{text}"
    );
    press_word(&mut first, "Code and agents");
    settle_until(&mut core, &mut [&mut first], |c| {
        let text = c[0].grid.text();
        text.contains("left ready") && text.contains("right ready")
    });

    // Saved under a name, it's the one in use, and every window lists it.
    run(&mut first, Command::SaveLayout);
    settle(&mut core, &mut [&mut first]);
    let text = first.grid.text();
    assert!(
        text.contains("Start the same agents in it") && text.contains("Terminal, Terminal"),
        "{text}"
    );
    // On cells the button is its fill, or its dark word is lost on the form.
    let theme = first.state.window.theme;
    let (y, x) = (0..first.grid.height())
        .find_map(|y| {
            let row = first.grid.row_text(y);
            let (before, _) = row
                .split_once(" Save  ")
                .filter(|(b, _)| b.contains("Cancel"))?;
            Some((y, before.chars().count() as u16 + 1))
        })
        .expect("the Save button");
    assert_eq!(first.grid.cell(x, y).style.bg, theme.accent);
    first.typed("Review day");
    first.key(Key::Enter, false);
    settle_until(&mut core, &mut [&mut first, &mut second], |c| {
        c.iter()
            .all(|c| c.state.replica.shell.layouts.saved.len() == 1)
    });
    run(&mut first, Command::LayoutMenu);
    settle_until(&mut core, &mut [&mut first], |c| {
        let text = c[0].grid.text();
        text.contains("YOURS") && text.contains("Review day") && text.contains("2 sessions")
    });
    first.key(Key::Esc, false);

    // A name that's taken says so, and saves nothing.
    run(&mut first, Command::SaveLayout);
    first.typed("review DAY");
    first.key(Key::Enter, false);
    settle_until(&mut core, &mut [&mut first], |c| {
        c[0].grid.text().contains("Choose a new layout name")
    });
    assert_eq!(core.app().state_layouts().len(), 1);

    // One program is left: the layout starts one more, beside it.
    core.app_mut().close_stand_in(1);
    settle_until(&mut core, &mut [&mut first, &mut second], |c| {
        c.iter().all(|c| c.state.replica.shell.programs.len() == 1)
    });
    run(&mut second, Command::CommandPalette);
    second.typed("Review day");
    settle_until(&mut core, &mut [&mut second], |c| {
        c[0].grid.text().contains("Layout: Review day")
    });
    second.key(Key::Enter, false);
    settle_until(&mut core, &mut [&mut first, &mut second], |c| {
        c[1].state.replica.shell.programs.len() == 2
    });
    settle(&mut core, &mut [&mut first, &mut second]);
    let text = second.grid.text();
    assert!(!text.contains("Start session"), "{text}");
    // Chosen again with nothing empty, it starts nothing.
    run(&mut second, Command::Layout(3));
    settle(&mut core, &mut [&mut first, &mut second]);
    assert_eq!(core.app().state_shell().programs.len(), 2);
}

/// Manage Layouts opens Settings with the layouts alone, and an older window is sent none.
#[test]
fn a_state_window_manages_its_layouts_and_an_older_one_gets_none() {
    let (_dir, mut core) = two_files();
    core.app_mut().save_layout("Review day", false, true);
    let mut client = StateClient::attach(&mut core, (170, 50));
    let mut older = StateClient::attach_at(&mut core, (170, 50), 106);
    settle(&mut core, &mut [&mut client, &mut older]);
    assert_eq!(client.state.replica.shell.layouts.saved.len(), 1);
    assert!(older.state.replica.shell.layouts.is_empty());
    run(&mut client, Command::ManageLayouts);
    settle_until(&mut core, &mut [&mut client], |c| {
        c[0].state.window.settings_area().is_some() && c[0].grid.text().contains("Review day")
    });
    // A window whose server is older says why it can't, and asks it for nothing.
    older.state.replica.minor = 106;
    run(&mut older, Command::SaveLayout);
    settle(&mut core, &mut [&mut older]);
    let text = older.grid.text();
    assert!(text.contains("Update the server to save layouts"), "{text}");
}

/// A program's tab dragged to the foot of the pane opens a split there, back on the other
/// group's strip joins it, and Esc or a release where it was leaves everything as it stood.
#[test]
fn a_state_window_drags_a_programs_tab_into_a_split_and_back() {
    let (_dir, mut core) = two_files();
    for name in ["Upper", "Lower"] {
        core.app_mut()
            .start_stand_in(name, &format!("echo {name} ready; cat"));
    }
    let mut client = StateClient::attach(&mut core, (150, 40));
    settle(&mut core, &mut [&mut client]);
    let mouse = |client: &mut StateClient, kind, (x, y): (u16, u16)| {
        client.input(Input::Mouse {
            kind,
            x: f32::from(x) + 0.5,
            y: f32::from(y) + 0.5,
            steps: 1,
            mods: Default::default(),
        });
    };
    let tab = |client: &StateClient, name: &str| {
        let programs = &client.state.replica.shell.programs;
        let id = programs.iter().find(|p| p.label == name).unwrap().id;
        let hit = cellix_components::state::window::Hit::Program(id);
        (0..40u16)
            .flat_map(|y| (0..150u16).map(move |x| (x, y)))
            .find(|(x, y)| client.state.window.hit(*x, *y) == Some(hit))
            .unwrap_or_else(|| panic!("no tab {name}: {}", client.grid.text()))
    };
    let both = |client: &StateClient| {
        let text = client.grid.text();
        text.contains("Upper ready") && text.contains("Lower ready")
    };

    // Let go of with Esc: nothing moves, and the release after it does nothing.
    let from = tab(&client, "Lower");
    let foot = (125, 37);
    mouse(&mut client, MouseKind::Left, from);
    mouse(&mut client, MouseKind::Drag, foot);
    settle(&mut core, &mut [&mut client]);
    assert!(
        client.grid.text().contains("Split Down"),
        "{}",
        client.grid.text()
    );
    client.key(Key::Esc, false);
    mouse(&mut client, MouseKind::Up, foot);
    settle(&mut core, &mut [&mut client]);
    assert!(!client.grid.text().contains("Split Down"));
    assert!(!both(&client), "{}", client.grid.text());

    // Dropped at the foot it has the lower half.
    mouse(&mut client, MouseKind::Left, from);
    mouse(&mut client, MouseKind::Drag, foot);
    mouse(&mut client, MouseKind::Up, foot);
    settle_until(&mut core, &mut [&mut client], |c| both(c[0]));
    let (upper, lower) = (tab(&client, "Upper"), tab(&client, "Lower"));
    assert!(lower.1 > upper.1 + 10, "{}", client.grid.text());

    // On the other's strip it joins it, and its own group closes.
    mouse(&mut client, MouseKind::Left, lower);
    mouse(&mut client, MouseKind::Drag, (upper.0 + 1, upper.1));
    settle(&mut core, &mut [&mut client]);
    assert!(
        client.grid.text().contains("Move to Split"),
        "{}",
        client.grid.text()
    );
    mouse(&mut client, MouseKind::Up, (upper.0 + 1, upper.1));
    settle(&mut core, &mut [&mut client]);
    assert_eq!(tab(&client, "Lower").1, tab(&client, "Upper").1);
    assert!(!both(&client), "{}", client.grid.text());
    assert_eq!(core.app().state_shell().programs.len(), 2);
}

/// The Agents layout has the window but for its list's columns: the agents in a grid under a
/// header that counts them, a helper behind in a strip. The header goes back to the file with
/// the agents beside it, and a saved layout keeps that it was this one.
#[test]
fn a_state_window_lays_its_agents_out_under_their_own_header() {
    use cellix_components::agents_page::Press;
    use cellix_components::state::window::Hit;
    use cellix_input::Command;
    let (_dir, mut core) = two_files();
    for name in ["First", "Second", "Helper"] {
        core.app_mut()
            .start_stand_in(name, &format!("echo {name} ready; cat"));
    }
    core.app_mut().dock_for_test().sessions[2].tabbed = false;
    core.app_mut().dock_for_test().sessions[1].agent_session = Some("second-session".into());
    // An agent is in the list once its hooks have said what it's doing.
    core.app_mut()
        .serve(cellix_agent::Request::Agent(cellix_agent::AgentEvent {
            session: "second-session".into(),
            agent: "Claude Code".into(),
            state: cellix_agent::AgentState::Working,
            detail: String::new(),
            folder: String::new(),
            pid: None,
            transcript: String::new(),
            name: String::new(),
            prompt: String::new(),
            by: None,
        }));
    let mut client = StateClient::attach(&mut core, (150, 40));
    settle(&mut core, &mut [&mut client]);
    client.state.window.foot.framed = true;
    let place = |client: &StateClient, word: &str| {
        let text = client.grid.text();
        let (y, line) = (text.lines().enumerate())
            .find(|(_, line)| line.contains(word))
            .unwrap_or_else(|| panic!("no {word}: {text}"));
        (line.split(word).next().unwrap().chars().count(), y)
    };
    let press = |client: &mut StateClient, press: Press| {
        let at =
            (0..150u16).find(|x| client.state.window.hit(*x, 0) == Some(Hit::AgentsHeader(press)));
        let x = at.unwrap_or_else(|| panic!("no {press:?}: {}", client.grid.text()));
        client.input(Input::Mouse {
            kind: MouseKind::Left,
            x: f32::from(x) + 0.5,
            y: 0.5,
            steps: 1,
            mods: Default::default(),
        });
    };

    run(&mut client, Command::CommandPalette);
    client.input(Input::Text("Layout: Agents".into()));
    client.key(Key::Enter, false);
    settle_until(&mut core, &mut [&mut client], |c| {
        let text = c[0].grid.text();
        text.contains("First ready") && text.contains("Second ready")
    });
    assert!(client.state.window.agents_layout());
    let rail = usize::from(client.state.window.agents_rail());
    let text = client.grid.text();
    assert!(text.contains("2 sessions · 1 helper"), "{text}");
    assert!(!text.contains("Helper ready"), "{text}");
    assert_eq!(text.matches("Start session").count(), 2, "{text}");
    assert!(!text.contains("hidden while"), "{text}");
    let (first, second) = (
        place(&client, "First ready"),
        place(&client, "Second ready"),
    );
    assert!(first.0 > rail && second.0 > first.0 + 40, "{text}");
    assert_eq!(first.1, second.1, "{text}");
    let blank = |line: &str| line.chars().take(rail).all(|c| c == ' ');
    let above_foot = text.lines().take(38);
    assert!(
        above_foot.into_iter().all(blank),
        "the list's columns: {text}"
    );

    // The list is told which agent has the keyboard, as its pane is pressed.
    client.input(Input::Mouse {
        kind: MouseKind::Left,
        x: second.0 as f32 + 0.5,
        y: second.1 as f32 + 0.5,
        steps: 1,
        mods: Default::default(),
    });
    let state = &client.state;
    assert!(
        state
            .window
            .agent_in_front(&state.replica, "second-session")
    );

    // Back to the file, with the agents beside it.
    press(&mut client, Press::File);
    settle(&mut core, &mut [&mut client]);
    assert!(!client.state.window.agents_layout());
    let text = client.grid.text();
    assert!(
        text.contains("First ready") && !text.contains("2 sessions"),
        "{text}"
    );

    // Its menu is the header's too, and one with no room for a header stays as it was.
    run(&mut client, Command::Layout(2));
    settle(&mut core, &mut [&mut client]);
    press(&mut client, Press::Layouts);
    settle(&mut core, &mut [&mut client]);
    assert!(client.grid.text().contains("the grid, as herdr"));
    client.key(Key::Esc, false);
    run(&mut client, Command::MaximizePane);
    settle(&mut core, &mut [&mut client]);
    assert!(!client.state.window.agents_layout());
    assert!(!client.grid.text().contains("2 sessions"));
}

/// The foot keeps the file's facts while an agent has the keyboard, and says what Cellix waits
/// on, as frames do. A window whose server is older has no wait to show.
#[test]
fn a_state_windows_foot_keeps_the_files_facts_and_says_what_cellix_waits_on() {
    let (_dir, mut core) = two_files();
    core.app_mut()
        .start_stand_in("First", "printf READY; sleep 60");
    core.app_mut().busy_for_test(Some("Committing…"));
    let mut client = StateClient::attach(&mut core, (150, 40));
    let mut old = StateClient::attach_at(&mut core, (150, 40), 106);
    settle(&mut core, &mut [&mut client, &mut old]);
    settle_until(&mut core, &mut [&mut client, &mut old], |c| {
        c[0].grid.row_text(39).contains("Committing")
    });
    settle_until(&mut core, &mut [&mut client, &mut old], |c| {
        c[0].state.window.side.focused && c[0].grid.text().contains("READY")
    });
    let foot = client.grid.row_text(39);
    let (wait, caret) = (foot.find("Committing"), foot.find("Ln 1, Col 1"));
    assert!(wait.is_some() && wait < caret, "{foot}");
    assert!(foot.contains("UTF-8"), "{foot}");
    assert!(!old.grid.row_text(39).contains("Committing"));

    core.app_mut().busy_for_test(None);
    core.stale_all();
    settle_until(&mut core, &mut [&mut client, &mut old], |c| {
        !c[0].grid.row_text(39).contains("Committing")
    });
    assert!(client.grid.row_text(39).contains("Ln 1, Col 1"));
}

/// Presses `words` where the window has them, in columns past `from`.
#[cfg(unix)]
fn press_on(core: &mut Core, client: &mut StateClient, words: &str) {
    let text = client.grid.text();
    let (y, x) = (text.lines().enumerate())
        .find_map(|(y, row)| Some((y, row[..row.find(words)?].chars().count())))
        .unwrap_or_else(|| panic!("no {words}:\n{text}"));
    for kind in [MouseKind::Left, MouseKind::Up] {
        client.input(Input::Mouse {
            kind,
            x: x as f32 + 1.5,
            y: y as f32 + 0.5,
            steps: 1,
            mods: Default::default(),
        });
    }
    settle(core, &mut [client]);
}

/// Presses the tab of `id`, which is in the row however narrow the pane is.
fn go_to(core: &mut Core, client: &mut StateClient, id: cellix_wire::state::ObjectId) {
    client.state.window.side.open = true;
    settle_until(core, &mut [client], |c| {
        let programs = &c[0].state.replica.shell.programs;
        programs.iter().any(|p| p.id == id)
    });
    client.draw();
    let tab = cellix_components::state::window::Hit::Program(id);
    press_at(core, client, tab);
}

/// Presses the first place on the window's top row that acts as `hit`.
fn press_at(core: &mut Core, client: &mut StateClient, hit: cellix_components::state::window::Hit) {
    let x = (0..client.grid.width())
        .find(|x| client.state.window.hit(*x, 0) == Some(hit))
        .unwrap_or_else(|| panic!("no {hit:?}:\n{}", client.grid.text()));
    for kind in [MouseKind::Left, MouseKind::Up] {
        client.input(Input::Mouse {
            kind,
            x: f32::from(x) + 0.5,
            y: 0.5,
            steps: 1,
            mods: Default::default(),
        });
    }
    settle(core, &mut [client]);
    client.draw();
}

/// The side pane's row is the frame's, column for column, at every width: its tabs cut short
/// together, the + and Maximize after them, the icons and the button that hides the pane.
#[test]
fn the_side_panes_row_is_the_same_on_frames_and_on_state() {
    let (_dir, mut core) = two_files();
    for name in [
        "Terminal",
        "Claude Code",
        "Gemini CLI",
        "Codex",
        "Server log",
    ] {
        core.app_mut().start_stand_in(name, "echo ready; cat");
    }
    let front = core.app().state_shell().programs[4].id;
    for width in [100u16, 124, 150, 170, 220, 300] {
        let mut frame = FrameClient::attach(&mut core, (width, 40));
        frame.settle(&mut core);
        let mut state = StateClient::attach(&mut core, (width, 40));
        settle(&mut core, &mut [&mut state]);
        go_to(&mut core, &mut state, front);
        frame.settle(&mut core);
        let row = |grid: &Grid| -> String {
            (0..width)
                .map(|x| grid.cell(x, 0).symbol.as_str().to_string())
                .collect()
        };
        let from = usize::from(state.state.window.layout().side.expect("a pane").tabs.x);
        let said = |grid: &Grid| row(grid).chars().skip(from).collect::<String>();
        assert_eq!(
            said(&state.grid),
            said(frame.mirror.grid()),
            "{width} columns"
        );
    }
}

/// The button at the far end hides the side pane and brings it back, as its command does,
/// and a double press on a tab maximizes it.
#[test]
fn a_state_windows_side_pane_hides_and_comes_back() {
    use cellix_components::state::window::Hit;
    let (_dir, mut core) = two_files();
    core.app_mut()
        .start_stand_in("Terminal", "echo running on; cat");
    let id = core.app().state_shell().programs[0].id;
    let mut a = StateClient::attach(&mut core, (170, 44));
    settle_until(&mut core, &mut [&mut a], |c| {
        c[0].grid.text().contains("running on")
    });
    a.draw();
    press_at(&mut core, &mut a, Hit::SideToggle);
    assert!(!a.state.window.side.open);
    assert!(!a.grid.text().contains("running on"), "{}", a.grid.text());
    press_at(&mut core, &mut a, Hit::SideToggle);
    assert!(a.grid.text().contains("running on"), "{}", a.grid.text());
    run(&mut a, cellix_input::Command::TogglePanel);
    assert!(!a.state.window.side.open);
    run(&mut a, cellix_input::Command::TogglePanel);
    assert!(a.state.window.side.open && !a.state.window.side.maximized);
    settle(&mut core, &mut [&mut a]);
    a.draw();
    for _ in 0..2 {
        press_at(&mut core, &mut a, Hit::Program(id));
    }
    assert!(a.state.window.side.maximized);
}

/// A pane put away while it had the window has it again when it's brought back, by its button,
/// by the command and by Ctrl+J, and not once it was restored before it went: in 0.42 a state
/// window brought it back at its usual width every time.
#[test]
fn a_state_windows_full_screen_pane_comes_back_full_screen() {
    use cellix_components::state::window::Hit;
    use cellix_input::Command;
    let (_dir, mut core) = two_files();
    core.app_mut()
        .start_stand_in("Terminal", "echo running on; cat");
    let mut a = StateClient::attach(&mut core, (170, 44));
    settle_until(&mut core, &mut [&mut a], |c| {
        c[0].grid.text().contains("running on")
    });
    a.draw();
    run(&mut a, Command::MaximizePane);
    assert!(a.state.window.side.maximized);
    let button = |core: &mut Core, a: &mut StateClient| press_at(core, a, Hit::SideToggle);
    let command = |_: &mut Core, a: &mut StateClient| {
        run(a, Command::TogglePanel);
        a.draw();
    };
    let key = |_: &mut Core, a: &mut StateClient| {
        a.key(Key::Char('j'), true);
        a.draw();
    };
    let ways: [&dyn Fn(&mut Core, &mut StateClient); 3] = [&button, &command, &key];
    for (i, way) in ways.iter().enumerate() {
        way(&mut core, &mut a);
        let side = &a.state.window.side;
        assert!(!side.open && !side.maximized, "{i}: put away");
        assert!(
            a.grid.text().contains("three"),
            "{i}: {}",
            a.grid.text()
        );
        way(&mut core, &mut a);
        let side = &a.state.window.side;
        assert!(side.open && side.maximized, "{i}: with the window again");
        assert!(
            !a.grid.text().contains("three"),
            "{i}: {}",
            a.grid.text()
        );
    }
    run(&mut a, Command::MaximizePane);
    for way in ways {
        way(&mut core, &mut a);
        way(&mut core, &mut a);
        let side = &a.state.window.side;
        assert!(side.open && !side.maximized, "it was beside the file");
    }
}

/// What stopped without finishing has the card that brings it back, as on frames: what starts
/// takes the tab's place in the window that pressed, and Close forgets it.
#[test]
#[cfg(unix)]
fn a_state_window_brings_back_what_stopped() {
    use std::os::unix::fs::PermissionsExt;
    let (_dir, mut core) = two_files();
    let root = core.app().workspace.root().to_path_buf();
    let folder = crate::hold::folder_of(&root);
    let aside = folder.join("stopped");
    std::fs::create_dir_all(&aside).unwrap();
    for at in [&folder, &aside] {
        std::fs::set_permissions(at, std::fs::Permissions::from_mode(0o700)).unwrap();
    }
    for key in ["1-1", "2-2"] {
        let job = serde_json::json!({
            "name": crate::agents::SHELL.0, "argv": ["sh"], "env": [], "folder": root,
            "size": [80, 24], "pixels": [0, 0], "member": null,
        });
        std::fs::write(aside.join(format!("{key}.json")), job.to_string()).unwrap();
        std::fs::write(aside.join(format!("{key}.quit")), "").unwrap();
    }
    core.app_mut()
        .start_stand_in("Terminal", "echo running on; cat");
    core.app_mut().recover_for_test();
    let ids: Vec<_> = (core.app().state_shell().programs.iter())
        .map(|p| p.id)
        .collect();
    assert_eq!(ids.len(), 3);
    let mut a = StateClient::attach(&mut core, (170, 44));
    let mut b = StateClient::attach(&mut core, (170, 44));
    let mut old =
        StateClient::attach_at(&mut core, (170, 44), cellix_wire::state::REVIVE_SINCE - 1);
    settle(&mut core, &mut [&mut a, &mut b, &mut old]);
    for window in [&mut a, &mut b, &mut old] {
        go_to(&mut core, window, ids[1]);
    }
    let title = "Stopped when you quit";
    settle_until(&mut core, &mut [&mut a, &mut b, &mut old], |c| {
        c[0].grid.text().contains(title) && c[1].grid.text().contains(title)
    });
    assert!(!old.grid.text().contains(title), "{}", old.grid.text());
    let frames = core.app().frames_front();
    press_on(&mut core, &mut a, "Start Again");
    // Typed before it's back, while its last screen still stands there: it's for what comes.
    a.typed("echo typed-ahead\r");
    settle_until(&mut core, &mut [&mut a, &mut b], |c| {
        !c[0].grid.text().contains(title)
    });
    let now: Vec<_> = (core.app().state_shell().programs.iter())
        .map(|p| (p.id, p.exited))
        .collect();
    assert_eq!(now.len(), 3);
    assert!(!now[1].1 && now[1].0 != ids[1], "not in its place: {now:?}");
    assert_eq!(a.state.window.side.active, Some(now[1].0));
    settle_until(&mut core, &mut [&mut a, &mut b], |c| {
        c[0].grid.text().matches("typed-ahead").count() > 1
    });
    assert_eq!(
        b.state.window.side.active,
        Some(now[1].0),
        "the other window was on the same tab"
    );
    assert_eq!(core.app().frames_front(), frames, "the frames' tab moved");

    // Closed, it's forgotten.
    go_to(&mut core, &mut a, ids[2]);
    settle_until(&mut core, &mut [&mut a], |c| {
        c[0].grid.text().contains(title)
    });
    press_on(&mut core, &mut a, "Close");
    settle(&mut core, &mut [&mut a]);
    assert_eq!(core.app().state_shell().programs.len(), 2);
    assert!(!aside.join("2-2.json").exists());
}

/// The browser's icon opens a browser in that window alone, one that can't start stays with why
/// and what to do about it, and a second press goes to the browser there is.
#[test]
#[cfg(unix)]
fn a_state_windows_browser_opens_and_says_why_it_cant() {
    let (dir, mut core) = core_with(&[("page.html", "<h1>hi</h1>\n"), ("notes.txt", "one\n")]);
    let program = dir.path().join("terminal-browser");
    core.app_mut()
        .browser_for_test(&program.display().to_string());
    // As on a machine with no HTML support: its offer stands in the same corner.
    core.app_mut().offer_for_test("HTML", "true");
    let minor = cellix_wire::MINOR;
    let mut a = StateClient::attach_with_cell(&mut core, (170, 44), minor, Some((10, 20)));
    let mut b = StateClient::attach_with_cell(&mut core, (170, 44), minor, Some((10, 20)));
    settle(&mut core, &mut [&mut a, &mut b]);
    assert!(a.grid.text().contains("HTML support"), "{}", a.grid.text());
    let icon = |a: &mut StateClient, core: &mut Core| {
        let button = cellix_components::state::window::Hit::Corner(2);
        let x = (0..170u16)
            .find(|x| a.state.window.hit(*x, 0) == Some(button))
            .expect("the browser's icon");
        a.input(Input::Mouse {
            kind: MouseKind::Left,
            x: f32::from(x) + 0.5,
            y: 0.5,
            steps: 1,
            mods: Default::default(),
        });
        settle(core, &mut [a]);
    };
    icon(&mut a, &mut core);
    settle_until(&mut core, &mut [&mut a, &mut b], |c| {
        c[0].grid.text().contains("Install terminal-browser?")
    });
    assert!(a.grid.text().contains("Retry"), "{}", a.grid.text());
    let offers = |c: &StateClient| c.grid.text().contains("HTML support");
    assert!(!offers(&a), "over Install and Retry: {}", a.grid.text());
    assert!(offers(&b), "nothing is in its way: {}", b.grid.text());
    assert!(!b.state.window.side.open, "{}", b.grid.text());

    // Once it's there, Retry opens the page of the file that was in front.
    crate::test_program::write_program(
        &program,
        "#!/bin/sh\nprintf 'showing %s' \"$(basename \"$2\")\"\nsleep 30\n",
    )
    .unwrap();
    press_on(&mut core, &mut a, "Retry");
    settle_until(&mut core, &mut [&mut a, &mut b], |c| {
        c[0].grid.text().contains("showing page.html")
    });
    // A press in the other window goes to that browser, and never closes it.
    for _ in 0..2 {
        icon(&mut b, &mut core);
        settle_until(&mut core, &mut [&mut a, &mut b], |c| {
            c[1].grid.text().contains("showing page.html")
        });
    }
    let browsers = core.app().state_shell().programs;
    assert_eq!(browsers.iter().filter(|p| p.browser).count(), 1);
}

/// While an agent asks, the line over its first row says what, as on frames, in a window that
/// watches it, and goes once it's answered. One that has ended says so at its pane's foot.
#[test]
fn a_state_window_says_what_an_agent_asks_and_that_one_ended() {
    use cellix_agent::AgentState;
    let (_dir, mut core) = two_files();
    core.app_mut().tab_for("Claude Code", "s1");
    let said = |core: &mut Core, state| {
        core.app_mut()
            .serve(cellix_agent::Request::Agent(cellix_agent::AgentEvent {
                session: "s1".into(),
                agent: "Claude Code".into(),
                state,
                detail: "Claude Code asks to run cargo publish".into(),
                folder: "/w".into(),
                pid: None,
                transcript: String::new(),
                name: String::new(),
                prompt: String::new(),
                by: None,
            }));
    };
    let mut a = StateClient::attach(&mut core, (200, 44));
    let mut old =
        StateClient::attach_at(&mut core, (200, 44), cellix_wire::state::REVIVE_SINCE - 1);
    settle(&mut core, &mut [&mut a, &mut old]);
    let asks = "Claude Code is asking to run cargo publish";
    assert!(!a.grid.text().contains(asks));
    said(&mut core, AgentState::NeedsYou);
    settle_until(&mut core, &mut [&mut a, &mut old], |c| {
        c[0].grid.row_text(1).contains(asks)
    });
    assert!(!old.grid.text().contains(asks), "{}", old.grid.text());
    said(&mut core, AgentState::Working);
    settle_until(&mut core, &mut [&mut a], |c| {
        !c[0].grid.text().contains(asks)
    });

    core.app_mut().start_stand_in("Server log", "echo done");
    let id = core.app().state_shell().programs[1].id;
    go_to(&mut core, &mut a, id);
    settle_until(&mut core, &mut [&mut a], |c| {
        (c[0].grid.text()).contains("Server log has ended. Close this tab, or press + for another.")
    });
}

/// Splitting the pane down shows both programs, each in its half, and a program behind another
/// is sized with the pane.
#[test]
fn a_state_windows_split_pane_shows_both_programs() {
    let (_dir, mut core) = core_with(&[("a.rs", "fn main() {}\n")]);
    let mut a = StateClient::attach(&mut core, (172, 48));
    settle(&mut core, &mut [&mut a]);
    a.state.window.side.bring();
    for (name, words) in [("Claude Code", "FIRST"), ("Codex", "SECOND")] {
        (core.app_mut()).start_stand_in(name, &format!("printf {words}; exec sleep 30"));
        core.stale_all();
        settle(&mut core, &mut [&mut a]);
    }
    settle_until(&mut core, &mut [&mut a], |c| {
        let text = c[0].grid.text();
        text.contains("FIRST") || text.contains("SECOND")
    });
    let down = cellix_input::Command::SplitSideDown;
    let out = (a.state.window).command(&mut a.state.replica, down, &cellix_render::CellMeasure);
    a.out(out.expect("a command a state window has"));
    settle_until(&mut core, &mut [&mut a], |c| {
        let text = c[0].grid.text();
        text.contains("FIRST") && text.contains("SECOND")
    });

    // The next window opens on the pane as it stands.
    settle(&mut core, &mut [&mut a]);
    let mut b = StateClient::attach(&mut core, (172, 48));
    settle(&mut core, &mut [&mut a, &mut b]);
    settle_until(&mut core, &mut [&mut a, &mut b], |c| {
        let text = c[1].grid.text();
        text.contains("FIRST") && text.contains("SECOND")
    });
}

/// What an agent opens shows in the window used last, whichever connected first.
#[test]
fn an_agents_file_opens_in_the_state_window_used_last() {
    let (dir, mut core) = core_with(&[("a.rs", "one\n"), ("b.rs", "two\n"), ("c.rs", "three\n")]);
    let mut a = StateClient::attach(&mut core, (120, 30));
    let mut b = StateClient::attach(&mut core, (120, 30));
    settle(&mut core, &mut [&mut a, &mut b]);
    let front = |c: &StateClient| {
        let id = c.state.window.file()?;
        let tabs = &c.state.replica.shell.tabs;
        tabs.iter().find(|t| t.id == id).map(|t| t.path.clone())
    };
    let mut open = |name: &str, a: &mut StateClient, b: &mut StateClient| {
        let view = core.app().sizing_view();
        let path = dir.path().canonicalize().unwrap().join(name);
        core.app_mut()
            .with_view(view, |app| app.open(&path))
            .unwrap();
        core.stale_all();
        settle(&mut core, &mut [a, b]);
    };
    open("b.rs", &mut a, &mut b);
    assert_eq!(front(&b).as_deref(), Some("b.rs"), "the one just opened");
    assert_ne!(front(&a).as_deref(), Some("b.rs"));
    let act = cellix_wire::state::Action::Command("save".into());
    let out = a
        .state
        .window
        .act_on(&a.state.replica, cellix_wire::state::SHELL, act);
    a.out(out);
    open("b.rs", &mut a, &mut b);
    open("c.rs", &mut a, &mut b);
    assert_eq!(front(&a).as_deref(), Some("c.rs"), "the one used last");
    assert_eq!(front(&b).as_deref(), Some("b.rs"));
}

/// Settings' Side pane on Left: the pane comes first, then the sidebar and the file, as on
/// frames. Its line is at its right, its hide button stays in the window's corner with the
/// icons, and hidden it leaves the file the whole width.
#[test]
fn a_state_windows_side_pane_stands_at_the_left() {
    for (size, cell) in [
        ((150, 40), None),
        ((150, 40), Some((10, 20))),
        ((100, 40), None),
    ] {
        let (_dir, mut core) = two_files();
        core.app_mut().settings.side_pane = Some("left".into());
        core.app_mut()
            .start_stand_in("Terminal", "echo running on; cat");
        let mut a = StateClient::attach_with_cell(&mut core, size, cellix_wire::MINOR, cell);
        if let Some((w, h)) = cell {
            // The views over the sidebar and no rail, as where there are pictures.
            a.measure = std::rc::Rc::new(cellix_render::FontMeasure::new(w.into(), h.into()));
        }
        settle_until(&mut core, &mut [&mut a], |c| {
            c[0].grid.text().contains("running on")
        });
        let about = format!("{size:?} {cell:?}:\n{}", a.grid.text());
        let layout = a.state.window.layout();
        let side = layout.side.expect("the pane");
        assert!(side.left && side.divider.x == 0, "{about}");
        assert_eq!(layout.frame, side.tabs.right(), "{about}");
        assert!(layout.tabs.x > layout.frame, "apart: {about}");
        assert_eq!(layout.tabs.right(), size.0, "{about}");
        if let Some(tree) = layout.tree {
            assert!(
                tree.x >= layout.frame && tree.right() <= layout.tabs.x,
                "{about}"
            );
        }
        // The line at its right, dragged: it follows the pointer.
        let drag = |a: &mut StateClient, kind, x: u16| {
            a.input(Input::Mouse {
                kind,
                x: f32::from(x) + 0.5,
                y: 20.5,
                steps: 1,
                mods: Default::default(),
            });
        };
        let edge = side.tabs.right();
        drag(&mut a, MouseKind::Left, edge);
        drag(&mut a, MouseKind::Drag, edge - 10);
        drag(&mut a, MouseKind::Up, edge - 10);
        settle(&mut core, &mut [&mut a]);
        let now = a.state.window.layout().side.unwrap();
        assert_eq!(now.tabs.right(), edge - 10, "{about}");
        // Typing goes to it, and the button in the corner hides it.
        let inside = now.body.x + 2;
        drag(&mut a, MouseKind::Left, inside);
        drag(&mut a, MouseKind::Up, inside);
        a.typed("hello\r");
        settle_until(&mut core, &mut [&mut a], |c| {
            c[0].grid.text().matches("hello").count() > 1
        });
        let whole = cellix_components::state::window::Hit::MaximizeSide;
        for full in [true, false] {
            let x = (0..size.0)
                .find(|x| a.state.window.hit(*x, 0) == Some(whole))
                .unwrap_or_else(|| panic!("no button to maximize: {about}"));
            for kind in [MouseKind::Move, MouseKind::Left, MouseKind::Up] {
                a.input(Input::Mouse {
                    kind,
                    x: f32::from(x) + 0.5,
                    y: 0.5,
                    steps: 1,
                    mods: Default::default(),
                });
            }
            settle(&mut core, &mut [&mut a]);
            let side = a.state.window.layout().side.unwrap();
            assert_eq!(side.left, !full, "{about}");
            assert_eq!(side.tabs.right() == size.0, full, "{about}");
        }
        let hide = cellix_components::state::window::Hit::SideToggle;
        let x = (size.0 - 6..size.0)
            .find(|x| a.state.window.hit(*x, 0) == Some(hide))
            .unwrap_or_else(|| panic!("no button in the corner: {about}"));
        a.input(Input::Mouse {
            kind: MouseKind::Left,
            x: f32::from(x) + 0.5,
            y: 0.5,
            steps: 1,
            mods: Default::default(),
        });
        settle(&mut core, &mut [&mut a]);
        let layout = a.state.window.layout();
        assert!(layout.side.is_none() && layout.frame == 0, "{about}");
        assert_eq!(
            a.state.window.hit(x, 0),
            Some(hide),
            "the way back: {about}"
        );
    }
}

/// A program starts at the size its pane has in the window that asked for it: a shell told of
/// another as its prompt stands writes the line being typed twice. So for the first, which
/// opens the pane, for one after it, and after the pane was made wider.
#[test]
fn a_program_starts_at_its_panes_size_in_a_state_window() {
    for (size, pixels) in [((170, 44), false), ((120, 40), true), ((100, 30), false)] {
        let (_dir, mut core) = two_files();
        let cell = pixels.then_some((17, 36));
        let mut client = StateClient::attach_with_cell(&mut core, size, 107, cell);
        if pixels {
            client.measure = std::rc::Rc::new(cellix_render::FontMeasure::new(17, 36));
        }
        settle(&mut core, &mut [&mut client]);
        for n in 0..3 {
            if n == 2 {
                client.state.window.side.width = client.state.window.side.width.map(|w| w + 6);
                client.draw();
                settle(&mut core, &mut [&mut client]);
            }
            run(&mut client, Command::NewTerminal);
            core.step(Instant::now());
            let listed = core.app().state_shell().programs;
            assert_eq!(listed.len(), n + 1, "it started");
            let object = listed[n].id;
            let started = session(&core, object).sized();
            settle(&mut core, &mut [&mut client]);
            // The first key has this window size the programs.
            client.typed("x");
            settle(&mut core, &mut [&mut client]);
            let now = session(&core, object).sized();
            assert_eq!(started, now, "program {n} at {size:?}, pixels {pixels}");
        }
    }
}

/// The Agents layout chosen with nothing running keeps the window, its groups waiting, as what
/// the workspace says next comes.
#[test]
fn a_state_windows_agents_layout_stays_with_nothing_running() {
    for width in [80, 190] {
        let (_dir, mut core) = two_files();
        let mut client = StateClient::attach(&mut core, (width, 44));
        settle(&mut core, &mut [&mut client]);
        client.state.window.foot.framed = true;
        run(&mut client, Command::Layout(2));
        settle(&mut core, &mut [&mut client]);
        core.app_mut().say("Something else");
        core.stale_all();
        settle(&mut core, &mut [&mut client]);
        assert!(client.state.window.agents_layout());
        assert!(
            client.state.window.agents_rail() > 0,
            "the header's columns"
        );
        let text = client.grid.text();
        assert!(text.contains("Start session"), "{text}");
        assert!(!text.contains("first line"), "the file's behind it: {text}");
    }
}

/// With the keyboard in an agent, Ctrl+J is its new line and leaves the pane open, as on frames;
/// the keys that size the words and show a numbered tab are the window's, and none is typed.
#[test]
fn a_state_windows_agent_has_ctrl_j_and_the_window_its_own_keys() {
    let (_dir, mut core) = core_with(&[("notes.txt", "one\ntwo\n")]);
    // `cat -e` marks a new line with a dollar sign.
    core.app_mut().start_stand_in(
        "Claude Code",
        "stty raw -echo; printf 'ready'; exec cat -ve",
    );
    core.app_mut().start_stand_in("Other", "exec cat");
    let mut a =
        StateClient::attach_with_cell(&mut core, (150, 40), cellix_wire::MINOR, Some((10, 28)));
    a.measure = std::rc::Rc::new(cellix_render::FontMeasure::new(10, 28).with_type_row(20));
    settle(&mut core, &mut [&mut a]);
    a.press_tab("Claude Code");
    settle_until(&mut core, &mut [&mut a], |c| {
        c[0].grid.text().contains("ready")
    });
    assert!(a.state.window.side.focused, "the agent has the keyboard");
    a.typed("alpha");
    a.key(Key::Char('j'), true);
    a.typed("omega");
    settle_until(&mut core, &mut [&mut a], |c| {
        c[0].grid.text().contains("omega")
    });
    assert!(a.grid.text().contains("alpha$"), "{}", a.grid.text());
    assert!(a.state.window.side.open && a.state.window.side.focused);

    let id = a.state.window.side.active.unwrap();
    let columns = |core: &Core| core.app().state_session(id).unwrap().program_head().columns;
    let was = columns(&core);
    a.key(Key::Char('='), true);
    settle_until(&mut core, &mut [&mut a], |_| true);
    a.draw();
    settle(&mut core, &mut [&mut a]);
    assert!(columns(&core) < was, "its words are larger, so fewer fit");
    // The pane's tabs, while it has the keyboard, and a number past them does nothing.
    let front = |a: &StateClient| {
        let programs = &a.state.replica.shell.programs;
        let at = (programs.iter()).position(|p| Some(p.id) == a.state.window.side.active);
        at.expect("a program in front")
    };
    for (key, at) in [(2, 1), (5, 1), (1, 0), (9, 1), (1, 0)] {
        a.key(Key::Number(key), true);
        settle(&mut core, &mut [&mut a]);
        assert_eq!(front(&a), at, "Ctrl+{key}");
    }
    let text = a.grid.text();
    assert!(!text.contains("^]") && !text.contains("omega1"), "{text}");
}

/// A selection dragged past the bottom of the text and held there scrolls it and takes on what
/// comes up, in code, on a page and in a program's output, and stops when it's let go.
#[test]
fn a_state_windows_held_drag_scrolls_what_its_selecting() {
    let lines = (1..200).map(|n| format!("line {n}\n")).collect::<String>();
    let page = (1..120)
        .map(|n| format!("Words {n} here.\n\n"))
        .collect::<String>();
    let (_dir, mut core) = core_with(&[("a.txt", &lines), ("b.md", &page)]);
    let script = "i=1; while [ $i -lt 200 ]; do echo out $i; i=$((i+1)); done; exec cat";
    core.app_mut().start_stand_in("Build", script);
    let mut a = StateClient::attach(&mut core, (150, 40));
    settle(&mut core, &mut [&mut a]);
    let mouse = |a: &mut StateClient, kind, (x, y): (u16, u16)| {
        a.input(Input::Mouse {
            kind,
            steps: 1,
            x: f32::from(x) + 0.5,
            y: f32::from(y) + 0.5,
            mods: Mods::default(),
        });
    };
    let find = |a: &StateClient, words: &str| {
        (0..a.grid.height())
            .find_map(|y| {
                let row = a.grid.row_text(y);
                let at = row.find(words)?;
                Some((row[..at].chars().count() as u16, y))
            })
            .unwrap_or_else(|| panic!("no {words} in {}", a.grid.text()))
    };
    for (tab, first, later) in [
        ("a.txt", "line 3", "line 60"),
        ("b.md", "Words 2", "Words 40"),
    ] {
        a.press_tab(tab);
        settle_until(&mut core, &mut [&mut a], |c| {
            c[0].grid.text().contains(first)
        });
        let from = find(&a, first);
        mouse(&mut a, MouseKind::Left, from);
        // On the bar at the foot, which is no part of the text.
        mouse(&mut a, MouseKind::Drag, (from.0 + 4, 39));
        settle_until(&mut core, &mut [&mut a], |c| {
            c[0].grid.text().contains(later)
        });
        mouse(&mut a, MouseKind::Up, (from.0 + 4, 39));
        assert!(
            a.state
                .wake()
                .is_none_or(|at| at > std::time::Instant::now())
        );
        settle(&mut core, &mut [&mut a]);
        let (from, to) = a.state.window.panes[0].selection().expect("selected");
        assert!(to.0 > from.0 + 40, "{tab}: {from:?} to {to:?}");
    }

    a.press_tab("Build");
    settle_until(&mut core, &mut [&mut a], |c| {
        c[0].grid.text().contains("out 199")
    });
    let from = find(&a, "out 190");
    mouse(&mut a, MouseKind::Left, from);
    // Over the tabs, above its output.
    mouse(&mut a, MouseKind::Drag, (from.0 + 2, 0));
    settle_until(&mut core, &mut [&mut a], |c| {
        c[0].grid.text().contains("out 100")
    });
    mouse(&mut a, MouseKind::Up, (from.0 + 2, 0));
    // Every line of it, though most were never on the screen together.
    settle_until(&mut core, &mut [&mut a], |c| !c[0].copied.is_empty());
    let copied = a.copied.last().unwrap();
    assert!(copied.lines().count() > 80, "{copied}");
    assert!(copied.contains("out 110\nout 111\n"), "{copied}");
    assert!(copied.contains("out 188\nout 189\n"), "{copied}");
}
