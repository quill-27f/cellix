//! The Problems list in a state window (#517).
use super::state_harness::*;
use super::*;
use cellix_lang::lsp::Diagnostic;

fn found(line: usize, severity: u64, message: &str) -> Diagnostic {
    Diagnostic {
        line,
        column: 0,
        message: message.into(),
        severity,
    }
}

fn mouse(kind: MouseKind, x: f32, y: f32) -> Input {
    Input::Mouse {
        kind,
        x,
        y,
        steps: 1,
        mods: Default::default(),
    }
}

fn place(grid: &Grid, words: &str) -> (f32, f32) {
    (0..grid.height())
        .find_map(|y| {
            let row = grid.row_text(y);
            let at = row.find(words)?;
            Some((row[..at].chars().count() as f32 + 0.5, f32::from(y) + 0.5))
        })
        .unwrap_or_else(|| panic!("no {words}:\n{}", grid.text()))
}

/// Two files with problems, one of them open.
fn broken() -> (tempfile::TempDir, Core) {
    let (dir, mut core) = core_with(&[("notes.txt", "one\ntwo\nthree\nfour\n")]);
    let root = core.root.clone();
    std::fs::write(root.join("other.txt"), "a\nb\nc\n").unwrap();
    let app = core.app_mut();
    let long = "Something broke here, and it goes on for longer than the row has room for";
    app.put_diagnostics(
        root.join("notes.txt"),
        vec![found(2, 2, "Unused word"), found(1, 1, long)],
    );
    app.put_diagnostics(root.join("other.txt"), vec![found(2, 1, "Missing end")]);
    (dir, core)
}

/// What the side pane shows under its tabs.
fn pane(grid: &Grid) -> Vec<String> {
    let at = place(grid, "Problems").0 as usize - 2;
    let row = |y| grid.row_text(y).chars().skip(at).collect::<String>();
    (1..grid.height() - 1).map(row).collect()
}

/// The count at the foot opens the list frames have, and a row goes to its place in a file
/// that wasn't open.
#[test]
fn the_problems_list_is_the_same_on_both_routes_and_a_row_goes_there() {
    let (_dir, mut core) = broken();
    let mut state = StateClient::attach(&mut core, (150, 44));
    settle(&mut core, &mut [&mut state]);
    state.state.window.foot.framed = true;
    state.draw();
    let mut frame = FrameClient::attach(&mut core, (150, 44));
    frame.settle(&mut core);
    let spot = |grid: &Grid| {
        let foot = grid.row_text(43);
        let at = foot.find('⊗').expect("the count of errors");
        (foot[..at].chars().count() as f32 + 0.5, 43.5)
    };
    let (x, y) = spot(&state.grid);
    state.input(mouse(MouseKind::Left, x, y));
    settle(&mut core, &mut [&mut state]);
    let (x, y) = spot(frame.mirror.grid());
    frame.send(&mut core, mouse(MouseKind::Left, x, y));
    state.draw();
    assert!(
        state.grid.text().contains("Missing end"),
        "{}",
        state.grid.text()
    );
    assert_eq!(pane(&state.grid), pane(frame.mirror.grid()));
    // Pointed at, a row offers Ask Agent and shows its whole message.
    let (x, y) = place(&state.grid, "Something broke");
    state.input(mouse(MouseKind::Move, x, y));
    state.draw();
    frame.send(&mut core, mouse(MouseKind::Move, x, y));
    // A frame window is drawn a pointer's move at the frame pace, not at once.
    core.step(Instant::now() + FRAME_GAP);
    frame.take();
    let text = state.grid.text();
    assert!(
        text.contains("Ask Agent") && text.contains("notes.txt:2"),
        "{text}"
    );
    assert_eq!(pane(&state.grid), pane(frame.mirror.grid()));

    let (x, y) = place(&state.grid, "Missing end");
    state.input(mouse(MouseKind::Left, x, y));
    settle(&mut core, &mut [&mut state]);
    state.draw();
    assert_eq!(state.label_of_active().as_deref(), Some("other.txt"));
    assert!(
        state.grid.row_text(43).contains("Ln 3"),
        "{}",
        state.grid.row_text(43)
    );
    // One found since shows without asking again, and Esc in the list closes it.
    let path = core.root.join("notes.txt");
    core.app_mut()
        .put_diagnostics(path, vec![found(0, 1, "Found later")]);
    // As the poll that takes a language server's words has the windows told.
    core.stale_all();
    settle_until(&mut core, &mut [&mut state], |c| {
        c[0].grid.text().contains("Found later")
    });
    assert!(
        state.grid.text().contains("Found later"),
        "{}",
        state.grid.text()
    );
}

/// Ask Agent starts a comment that asks about the problem, with the code round it.
#[test]
fn ask_agent_on_a_problem_writes_a_comment_that_asks_in_a_state_window() {
    let (_dir, mut core) = broken();
    let mut a = StateClient::attach(&mut core, (150, 44));
    settle(&mut core, &mut [&mut a]);
    let out = a.state.window.toggle_problems(&a.state.replica);
    a.out(out);
    settle(&mut core, &mut [&mut a]);
    a.draw();
    let (x, y) = place(&a.grid, "Something broke");
    a.input(mouse(MouseKind::Move, x, y));
    a.draw();
    let (x, y) = place(&a.grid, "Ask Agent");
    a.input(mouse(MouseKind::Left, x + 2.0, y));
    settle(&mut core, &mut [&mut a]);
    a.draw();
    a.typed("why is this");
    a.key(Key::Enter, false);
    settle(&mut core, &mut [&mut a]);
    let shown = a.state.replica.comments.as_ref().expect("comments");
    let thread = &shown.threads.last().expect("a comment").thread;
    assert_eq!((thread.file.as_str(), thread.line), ("notes.txt", 2));
    assert_eq!(thread.text, "why is this");
    assert!(thread.selection.contains("three"), "{:?}", thread.selection);
    let about = format!("{:?}", thread.about);
    assert!(about.contains("Something broke here"), "{about}");
}

/// A problem fixed since it was shown opens nothing, and one of the same place isn't it.
#[test]
fn a_problem_gone_since_it_was_shown_opens_nothing_else() {
    use cellix_wire::problems::{Item, Press};
    let (_dir, mut core) = broken();
    let press = |line, message: &str| Press::Open {
        file: "other.txt".into(),
        item: Item {
            error: true,
            line,
            message: message.into(),
        },
    };
    let app = core.app_mut();
    assert!(app.state_problem_press(press(2, "Another")).is_err());
    assert!(app.state_problem_press(press(1, "Missing end")).is_err());
    assert!(app.state_problem_press(press(2, "Missing end")).is_ok());
}

/// The status row says what the problem on the caret's line is, until the caret leaves it.
#[test]
fn a_state_windows_status_row_says_the_problem_on_its_line() {
    let (dir, mut core) = core_with(&[("a.txt", "one\ntwo\nthree\n")]);
    let path = dir.path().canonicalize().unwrap().join("a.txt");
    let mut a = StateClient::attach(&mut core, (120, 30));
    let found = vec![found(1, 1, "Undefined word"), found(1, 2, "Another")];
    core.app_mut().put_diagnostics(path.clone(), found);
    core.stale_all();
    settle_until(&mut core, &mut [&mut a], |c| {
        c[0].state.replica.shell.problems == (1, 1)
    });
    a.draw();
    let says = |a: &StateClient| a.grid.row_text(29).contains("Undefined word");
    assert!(!says(&a), "{}", a.grid.text());
    a.key(Key::Down, false);
    a.draw();
    assert!(says(&a), "{}", a.grid.text());
    a.key(Key::Down, false);
    a.draw();
    assert!(!says(&a), "{}", a.grid.text());
    a.key(Key::Up, false);
    a.draw();
    assert!(says(&a), "{}", a.grid.text());
    core.app_mut().put_diagnostics(path, Vec::new());
    core.stale_all();
    settle_until(&mut core, &mut [&mut a], |c| {
        c[0].state.replica.shell.problems == (0, 0)
    });
    a.draw();
    assert!(!says(&a), "{}", a.grid.text());
}
