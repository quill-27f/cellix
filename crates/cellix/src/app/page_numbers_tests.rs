//! View: Toggle Line Numbers on Pages numbers a typeset page's source lines at the pane's
//! left edge, as code's are, on the cell tier and on pixels; the page moves over to make
//! room, a press on its words still lands on the letter pressed, and the choice is kept.

use std::fs;
use std::rc::Rc;

use cellix_input::{Command, Event, Key, KeyEvent, Mods, MouseEvent, MouseKind};
use cellix_render::{Grid, Paint, UNIT};

use super::App;

const TEXT: &str = "# Title\n\nFirst paragraph here.\n\n- item one\n";

fn screen(app: &App) -> Grid {
    let mut grid = Grid::new(app.size().0, app.size().1, app.background());
    app.draw(&mut grid);
    grid
}

/// The row `words` are on and the column they start in: written in cells on the cell tier,
/// painted on pixels, where the cells under painted words read as blanks.
fn place_of(grid: &Grid, words: &str) -> (u16, usize) {
    let cells = (0..grid.height()).find_map(|y| {
        let text = grid.row_text(y);
        let at = text.find(words)?;
        Some((y, text[..at].chars().count()))
    });
    let painted = || {
        grid.paint.iter().find_map(|p| match p {
            Paint::Text { x, y, text, .. } if text.starts_with(words) => {
                // The row its words stand in most: a tall heading's are painted lower.
                Some((((*y + UNIT / 2) / UNIT) as u16, (*x / UNIT) as usize))
            }
            _ => None,
        })
    };
    painted()
        .or(cells)
        .unwrap_or_else(|| panic!("{words:?} isn't on the screen"))
}

/// The number shown left of the page's words on the row holding `words`, if any, and the
/// column the words start in.
fn number_before(grid: &Grid, words: &str) -> (Option<String>, usize) {
    let (y, at) = place_of(grid, words);
    let before: String = grid.row_text(y).chars().take(at).collect();
    let number = before
        .split_whitespace()
        .rfind(|w| w.chars().all(|c| c.is_ascii_digit()))
        .map(str::to_string);
    (number, at)
}

fn opened(pixels: bool) -> (tempfile::TempDir, App) {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("note.md");
    fs::write(&file, TEXT).unwrap();
    let mut app = App::new(dir.path().to_path_buf(), (120, 30));
    if pixels {
        app.set_measure(Rc::new(cellix_render::FontMeasure::new(10, 20)));
    }
    app.open(&file).unwrap();
    (dir, app)
}

fn numbers_each_source_line(pixels: bool) {
    let (_dir, mut app) = opened(pixels);
    let (none, unnumbered) = number_before(&screen(&app), "First");
    assert_eq!(none, None, "off by default");
    app.run(Command::TogglePageLineNumbers);
    assert_eq!(
        app.settings.page_line_numbers,
        Some(true),
        "kept for next time"
    );
    let grid = screen(&app);
    assert_eq!(number_before(&grid, "Title").0.as_deref(), Some("1"));
    assert_eq!(number_before(&grid, "item").0.as_deref(), Some("5"));
    let (number, words) = number_before(&grid, "First");
    assert_eq!(number.as_deref(), Some("3"));
    // The page moved over for them, and they stand left of its words.
    assert!(words >= unnumbered, "{words} < {unnumbered}");
    // A press on a word still puts the caret at the letter pressed.
    let (y, _) = place_of(&grid, "First");
    for kind in [MouseKind::Left, MouseKind::Up] {
        app.handle(Event::Mouse(MouseEvent {
            kind,
            x: words as u16,
            y,
            fine_x: words as f32 + 0.1,
            fine_y: f32::from(y) + 0.5,
            mods: Mods::default(),
        }));
    }
    app.handle(Event::Key(KeyEvent {
        key: Key::Char('X'),
        mods: Mods::default(),
    }));
    let now = app.editors[0].buffer.rope().to_string();
    assert!(now.contains("XFirst paragraph"), "{now}");
    // Off again: the page has its columns back.
    app.run(Command::TogglePageLineNumbers);
    assert_eq!(app.settings.page_line_numbers, Some(false));
    assert_eq!(number_before(&screen(&app), "XFirst").0, None);
}

#[test]
fn a_page_numbers_its_source_lines_when_asked() {
    numbers_each_source_line(false);
}

#[test]
fn a_page_numbers_its_source_lines_when_asked_on_pixels() {
    numbers_each_source_line(true);
}

#[test]
fn plain_console_wide_equations_leave_the_number_column_clear() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("note.md");
    let formula = format!("\\alpha_{{ij}} = {}", "b + ".repeat(42));
    fs::write(
        &file,
        format!("# Math\n\nOne\n\nTwo\n\nThree\n\n$$\n{formula}\n$$\n"),
    )
    .unwrap();
    let mut app = App::new(dir.path().to_path_buf(), (150, 44));
    app.open(&file).unwrap();
    app.run(Command::TogglePageLineNumbers);
    let grid = screen(&app);
    let line = (0..grid.height())
        .map(|y| grid.row_text(y))
        .find(|row| row.contains("\\alpha"))
        .expect("equation source");
    let before = line.split_once("\\alpha").unwrap().0;
    assert!(
        before.trim_end().ends_with("10") && before.ends_with(' '),
        "{line}"
    );
}
