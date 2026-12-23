//! Zoom for an open file: Ctrl+=, Ctrl+- and Ctrl+0, the palette's View: Zoom In, Zoom Out and
//! Reset Zoom, Ctrl with the wheel and the menu over the bar's "Zoom 125%" set the words in
//! front larger or smaller, in that tab only, as a browser zooms a page. Driven through the
//! app and read off the drawn grid's paint.

use std::fs;
use std::rc::Rc;

use cellix_input::{Command, Event, Key, KeyEvent, Mods, MouseEvent, MouseKind};
use cellix_render::{FontMeasure, Grid, Paint, UNIT};
use tempfile::TempDir;

use super::App;

const PAGE: &str = "# Notes\n\n### A third heading\n\nThe quick brown fox jumps over the \
lazy dog while the slow green turtle walks along the river bank and the wise old owl \
watches from the tall oak tree, counting every leaf that falls in the cold autumn wind.\n\n\
Last line here.\n";

/// Rows Cellix lays out of its own, 1.4 of the terminal's line as Airy's are, so words have
/// room to grow; or the terminal's own line, with `line`.
fn measure(line: bool) -> Rc<FontMeasure> {
    if line {
        Rc::new(FontMeasure::new(10, 20))
    } else {
        Rc::new(FontMeasure::new(10, 28).with_type_row(20))
    }
}

fn open(name: &str, text: &str, pixels: Option<bool>) -> (TempDir, App) {
    open_in(name, text, pixels, 120)
}

fn open_in(name: &str, text: &str, pixels: Option<bool>, width: u16) -> (TempDir, App) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(name);
    fs::write(&path, text).unwrap();
    let mut app = App::new(dir.path().to_path_buf(), (width, 36));
    // As a window on the folder reads what was kept before it writes.
    app.restore_state();
    if let Some(line) = pixels {
        app.set_measure(measure(line));
    }
    app.open(&path).unwrap();
    (dir, app)
}

fn screen(app: &App) -> Grid {
    let mut grid = Grid::new(app.size().0, app.size().1, app.background());
    app.draw(&mut grid);
    grid
}

fn ctrl(app: &mut App, c: char) {
    app.handle(Event::Key(KeyEvent {
        key: Key::Char(c),
        mods: Mods {
            ctrl: true,
            ..Mods::default()
        },
    }));
}

fn typed(app: &mut App, c: char) {
    app.handle(Event::Key(KeyEvent {
        key: Key::Char(c),
        mods: Mods::default(),
    }));
}

/// The painted run that starts with `words`: its column, row and size.
fn run_of(grid: &Grid, words: &str) -> (f32, u16, u8) {
    grid.paint
        .iter()
        .find_map(|p| match p {
            Paint::Text {
                x, y, text, font, ..
            } if text.starts_with(words) => Some((
                *x as f32 / UNIT as f32,
                ((*y + UNIT / 2) / UNIT) as u16,
                font.size,
            )),
            _ => None,
        })
        .unwrap_or_else(|| panic!("{words:?} isn't painted"))
}

/// Where a place in the file is drawn, by the words that start there.
fn spot(app: &App, words: &str) -> (f32, u16) {
    let text = app.active_text().unwrap();
    let byte = text.find(words).unwrap_or_else(|| panic!("no {words:?}"));
    let place = text[..byte].chars().count();
    app.editors[app.active()]
        .cell_of(app.focused_area(), place)
        .unwrap_or_else(|| panic!("{words:?} isn't in view"))
}

fn press(app: &mut App, (x, y): (f32, u16)) {
    for kind in [MouseKind::Left, MouseKind::Up] {
        app.handle(Event::Mouse(MouseEvent {
            kind,
            x: x as u16,
            y,
            fine_x: x,
            fine_y: f32::from(y) + 0.5,
            mods: Mods::default(),
        }));
    }
}

/// Rows a paragraph takes, from its first words to its last.
fn rows_between(app: &App, first: &str, last: &str) -> u16 {
    spot(app, last).1 - spot(app, first).1 + 1
}

/// Zoomed in, a page's words are painted larger and a long paragraph takes more rows; a
/// heading that no longer fits a row stands two tall; a press on a word still lands on it;
/// presses stop where a row can't hold larger words; and Ctrl+0 draws the page as it was.
#[test]
fn a_page_zooms_in_and_back() {
    let (_dir, mut app) = open("note.md", PAGE, Some(false));
    let before = screen(&app);
    let (_, _, size) = run_of(&before, "The quick");
    assert_eq!(size, 100);
    let rows = rows_between(&app, "The quick", "autumn wind");

    ctrl(&mut app, '=');
    ctrl(&mut app, '=');
    assert_eq!(app.editors[0].zoom_shown(), 125);
    let grid = screen(&app);
    assert_eq!(run_of(&grid, "The quick").2, 125, "the words are larger");
    let zoomed = rows_between(&app, "The quick", "autumn wind");
    assert!(zoomed > rows, "{zoomed} rows, not more than {rows}");
    assert!(grid.text().contains("Zoom 125%"), "the bar says so");

    // At 125% a third-level heading no longer fits its row, and stands two tall.
    let area = app.focused_area();
    let page = app.editors[0].page_rows(area);
    let heading = page
        .iter()
        .find(|row| row.heading == 3)
        .expect("the heading");
    assert!(heading.tall, "it stands two rows tall");
    // Airy rows hold words to 125%: a press past it does nothing but say so.
    ctrl(&mut app, '=');
    assert_eq!(app.editors[0].zoom_shown(), 125);
    assert!(
        app.message.borrow().contains("as large as these rows hold"),
        "{}",
        app.message.borrow()
    );

    // Ctrl+0 is the page as it was.
    ctrl(&mut app, '0');
    assert_eq!(app.editors[0].zoom_shown(), 100);
    app.say("");
    let back = screen(&app);
    app.say("");
    assert_eq!(back.paint, before.paint, "the same paint as before");
    assert_eq!(back.text(), before.text());
}

/// In a pane wider than the reading width, a zoomed page widens by as much as its letters
/// do, as a browser's does, so a line holds as many of them, as far as the pane has room.
#[test]
fn a_zoomed_page_widens_in_a_wide_pane() {
    let (_dir, mut app) = open_in("note.md", PAGE, Some(false), 260);
    let (left, _, _) = run_of(&screen(&app), "A third");
    let rows = rows_between(&app, "The quick", "autumn wind");
    app.run(Command::ZoomIn);
    app.run(Command::ZoomIn);
    let (zoomed, _, _) = run_of(&screen(&app), "A third");
    assert!(zoomed < left - 5.0, "{zoomed} not left of {left}");
    let now = rows_between(&app, "The quick", "autumn wind");
    assert!(now <= rows + 1, "{now} rows where it took {rows}");
}

/// After zooming, a press on a word puts the caret at that word, and typing goes in there.
#[test]
fn a_press_on_a_zoomed_word_types_there() {
    let (_dir, mut app) = open("note.md", PAGE, Some(false));
    app.run(Command::ZoomIn);
    app.run(Command::ZoomIn);
    assert_eq!(app.editors[0].zoom_shown(), 125);
    let grid = screen(&app);
    let (x, y) = spot(&app, "brown fox");
    let (_, painted_row, size) = run_of(&grid, "The quick");
    assert_eq!(size, 125);
    assert_eq!(painted_row, spot(&app, "The quick").1);
    press(&mut app, (x + 0.1, y));
    typed(&mut app, 'X');
    let now = app.editors[0].buffer.rope().to_string();
    assert!(now.contains("quick Xbrown fox"), "{now}");
}

/// Zoomed out, the words are smaller and the paragraph takes no more rows; rows the
/// terminal's height hold a page's words at their own size and no larger, and a press says
/// where there's room.
#[test]
fn a_page_zooms_out_and_rows_the_terminals_height_hold_less() {
    let (_dir, mut app) = open("note.md", PAGE, Some(false));
    let rows = rows_between(&app, "The quick", "autumn wind");
    app.run(Command::ZoomOut);
    assert_eq!(app.editors[0].zoom_shown(), 90);
    assert_eq!(run_of(&screen(&app), "The quick").2, 90);
    assert!(rows_between(&app, "The quick", "autumn wind") <= rows);

    let (_dir, mut app) = open("note.md", PAGE, Some(true));
    ctrl(&mut app, '=');
    assert_eq!(app.editors[0].zoom_shown(), 100);
    assert_eq!(run_of(&screen(&app), "The quick").2, 100);
    assert!(
        app.message.borrow().contains("Row height"),
        "{}",
        app.message.borrow()
    );
}

/// A paper's formulas are typeset at the zoomed size with the words around them.
#[test]
fn a_papers_formulas_grow_with_its_words() {
    let paper = "\\documentclass{article}\n\\begin{document}\n\\section{Intro}\n\
                 The share is $\\frac{a}{b}$ of the whole.\n\\end{document}\n";
    let (_dir, mut app) = open("paper.tex", paper, Some(false));
    let width = |grid: &Grid| {
        grid.paint
            .iter()
            .filter_map(|p| match p {
                Paint::Image { bounds, bitmap, .. } if bitmap.width > 2 => Some(bounds.w),
                _ => None,
            })
            .max()
            .expect("the formula's picture")
    };
    let before = width(&screen(&app));
    app.run(Command::ZoomIn);
    app.run(Command::ZoomIn);
    let after = width(&screen(&app));
    assert!(
        after as f32 > before as f32 * 1.15,
        "{after} not larger than {before}"
    );
}

/// A tab's zoom comes back with it in the next run, and the other tabs keep their own size.
#[test]
fn a_tabs_zoom_survives_a_restart() {
    let (dir, mut app) = open("note.md", PAGE, Some(false));
    let other = dir.path().join("other.md");
    fs::write(&other, "Other words.\n").unwrap();
    app.run(Command::ZoomIn);
    app.open(&other).unwrap();
    assert_eq!(app.editors[app.active()].zoom_shown(), 100, "its own size");
    app.keep_state().unwrap();
    let mut next = App::new(dir.path().to_path_buf(), (120, 36));
    next.set_measure(measure(false));
    next.restore_state();
    let folder = crate::hold::folder_of(dir.path());
    let _ = fs::remove_dir_all(&folder);
    let zooms: Vec<(String, u16)> = next
        .editors
        .iter()
        .map(|e| (e.title(), e.zoom_shown()))
        .collect();
    assert!(zooms.contains(&("note.md".into(), 110)), "{zooms:?}");
    assert!(zooms.contains(&("other.md".into(), 100)), "{zooms:?}");
}

/// On the cell tier the letters are the terminal's: zoom leaves the screen as it was and
/// says the terminal's own zoom is the one there.
#[test]
fn on_cells_zoom_points_to_the_terminals_own() {
    let (_dir, mut app) = open("note.md", PAGE, None);
    let before = screen(&app);
    ctrl(&mut app, '=');
    assert!(
        app.message.borrow().contains("terminal's own zoom"),
        "{}",
        app.message.borrow()
    );
    app.say("");
    let after = screen(&app);
    assert_eq!(after.text(), before.text());
    assert_eq!(app.editors[0].zoom_shown(), 100);
}

/// Ctrl with the wheel zooms, away larger and towards smaller.
#[test]
fn ctrl_and_the_wheel_zoom() {
    let (_dir, mut app) = open("note.md", PAGE, Some(false));
    let (x, y) = spot(&app, "The quick");
    let wheel = |app: &mut App, kind| {
        app.handle(Event::Mouse(MouseEvent {
            kind,
            x: x as u16,
            y,
            fine_x: x,
            fine_y: f32::from(y) + 0.5,
            mods: Mods {
                ctrl: true,
                ..Mods::default()
            },
        }));
    };
    wheel(&mut app, MouseKind::ScrollUp);
    assert_eq!(app.editors[0].zoom_shown(), 110);
    wheel(&mut app, MouseKind::ScrollDown);
    wheel(&mut app, MouseKind::ScrollDown);
    assert_eq!(app.editors[0].zoom_shown(), 90);
    assert_eq!(app.editors[0].top(), 0, "the wheel didn't scroll as well");
}

const CODE: &str = "fn main() {\n    let total = 40 + 2;\n    println!(\"{}\", total);\n}\n";

/// Code's painted runs on row `y`: each one's column, text and font.
fn code_runs(grid: &Grid, y: u16) -> Vec<(f32, String, cellix_render::Font)> {
    grid.paint
        .iter()
        .filter_map(|p| match p {
            Paint::Text {
                x,
                y: at,
                text,
                font,
                ..
            } if font.mono && (*at + UNIT / 2) / UNIT == i32::from(y) => {
                Some((*x as f32 / UNIT as f32, text.clone(), *font))
            }
            _ => None,
        })
        .collect()
}

/// The row whose painted code holds `words`.
fn code_row(grid: &Grid, words: &str) -> u16 {
    (0..grid.height())
        .find(|y| {
            code_runs(grid, *y)
                .iter()
                .any(|(_, text, _)| text.contains(words))
        })
        .unwrap_or_else(|| panic!("{words:?} isn't painted"))
}

/// Where letter `nth` of the painted run holding `words` on row `y` stands, by the code's
/// own font, and how wide a letter of it is: one column a letter, each as wide as that
/// font's.
fn letter_at(app: &App, grid: &Grid, y: u16, words: &str, nth: usize) -> (f32, f32) {
    let runs = code_runs(grid, y);
    let (x, text, font) = runs
        .iter()
        .find(|(_, text, _)| text.contains(words))
        .unwrap_or_else(|| panic!("{words:?} isn't painted on row {y}: {runs:?}"));
    let column = text.find(words).unwrap() + nth;
    let wide = app.view.measure.width("M", *font);
    (x + column as f32 * wide, wide)
}

/// The exact fills of `color` painted on row `y`, as their left edges and widths.
fn fills(grid: &Grid, y: u16, color: cellix_render::Rgb) -> Vec<(f32, f32)> {
    grid.paint
        .iter()
        .filter_map(|p| match p {
            Paint::Image {
                bounds, color: c, ..
            } if *c == color && bounds.y / UNIT == i32::from(y) && bounds.h == UNIT => {
                Some((bounds.x as f32 / UNIT as f32, bounds.w as f32 / UNIT as f32))
            }
            _ => None,
        })
        .collect()
}

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.08
}

fn shift_right(app: &mut App, times: usize) {
    for _ in 0..times {
        app.handle(Event::Key(KeyEvent {
            key: Key::Right,
            mods: Mods {
                shift: true,
                ..Mods::default()
            },
        }));
    }
}

/// Zoomed, code is painted in its own font, larger, a column a letter: a press on a letter
/// lands on it, the caret stands at the letter's edge, a selection and Find's matches cover
/// the letters they hold, and Ctrl+0 draws the code as it was, in cells.
#[test]
fn code_zooms_and_everything_lines_up_with_its_letters() {
    let (_dir, mut app) = open("main.rs", CODE, Some(false));
    let before = screen(&app);
    let row = (0..before.height())
        .find(|y| before.row_text(*y).contains("let total"))
        .expect("the code in cells");
    assert!(code_runs(&before, row).is_empty(), "cells, not paint");

    ctrl(&mut app, '=');
    assert_eq!(app.editors[0].zoom_shown(), 110);
    // As far as these rows hold code's letters.
    ctrl(&mut app, '=');
    assert_eq!(app.editors[0].zoom_shown(), 110);
    let grid = screen(&app);
    assert!(grid.text().contains("Zoom 110%"));
    assert_eq!(code_row(&grid, "let"), row, "on the row it was on");
    let runs = code_runs(&grid, row);
    let (_, _, font) = runs
        .iter()
        .find(|(_, text, _)| text.contains("total"))
        .expect("the line painted");
    let normal = crate::zoom::code_size(100, &*app.view.measure);
    assert!(
        f32::from(font.size) >= f32::from(normal) * 1.08,
        "{} against {normal}",
        font.size
    );
    // A column a letter, each as wide as a letter of that font, a tenth wider than a cell.
    let (t, wide) = letter_at(&app, &grid, row, "total", 0);
    assert!(wide > 1.05, "{wide}");

    // A press on the "t" of "total" puts the caret before it, at its painted edge.
    press(&mut app, (t + wide * 0.3, row));
    let grid = screen(&app);
    let caret = grid.caret.expect("a caret");
    let at = caret.x as f32 / UNIT as f32;
    assert!(near(at, t), "{at} for {t}");

    // Selected, "total" is covered from its first letter to its last.
    shift_right(&mut app, 5);
    let grid = screen(&app);
    let selected = fills(&grid, row, app.view.theme.selection);
    assert!(
        selected
            .iter()
            .any(|(x, w)| near(*x, t) && near(*w, 5.0 * wide)),
        "{selected:?} for {t} and {}",
        5.0 * wide
    );
    // And typing goes in where the press was.
    app.handle(Event::Key(KeyEvent::plain(Key::Left)));
    typed(&mut app, 'X');
    assert!(app.active_text().unwrap().contains("let Xtotal"));

    // Find marks the second "total" over its letters.
    app.run(Command::FindInFile);
    for c in "total".chars() {
        typed(&mut app, c);
    }
    let grid = screen(&app);
    let second = code_row(&grid, "println");
    let (from, _) = letter_at(&app, &grid, second, "total", 0);
    let marked: Vec<(f32, f32)> = [app.view.theme.found, app.view.theme.current_match()]
        .into_iter()
        .flat_map(|color| fills(&grid, second, color))
        .collect();
    assert!(
        marked
            .iter()
            .any(|(x, w)| near(*x, from) && near(*w, 5.0 * wide)),
        "{marked:?} for {from}"
    );
    app.handle(Event::Key(KeyEvent::plain(Key::Esc)));

    // Ctrl+0: the code is drawn as it was.
    ctrl(&mut app, '0');
    assert_eq!(app.editors[0].zoom_shown(), 100);
    let back = screen(&app);
    assert!(back.row_text(row).contains("let Xtotal"));
    assert!(code_runs(&back, row).is_empty());
}

/// Zoomed out, code's letters are smaller and a press still lands on the one pressed.
#[test]
fn zoomed_out_code_is_smaller_and_presses_land() {
    let (_dir, mut app) = open("main.rs", CODE, Some(false));
    app.run(Command::ZoomOut);
    app.run(Command::ZoomOut);
    assert_eq!(app.editors[0].zoom_shown(), 80);
    let grid = screen(&app);
    let row = code_row(&grid, "let");
    let (t, wide) = letter_at(&app, &grid, row, "total", 0);
    assert!(wide < 0.85, "{wide}");
    press(&mut app, (t + wide * 0.4, row));
    typed(&mut app, 'Y');
    assert!(app.active_text().unwrap().contains("let Ytotal"));
}

/// On rows the terminal's height code's letters already fill a row, so code can't be set
/// larger, and a press says where there's room; it can still be set smaller.
#[test]
fn code_on_rows_the_terminals_height_only_zooms_out() {
    let (_dir, mut app) = open("main.rs", CODE, Some(true));
    ctrl(&mut app, '=');
    assert_eq!(app.editors[0].zoom_shown(), 100);
    assert!(
        app.message.borrow().contains("Row height"),
        "{}",
        app.message.borrow()
    );
    app.run(Command::ZoomOut);
    assert_eq!(app.editors[0].zoom_shown(), 90);
}

fn key_with(app: &mut App, c: char, mods: Mods) {
    app.handle(Event::Key(KeyEvent {
        key: Key::Char(c),
        mods,
    }));
}

/// Ctrl+- zooms out, as in VS Code and browsers, and Ctrl+Alt+- goes back to where a jump
/// left, VS Code's Go Back on Linux and Windows.
#[test]
fn ctrl_minus_zooms_the_file_out_and_ctrl_alt_minus_goes_back() {
    let (_dir, mut app) = open("note.md", PAGE, Some(false));
    ctrl(&mut app, '-');
    assert_eq!(app.editors[0].zoom_shown(), 90);
    let grid = screen(&app);
    assert_eq!(run_of(&grid, "The quick").2, 90, "the words are smaller");
    assert!(grid.text().contains("Zoom 90%"), "the bar says so");
    ctrl(&mut app, '-');
    assert_eq!(app.editors[0].zoom_shown(), 80);
    ctrl(&mut app, '0');
    assert_eq!(app.editors[0].zoom_shown(), 100);

    // Go to Line is a jump; Ctrl+Alt+- comes back from it and leaves the zoom alone.
    let (_dir, mut app) = open("main.rs", CODE, Some(false));
    let line = |app: &App| {
        let editor = &app.editors[0];
        let rope = editor.buffer.rope();
        rope.char_to_line(editor.selections.primary().head)
    };
    ctrl(&mut app, 'l');
    typed(&mut app, '3');
    app.handle(Event::Key(KeyEvent::plain(Key::Enter)));
    assert_eq!(line(&app), 2, "went to line 3");
    let both = Mods {
        ctrl: true,
        alt: true,
        ..Mods::default()
    };
    key_with(&mut app, '-', both);
    assert_eq!(line(&app), 0, "back where the jump left");
    assert_eq!(app.editors[0].zoom_shown(), 100, "and not zoomed");
}

/// The words a menu row is painted with: where to press it, in columns and rows with their
/// fractions, its middle.
fn menu_spot(grid: &Grid, label: &str) -> (f32, f32) {
    grid.paint
        .iter()
        .find_map(|p| match p {
            Paint::Text { x, y, text, .. } if text == label => {
                Some((*x as f32 / UNIT as f32 + 0.5, *y as f32 / UNIT as f32 + 0.5))
            }
            _ => None,
        })
        .unwrap_or_else(|| panic!("{label:?} isn't painted"))
}

fn press_fine(app: &mut App, (x, y): (f32, f32)) {
    for kind in [MouseKind::Left, MouseKind::Up] {
        app.handle(Event::Mouse(MouseEvent {
            kind,
            x: x as u16,
            y: y as u16,
            fine_x: x,
            fine_y: y,
            mods: Mods::default(),
        }));
    }
}

/// The rows of the menu that's open, if one is.
fn menu_labels(app: &App) -> Option<Vec<String>> {
    match &app.view.overlay {
        super::Overlay::Menu(menu) => Some(menu.labels()),
        _ => None,
    }
}

/// Presses the bar's "Zoom 125%", where the bar drew it.
fn press_bar_zoom(app: &mut App) {
    let _ = screen(app);
    let (at, end) = app.status_zoom().expect("the bar's zoom");
    let y = app.size().1 - 1;
    let x = f32::from(at + end) / 2.0;
    press(app, (x, y));
}

/// The bar's "Zoom 125%" is a button: under the pointer it takes the hand and is lit in the
/// words' colour, and a press opens a menu over it of Reset to 100% and every step, the one
/// shown checked. Choosing 150% sets the tab there and the bar says so; Reset takes it back
/// to 100% and the bar's zoom goes.
#[test]
fn the_bars_zoom_opens_a_menu_of_sizes() {
    let (_dir, mut app) = open_in("note.md", PAGE, Some(false), 140);
    // Rows tall enough for 150%: a row two of the terminal's lines tall.
    app.set_measure(Rc::new(FontMeasure::new(10, 40).with_type_row(20)));
    let most = app.editors[0].zoom_most();
    assert!(most >= 150, "{most}");
    ctrl(&mut app, '=');
    ctrl(&mut app, '=');
    assert_eq!(app.editors[0].zoom_shown(), 125);
    app.say("");
    let grid = screen(&app);
    assert!(grid.text().contains("Zoom 125%"));
    let (at, end) = app.status_zoom().expect("a place on the bar");
    let y = app.size().1 - 1;
    // Under the pointer: a hand, and its words painted on their own, lit.
    app.handle(Event::Mouse(MouseEvent {
        kind: MouseKind::Move,
        x: at + 1,
        y,
        fine_x: f32::from(at) + 1.5,
        fine_y: f32::from(y) + 0.5,
        mods: Mods::default(),
    }));
    assert_eq!(app.pointer(), "pointer");
    let lit = screen(&app);
    let words = lit.paint.iter().find_map(|p| match p {
        Paint::Text { text, color, x, .. } if text == "Zoom 125%" => Some((*color, *x)),
        _ => None,
    });
    let (color, right) = words.expect("the zoom's words painted on their own");
    assert_eq!(color, app.view.theme.text.fg);
    let right = right as f32 / UNIT as f32;
    assert!(
        right > f32::from(at) && right <= f32::from(end) + 0.01,
        "{right} outside {at}..{end}"
    );

    press_bar_zoom(&mut app);
    let labels = menu_labels(&app).expect("a menu");
    assert_eq!(labels[0], "Reset to 100%");
    let steps: Vec<String> = crate::zoom::STEPS.iter().map(|s| format!("{s}%")).collect();
    assert_eq!(labels[1..], steps[..]);
    let super::Overlay::Menu(menu) = &app.view.overlay else {
        unreachable!()
    };
    assert!(menu.area().bottom() <= y, "over the bar, not on it");
    assert!(menu.offers("150%") && menu.offers("Reset to 100%"));
    let grid = screen(&app);
    // The one shown is checked: the one check is beside 125%'s words, nearer them than any
    // other row's.
    let checks: Vec<f32> = grid
        .paint
        .iter()
        .filter_map(|p| match p {
            Paint::Icon {
                icon: cellix_render::Icon::Check,
                bounds,
                ..
            } => Some((bounds.y + bounds.h / 2) as f32 / UNIT as f32),
            _ => None,
        })
        .collect();
    assert_eq!(checks.len(), 1, "one row checked");
    let nearest = steps
        .iter()
        .min_by(|a, b| {
            let off = |label: &str| (menu_spot(&grid, label).1 - checks[0]).abs();
            off(a).total_cmp(&off(b))
        })
        .unwrap();
    assert_eq!(nearest, "125%", "125% has the check");

    press_fine(&mut app, menu_spot(&grid, "150%"));
    assert!(menu_labels(&app).is_none(), "chosen, it closes");
    assert_eq!(app.editors[0].zoom_shown(), 150);
    app.say("");
    let grid = screen(&app);
    assert!(
        grid.text().contains("Zoom 150%"),
        "the bar says the new size"
    );
    assert_eq!(run_of(&grid, "The quick").2, 150);

    press_bar_zoom(&mut app);
    let grid = screen(&app);
    press_fine(&mut app, menu_spot(&grid, "Reset to 100%"));
    assert_eq!(app.editors[0].zoom_shown(), 100);
    app.say("");
    let grid = screen(&app);
    assert!(
        !grid.text().contains("Zoom "),
        "at 100% the bar has no zoom"
    );
    assert_eq!(app.status_zoom(), None);
}

/// A step larger than the rows hold is greyed and says so, and a press on it leaves the
/// zoom as it was and the menu open; the keyboard walks the rest and Enter picks.
#[test]
fn a_step_past_what_the_rows_hold_is_greyed() {
    let (_dir, mut app) = open("note.md", PAGE, Some(false));
    // Airy rows hold a page's words to 125%.
    assert_eq!(app.editors[0].zoom_most(), 125);
    ctrl(&mut app, '=');
    assert_eq!(app.editors[0].zoom_shown(), 110);
    press_bar_zoom(&mut app);
    let super::Overlay::Menu(menu) = &app.view.overlay else {
        panic!("no menu")
    };
    for step in crate::zoom::STEPS {
        let label = format!("{step}%");
        assert_eq!(menu.offers(&label), step <= 125, "{label}");
    }
    let grid = screen(&app);
    let says_why = grid
        .paint
        .iter()
        .filter(|p| matches!(p, Paint::Text { text, .. } if text == super::zooming::TOO_LARGE))
        .count();
    assert_eq!(says_why, 1, "the first greyed step says why, once");
    // Reset has its key at its end.
    let keyed = grid
        .paint
        .iter()
        .any(|p| matches!(p, Paint::Text { text, .. } if text == "Ctrl+0"));
    assert!(keyed, "Reset shows Ctrl+0");
    press_fine(&mut app, menu_spot(&grid, "150%"));
    assert_eq!(app.editors[0].zoom_shown(), 110, "nothing changed");
    assert!(menu_labels(&app).is_some(), "the menu stays open");

    // The keyboard: Up from nothing goes round to the last row that can be picked.
    app.handle(Event::Key(KeyEvent::plain(Key::Up)));
    app.handle(Event::Key(KeyEvent::plain(Key::Enter)));
    assert_eq!(app.editors[0].zoom_shown(), 125);
    assert!(menu_labels(&app).is_none());
    // And Esc closes it with nothing chosen.
    press_bar_zoom(&mut app);
    app.handle(Event::Key(KeyEvent::plain(Key::Esc)));
    assert!(menu_labels(&app).is_none());
    assert_eq!(app.editors[0].zoom_shown(), 125);
}
