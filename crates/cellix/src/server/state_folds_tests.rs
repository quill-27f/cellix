//! Code folded in a state window: each pane's own, over regions the server finds.
use super::Core;
use super::state_harness::*;
use super::state_tests::code_cells;
use cellix_input::Command;
use cellix_render::Grid;
use cellix_wire::state::{FOLDS_SINCE, ObjectId};
use cellix_wire::{Input, Mods, MouseKind};

const NESTED: &str = "struct A;\n\nimpl A {\n    fn one() {\n        first();\n        second();\n    }\n\n    fn two() {}\n}\n\nfn after() {}\n";

/// `code.rs` open with no language server, whose regions would come when they came.
fn code(text: &str) -> (tempfile::TempDir, Core) {
    let dir = tempfile::tempdir().unwrap();
    let root = dunce::canonicalize(dir.path()).unwrap();
    std::fs::create_dir(root.join(".cellix")).unwrap();
    let settings = r#"{"language_servers": {"Rust": ["cellix-no-such-server"]}}"#;
    std::fs::write(root.join(".cellix/settings.json"), settings).unwrap();
    std::fs::write(root.join("code.rs"), text).unwrap();
    std::fs::write(root.join("n.md"), "# T\n\n- a\n  - b\n").unwrap();
    let mut app = crate::app::App::new(root.clone(), (100, 30));
    app.open(&root.join("code.rs")).unwrap();
    (dir, Core::new(app, None))
}

fn bracket(client: &mut StateClient, key: char) {
    client.input(Input::Key {
        key: Key::Char(key),
        mods: Mods {
            ctrl: true,
            shift: true,
            ..Default::default()
        },
        repeat: false,
    });
}

fn mouse(client: &mut StateClient, kind: MouseKind, (x, y): (u16, u16)) {
    client.input(Input::Mouse {
        kind,
        x: f32::from(x) + 0.5,
        y: f32::from(y) + 0.5,
        mods: Mods::default(),
        steps: 1,
    });
}

fn command(client: &mut StateClient, command: Command) {
    let state = &mut client.state;
    let out = (state.window).command(&mut state.replica, command, &cellix_render::CellMeasure);
    client.out(out.expect("a way to run it"));
    client.draw();
}

fn shows(client: &StateClient, words: &str) -> bool {
    client.grid.text().contains(words)
}

fn caret(client: &StateClient) -> (u32, usize) {
    let window = &client.state.window;
    window.panes[window.focus].view().caret
}

fn file(client: &StateClient) -> ObjectId {
    client.state.replica.shell.tabs[0].id
}

#[test]
fn a_state_window_folds_code_by_key_and_by_press() {
    let (_dir, mut core) = code(NESTED);
    let mut a = StateClient::attach(&mut core, (100, 30));
    let mut b = StateClient::attach(&mut core, (100, 30));
    settle(&mut core, &mut [&mut a, &mut b]);
    for _ in 0..3 {
        a.key(Key::Down, false);
    }
    bracket(&mut a, '[');
    settle(&mut core, &mut [&mut a, &mut b]);
    let (x, y) = code_cells(&a.grid, "fn one() {");
    let row = a.grid.row_text(y);
    assert!(row.contains("fn one() { ⋯ }"), "{row:?}");
    assert!(row.contains('›'), "a fold keeps its chevron: {row:?}");
    assert!(!shows(&a, "first();") && shows(&a, "fn two"));
    assert!(shows(&b, "first();"), "the other window's stays open");
    // The bracket it took in keeps its pair's colour.
    let brace = x + "fn one() { ⋯ ".chars().count() as u16;
    let paired = code_cells(&a.grid, "fn two() {}").0 + "fn two() {".len() as u16;
    let two = code_cells(&a.grid, "fn two() {}").1;
    assert_eq!(
        a.grid.cell(brace, y).style.fg,
        a.grid.cell(paired, two).style.fg
    );

    // Down and Up step over it.
    a.key(Key::Down, false);
    assert_eq!(caret(&a).0, 7);
    bracket(&mut a, ']');
    assert!(!shows(&a, "first();"), "line 8 is in no fold of its own");
    a.key(Key::Up, false);
    assert_eq!(caret(&a).0, 3);
    bracket(&mut a, ']');
    assert!(shows(&a, "first();"));

    // The chevrons come up beside the code, and one folds and opens.
    let (x, y) = code_cells(&a.grid, "impl A {");
    assert!(!a.grid.row_text(y).contains('⌄'), "none at rest");
    mouse(&mut a, MouseKind::Move, (x - 3, y));
    assert!(a.grid.row_text(y).contains('⌄'), "{}", a.grid.row_text(y));
    let pointer = a.state.window.pointer(&a.state.replica);
    assert_eq!(pointer, cellix_wire::Pointer::Pointer);
    mouse(&mut a, MouseKind::Left, (x - 3, y));
    mouse(&mut a, MouseKind::Up, (x - 3, y));
    assert!(shows(&a, "impl A { ⋯ }") && !shows(&a, "fn one"));
    assert_eq!(caret(&a), (2, "impl A {".len()), "out of what's folded");
    // So does the chip.
    let chip = x + "impl A { ".len() as u16;
    mouse(&mut a, MouseKind::Left, (chip, y));
    mouse(&mut a, MouseKind::Up, (chip, y));
    assert!(shows(&a, "fn one() {"));
}

#[test]
fn a_state_windows_folds_follow_their_lines_and_open_for_the_caret() {
    let (_dir, mut core) = code(NESTED);
    let mut a = StateClient::attach(&mut core, (100, 30));
    let mut b = StateClient::attach(&mut core, (100, 30));
    settle(&mut core, &mut [&mut a, &mut b]);
    command(&mut a, Command::FoldAll);
    assert!(shows(&a, "impl A { ⋯ }") && !shows(&a, "fn one"));
    command(&mut a, Command::UnfoldAll);
    assert!(shows(&a, "first();"));
    for _ in 0..3 {
        a.key(Key::Down, false);
    }
    bracket(&mut a, '[');
    a.key(Key::Up, false);
    a.key(Key::Up, false);
    a.key(Key::Up, false);
    // Shown before the server has it, and once it has.
    a.key(Key::Enter, false);
    a.draw();
    assert!(shows(&a, "fn one() { ⋯ }"), "{}", a.grid.text());
    settle(&mut core, &mut [&mut a, &mut b]);
    assert!(shows(&a, "fn one() { ⋯ }") && !shows(&a, "first();"));
    // Another window's lines move it too, and a word typed inside leaves it folded.
    b.key(Key::Enter, false);
    settle(&mut core, &mut [&mut a, &mut b]);
    press_word(&mut b, "first();");
    b.typed("word");
    settle(&mut core, &mut [&mut a, &mut b]);
    assert!(buffer_text(&core, "code.rs").contains("word"));
    assert!(shows(&a, "fn one() { ⋯ }"), "{}", a.grid.text());

    // Find goes inside: it opens.
    a.key(Key::Char('f'), true);
    a.typed("second");
    a.key(Key::Enter, false);
    settle(&mut core, &mut [&mut a, &mut b]);
    assert!(shows(&a, "second();"), "{}", a.grid.text());
}

#[test]
fn a_state_window_folds_wrapped_code_and_asks_only_for_what_shows() {
    let body: String = (0..3000)
        .map(|n| format!("    step({n}); // {}\n", "words that wrap ".repeat(5)))
        .collect();
    let text = format!("fn long() {{\n{body}}}\nfn next() {{\n    last();\n}}\n");
    let (_dir, mut core) = code(&text);
    let mut a = StateClient::attach(&mut core, (80, 24));
    settle(&mut core, &mut [&mut a]);
    for wrapped in [false, true] {
        if wrapped {
            super::state_wrap_tests::toggle(&mut a);
            settle(&mut core, &mut [&mut a]);
        }
        bracket(&mut a, '[');
        settle(&mut core, &mut [&mut a]);
        assert!(shows(&a, "fn long() { ⋯ }"), "{}", a.grid.text());
        assert!(shows(&a, "last();"), "{}", a.grid.text());
        let doc = a.state.replica.doc(file(&a)).unwrap();
        assert!(doc.line(1500).is_none(), "nothing asked for inside it");
        assert!(doc.line(3001).is_some(), "but its closing bracket");
        // All of it is in view, so a wheel moves nothing.
        mouse(&mut a, MouseKind::ScrollDown, (40, 10));
        assert!(shows(&a, "fn long() { ⋯ }"));
        // A press below lands on the line that's there.
        press_word(&mut a, "last();");
        assert_eq!(caret(&a).0, 3003, "wrapped: {wrapped}");
        a.key(Key::Up, false);
        a.key(Key::Up, false);
        assert_eq!(caret(&a).0, 0);
        bracket(&mut a, ']');
        settle(&mut core, &mut [&mut a]);
        assert!(shows(&a, "step(1);"), "{}", a.grid.text());
    }
    assert_eq!(buffer_text(&core, "code.rs"), text);
}

#[test]
fn a_page_and_an_older_server_fold_nothing() {
    let (_dir, mut core) = code(NESTED);
    for name in ["n.md", "code.rs"] {
        let path = core.app().workspace.root().join(name);
        core.app_mut().open(&path).unwrap();
    }
    let mut old = StateClient::attach_at(&mut core, (100, 30), FOLDS_SINCE - 1);
    settle(&mut core, &mut [&mut old]);
    command(&mut old, Command::FoldAll);
    assert!(shows(&old, "first();"));
    let mut a = StateClient::attach(&mut core, (100, 30));
    settle(&mut core, &mut [&mut a]);
    a.press_tab("n.md");
    settle(&mut core, &mut [&mut a]);
    command(&mut a, Command::FoldAll);
    assert_eq!(
        a.state.window.said.as_deref(),
        Some("Nothing folds here"),
        "{}",
        a.grid.text()
    );
}

/// Every row of the code, and how each of its cells looks, as the frame editor draws it.
#[test]
fn a_state_window_pins_the_scopes_headers_as_the_editor_does() {
    let text = crate::app::view_tests::SCHEDULER;
    let (dir, mut core) = code(text);
    let mut a = StateClient::attach(&mut core, (120, 24));
    settle(&mut core, &mut [&mut a]);
    let mut app = crate::app::App::new(dir.path().to_path_buf(), (120, 24));
    app.open(&dir.path().join("code.rs")).unwrap();
    // The editor's colours come from a thread of its own.
    let mut frame = Grid::new(120, 24, app.theme().text);
    let coloured = |grid: &Grid| {
        let (x, y) = code_cells(grid, "//! Runs");
        grid.cell(x, y).style.fg != app.theme().text.fg
    };
    for _ in 0..500 {
        app.draw(&mut frame);
        if coloured(&frame) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    settle_until(&mut core, &mut [&mut a], |c| coloured(&c[0].grid));
    let area = crate::app::view_tests::code_from(&mut app, 0);
    assert_eq!(a.state.window.panes[0].area(), area, "the same room");
    let looks = |grid: &Grid| {
        (area.y..area.bottom())
            .map(|y| {
                // The window keeps one more column clear beside the scrollbar.
                (area.x..area.right() - 2)
                    .map(|x| {
                        let cell = grid.cell(x, y);
                        let style = cell.style;
                        (cell.symbol.to_string(), style.fg, style.bg, style.underline)
                    })
                    .collect::<Vec<_>>()
            })
            .collect::<Vec<_>>()
    };
    let most = (text.lines().count() as u32 + 1).saturating_sub(u32::from(area.h));
    let mut pinned = 0;
    for wrapped in [false, true] {
        if wrapped {
            app.run(Command::ToggleWordWrap);
            super::state_wrap_tests::toggle(&mut a);
            settle(&mut core, &mut [&mut a]);
        }
        for top in 0..=most {
            crate::app::view_tests::code_from(&mut app, top as usize);
            app.draw(&mut frame);
            let lines = text.lines().count() as u32 + 1;
            a.state.window.panes[0].scroll_to(lines, top);
            // What the view lacks is asked for with the next input.
            mouse(&mut a, MouseKind::Move, (60, 0));
            settle(&mut core, &mut [&mut a]);
            a.draw();
            let (ours, theirs) = (looks(&a.grid), looks(&frame));
            for (row, (ours, theirs)) in ours.iter().zip(&theirs).enumerate() {
                let words = |cells: &[(String, _, _, _)]| -> String {
                    cells.iter().map(|c| c.0.as_str()).collect()
                };
                assert_eq!(
                    words(ours),
                    words(theirs),
                    "row {row} from {top}, {wrapped}"
                );
                assert!(ours == theirs, "row {row} from {top}: {}", words(ours));
            }
            pinned += a.state.window.panes[0].pins().len();
        }
    }
    assert!(pinned > 20, "headers were pinned");
}

#[test]
fn a_pinned_header_takes_a_press_and_keeps_clear_of_the_caret() {
    let text = crate::app::view_tests::SCHEDULER;
    let (_dir, mut core) = code(text);
    let mut a = StateClient::attach(&mut core, (120, 24));
    settle(&mut core, &mut [&mut a]);
    let go = |a: &mut StateClient, core: &mut Core, line: &str| {
        command(a, Command::GoToLine);
        a.typed(line);
        a.key(Key::Enter, false);
        settle(core, &mut [a]);
    };
    // Come to from below, a line stands under its headers, not behind them.
    go(&mut a, &mut core, "46");
    go(&mut a, &mut core, "27");
    assert_eq!(caret(&a).0, 26);
    let y = code_cells(&a.grid, "job.due = now").1;
    let top = a.state.window.panes[0].area().y;
    let pins = a.state.window.panes[0].pins().to_vec();
    assert_eq!(pins, [10, 15, 17, 22, 24], "{}", a.grid.text());
    assert_eq!(y, top + pins.len() as u16, "{}", a.grid.text());
    // Up brings the line over it out too.
    a.key(Key::Up, false);
    settle(&mut core, &mut [&mut a]);
    assert!(
        a.state.window.panes[0].caret_cell().is_some(),
        "{}",
        a.grid.text()
    );

    // A press on a header goes to it, and one on its chevron folds it.
    go(&mut a, &mut core, "46");
    go(&mut a, &mut core, "27");
    press_word(&mut a, "while let");
    settle(&mut core, &mut [&mut a]);
    assert_eq!(caret(&a), (17, 8));
    let (x, y) = code_cells(&a.grid, "while let");
    assert_eq!(y, top + 2, "under the two outside it");
    assert!(shows(&a, "if job.due > now"), "{}", a.grid.text());
    go(&mut a, &mut core, "46");
    go(&mut a, &mut core, "27");
    mouse(&mut a, MouseKind::Move, (x - 8 - 3, y));
    assert!(a.grid.row_text(y).contains('⌄'), "{}", a.grid.row_text(y));
    mouse(&mut a, MouseKind::Left, (x - 8 - 3, y));
    settle(&mut core, &mut [&mut a]);
    assert!(
        a.grid
            .text()
            .lines()
            .any(|l| l.contains("while let") && l.contains("{ ⋯ }")),
        "{}",
        a.grid.text()
    );
}
