//! Typing in a Markdown table's cell goes in at the caret, in that cell, whichever cell it
//! is, on the cell tier and on pixels. A space typed in a row's third cell went into its
//! first (reported on 2026-12-06).

use std::fs;
use std::rc::Rc;

use cellix_core::Selection;
use cellix_input::{Event, Key, KeyEvent, Mods};
use cellix_render::Grid;

use super::App;

fn screen(app: &App) -> Grid {
    let mut grid = Grid::new(app.size().0, app.size().1, app.background());
    app.draw(&mut grid);
    grid
}

fn typed(app: &mut App, text: &str) {
    for c in text.chars() {
        app.handle(Event::Key(KeyEvent {
            key: Key::Char(c),
            mods: Mods::default(),
        }));
        screen(app);
    }
}

fn type_in_the_third_cell(pixels: bool) {
    let dir = tempfile::tempdir().unwrap();
    let text = "Before.\n\n| Name | Kind | Note |\n|------|------|------|\n| one | two | three |\n\nAfter.\n";
    let file = dir.path().join("note.md");
    fs::write(&file, text).unwrap();
    let mut app = App::new(dir.path().to_path_buf(), (120, 30));
    if pixels {
        app.set_measure(Rc::new(cellix_render::FontMeasure::new(10, 20)));
    }
    app.open(&file).unwrap();
    screen(&app);
    let after = text.find("three").unwrap() + "three".len();
    app.editors[0]
        .selections
        .set_single(Selection::cursor(after));
    screen(&app);
    typed(&mut app, " and more");
    let now = app.editors[0].buffer.rope().to_string();
    assert!(
        now.contains("| one | two | three and more |"),
        "typed in the third cell, tier pixels={pixels}:\n{now}"
    );
    // A middle cell's padding is followed by the next cell's words, which mustn't take it.
    let after = now.find("two").unwrap() + "two".len();
    app.editors[0]
        .selections
        .set_single(Selection::cursor(after));
    screen(&app);
    typed(&mut app, " too");
    let now = app.editors[0].buffer.rope().to_string();
    assert!(
        now.contains("| one | two too | three and more |"),
        "typed in the second cell, tier pixels={pixels}:\n{now}"
    );
}

#[test]
fn a_space_typed_in_a_tables_third_cell_stays_in_that_cell() {
    type_in_the_third_cell(false);
}

#[test]
fn a_space_typed_in_a_tables_third_cell_stays_in_that_cell_on_pixels() {
    type_in_the_third_cell(true);
}
