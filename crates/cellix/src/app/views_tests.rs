//! Two windows onto one workspace: each view has its own size, pointer and overlay, and
//! shares the files, carets and questions (docs/plans/server-client.md §3). Driven through
//! `with_view` and `draw_view`, as the server drives a client's view, and read off each
//! view's grid.

use std::fs;

use cellix_input::{Command, Event, Key, KeyEvent, Mods, MouseEvent, MouseKind};
use cellix_render::Grid;
use tempfile::TempDir;

use super::view::ViewId;
use super::{App, Overlay};

fn project(lines: usize) -> (TempDir, App) {
    let dir = tempfile::tempdir().unwrap();
    let text: String = (1..=lines).map(|n| format!("line {n}\n")).collect();
    fs::write(dir.path().join("notes.txt"), text).unwrap();
    let app = App::new(dir.path().to_path_buf(), (100, 30));
    (dir, app)
}

/// A second window attached at `size`, a terminal on the cell tier.
fn attach(app: &mut App, (cols, rows): (u16, u16)) -> ViewId {
    app.add_view(&cellix_wire::Display {
        cols,
        rows,
        ..cellix_wire::Display::default()
    })
}

fn draw(app: &mut App, view: ViewId) -> Grid {
    let mut grid = Grid::new(1, 1, cellix_render::Style::default());
    app.draw_view(view, &mut grid);
    grid
}

fn key(app: &mut App, view: ViewId, key: Key) {
    let event = Event::Key(KeyEvent {
        key,
        mods: Mods::default(),
    });
    app.with_view(view, |app| app.handle(event));
}

fn typed(app: &mut App, view: ViewId, text: &str) {
    for c in text.chars() {
        key(app, view, Key::Char(c));
    }
}

fn press(app: &mut App, view: ViewId, kind: MouseKind, (x, y): (u16, u16)) {
    let event = Event::Mouse(MouseEvent {
        kind,
        x,
        y,
        fine_x: f32::from(x) + 0.5,
        fine_y: f32::from(y) + 0.5,
        mods: Mods::default(),
    });
    app.with_view(view, |app| app.handle(event));
}

/// Where `text` starts on the grid.
fn find(grid: &Grid, text: &str) -> Option<(u16, u16)> {
    (0..grid.height()).find_map(|y| {
        let row = grid.row_text(y);
        let at = row.find(text)?;
        Some((row[..at].chars().count() as u16, y))
    })
}

/// One file, two windows of different sizes: each frame is laid out at its own window's
/// size, and both show the same text with the caret on the same line, whichever window typed.
#[test]
fn two_views_draw_the_same_file_at_their_own_sizes() {
    let (dir, mut app) = project(60);
    app.open(&dir.path().join("notes.txt")).unwrap();
    let wide = attach(&mut app, (140, 45));
    typed(&mut app, 0, "Z");
    // The caret the narrow window left after the Z goes down three lines from the wide one.
    for _ in 0..3 {
        key(&mut app, wide, Key::Down);
    }
    typed(&mut app, wide, "Q");

    let narrow = draw(&mut app, 0);
    let large = draw(&mut app, wide);
    assert_eq!((narrow.width(), narrow.height()), (100, 30));
    assert_eq!((large.width(), large.height()), (140, 45));
    for grid in [&narrow, &large] {
        let typed_here = find(grid, "Zline 1");
        let typed_there = find(grid, "lQine 4");
        assert!(typed_here.is_some(), "{}", grid.text());
        let (_, row) = typed_there.unwrap_or_else(|| panic!("{}", grid.text()));
        assert_eq!(grid.cursor.map(|(_, y)| y), Some(row), "{}", grid.text());
    }
    // The wide window shows more of the file, and the narrow one keeps its own size.
    assert!(find(&large, "line 40").is_some(), "{}", large.text());
    assert!(find(&narrow, "line 40").is_none(), "{}", narrow.text());
    assert_eq!(app.size(), (100, 30));
    assert_eq!(app.with_view(wide, |app| app.size()), (140, 45));
}

/// A menu one window opened is that window's: the other doesn't draw it, and its keys
/// don't reach it.
#[test]
fn a_menu_opened_in_one_view_is_not_in_the_other() {
    let (_dir, mut app) = project(5);
    let other = attach(&mut app, (120, 40));
    let at = find(&draw(&mut app, other), "notes.txt").expect("the file in the Explorer");
    press(&mut app, other, MouseKind::Right, at);

    let there = draw(&mut app, other);
    let here = draw(&mut app, 0);
    assert!(
        find(&there, "Copy Relative Path").is_some(),
        "{}",
        there.text()
    );
    assert!(
        find(&here, "Copy Relative Path").is_none(),
        "{}",
        here.text()
    );
    assert!(matches!(app.view.overlay, Overlay::None));

    // Esc in this window leaves the other's menu open; in the other it closes it.
    key(&mut app, 0, Key::Esc);
    assert!(find(&draw(&mut app, other), "Copy Relative Path").is_some());
    key(&mut app, other, Key::Esc);
    assert!(find(&draw(&mut app, other), "Copy Relative Path").is_none());
}

/// A question about the workspace is every window's: both draw it, the other window's
/// answer is the answer, and it's gone from both.
#[test]
fn a_save_question_shows_in_every_view_and_one_answer_closes_it() {
    let (dir, mut app) = project(5);
    let path = dir.path().join("notes.txt");
    app.open(&path).unwrap();
    let other = attach(&mut app, (120, 40));
    typed(&mut app, 0, "x");
    app.run(Command::CloseTab);

    for view in [0, other] {
        let grid = draw(&mut app, view);
        assert!(
            find(&grid, "Save changes to notes.txt").is_some(),
            "{}",
            grid.text()
        );
        assert!(find(&grid, "[Don't Save]").is_some(), "{}", grid.text());
    }
    assert!(app.asking());

    // Don't Save, from the window that didn't ask.
    key(&mut app, other, Key::Right);
    key(&mut app, other, Key::Enter);
    assert!(!app.asking());
    for view in [0, other] {
        let grid = draw(&mut app, view);
        assert!(find(&grid, "Save changes to").is_none(), "{}", grid.text());
        assert!(
            find(&grid, "xline 1").is_none(),
            "the tab closed:\n{}",
            grid.text()
        );
    }
    let on_disk = fs::read_to_string(&path).unwrap();
    assert!(on_disk.starts_with("line 1"), "{on_disk}");
}

/// A terminal has one size: the side pane's program takes the size of the window that
/// typed or pressed last, as tmux's `window-size latest`, and the other window draws it as
/// it is without resizing it.
#[test]
#[cfg(unix)]
fn the_side_pane_takes_the_size_of_the_view_that_typed_last() {
    let (_dir, mut app) = project(5);
    let sh = ["sh".to_string()];
    let root = app.workspace.root().to_path_buf();
    app.start_session(crate::agents::SHELL.0, &sh, &[], &root);
    app.dock.focused = false;
    let large = attach(&mut app, (180, 50));
    assert!(app.dock.open);

    draw(&mut app, 0);
    let small = app.dock.sessions[0].size();
    // Drawn for the large window, which hasn't typed: the program keeps its size.
    let grid = draw(&mut app, large);
    assert_eq!((grid.width(), grid.height()), (180, 50));
    assert_eq!(app.dock.sessions[0].size(), small);
    assert_eq!(app.sizing_view(), 0);

    // The large window presses a key: its next frame sizes the program.
    key(&mut app, large, Key::Esc);
    assert_eq!(app.sizing_view(), large);
    draw(&mut app, large);
    let big = app.dock.sessions[0].size();
    assert!(big.0 > small.0 && big.1 > small.1, "{small:?} then {big:?}");
    // The small window draws the larger program clipped, and doesn't take it back.
    let grid = draw(&mut app, 0);
    assert_eq!((grid.width(), grid.height()), (100, 30));
    assert_eq!(app.dock.sessions[0].size(), big);

    // Until it types again.
    key(&mut app, 0, Key::Esc);
    draw(&mut app, 0);
    assert_eq!(app.dock.sessions[0].size(), small);
}

#[test]
fn a_shared_question_keeps_input_out_of_another_windows_palette() {
    let (dir, mut app) = project(5);
    app.open(&dir.path().join("notes.txt")).unwrap();
    typed(&mut app, 0, "x");
    let other = attach(&mut app, (120, 40));
    app.with_view(other, |app| app.run(Command::CommandPalette));
    typed(&mut app, other, "Save");
    let before = draw(&mut app, other);
    assert!(find(&before, "Save").is_some());
    app.run(Command::CloseTab);
    app.with_view(other, |app| app.handle(Event::Paste("hidden input".into())));
    assert!(find(&draw(&mut app, other), "Save changes to notes.txt").is_some());
    key(&mut app, other, Key::Esc);
    assert!(!app.asking());
    assert_eq!(draw(&mut app, other).text(), before.text());
    key(&mut app, other, Key::Esc);
    assert!(find(&draw(&mut app, 0), "xline 1").is_some());
}
