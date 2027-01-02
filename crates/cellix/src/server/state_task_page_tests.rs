//! The Task page in a window drawn from data: the page frames draw, stepped through here and
//! acted on there.
use super::state_harness::*;
use super::*;
use cellix_input::Command;
use cellix_render::Grid;
use cellix_review::tasks::{self, Event};

fn prompt(at: u64, session: &str, text: &str, commit: Option<String>) -> Event {
    Event::Prompt {
        at,
        session: session.into(),
        agent: "Claude Code".into(),
        text: text.into(),
        commit,
        threads: 0,
        attempt: None,
    }
}

fn turn(root: &Path, label: &str) -> Option<String> {
    cellix_review::checkpoint(root, label).map(|turn| turn.commit)
}

/// A folder in git where an agent wrote in two turns, with a test run in the first, and
/// another session has a task of its own.
fn worked() -> (tempfile::TempDir, Core) {
    use super::state_review_tests::git;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    std::fs::write(root.join("notes.txt"), "one\ntwo\nthree\n").unwrap();
    git(&root, &["init", "-q", "-b", "main"]);
    git(&root, &["add", "."]);
    let who = ["-c", "user.name=t", "-c", "user.email=t@t"];
    git(&root, &[&who[..], &["commit", "-qm", "one"]].concat());
    let mut app = crate::app::App::new(root.clone(), (150, 44));
    app.open(&root.join("notes.txt")).unwrap();
    app.handle(cellix_input::Event::Tick);
    let core = Core::new(app, None);
    let first = turn(&root, "first");
    std::fs::write(root.join("notes.txt"), "one\ntwo\nthree\nfour\n").unwrap();
    let second = turn(&root, "second");
    let start = tasks::now() - 100_000;
    for event in [
        prompt(start - 50_000, "s2", "Tidy the docs", None),
        prompt(start, "s1", "Add a refund route", first),
        Event::Test {
            at: start + 10,
            session: "s1".into(),
            command: "cargo test refund".into(),
            passed: true,
            output: "1 passed; 0 failed".into(),
        },
        prompt(start + 20_000, "s1", "Now keep the old name", second),
    ] {
        tasks::record(&root, &event).unwrap();
    }
    (dir, core)
}

/// Runs a command as its row in the palette does.
fn run(client: &mut StateClient, command: Command) {
    let out = client
        .state
        .window
        .command(
            &mut client.state.replica,
            command,
            &cellix_render::CellMeasure,
        )
        .expect("a command this window has");
    client.out(out);
}

fn open(core: &mut Core, client: &mut StateClient) {
    run(client, Command::ShowAgentTask);
    settle_until(core, &mut [client], |c| {
        c[0].grid.text().contains("Turn 2") && !c[0].grid.text().contains("Reading")
    });
}

fn place(grid: &Grid, words: &str) -> (f32, f32) {
    let rows = grid.area().h;
    (0..rows)
        .find_map(|y| {
            let row = grid.row_text(y);
            let at = row.find(words)?;
            let middle = words.chars().count() as f32 - 1.0;
            Some((
                row[..at].chars().count() as f32 + middle + 0.5,
                f32::from(y) + 0.5,
            ))
        })
        .unwrap_or_else(|| panic!("no {words:?} on screen:\n{}", grid.text()))
}

fn press(client: &mut StateClient, words: &str) {
    client.draw();
    let (x, y) = place(&client.grid, words);
    client.input(Input::Mouse {
        kind: MouseKind::Left,
        x,
        y,
        steps: 1,
        mods: Default::default(),
    });
}

/// The page says the same as a frame window's, and stands in a tab after the files'.
#[test]
fn the_task_page_is_the_same_on_both_routes() {
    let (_dir, mut core) = worked();
    let mut state = StateClient::attach(&mut core, (150, 44));
    settle(&mut core, &mut [&mut state]);
    state.state.window.foot.framed = true;
    open(&mut core, &mut state);
    let mut frame = FrameClient::attach(&mut core, (150, 44));
    frame.settle(&mut core);
    frame.key(&mut core, Key::Char('p'), true);
    frame.typed(&mut core, ">Show Agent Task");
    frame.key(&mut core, Key::Enter, false);
    let deadline = Instant::now() + Duration::from_secs(20);
    while !frame.mirror.grid().text().contains("cargo test refund")
        && !frame.mirror.grid().text().contains("Now keep the old name")
        || frame.mirror.grid().text().contains("…  ")
    {
        assert!(Instant::now() < deadline, "{}", frame.mirror.grid().text());
        frame.settle(&mut core);
    }
    frame.settle(&mut core);
    state.draw();
    let page = |grid: &Grid| -> Vec<String> {
        (0..42)
            .map(|y| grid.row_text(y).chars().skip(37).collect::<String>())
            .map(|row| row.trim_end().to_string())
            .collect()
    };
    let (drawn, framed) = (page(&state.grid), page(frame.mirror.grid()));
    assert!(drawn[0].contains("Task · Add a refund"), "{}", drawn[0]);
    assert_eq!(drawn[1..], framed[1..], "\n{}", state.grid.text());
}

/// Stepping through the task asks the workspace for nothing, Esc goes back to the file and the
/// tab stays, and Close Tab closes it.
#[test]
fn a_state_window_steps_through_a_task_by_itself() {
    let (_dir, mut core) = worked();
    let mut a = StateClient::attach(&mut core, (150, 44));
    settle(&mut core, &mut [&mut a]);
    open(&mut core, &mut a);
    a.key(Key::Up, false);
    a.draw();
    let text = a.grid.text();
    assert!(
        text.contains("Turn 1") && text.contains("cargo test refund"),
        "{text}"
    );
    // Typing mustn't reach the file behind.
    a.typed("zz");
    settle(&mut core, &mut [&mut a]);
    a.key(Key::Esc, false);
    a.draw();
    let text = a.grid.text();
    assert!(text.contains("Task · Add a refund"), "{text}");
    assert!(!text.contains("cargo test refund"), "{text}");
    assert!(!text.contains("zz"), "{text}");
    press(&mut a, "Task · Add a refund");
    a.draw();
    assert!(
        a.grid.text().contains("cargo test refund"),
        "{}",
        a.grid.text()
    );
    a.key(Key::Char('w'), true);
    settle(&mut core, &mut [&mut a]);
    a.draw();
    assert!(!a.grid.text().contains("Task ·"), "{}", a.grid.text());
}

/// What the page's buttons do reaches the workspace for the step that was drawn: a test's
/// output opens, a turn opens in Review, and Undo Turn asks, then puts the turn's files back.
#[test]
fn a_state_windows_task_page_reviews_and_undoes_the_turn_shown() {
    let (_dir, mut core) = worked();
    let path = core.root.join("notes.txt");
    std::fs::write(core.root.join("later.txt"), "after\n").unwrap();
    let mut a = StateClient::attach(&mut core, (150, 44));
    settle(&mut core, &mut [&mut a]);
    open(&mut core, &mut a);
    a.key(Key::Up, false);
    press(&mut a, "cargo test refund");
    settle_until(&mut core, &mut [&mut a], |c| {
        c[0].grid.text().contains("1 passed; 0 failed")
    });
    press(&mut a, "Task · Add a refund");
    press(&mut a, "Review Turn");
    settle_until(&mut core, &mut [&mut a], |c| {
        c[0].state.window.over() == Some(cellix_components::state::window::Over::Review)
    });
    run(&mut a, Command::CloseTab);
    settle(&mut core, &mut [&mut a]);
    press(&mut a, "Undo Turn");
    settle_until(&mut core, &mut [&mut a], |c| {
        c[0].grid.text().contains("Undo turn 1?")
    });
    assert!(
        a.grid.text().contains("the file it changed"),
        "{}",
        a.grid.text()
    );
    // The question stands a moment before what throws work away answers.
    settle(&mut core, &mut [&mut a]);
    press(&mut a, "[Undo]");
    settle_until(&mut core, &mut [&mut a], |_| {
        std::fs::read_to_string(&path).unwrap() == "one\ntwo\nthree\n"
    });
    assert!(
        core.root.join("later.txt").exists(),
        "what came after stays"
    );
}

/// A plan's words come once its version is chosen, and one without a checkpoint says why it
/// can't be reviewed.
#[test]
fn a_state_windows_task_page_shows_a_plans_words() {
    let (_dir, mut core) = worked();
    let folder = core.root.join("plans");
    std::fs::create_dir(&folder).unwrap();
    let file = folder.join("Plan.md");
    std::fs::write(&file, "# Refunds\n\nKeep the old name as an alias.\n").unwrap();
    let plan = Event::Plan {
        at: tasks::now() - 110_000,
        session: "s1".into(),
        agent: "Claude Code".into(),
        file: file.display().to_string(),
    };
    tasks::record(&core.root, &plan).unwrap();
    let mut a = StateClient::attach(&mut core, (150, 44));
    settle(&mut core, &mut [&mut a]);
    run(&mut a, Command::ShowAgentTask);
    settle_until(&mut core, &mut [&mut a], |c| {
        (c[0].grid.text()).contains("Keep the old name as an alias.")
    });
    press(&mut a, "Open Plan");
    settle(&mut core, &mut [&mut a]);
    assert_eq!(a.label_of_active().as_deref(), Some("Plan.md"));
}

/// Another task is a pick away, and one renamed here has its new name.
#[test]
fn a_state_window_switches_and_renames_tasks() {
    let (_dir, mut core) = worked();
    let mut a = StateClient::attach(&mut core, (150, 44));
    settle(&mut core, &mut [&mut a]);
    open(&mut core, &mut a);
    press(&mut a, "route ▾");
    press(&mut a, "Tidy the docs");
    settle_until(&mut core, &mut [&mut a], |c| {
        c[0].grid.text().contains("Task · Tidy the docs")
    });
    press(&mut a, "docs ▾");
    press(&mut a, "Rename This Task…");
    a.key(Key::Char('a'), true);
    a.typed("Docs, tidied");
    a.key(Key::Enter, false);
    settle_until(&mut core, &mut [&mut a], |c| {
        c[0].grid.text().contains("Task · Docs, tidied")
    });
}

/// Undo Agent Turn from the palette asks the question frames ask, with no page open (#520).
#[test]
fn a_state_window_undoes_the_last_turn_from_the_palette() {
    let (_dir, mut core) = worked();
    let mut a = StateClient::attach(&mut core, (150, 44));
    settle(&mut core, &mut [&mut a]);
    a.key(Key::Char('p'), true);
    a.typed(">Undo Agent Turn");
    a.draw();
    assert!(
        a.grid.text().contains("Undo Agent Turn"),
        "{}",
        a.grid.text()
    );
    a.key(Key::Enter, false);
    settle_until(&mut core, &mut [&mut a], |c| {
        let text = c[0].grid.text();
        text.contains("Undo back to") && text.contains("Undo Turn")
    });
}

/// A task is a tab on the files' row, so in a narrow window the button for the side pane stays
/// at its end, as on frames.
#[test]
fn the_panel_button_stays_over_a_task_in_a_narrow_window() {
    let (_dir, mut core) = worked();
    let mut a = StateClient::attach(&mut core, (72, 40));
    settle(&mut core, &mut [&mut a]);
    run(&mut a, Command::ShowAgentTask);
    settle_until(&mut core, &mut [&mut a], |c| {
        c[0].grid.text().contains("Turn 2") && !c[0].grid.text().contains("Reading")
    });
    let mark = |a: &StateClient| a.state.window.side.open;
    let before = mark(&a);
    for kind in [MouseKind::Left, MouseKind::Up] {
        a.input(Input::Mouse {
            kind,
            x: 69.5,
            y: 0.5,
            steps: 1,
            mods: Default::default(),
        });
    }
    settle(&mut core, &mut [&mut a]);
    assert_ne!(mark(&a), before, "{}", a.grid.text());
}

/// Find over an agent's task looks through the task's words, as on frames, and never the file
/// behind it.
#[test]
fn find_in_a_state_window_looks_through_the_task_page() {
    let (_dir, mut core) = worked();
    let mut a = StateClient::attach(&mut core, (150, 44));
    settle(&mut core, &mut [&mut a]);
    open(&mut core, &mut a);
    a.key(Key::Char('f'), true);
    a.typed("refund");
    settle(&mut core, &mut [&mut a]);
    let text = a.grid.text();
    assert!(text.contains("1 of "), "{text}");
    assert!(text.contains("Add a refund route"), "{text}");
    a.key(Key::Esc, false);
    settle(&mut core, &mut [&mut a]);
    assert!(!a.grid.text().contains("1 of "), "{}", a.grid.text());
}
