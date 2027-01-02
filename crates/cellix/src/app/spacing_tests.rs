//! The spacing the reviews of 0.11.0's tour measured, in the pixels the tour's terminal has
//! (17 px columns, rows of 50 with words sized for 36): a task's box square with air before
//! its words, a status message using the room it has, a program in the pane clear of the
//! sheet's edge, bands and cards as far in from both sides of their sheet, nothing within
//! 8 px of a line, and panels as far from their top as from their sides.

use std::fs;
use std::path::PathBuf;
use std::rc::Rc;

use cellix_input::{Event, Mods, MouseEvent, MouseKind};
use cellix_render::{Bounds, FontMeasure, Grid, Paint, UNIT, stood};
use tempfile::TempDir;

use super::*;
use crate::find::{Find, Looked};

/// The tour's terminal: columns of 17 px, rows of 50, words sized for a line of 36.
const CELL: f32 = 17.0;
const ROW: f32 = 50.0;
const LINE: f32 = 36.0;

fn airy(app: &mut App) {
    app.set_measure(Rc::new(FontMeasure::new(17, 50).with_type_row(36)));
}

fn project(size: (u16, u16)) -> (TempDir, App) {
    let dir = tempfile::tempdir().unwrap();
    fs::create_dir(dir.path().join("src")).unwrap();
    fs::write(dir.path().join("src/lib.rs"), "fn main() {}\n").unwrap();
    fs::write(dir.path().join("alpha.txt"), "first line\n").unwrap();
    let mut app = App::new(dir.path().to_path_buf(), size);
    airy(&mut app);
    (dir, app)
}

fn screen(app: &App) -> Grid {
    let mut grid = Grid::new(app.size().0, app.size().1, app.background());
    app.draw(&mut grid);
    grid
}

#[test]
fn file_details_leave_the_restart_action_clear_on_the_painted_bar() {
    let (dir, mut app) = project((150, 40));
    app.open(&dir.path().join("alpha.txt")).unwrap();
    app.installed.newer = Some("0.99.0".into());
    for desktop in [false, true] {
        app.view.desktop = desktop;
        let grid = screen(&app);
        let row = grid.height() - 1;
        let position = |words: &str, right: bool| {
            grid.paint_on_row(row)
                .find_map(|p| match p {
                    Paint::Text {
                        text,
                        x,
                        align_right,
                        ..
                    } if text.contains(words) && *align_right == right => Some(px(*x)),
                    _ => None,
                })
                .unwrap_or_else(|| panic!("missing {words} on {:?}", grid.row_text(row)))
        };
        let end = position("UTF-8", true);
        let start = position("0.99.0", false);
        assert!(start - end >= 8.0, "desktop={desktop}: {end} to {start}");
        assert!(position("Restart Server", false) > start);
    }
}

fn mouse(kind: MouseKind, x: u16, y: u16) -> Event {
    Event::Mouse(MouseEvent {
        kind,
        x,
        y,
        fine_x: f32::from(x),
        fine_y: f32::from(y) + 0.5,
        mods: Mods::default(),
    })
}

/// Columns in units, as pixels.
fn px(units: i32) -> f32 {
    units as f32 * CELL / UNIT as f32
}

/// A shape's top and height in pixels, as the rasterizer stands it on a row of 50.
fn tall(bounds: Bounds) -> (f32, f32) {
    stood(bounds.y, bounds.h, ROW, LINE)
}

/// The pixel a row starts at.
fn row_top(row: u16) -> f32 {
    f32::from(row) * ROW
}

/// Every panel painted, with its fill and border.
fn panels(grid: &Grid) -> Vec<(Bounds, Option<Rgb>, Option<Rgb>, bool)> {
    grid.paint
        .iter()
        .filter_map(|p| match p {
            Paint::Panel {
                bounds,
                fill,
                border,
                inset,
                ..
            } => Some((*bounds, *fill, *border, *inset)),
            _ => None,
        })
        .collect()
}

/// Where the words of a painted run that starts with `start` begin, in pixels.
fn words_at(grid: &Grid, start: &str) -> f32 {
    let x = grid.paint.iter().find_map(|p| match p {
        Paint::Text { x, text, .. } if text.starts_with(start) => Some(*x),
        _ => None,
    });
    px(x.unwrap_or_else(|| panic!("no words {start:?}")))
}

/// What floating layers do badly to the words under and beside them (`Grid::layer_hazards`).
pub(super) fn layer_hazards(app: &App, grid: &Grid) -> Vec<String> {
    grid.layer_hazards(&*app.view.measure)
}

/// A task's box is square on screen, as tall as the line words are sized for allows, and
/// stands at least 9 px before its words, checked or not. It was 33 by 25 with its words
/// touching it.
#[test]
fn a_tasks_box_is_square_with_air_before_its_words() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("note.md");
    fs::write(
        &path,
        "- plain item\n\n- [ ] Check the spend cap\n- [x] Dry-run by default\n",
    )
    .unwrap();
    let mut app = App::new(dir.path().to_path_buf(), (150, 40));
    airy(&mut app);
    app.open(&path).unwrap();
    let grid = screen(&app);
    let theme = app.view.theme;
    let boxes: Vec<Bounds> = panels(&grid)
        .into_iter()
        .filter(|(_, fill, border, _)| {
            *border == Some(theme.gutter.fg) && fill.is_none()
                || *fill == Some(theme.accent) && *border == Some(theme.accent)
        })
        .map(|(bounds, ..)| bounds)
        .collect();
    assert_eq!(boxes.len(), 2, "a box each");
    for (bounds, words) in boxes.iter().zip(["Check", "Dry"]) {
        let wide = px(bounds.w);
        let (_, high) = tall(*bounds);
        assert!((wide - high).abs() <= 1.0, "square: {wide} by {high}");
        assert!(high >= 18.0, "about a capital's height or more: {high}");
        let air = words_at(&grid, words) - px(bounds.x + bounds.w);
        assert!(air >= 9.0, "{words}: {air} px before its words");
    }
    // The words of every kind of item still line up.
    let bullet = words_at(&grid, "plain");
    assert!((words_at(&grid, "Check") - bullet).abs() < 1.0);
}

/// A status message has the bar up to the details at its other end, as they're painted, and
/// ends in an ellipsis only where even that's too short. With a file maximized, what says so
/// was cut at "to re" with 375 px free.
#[test]
fn a_status_message_uses_the_room_the_details_leave() {
    let (dir, mut app) = project((150, 40));
    app.open(&dir.path().join("alpha.txt")).unwrap();
    app.message.borrow_mut().clear();
    app.view.maximized = Some(Maximized::Editor);
    let grid = screen(&app);
    let said = grid.paint.iter().find_map(|p| match p {
        Paint::Text { text, .. } if text.starts_with("Sidebar and panes hidden") => {
            Some(text.clone())
        }
        _ => None,
    });
    let said = said.expect("the bar says what's hidden");
    assert!(said.ends_with("to restore"), "{said}");
    // One that can't fit ends in an ellipsis, short of the details.
    app.view.maximized = None;
    app.say(format!("Couldn't open {}", "a-very-long-name/".repeat(20)));
    let grid = screen(&app);
    let said = grid.paint.iter().find_map(|p| match p {
        Paint::Text { text, x, .. } if text.starts_with("Couldn't open") => {
            Some((text.clone(), *x))
        }
        _ => None,
    });
    let (said, x) = said.expect("the message");
    assert!(said.ends_with('…'), "{said}");
    let font = cellix_render::Font {
        size: 90,
        ..cellix_render::Font::default()
    };
    let end = px(x) + app.view.measure.width(&said, font) * CELL;
    let (bell, _) = app.status_bell().expect("the bell");
    assert!(
        end <= f32::from(bell) * CELL,
        "{end} px, the bell at {}",
        bell
    );
}

/// With pictures, a program in the pane has a column fewer than the pane, so its last
/// column doesn't stand on the sheet's edge at the window's side; on cells it has them all.
#[test]
fn a_program_in_the_pane_keeps_a_column_of_air_by_the_windows_edge() {
    let (_dir, mut app) = project((150, 40));
    app.run(Command::ListAgents);
    let screen_area = app.dock_screen().unwrap();
    assert_eq!(app.session_size(), Some((screen_area.w - 1, screen_area.h)));
    app.set_measure(Rc::new(CellMeasure));
    let screen_area = app.dock_screen().unwrap();
    assert_eq!(app.session_size(), Some((screen_area.w, screen_area.h)));
}

/// A program in the pane beside the file stands `PROGRAM_AIR` px clear of its sheet's line,
/// as one in the agents layout does of its border: it stood half a column in from the sheet's
/// edge, 7 px from the line in the tour (#126). On either side of the window, and on cells
/// one column in as before.
#[test]
fn a_program_in_the_side_pane_keeps_its_air_from_the_sheets_line() {
    let (_dir, mut app) = project((150, 40));
    app.run(Command::ListAgents);
    let line = measures::line_pixels(&*app.view.measure);
    for left in [false, true] {
        if left {
            app.settings.side_pane = Some("left".to_string());
        }
        assert_eq!(app.pane_on_left(), left);
        let pane = app.dock_area().unwrap();
        let screen_area = app.dock_screen().unwrap();
        let sheet_line = (f32::from(pane.x) + SHEET_EDGE) * CELL + line;
        let air = f32::from(screen_area.x) * CELL - sheet_line;
        assert!(
            air >= 16.0,
            "{air} px from the sheet's line, the pane on the left: {left}"
        );
        assert_eq!(screen_area.right(), pane.right(), "to the pane's end");
        // The program is as wide as what's drawn of it, less the column by the window's side.
        assert_eq!(app.session_size(), Some((screen_area.w - 1, screen_area.h)));
    }
    app.set_measure(Rc::new(CellMeasure));
    let pane = app.dock_area().unwrap();
    assert_eq!(
        app.dock_screen().unwrap().x,
        pane.x + 1,
        "on cells, the column it had"
    );
}

/// The sheet beside the file starts half way across the pane's first column and ends at
/// the window's side; its line is inside each edge, two pixels thick as the painter draws it
/// here. Returns the gaps between those lines' far sides and a band.
fn gaps(app: &App, band: Bounds) -> (f32, f32) {
    let pane = app.dock_area().unwrap();
    let line = measures::line_pixels(&*app.view.measure);
    let left_line = (f32::from(pane.x) + SHEET_EDGE) * CELL + line;
    let right_line = f32::from(pane.right()) * CELL - line;
    (px(band.x) - left_line, right_line - px(band.x + band.w))
}

/// A problem's row names its line, "Ln 2", as the status bar names one: a bare "2" beside
/// the dot read as a count of problems.
#[test]
fn a_problems_row_names_its_line() {
    let (dir, mut app) = project((150, 40));
    let warning = Diagnostic {
        line: 1,
        column: 0,
        message: "unused parameter".to_string(),
        severity: 2,
    };
    let error = Diagnostic {
        line: 3,
        column: 0,
        message: "undeclared count".to_string(),
        severity: 1,
    };
    app.diagnostics
        .insert(dir.path().join("src/lib.rs"), vec![warning, error]);
    app.toggle_problems();
    let grid = screen(&app);
    let row = (0..grid.height())
        .find(|y| grid.row_text(*y).contains("unused parameter"))
        .expect("the problem's row");
    let text = grid.row_text(row);
    assert!(
        text.contains("⚠  Ln 2  unused parameter"),
        "its line, named, and a warning by shape: {text}"
    );
    let row = (0..grid.height())
        .find(|y| grid.row_text(*y).contains("undeclared count"))
        .expect("the error's row");
    let text = grid.row_text(row);
    assert!(
        text.contains("⊗  Ln 4  undeclared count"),
        "an error by shape: {text}"
    );
}

/// A pointed row's band in the pane is 8 px in from the sheet's line on both sides: the
/// Problems list's stood 15 px from it on the left and 6 on the right, the Agents list's 8
/// and 5. A comment's card is as far from the line on its right as on its left.
#[test]
fn bands_and_cards_stand_as_far_in_from_both_sides_of_the_sheet() {
    let (dir, mut app) = project((150, 40));
    let file = dir.path().join("src/lib.rs");
    let problem = Diagnostic {
        line: 0,
        column: 0,
        message: "cannot find value `count`".to_string(),
        severity: 1,
    };
    app.diagnostics.insert(file, vec![problem]);
    app.toggle_problems();
    let grid = screen(&app);
    let y = (0..grid.height())
        .find(|y| grid.row_text(*y).contains("cannot find"))
        .expect("the problem's row");
    app.handle(mouse(MouseKind::Move, app.dock_area().unwrap().x + 6, y));
    let grid = screen(&app);
    let hover = app.view.theme.row_hover;
    let band = panels(&grid)
        .into_iter()
        .find(|(_, fill, ..)| *fill == Some(hover))
        .expect("a band under the pointer")
        .0;
    let (left, right) = gaps(&app, band);
    assert!(
        (7.5..=8.5).contains(&left),
        "Problems: {left} px on the left"
    );
    assert!(
        (7.5..=8.5).contains(&right),
        "Problems: {right} px on the right"
    );
    // The Agents list's rows.
    app.run(Command::ListAgents);
    let grid = screen(&app);
    let y = (0..grid.height())
        .find(|y| grid.row_text(*y).contains("Terminal"))
        .expect("the Terminal row");
    app.handle(mouse(MouseKind::Move, app.dock_area().unwrap().x + 6, y));
    let grid = screen(&app);
    let band = panels(&grid)
        .into_iter()
        .find(|(_, fill, ..)| *fill == Some(hover))
        .expect("a band under the pointer")
        .0;
    let (left, right) = gaps(&app, band);
    // Its left starts under the frame's half column, which the sheet's edge covers.
    assert!(left <= 9.5, "Agents: {left} px on the left");
    assert!(
        (7.5..=8.5).contains(&right),
        "Agents: {right} px on the right"
    );
}

/// A comment's card stands as far from the sheet's line on its right as on its left. It was
/// 8 px on the left and 17 on the right beside the file.
#[test]
fn a_comments_card_is_as_far_from_both_sides_of_the_sheet() {
    let (dir, mut app) = project((150, 40));
    app.open(&dir.path().join("alpha.txt")).unwrap();
    app.add_comment("alpha.txt".to_string(), 0, "worth a look".to_string());
    app.run(Command::ShowComments);
    let grid = screen(&app);
    let card = app.view.theme.popup;
    let found = panels(&grid)
        .into_iter()
        .find(|(_, fill, ..)| *fill == Some(card))
        .expect("a card")
        .0;
    let (left, right) = gaps(&app, found);
    assert!(
        (left - right).abs() <= 1.0,
        "{left} px on the left, {right} on the right"
    );
    assert!(left >= 7.0, "{left}");
    // The list's head stands on the cards' edges: the order's chip starts where a card
    // starts, and Check My Review ends where one ends. They stood 8 px inside on the left
    // and 17 on the right.
    app.add_comment("alpha.txt".to_string(), 0, "and this".to_string());
    let grid = screen(&app);
    let found = panels(&grid)
        .into_iter()
        .find(|(_, fill, ..)| *fill == Some(card))
        .expect("a card")
        .0;
    // Both quiet: the order's chip the first on the left, Check My Review the last on the right.
    let quiet = app.view.theme.quiet_button(app.view.theme.sidebar.bg);
    let head: Vec<Bounds> = panels(&grid)
        .into_iter()
        .filter(|(b, fill, ..)| *fill == Some(quiet) && b.y < found.y && b.x + UNIT >= found.x)
        .map(|(b, ..)| b)
        .collect();
    let order = *head.iter().min_by_key(|b| b.x).expect("the order's chip");
    assert!(
        (px(order.x) - px(found.x)).abs() <= 1.0,
        "the order at {} px, the card at {}",
        px(order.x),
        px(found.x)
    );
    let check = *head
        .iter()
        .max_by_key(|b| b.x + b.w)
        .expect("Check My Review");
    let (end, card_end) = (px(check.x + check.w), px(found.x + found.w));
    assert!(
        (end - card_end).abs() <= 1.0,
        "it ends at {end}, the card at {card_end}"
    );
}

/// The top of a floating thing under a tab row is at least 8 px from the tab row's line:
/// a tooltip under the pane's ⤢ (4 px before), the menu a tab drops (on the line before,
/// then 7 px from its far side), the menu the pane's + drops (on the line), Show Source
/// (4 px under it), and the Find bar over the pane (5 px over it). The line is two pixels
/// thick here, as the painter draws it on a line of 36, and the air counts from its foot.
#[test]
fn nothing_under_a_tab_row_stands_within_8_px_of_its_line() {
    let (dir, mut app) = project((150, 40));
    app.open(&dir.path().join("alpha.txt")).unwrap();
    app.run(Command::ListAgents);
    assert_eq!(measures::line_pixels(&*app.view.measure), 2.0);
    let line = row_top(1) + measures::line_pixels(&*app.view.measure);
    // The tooltip under the button that maximizes the pane.
    let area = app.title_of(app.dock_area().unwrap());
    let button = app.dock.maximize_button(area);
    let on = (button..button + 3).find(|x| app.on_maximize_button(*x, area.y));
    app.handle(mouse(MouseKind::Move, on.expect("the button"), area.y));
    let grid = screen(&app);
    let tip = grid.paint.iter().find_map(|p| match p {
        Paint::Panel {
            bounds,
            shadow: true,
            ..
        } => Some(*bounds),
        _ => None,
    });
    let (top, _) = tall(tip.expect("a tip"));
    assert!(
        top - line >= 8.0,
        "the tip: {} px under the line",
        top - line
    );
    // The menu a tab drops.
    app.handle(mouse(MouseKind::Move, 0, 20));
    let (_, x, _) = app
        .visible_tabs()
        .into_iter()
        .next()
        .expect("the file's tab");
    app.handle(mouse(MouseKind::Right, x + 1, 0));
    assert!(matches!(app.view.overlay, Overlay::Menu(_)), "a menu");
    let grid = screen(&app);
    let menu = grid.paint.iter().find_map(|p| match p {
        Paint::Panel {
            bounds,
            shadow: true,
            ..
        } => Some(*bounds),
        _ => None,
    });
    let panel = menu.expect("its panel");
    let (top, _) = tall(panel);
    assert!(
        top - line >= 8.0,
        "the menu: {} px under the line",
        top - line
    );
    // And its first words as far under its top as every menu's are.
    let words = grid.paint.iter().find_map(|p| match p {
        Paint::Text { y, text, .. } if text == "Close" => Some(*y),
        _ => None,
    });
    let over = (words.expect("its first row") - panel.y) as f32 / UNIT as f32;
    assert!(
        (over - cellix_components::menu::PADDING).abs() < 0.02,
        "{over} rows over its first row"
    );
    app.view.overlay = Overlay::None;
    // The menu the pane's + drops.
    let area = app.title_of(app.dock_area().unwrap());
    let plus = app.dock.plus_x(area);
    app.handle(mouse(MouseKind::Left, plus + 1, area.y));
    assert!(matches!(app.view.overlay, Overlay::Menu(_)), "the + menu");
    let grid = screen(&app);
    let menu = grid.paint.iter().find_map(|p| match p {
        Paint::Panel {
            bounds,
            shadow: true,
            ..
        } => Some(*bounds),
        _ => None,
    });
    let (top, _) = tall(menu.expect("its panel"));
    assert!(
        top - line >= 8.0,
        "the + menu: {} px under the line",
        top - line
    );
    app.view.overlay = Overlay::None;
    // Find over a list in the pane.
    app.view.overlay = Overlay::Find(Find {
        listed: true,
        looked: Looked::Pane,
        ..Find::default()
    });
    let bar = app.find_bar();
    assert_eq!(
        bar.y,
        app.dock_screen().unwrap().y + 1,
        "a row under the tab row"
    );
    let grid = screen(&app);
    let raised = grid.paint.iter().find_map(|p| match p {
        Paint::Panel {
            bounds,
            shadow: true,
            ..
        } if bounds.y >= i32::from(bar.y - 1) * UNIT => Some(*bounds),
        _ => None,
    });
    let (top, _) = tall(raised.expect("the bar's panel"));
    assert!(
        top - line >= 8.0,
        "the Find bar: {} px under the line",
        top - line
    );
}

/// Show Source stands on the row under the tab row, as far under the tab row's line as its
/// end is from the line down the sheet's side, more than 8 px: as tall as the row's control
/// it stood 4 px under the line, and then 7 under it against 16 from the side.
#[test]
fn show_source_keeps_clear_of_the_tab_line() {
    let dir = tempfile::tempdir().unwrap();
    let path: PathBuf = dir.path().join("data.csv");
    fs::write(&path, "a,b\n1,2\n").unwrap();
    let mut app = App::new(dir.path().to_path_buf(), (150, 40));
    airy(&mut app);
    app.open(&path).unwrap();
    let Some((cell, _)) = app.page_switch() else {
        panic!("a page with a switch");
    };
    let grid = screen(&app);
    let chip = panels(&grid)
        .into_iter()
        .find(|(bounds, fill, ..)| {
            fill.is_some()
                && bounds.y < 2 * UNIT
                && bounds.y >= UNIT
                && bounds.x >= i32::from(cell.x) * UNIT
                && bounds.x < i32::from(cell.right()) * UNIT
        })
        .expect("its chip");
    assert!(chip.3, "a button inside its row");
    let (top, _) = cellix_render::inset(chip.0.y, chip.0.h, ROW, LINE);
    let line = measures::line_pixels(&*app.view.measure);
    let under = top - (row_top(1) + line);
    let side = f32::from(app.main_area().right()) * CELL - line - px(chip.0.x + chip.0.w);
    assert!(under >= 8.0, "{under} px under the line");
    assert!(
        (under - side).abs() <= 2.0,
        "{under} px under the line, {side} from the side"
    );
}

/// The scrollbar beside Show Source starts 8 px under the button's foot, its thumb at the top
/// of the page as well as further down: at the top it stood 2 px under the button and 5 px
/// right of it (0.11.0's release check, P3, 65 and 66).
#[test]
fn the_scrollbar_starts_clear_of_show_source() {
    let dir = tempfile::tempdir().unwrap();
    let path: PathBuf = dir.path().join("data.csv");
    let rows: String = (0..200).map(|n| format!("{n},{}\n", n * 2)).collect();
    fs::write(&path, format!("a,b\n{rows}")).unwrap();
    let mut app = App::new(dir.path().to_path_buf(), (150, 40));
    airy(&mut app);
    // With a minimap there's no scrollbar.
    app.settings.minimap = Some(false);
    app.open(&path).unwrap();
    let Some((cell, _)) = app.page_switch() else {
        panic!("a page with a switch");
    };
    let thumb_top = |app: &App| {
        let grid = screen(app);
        let scrollbar = app.view.theme.scrollbar;
        let thumb = panels(&grid)
            .into_iter()
            .find(|(_, fill, ..)| *fill == Some(scrollbar))
            .expect("a thumb: the page is longer than the pane");
        let chip = panels(&grid)
            .into_iter()
            .find(|(bounds, fill, _, inset)| {
                fill.is_some()
                    && *inset
                    && bounds.x >= i32::from(cell.x) * UNIT
                    && bounds.x < i32::from(cell.right()) * UNIT
            })
            .expect("Show Source's chip");
        let (top, height) = cellix_render::inset(chip.0.y, chip.0.h, ROW, LINE);
        (
            tall(thumb.0).0,
            top + height,
            px(thumb.0.x),
            px(chip.0.x + chip.0.w),
        )
    };
    let (thumb, foot, x, end) = thumb_top(&app);
    assert!(
        x > end,
        "the scrollbar is right of the button: {x} and {end}"
    );
    assert!(
        thumb - foot >= 8.0 - 0.5,
        "at the top, {} px under the button",
        thumb - foot
    );
    // Scrolled a little, the thumb is still on its track, under the button.
    for _ in 0..2 {
        app.handle(mouse(MouseKind::ScrollDown, 40, 20));
    }
    let (moved, foot, ..) = thumb_top(&app);
    assert!(moved >= thumb, "the thumb went down: {moved} from {thumb}");
    assert!(
        moved - foot >= 8.0 - 0.5,
        "{} px under the button",
        moved - foot
    );
}

/// Find's marks in a list are put in under the letters they mark, which moves along what's
/// painted after them; the status bar's paint, which the bar at the foot moves with its row
/// later, is still the status bar's alone. Its range had slipped a step back, and the pane's
/// foot line went down 20 px with the bar.
#[test]
fn finds_marks_in_a_list_leave_the_status_bars_paint_its_own() {
    let (dir, mut app) = project((150, 40));
    app.view.show_sidebar = false;
    app.open(&dir.path().join("alpha.txt")).unwrap();
    for n in 1..=3 {
        let text = format!("note {n} about needles");
        app.add_comment("alpha.txt".to_string(), 0, text);
    }
    app.run(Command::ShowComments);
    let panel = app.dock_panel().unwrap();
    app.handle(mouse(MouseKind::Left, panel.x + 3, panel.y));
    app.handle(mouse(MouseKind::Up, panel.x + 3, panel.y));
    app.handle(Event::Key(cellix_input::KeyEvent::ctrl('f')));
    assert!(matches!(&app.view.overlay, Overlay::Find(find) if find.listed));
    for c in "needles".chars() {
        app.handle(Event::Key(cellix_input::KeyEvent::plain(Key::Char(c))));
    }
    let grid = screen(&app);
    let marks = grid
        .paint
        .iter()
        .filter(|p| matches!(p, Paint::Panel { radius: 8, .. }))
        .count();
    assert!(marks >= 3, "marks behind the letters: {marks}");
    let (from, to) = app.view.status_paint.get();
    assert!(from < to, "the status bar painted");
    let bar = i32::from(app.size().1 - 1) * UNIT;
    for paint in &grid.paint[from..to] {
        let y = match paint {
            Paint::Text { y, .. } => *y,
            Paint::Panel { bounds, .. }
            | Paint::Hairline { bounds, .. }
            | Paint::Icon { bounds, .. }
            | Paint::Spinner { bounds, .. } => bounds.y + bounds.h / 2,
            _ => bar,
        };
        assert!(
            y >= bar - UNIT / 2,
            "{paint:?} isn't the status bar's, on row {}",
            y / UNIT
        );
    }
}

/// The raised panel painted last: a floating bar's or a panel's, as bounds.
fn last_raised(grid: &Grid) -> Bounds {
    let found = grid.paint.iter().rev().find_map(|p| match p {
        Paint::Panel {
            bounds,
            shadow: true,
            ..
        } => Some(*bounds),
        _ => None,
    });
    found.expect("a raised panel")
}

/// Where the painted words starting with `start` stand: their row's top in pixels.
fn words_top(grid: &Grid, start: &str) -> f32 {
    let y = grid.paint.iter().find_map(|p| match p {
        Paint::Text { y, text, .. } if text.starts_with(start) => Some(*y),
        _ => None,
    });
    y.unwrap_or_else(|| panic!("no words {start:?}")) as f32 * ROW / UNIT as f32
}

/// Boxes hold what they hold in the middle: the New file prompt has as much over its
/// question's capitals as under its box (19 px and 10), the symbols panel as much under its
/// last line as over its buttons (13 and 20), and Find over a list in the pane starts its
/// box where the chevron would be and ends where the list's words do (a 54 px empty slot,
/// and 17 px past them).
#[test]
fn boxes_hold_what_they_hold_in_their_middle() {
    let (dir, mut app) = project((150, 40));
    app.open(&dir.path().join("alpha.txt")).unwrap();
    let (caps, tails) = measures::words_in_row(&*app.view.measure).unwrap();
    // The New file prompt.
    app.menu_action(MenuAction::NewFile(dir.path().to_path_buf()));
    assert!(matches!(app.view.overlay, Overlay::Prompt(_)));
    let grid = screen(&app);
    let bar = last_raised(&grid);
    let (top, high) = tall(bar);
    let over = words_top(&grid, "New file") + caps - top;
    let field = panels(&grid)
        .into_iter()
        .filter(|(b, fill, ..)| *fill == Some(app.view.theme.input) && b.y > bar.y)
        .map(|(b, ..)| b)
        .next()
        .expect("its box");
    let (field_top, field_high) = tall(field);
    let under = top + high - (field_top + field_high);
    assert!(
        (over - under).abs() <= 2.0,
        "{over} px over the question, {under} under the box"
    );
    // Its sides off the file's sheet's line.
    let line = f32::from(app.main_area().x) * CELL;
    let left = px(bar.x);
    assert!(
        (left - line).abs() >= measures::LINE_AIR,
        "{left} by {line}"
    );
    app.view.overlay = Overlay::None;
    // The symbols panel.
    let panel =
        crate::panels::MathPanel::new((30, 4), &*app.view.measure, &crate::card_page::Pages);
    app.view.overlay = Overlay::Math(panel);
    let grid = screen(&app);
    let raised = last_raised(&grid);
    let (top, high) = tall(raised);
    // Its last line: the symbol's name and source, the lowest words painted on it.
    let last = grid
        .paint
        .iter()
        .filter_map(|p| match p {
            Paint::Text { y, x, .. }
                if *y >= raised.y
                    && *y < raised.y + raised.h
                    && *x >= raised.x
                    && *x < raised.x + raised.w =>
            {
                Some(*y)
            }
            _ => None,
        })
        .max()
        .expect("its words");
    let under = top + high - (last as f32 * ROW / UNIT as f32 + tails);
    let side = 1.2 * CELL;
    assert!(
        (under - side).abs() <= 2.0,
        "{under} px under its last line, {side} round its buttons"
    );
    app.view.overlay = Overlay::None;
}

/// Find over a list in the pane has no chevron, and its box starts where the chevron would
/// be; the bar ends where the list's words do, two columns from the pane's side.
#[test]
fn find_over_a_list_starts_its_box_at_its_edge() {
    let (dir, mut app) = project((150, 40));
    app.open(&dir.path().join("alpha.txt")).unwrap();
    app.add_comment("alpha.txt".to_string(), 0, "needles".to_string());
    app.run(Command::ShowComments);
    app.view.overlay = Overlay::Find(Find {
        listed: true,
        looked: Looked::Pane,
        ..Find::default()
    });
    let bar = app.find_bar();
    let screen_area = app.dock_screen().unwrap();
    assert_eq!(bar.right() + 2, screen_area.right(), "two columns in");
    let grid = screen(&app);
    let field = panels(&grid)
        .into_iter()
        .filter(|(b, fill, ..)| {
            *fill == Some(app.view.theme.input) && b.y >= i32::from(bar.y) * UNIT
        })
        .map(|(b, ..)| b)
        .next()
        .expect("its box");
    // A column in, and the box's own line inside its cells, where the chevron's room put it
    // three and a half columns in.
    assert!(
        px(field.x) - f32::from(bar.x) * CELL <= CELL + 4.0,
        "the box at {} px, the bar at {}",
        px(field.x),
        f32::from(bar.x) * CELL
    );
}

/// The rows `rows` of what's drawn, as the tour's terminal shows them: each pixel row's
/// colours, from the window's left edge.
fn picture(grid: &Grid, rows: std::ops::Range<u16>) -> Vec<Vec<Rgb>> {
    use cellix_render::{Rasterizer, SoftwareRasterizer};
    let mut rasterizer = SoftwareRasterizer::new(17, 50)
        .expect("fonts are in the binary")
        .with_type_row(36);
    let mut out = Vec::new();
    for y in rows {
        let image = rasterizer.row(grid, y);
        for line in 0..image.height {
            let pixels = (0..image.width)
                .map(|x| {
                    let at = (line * image.width + x) * 3;
                    Rgb(image.rgb[at], image.rgb[at + 1], image.rgb[at + 2])
                })
                .collect();
            out.push(pixels);
        }
    }
    out
}

/// Whether two colours are apart by more than a hair.
fn apart(a: Rgb, b: Rgb) -> bool {
    let d = |p: u8, q: u8| p.abs_diff(q) > 24;
    d(a.0, b.0) || d(a.1, b.1) || d(a.2, b.2)
}

/// A card's air in pixels, measured in its picture: over its title's capitals, under its
/// buttons, and between what's last over its buttons and them. `area` is its cells, `main`
/// its main button's colour.
fn card_air(app: &App, area: Rect, main: Rgb) -> (usize, usize, usize) {
    let grid = screen(app);
    let rows = picture(&grid, area.y..area.bottom());
    let popup = app.view.theme.popup;
    // Down its right side, past its words: the panel's own colour from its top to its foot.
    let side = usize::from(area.right()) * 17 - 12;
    let inside: Vec<usize> = (0..rows.len())
        .filter(|y| rows[*y][side] == popup)
        .collect();
    let (top, foot) = (inside[0], inside[inside.len() - 1]);
    let (from, to) = (
        usize::from(area.x) * 17 + 24,
        usize::from(area.right()) * 17 - 24,
    );
    // A command's box counts whole, though its ground is a hair from the card's.
    let pill = app.view.theme.code_bg;
    let inked = |y: usize| {
        let row = &rows[y][from..to];
        row.iter().any(|p| apart(*p, popup)) || row.iter().filter(|p| **p == pill).count() >= 20
    };
    let caps = (top..foot).find(|y| inked(*y)).expect("its title");
    // Its buttons' rows: the main one's colour or a quiet one's, whole. The blended row at
    // their edge isn't counted as words.
    let quiet = app.view.theme.quiet_button(popup);
    let button_rows: Vec<usize> = (top..foot)
        .filter(|y| {
            let row = &rows[*y][from..to];
            row.iter().filter(|p| **p == main || **p == quiet).count() >= 20
        })
        .collect();
    let (button, button_foot) = (button_rows[0], button_rows[button_rows.len() - 1]);
    let over = (caps..button - 1)
        .rev()
        .find(|y| inked(*y))
        .expect("its words");
    (caps - top, foot - button_foot, button - over - 1)
}

/// A card has a dialog's air round it: as much over its title's capitals and under its
/// buttons as at its sides, 24 px from its line (this counts from the first row inside it, so
/// 21 to 27), and 24 px between its words, or the box of a command, and its buttons. The
/// install card had 21 over and under and 17 over its buttons, the logout card 11 under its
/// command's box, against 34 px at their sides.
#[test]
fn a_card_has_a_dialogs_air_round_it() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("Main.java"), "class Main {}\n").unwrap();
    let mut app = App::new(dir.path().to_path_buf(), (120, 30));
    airy(&mut app);
    // Its last line says what Install runs. The air is read off the ink, so the line has a
    // letter with a tail, as the line before it had: "Runs exit 0" ends at its baseline, and
    // read 28 px from it.
    app.server_install = Some("sleep 0".to_string());
    app.open(&dir.path().join("Main.java")).unwrap();
    app.servers.clear();
    app.note_missing("Java");
    let button = app.view.theme.button;
    let (over, under, gap) = card_air(&app, app.offer_area(), button);
    assert!((21..=27).contains(&over), "{over} px over its title");
    assert!(over.abs_diff(under) <= 3, "{over} px over, {under} under");
    assert!((22..=27).contains(&gap), "{gap} px over its buttons");
    // The logout card, whose command's box is last over its buttons.
    app.not_now.push("Java".to_string());
    app.linger = Linger::Offered;
    let (over, under, gap) = card_air(&app, app.linger_area(), button);
    assert!((21..=27).contains(&over), "{over} px over its title");
    assert!(over.abs_diff(under) <= 3, "{over} px over, {under} under");
    assert!(
        (22..=27).contains(&gap),
        "{gap} px from its box to its buttons"
    );
}

/// A card over the side pane stands 16 px from the pane's lines on both sides with its words
/// 24 px of its ground in, its buttons ending as far in from its right, and a command's box on
/// those insets, ending with the buttons, with the command 12 px into it (the release review of
/// next: 12 px outside the words, the box ran 22 px past the buttons). The install, logout and
/// stopped-session cards stood 24 px from the pane's left line and 33 from its right with their
/// words 33 px in; the logout card's box had its edge on its
/// words' column, 12 px from its own words, and then 16 px outside it, 8 px inside the card's
/// edge (0.11.0's release check, P5).
#[test]
fn a_card_over_the_pane_stands_16_px_from_its_sides_with_its_words_24_in() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("Main.java"), "class Main {}\n").unwrap();
    let mut app = App::new(dir.path().to_path_buf(), (150, 40));
    airy(&mut app);
    app.server_install = Some("exit 0".to_string());
    app.open(&dir.path().join("Main.java")).unwrap();
    app.run(Command::ListAgents);
    app.servers.clear();
    app.note_missing("Java");
    let buttons = [
        app.view.theme.button,
        app.view.theme.quiet_button(app.view.theme.popup),
    ];
    // The card under `title`: its panel, and where its words start, in pixels.
    let card = |app: &App, grid: &Grid, title: &str| {
        let words = words_at(grid, title);
        let found = grid.paint.iter().rev().find_map(|p| match p {
            Paint::Panel {
                bounds,
                shadow: true,
                ..
            } if px(bounds.x) <= words && words < px(bounds.x + bounds.w) && bounds.h > UNIT => {
                Some(*bounds)
            }
            _ => None,
        });
        let found = found.unwrap_or_else(|| panic!("{title}'s card"));
        let (left, right) = gaps(app, found);
        assert!(
            (14.5..=17.5).contains(&left),
            "{title}: {left} px from the pane's left"
        );
        assert!(
            (14.5..=17.5).contains(&right),
            "{title}: {right} px from its right"
        );
        let inside = words - px(found.x);
        assert!(
            (22.5..=26.5).contains(&inside),
            "{title}: its words {inside} px in"
        );
        // Its buttons end at least 24 px of its ground in from its right, its line and the
        // blended pixel inside it past that, as its words' ink starts from its left (their
        // cells start 25.5 px in).
        let room = measures::CARD_INSET + CARD_LINE_INK;
        for (bounds, fill, ..) in panels(grid) {
            let within = bounds.x >= found.x && bounds.x + bounds.w <= found.x + found.w;
            if within && bounds.h < UNIT && fill.is_some_and(|f| buttons.contains(&f)) {
                let end = px(found.x + found.w) - px(bounds.x + bounds.w);
                assert!(
                    end >= room - 0.5,
                    "{title}: a button ends {end} px from its right"
                );
            }
        }
        (found, words)
    };
    let grid = screen(&app);
    card(&app, &grid, "Install Java");
    // The logout card, whose command stands in a box.
    app.not_now.push("Java".to_string());
    app.linger = Linger::Offered;
    let grid = screen(&app);
    let (_, words) = card(&app, &grid, "Agents here stop");
    let well = panels(&grid)
        .into_iter()
        .find(|(_, fill, ..)| *fill == Some(app.view.theme.input))
        .expect("the command's box")
        .0;
    // The box on the card's insets, 24 px of its ground in from both its sides past its line
    // and the blended pixel, ending with the buttons, the command 12 px into it.
    let (card, _) = card(&app, &grid, "Agents here stop");
    let (inside, inside_right) = (
        px(well.x) - px(card.x),
        px(card.x + card.w) - px(well.x + well.w),
    );
    let room = measures::CARD_INSET + CARD_LINE_INK;
    assert!(
        (inside - room).abs() <= 1.0 && (inside_right - room).abs() <= 1.0,
        "the box {inside} and {inside_right} px inside the card"
    );
    let command = words_at(&grid, "loginctl") - px(well.x);
    assert!(
        (command - 12.0).abs() <= 1.0,
        "the command {command} px into its box, by {words} words"
    );
}

/// A card in a sheet's corner stands as far over the line at its sheet's foot as its side
/// stands from the sheet's side: 16 px over the side pane, where the install and logout cards
/// floated 79 px over the pane's foot (0.11.0's release check, P6), and over the file as far as
/// from the file's side. Its buttons go down with it, and a press on the foot of one, painted
/// under its row, takes it.
#[test]
fn a_corner_card_stands_as_far_over_its_sheets_foot_as_from_its_side() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("Main.java"), "class Main {}\n").unwrap();
    let mut app = App::new(dir.path().to_path_buf(), (150, 40));
    airy(&mut app);
    app.server_install = Some("exit 0".to_string());
    app.open(&dir.path().join("Main.java")).unwrap();
    app.servers.clear();
    app.note_missing("Java");
    let line = measures::line_pixels(&*app.view.measure);
    // The raised panel holding `title`: how far its foot is over the line at the foot of
    // `sheet`, and its side from the line at the sheet's side.
    let air = |app: &App, title: &str, sheet: Rect| {
        let grid = screen(app);
        let words = words_at(&grid, title);
        let found = grid.paint.iter().rev().find_map(|p| match p {
            Paint::Panel {
                bounds,
                shadow: true,
                ..
            } if px(bounds.x) <= words && words < px(bounds.x + bounds.w) && bounds.h > UNIT => {
                Some(*bounds)
            }
            _ => None,
        });
        let card = found.unwrap_or_else(|| panic!("{title}'s card"));
        let foot = (card.y + card.h) as f32 * ROW / UNIT as f32;
        let under = f32::from(sheet.bottom()) * ROW - line - foot;
        let side = f32::from(sheet.right()) * CELL - line - px(card.x + card.w);
        (under, side)
    };
    let (under, side) = air(&app, "Install Java", app.main_area());
    assert!(
        side > 8.0 && (under - side).abs() <= 1.5,
        "over the file: {under} px over its foot, {side} from its side"
    );
    app.run(Command::ListAgents);
    let pane = app.dock_area().expect("the side pane");
    let (under, side) = air(&app, "Install Java", pane);
    assert!(
        (14.0..=17.5).contains(&under) && (under - side).abs() <= 1.5,
        "over the pane: {under} px over its foot, {side} from its side"
    );
    // Not Now's foot is painted a tenth of a row into the row under its cells.
    let row = app.offer_button_row();
    let (_, cells, x) = app
        .offer_buttons()
        .into_iter()
        .find(|(label, ..)| *label == "Not Now")
        .expect("Not Now");
    let x = x + cells.chars().count() as u16 / 2;
    let press = |kind| {
        Event::Mouse(MouseEvent {
            kind,
            x,
            y: row + 1,
            fine_x: f32::from(x) + 0.5,
            fine_y: f32::from(row) + 1.1,
            mods: Mods::default(),
        })
    };
    app.handle(press(MouseKind::Left));
    app.handle(press(MouseKind::Up));
    assert!(
        app.not_now.iter().any(|l| l == "Java"),
        "the press took Not Now"
    );
    // The logout card, over the pane too.
    app.linger = Linger::Offered;
    let (under, side) = air(&app, "Agents here stop", pane);
    assert!(
        (14.0..=17.5).contains(&under) && (under - side).abs() <= 1.5,
        "the logout card: {under} px over the pane's foot, {side} from its side"
    );
}

/// A card that asks has its buttons at its right, ending where its words do, the answer last
/// and rightmost, one gap between each: the install and logout cards had them from their
/// words' left edge with the answer first, the card asking to start an agent the other way
/// round (0.11.0's polish review). The filled one is painted rightmost, and a press lands on
/// the button painted there.
#[test]
fn a_cards_buttons_end_at_its_right_with_the_answer_last() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("Main.java"), "class Main {}\n").unwrap();
    let mut app = App::new(dir.path().to_path_buf(), (150, 40));
    airy(&mut app);
    app.server_install = Some("exit 0".to_string());
    app.open(&dir.path().join("Main.java")).unwrap();
    app.servers.clear();
    app.note_missing("Java");
    let wide = |cells: &str| cells.chars().count() as u16;
    let area = app.offer_area();
    let buttons = app.offer_buttons();
    let labels: Vec<&str> = buttons.iter().map(|(label, ..)| label.as_str()).collect();
    let mut order = app.offer_labels();
    order.reverse();
    assert_eq!(labels, order, "the answer last");
    let (_, cells, x) = buttons.last().unwrap();
    assert_eq!(
        x + wide(cells),
        area.right() - 2,
        "ending where the words do"
    );
    for pair in buttons.windows(2) {
        assert_eq!(
            pair[0].2 + wide(&pair[0].1) + BUTTON_GAP,
            pair[1].2,
            "one gap"
        );
    }
    // The filled one is the rightmost painted.
    let grid = screen(&app);
    let row = i32::from(app.offer_button_row()) * UNIT;
    let chips: Vec<(Bounds, Option<Rgb>)> = panels(&grid)
        .into_iter()
        .filter(|(b, ..)| b.h < UNIT && b.y >= row - UNIT / 2 && b.y < row + UNIT && b.w > UNIT)
        .map(|(b, fill, ..)| (b, fill))
        .collect();
    let right = chips
        .iter()
        .max_by_key(|(b, _)| b.x + b.w)
        .expect("its buttons");
    assert_eq!(
        right.1,
        Some(app.view.theme.button),
        "the filled one rightmost: {chips:?}"
    );
    // The logout card's too, under it.
    app.not_now.push("Java".to_string());
    app.linger = Linger::Offered;
    let area = app.linger_area();
    let placed = app.linger_buttons();
    let (cells, x) = placed.last().unwrap();
    assert_eq!(LINGER_BUTTONS[2], "Turn On");
    assert_eq!(x + wide(cells), area.right() - 2);
    // A press on Copy Command, now in the middle, takes Copy Command.
    let (cells, x) = &placed[1];
    let at = x + wide(cells) / 2;
    let y = app.linger_button_row();
    app.handle(mouse(MouseKind::Left, at, y));
    app.handle(mouse(MouseKind::Up, at, y));
    assert!(app.view.outgoing_clipboard.is_some(), "Copy Command copied");
}

/// A row of a list that holds a button is washed its whole height when pointed at, so the
/// button on it has 8 px and more of the wash over and under it: Problems' Ask Agent, as a
/// language server's Install in Settings. In a wash of 39 px set in from the row, Ask Agent's
/// foot lay on the wash's once it went down onto the row's baseline (the polish review).
/// Measured in the picture.
#[test]
fn a_pointed_row_with_a_button_is_washed_whole_round_it() {
    let (dir, mut app) = project((150, 40));
    let problem = Diagnostic {
        line: 0,
        column: 0,
        message: "cannot find value".to_string(),
        severity: 1,
    };
    app.diagnostics
        .insert(dir.path().join("src/lib.rs"), vec![problem]);
    app.toggle_problems();
    let text = screen(&app).text();
    let (y, line) = text
        .lines()
        .enumerate()
        .find(|(_, line)| line.contains("cannot find"))
        .expect("the problem's row");
    let x = line[..line.find("cannot find").unwrap()].chars().count();
    let y = u16::try_from(y).unwrap();
    app.handle(mouse(MouseKind::Move, u16::try_from(x).unwrap(), y));
    let (chip, ..) = app.problem_ask_at(y).expect("Ask Agent");
    let grid = screen(&app);
    let rows = picture(&grid, y..y + 1);
    let wash = app.view.theme.row_hover;
    let quiet = app.view.theme.quiet_button(wash);
    // Down a column inside the button, clear of its corners and its words.
    let column: Vec<Rgb> = rows
        .iter()
        .map(|row| row[usize::from(chip.x) * 17 + 12])
        .collect();
    let button: Vec<usize> = (0..column.len()).filter(|y| column[*y] == quiet).collect();
    let (top, foot) = (button[0], *button.last().expect("its chip"));
    let washed = |range: std::ops::Range<usize>| range.into_iter().all(|y| column[y] == wash);
    assert!(
        washed(0..top.saturating_sub(1)) && washed(foot + 2..column.len()),
        "the wash the whole row round it: {column:?}"
    );
    let under = column.len() - 1 - foot;
    assert!(
        top >= 8 && under >= 8,
        "{top} px of the wash over the button and {under} under it"
    );
}

/// Every floating card keeps 24 px of its ground inside its line: its words' ink starts that
/// far from its left, its last button ends that far from its right, its title's capitals stand
/// that far under its top and its buttons' foot that far over its foot, over the file and over
/// the side pane alike, so from its edge, past its line and the blended pixel inside it, 26.
/// The install card over the file had 32 and 29, and over the pane its buttons ended 32 to 34
/// px from its right (the release review of next); at 24 from the edge they kept 22 of ground.
/// (`card_air` counts from the first row of ground, so its 21 to 27 is 24 within a few rows'
/// rounding.)
#[test]
fn every_floating_card_keeps_24_px_inside_its_edges() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("Main.java"), "class Main {}\n").unwrap();
    let mut app = App::new(dir.path().to_path_buf(), (150, 40));
    airy(&mut app);
    app.server_install = Some("exit 0".to_string());
    app.open(&dir.path().join("Main.java")).unwrap();
    app.servers.clear();
    app.note_missing("Java");
    let sides = |app: &App, title: &str| {
        let grid = screen(app);
        let words = words_at(&grid, title);
        let card = grid
            .paint
            .iter()
            .rev()
            .find_map(|p| match p {
                Paint::Panel {
                    bounds,
                    shadow: true,
                    ..
                } if px(bounds.x) <= words
                    && words < px(bounds.x + bounds.w)
                    && bounds.h > UNIT =>
                {
                    Some(*bounds)
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("{title}'s card"));
        let ends = panels(&grid)
            .into_iter()
            .filter(|(b, fill, ..)| {
                let inside = b.y > card.y && b.y < card.y + card.h;
                fill.is_some() && b.h < UNIT && b.w > UNIT && inside && b.x > card.x
            })
            .map(|(b, ..)| px(b.x + b.w))
            .fold(0.0, f32::max);
        (words - px(card.x), px(card.x + card.w) - ends)
    };
    let main = app.view.theme.button;
    let room = measures::CARD_INSET + CARD_LINE_INK;
    for over_pane in [false, true] {
        if over_pane {
            app.run(Command::ListAgents);
        }
        let (left, right) = sides(&app, "Install Java");
        assert!(
            (22.5..=26.5).contains(&left) && (right - room).abs() <= 1.0,
            "the install card: words {left} px in, buttons {right} px from its right"
        );
        let (over, under, _) = card_air(&app, app.offer_area(), main);
        assert!(
            (20..=27).contains(&over) && (20..=27).contains(&under) && over.abs_diff(under) <= 3,
            "the install card: {over} px over its title, {under} under its buttons"
        );
    }
    app.not_now.push("Java".to_string());
    app.linger = Linger::Offered;
    let (left, right) = sides(&app, "Agents here stop");
    assert!(
        (22.5..=26.5).contains(&left) && (right - room).abs() <= 1.0,
        "the logout card: words {left} px in, buttons {right} px from its right"
    );
    // The Ask card, its question's field on the same insets as its title and its buttons:
    // a column into its cells, the field reached 20 px from its line and its title 33
    // (the release review of 0.12.0, q1-ask-field). A stand-in for Claude Code, so it asks;
    // nothing runs it.
    app.linger = Linger::Settled;
    let bin = dir.path().join("bin");
    fs::create_dir(&bin).unwrap();
    crate::test_program::write_program(&bin.join("claude"), "#!/bin/sh\nexit 0\n").unwrap();
    app.side_path = Some(bin.into_os_string());
    app.run(Command::AskAgent);
    let (left, right) = sides(&app, "Ask Claude");
    assert!(
        (22.5..=26.5).contains(&left) && (right - room).abs() <= 1.0,
        "the Ask card: words {left} px in, buttons {right} px from its right"
    );
    let grid = screen(&app);
    let words = words_at(&grid, "Ask Claude");
    let card = (grid.paint.iter().rev())
        .find_map(|p| match p {
            Paint::Panel {
                bounds,
                shadow: true,
                ..
            } if px(bounds.x) <= words && words < px(bounds.x + bounds.w) => Some(*bounds),
            _ => None,
        })
        .expect("the Ask card");
    let field = (grid.paint.iter())
        .find_map(|p| match p {
            Paint::Panel {
                bounds,
                fill: Some(fill),
                border: Some(_),
                ..
            } if *fill == app.view.theme.popup_input() && bounds.y > card.y => Some(*bounds),
            _ => None,
        })
        .expect("its field");
    let (from_left, from_right) = (
        px(field.x) - px(card.x),
        px(card.x + card.w) - px(field.x + field.w),
    );
    assert!(
        (from_left - room).abs() <= 1.0 && (from_right - room).abs() <= 1.0,
        "the Ask card's field: {from_left} px from its left, {from_right} from its right"
    );
}

/// The table picker's squares stand as far from its top as from its sides: on its first row
/// they were 7 px from its top and 20 from its sides.
#[test]
fn a_panels_grid_is_as_far_from_its_top_as_its_sides() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("note.md");
    fs::write(&path, "# Title\n\nSome words.\n").unwrap();
    let mut app = App::new(dir.path().to_path_buf(), (150, 40));
    airy(&mut app);
    app.open(&path).unwrap();
    let picker = TablePicker::new((40, 3), &*app.view.measure);
    let area = picker.area();
    app.view.overlay = Overlay::TablePicker(picker);
    let grid = screen(&app);
    let squares: Vec<Bounds> = panels(&grid)
        .into_iter()
        .filter(|(bounds, _, border, _)| {
            border.is_some() && bounds.y >= i32::from(area.y) * UNIT && bounds.h < UNIT
        })
        .map(|(bounds, ..)| bounds)
        .collect();
    let first = squares.first().expect("the squares");
    let side = px(first.x) - f32::from(area.x) * CELL;
    let (top, _) = tall(*first);
    let above = top - row_top(area.y);
    assert!(
        (above - side).abs() <= 3.0,
        "{above} px over, {side} beside"
    );
    // A press on the first square still picks one by one.
    app.handle(mouse(MouseKind::Move, area.x + 2, area.y));
    let Overlay::TablePicker(picker) = &app.view.overlay else {
        panic!("still open");
    };
    let fine = (top + 4.0) / ROW;
    assert_eq!(picker.size_at(area.x + 2, fine), Some((1, 1)));
}

/// The table picker's label stands on the squares' left edge, its capitals 24 px under them
/// and its words 22 px over the panel's foot: it stood 15 px right of their edge, 59 px under
/// them and 12 over the foot (0.11.0's release review, B7, 48-table-picker).
#[test]
fn the_table_pickers_label_stands_under_its_squares() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("note.md");
    fs::write(&path, "# Title\n\nSome words.\n").unwrap();
    let mut app = App::new(dir.path().to_path_buf(), (150, 40));
    airy(&mut app);
    app.open(&path).unwrap();
    let picker = TablePicker::new((40, 3), &*app.view.measure);
    let area = picker.area();
    app.view.overlay = Overlay::TablePicker(picker);
    let grid = screen(&app);
    let theme = app.view.theme;
    let squares: Vec<Bounds> = panels(&grid)
        .into_iter()
        .filter(|(bounds, _, border, _)| {
            border.is_some() && bounds.y >= i32::from(area.y) * UNIT && bounds.h < UNIT
        })
        .map(|(bounds, ..)| bounds)
        .collect();
    let left = px(squares.first().expect("the squares").x);
    let (top, high) = tall(*squares.last().unwrap());
    let under_squares = top + high;
    let panel = grid
        .paint
        .iter()
        .find_map(|p| match p {
            Paint::Panel {
                bounds,
                shadow: true,
                fill: Some(fill),
                ..
            } if *fill == theme.popup => Some(*bounds),
            _ => None,
        })
        .expect("the picker's panel");
    let (panel_top, panel_tall) = tall(panel);
    let foot = panel_top + panel_tall;
    // The label's ink, under the squares and inside the panel.
    let rows = picture(&grid, area.y..area.bottom());
    let (from, to) = (left as usize - 10, left as usize + 260);
    let inked: Vec<(f32, usize)> = (rows.iter().enumerate())
        .map(|(line, pixels)| (row_top(area.y) + line as f32, pixels))
        .filter(|(at, _)| *at > under_squares + 2.0 && *at < foot - 2.0)
        .filter_map(|(at, pixels)| {
            let first = (from..to).find(|x| apart(pixels[*x], theme.popup))?;
            Some((at, first))
        })
        .collect();
    let (ink_top, _) = *inked.first().expect("the label's words");
    let (ink_foot, _) = *inked.last().unwrap();
    let ink_left = inked.iter().map(|(_, x)| *x).min().unwrap() as f32;
    let over = ink_top - under_squares;
    let under = foot - (ink_foot + 1.0);
    assert!((over - 24.0).abs() <= 1.5, "{over} px under the squares");
    assert!((under - 22.0).abs() <= 2.0, "{under} px over the foot");
    assert!(
        (ink_left - left).abs() <= 3.0,
        "the words at {ink_left} px, the squares' edge at {left}"
    );
}

/// The tip on screen, the last raised panel painted, as its left and right edges and its top
/// and foot in pixels: where it's placed, where it's drawn exactly there
/// (`Grid::exact_popup`), or as a row of 50 stands it.
fn tip_pixels(grid: &Grid) -> (f32, f32, f32, f32) {
    let tip = grid.paint.iter().rev().find_map(|p| match p {
        Paint::Panel {
            bounds,
            shadow: true,
            inset,
            ..
        } => Some((*bounds, *inset)),
        _ => None,
    });
    let (tip, exact) = tip.expect("a tip");
    let (top, high) = if exact {
        let rows = |units: i32| units as f32 * ROW / UNIT as f32;
        (rows(tip.y), rows(tip.h))
    } else {
        tall(tip)
    };
    (px(tip.x), px(tip.x + tip.w), top, top + high)
}

/// Quit's tip, over the bar at the foot, ends 8 px or more from the line down the window's
/// side, as every tip ends at it: it stood 7 px from the pane's.
#[test]
fn a_tip_at_the_windows_side_keeps_clear_of_the_sheets_line() {
    let (_dir, mut app) = project((150, 40));
    for pane in [false, true] {
        if pane {
            app.run(Command::ListAgents);
        }
        let quit = app.quit_button().expect("Quit");
        app.handle(mouse(MouseKind::Move, quit.x + 3, quit.y));
        let grid = screen(&app);
        let tip = tip_pixels(&grid);
        let line = f32::from(app.size().0) * CELL - measures::line_pixels(&*app.view.measure);
        assert!(
            line - tip.1 >= measures::LINE_AIR - 0.5,
            "pane {pane}: {} px from the side's line",
            line - tip.1
        );
        app.handle(mouse(MouseKind::Move, 1, 20));
    }
}

/// Every tip under a bar stands 10 px under the bar's line, under its control: a view's and
/// the sidebar button's under the views, a pane view's under the pane's strip, and the
/// sidebar button's under the tab row. It's a layer, and covers the top of what's under it,
/// the branch's chip or a minimap's first lines: moved past them, the rail's tip and Hide
/// Sidebar's stood 85 px under their icons and cut a folder's name in half, and Browser's
/// 60 px under its line, still on the minimap.
#[test]
fn every_tip_under_a_bar_stands_10_px_under_its_line_under_its_control() {
    let (dir, mut app) = project((150, 40));
    app.branch = Some("main".to_string());
    let long: String = (0..300).map(|i| format!("let line_{i} = {i};\n")).collect();
    let path = dir.path().join("long.rs");
    fs::write(&path, long).unwrap();
    app.open(&path).unwrap();
    let line = measures::line_pixels(&*app.view.measure);
    // Pointed at `(x, y)` on a bar's row, on a control from column `from` to `to`.
    let check = |app: &mut App, (x, y): (u16, u16), (from, to): (u16, u16), what: &str| {
        app.handle(mouse(MouseKind::Move, x, y));
        let grid = screen(app);
        let tip = tip_pixels(&grid);
        let under = tip.2 - (row_top(y + 1) + line);
        assert!(
            (8.5..=11.0).contains(&under),
            "{what}: {under} px under its line"
        );
        let (from, to) = (f32::from(from) * CELL, f32::from(to) * CELL);
        assert!(
            tip.0 < to && tip.1 > from,
            "{what}: the tip {tip:?} isn't under its control, {from} to {to}"
        );
        app.handle(mouse(MouseKind::Move, 60, 20));
    };
    let rail = app.activity_area();
    assert!(app.views_on_top(), "the views across the sidebar's top");
    for (view, name) in RAIL_NAMES.iter().enumerate() {
        let x = app.view_x(view, rail);
        check(&mut app, (x + 1, rail.y), (x, x + VIEW_STEP), name);
    }
    let hide = app.sidebar_hide().expect("Hide Sidebar");
    check(&mut app, (hide.x, hide.y), (hide.x, hide.right()), "Hide");
    // Over a minimap, under the icons at the top right.
    let actions = app.pane_actions();
    let browser = actions.iter().find(|(.., name)| *name == "Browser");
    let (cell, ..) = browser.expect("the Browser view's icon");
    let on = (cell.x + cell.w / 2, cell.y);
    check(&mut app, on, (cell.x, cell.right()), "Browser");
    // Under the tab row, with the sidebar hidden.
    app.run(Command::ToggleSidebar);
    let show = app.main_area().x;
    assert!(app.sidebar_button() && app.on_tabs_button(show));
    check(&mut app, (show, 0), (show, show + MENU_BUTTON), "Show");
}

/// An agent's tab's tip, what it says of the context, stands under the tab from where the
/// tab starts and inside the pane, `LINE_AIR` from its lines, and on a second line where it's
/// longer than that, broken at a " · ": from the pointer it ran over the file's sheet's line
/// and ended 9 px from the window's side, and cut with "…" on one line it lost what it said
/// last, "right-click to open the tra…", with 48 px empty after it (0.11.0's release check,
/// P7, 64-transcript-tab-hover).
#[test]
fn a_pane_tabs_tip_stands_inside_the_pane_from_the_tabs_start() {
    let (dir, mut app) = project((150, 40));
    let fake = dir.path().join("fake-agent");
    crate::test_program::write_program(&fake, "#!/bin/sh\nexec sleep 30\n").unwrap();
    app.agent_program = Some(fake.display().to_string());
    app.open_agent("claude");
    let index = app.dock.sessions.len() - 1;
    let usage = crate::transcript::Usage {
        context: 124_000,
        window: 1_000_000,
        input: 820_000,
        output: 1_000,
        model: "claude-opus-5-5".to_string(),
    };
    // The first tab: its key, Ctrl+1, ends the last line after a " · ".
    let said = format!("{} · Ctrl+1", crate::transcript::describe(&usage));
    app.dock.sessions[index].usage = Some(usage);
    let area = app.dock_area().expect("the pane");
    let title = app.title_of(area);
    let start = app.dock.tab_start_at(title, title.x + 3);
    assert_eq!(start, Some(title.x), "the agent's tab is the pane's first");
    app.handle(mouse(MouseKind::Move, title.x + 3, title.y));
    let grid = screen(&app);
    let tip = tip_pixels(&grid);
    // Its lines, each with where its words stand, in pixels from the window's top.
    let lines: Vec<(String, f32)> = (grid.paint.iter())
        .filter_map(|p| match p {
            Paint::Text { text, y, font, .. }
                if font.size == TOOLTIP_SIZE
                    && said.to_lowercase().contains(&text.to_lowercase()) =>
            {
                Some((text.clone(), *y as f32 / UNIT as f32))
            }
            _ => None,
        })
        .collect();
    // Too long for the pane at this width, it's on two lines, all of it, broken at a " · ",
    // the second a phrase of its own that starts with a capital: "Right-click to open the
    // transcript", where it read "right-click…" (the release review of 0.12.0).
    assert_eq!(lines.len(), 2, "{lines:?}");
    let second = lines[1].0.as_str();
    assert!(second.starts_with(|c: char| c.is_uppercase()), "{lines:?}");
    assert_eq!(
        format!("{} · {}", lines[0].0, second).to_lowercase(),
        said.to_lowercase(),
        "{lines:?}"
    );
    assert!(said.ends_with(&second[1..]), "{lines:?}");
    assert!(!second.ends_with('…'), "{lines:?}");
    // The second line a line of the terminal's under the first, both inside the tip with the
    // air a tip of one line has over and under its words.
    let step = (lines[1].1 - lines[0].1) * ROW;
    assert!(
        (step - LINE).abs() < 1.0,
        "{step} px from one line to the next"
    );
    let (first, last) = (lines[0].1 * ROW, lines[1].1 * ROW);
    let (over, under) = (
        first + (ROW - LINE) / 2.0 - tip.2,
        tip.3 - (last + (ROW + LINE) / 2.0),
    );
    // The box and its words each stand on a 64th of a row, 0.8 px here.
    assert!(
        over > 0.0 && (over - under).abs() <= 1.6,
        "{over} px over its first line's box, {under} under its last's"
    );
    // Inside the pane, clear of its lines, from where the tab starts.
    let near = measures::LINE_AIR + measures::line_pixels(&*app.view.measure);
    let lines = app.sheet_lines();
    for line in &lines {
        let line = line * CELL;
        for edge in [tip.0, tip.1] {
            assert!(
                (edge - line).abs() >= near - 0.5,
                "the tip {tip:?} {} px from the line at {line}",
                (edge - line).abs()
            );
        }
    }
    let side = (f32::from(area.x) + SHEET_EDGE) * CELL;
    assert!(
        tip.0 > side && tip.0 - side <= near + 1.0,
        "starts {} px into the pane",
        tip.0 - side
    );
    let end = f32::from(area.right()) * CELL;
    assert!(tip.1 < end, "{} px past the pane", tip.1 - end);
}

/// A formula's picture under its open source stands 16 px under the source's box: it stood
/// 4 px under it, and its numerator touched the box's thumb (0.11.0's final review, C14,
/// 46-formula-open).
#[test]
fn an_open_formulas_picture_stands_clear_under_its_source() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("note.md");
    let text = "Words before it.\n\n$$\n\\frac{a}{b} = c\n$$\n\nWords after it.\n";
    fs::write(&path, text).unwrap();
    let mut app = App::new(dir.path().to_path_buf(), (150, 40));
    airy(&mut app);
    app.open(&path).unwrap();
    let theme = app.view.theme;
    let picture = |grid: &Grid| {
        grid.paint.iter().find_map(|p| match p {
            Paint::Image { bounds, .. } => Some(*bounds),
            _ => None,
        })
    };
    assert!(
        picture(&screen(&app)).is_some(),
        "typeset with the caret away"
    );
    // The caret in its source opens it, with the picture under it.
    let inside = text.find("frac").unwrap();
    let editor = app.editor_mut().unwrap();
    editor.selections.set_single(Selection::cursor(inside));
    let grid = screen(&app);
    let code = panels(&grid)
        .into_iter()
        .find(|(_, fill, border, _)| *fill == Some(theme.code_bg) && *border == Some(theme.border))
        .expect("the source's box");
    let (top, height) = tall(code.0);
    let below = picture(&grid).expect("its picture under it");
    let gap = below.y as f32 / UNIT as f32 * ROW - (top + height);
    assert!((gap - 16.0).abs() <= 1.0, "{gap} px under the box");
}

/// Where a box of code wider than the page has its sideways thumb, measured in its picture as
/// the reviews measure, from one's last inked row or column to the other's first: from the
/// thumb to the border under it, from the box's side to the thumb, and from the code over it to
/// the thumb. Asserts 8 to 10 px for the first two and 8 or more for the last, and gives the
/// box's foot in pixels.
fn thumb_air(app: &App, grid: &Grid) -> f32 {
    let theme = app.view.theme;
    let code = panels(grid)
        .into_iter()
        .find(|(_, fill, border, _)| *fill == Some(theme.code_bg) && *border == Some(theme.border))
        .expect("the source's box");
    let (top, height) = tall(code.0);
    let foot = top + height;
    let thumb = panels(grid)
        .into_iter()
        .find(|(_, fill, ..)| *fill == Some(theme.scrollbar))
        .expect("a sideways thumb: the source is wider than the page");
    let (thumb_top, _) = tall(thumb.0);
    assert!(thumb_top > top, "inside the box");
    // In the picture of the box's last two rows and the one under them.
    let last = ((foot - 1.0) / ROW) as u16;
    let rows = picture(grid, last - 2..last + 1);
    let ground = theme.code_bg;
    // Anything not the box's ground, a letter's or a line's faintest edge too.
    let seen = |p: Rgb| {
        let d = |a: u8, b: u8| a.abs_diff(b) > 10;
        d(p.0, ground.0) || d(p.1, ground.1) || d(p.2, ground.2)
    };
    let box_left = px(code.0.x) as usize;
    let (thumb_from, thumb_to) = (px(thumb.0.x) as usize, px(thumb.0.x + thumb.0.w) as usize);
    // The border at the box's foot, down a column past the thumb's end.
    let column = thumb_to + 12;
    let start = (foot - row_top(last - 2) - 20.0) as usize;
    let border = (start..rows.len())
        .find(|y| seen(rows[*y][column]))
        .expect("the box's border");
    // Up from it, down a column through the thumb: the thumb, and the code's ink over it.
    let through = thumb_from + 20;
    let thumb_foot = (0..border)
        .rev()
        .find(|y| seen(rows[*y][through]))
        .expect("the thumb");
    let thumb_head = (0..thumb_foot)
        .rev()
        .find(|y| !seen(rows[*y][through]))
        .expect("over the thumb")
        + 1;
    let under = border - thumb_foot;
    assert!(
        (8..=10).contains(&under),
        "{under} px over the box's border"
    );
    let inside = box_left + 4..column;
    let words = (0..thumb_head)
        .rev()
        .find(|y| inside.clone().any(|x| seen(rows[*y][x])))
        .expect("the code over it");
    let over = thumb_head - words;
    assert!(over >= 8, "{over} px under the code");
    // Along its row from the box's side: the border, the box's ground, then the thumb.
    let row = &rows[(thumb_head + thumb_foot) / 2];
    let edge = (box_left..through)
        .find(|x| seen(row[*x]) && !seen(row[*x + 1]))
        .expect("the box's side");
    let thumb_start = (edge + 1..through)
        .find(|x| seen(row[*x]))
        .expect("the thumb's end");
    let side = thumb_start - edge;
    assert!(
        (8..=10).contains(&side),
        "{side} px in from the box's border"
    );
    foot
}

/// A box of code wider than the page reaches further under its last line, so its sideways
/// thumb stands 8 px clear of the border under it and at its sides and of the code over it,
/// tails and all: in the box's usual room it stood 6 px under a "$$" (0.12.0's release review,
/// 46-formula-open).
#[test]
fn a_wide_code_boxs_thumb_keeps_clear_of_its_border_and_its_code() {
    let dir = tempfile::tempdir().unwrap();
    let long = "let quality = weigh(gathering_everything, by_query, (yet_more, pq), \
        and_again, typography_long_enough_to_run_past_the_page, and_beyond(gp, qy));";
    let text = format!("Before it.\n\n```rust\n{long}\n{long}\n```\n\nAfter the code.\n");
    fs::write(dir.path().join("note.md"), text).unwrap();
    let mut app = App::new(dir.path().to_path_buf(), (150, 40));
    airy(&mut app);
    app.open(&dir.path().join("note.md")).unwrap();
    let grid = screen(&app);
    thumb_air(&app, &grid);
}

/// A drawing's source, wider than the page, keeps its sideways thumb inside its box, 8 px clear
/// of the box's border at its foot and its sides and of the code over it, and "Drawing with
/// LaTeX…" stands 16 px under the box, the first thing under it. The thumb ran 14 px under the
/// box, through the note, which stood 10 px under the box and read as its caption (0.11.0's
/// release check, P4, 82-paper-changes-row); then, 4 px inside the box's edge, it stood 2 px
/// from its border (0.12.0's release review, finding 3 of its first half, 160, 161, 46).
#[test]
fn a_drawings_note_stands_clear_under_its_box_and_thumb() {
    let dir = tempfile::tempdir().unwrap();
    let long = "\\draw (0,0) node {a label long enough to run on past the edge of the page} \
        -- (4,0) node {and on past it again} -- (8,0) node {and once more};";
    let text = format!("Before it.\n\n```tikz\n{long}\n```\n\nAfter the drawing.\n");
    fs::write(dir.path().join("note.md"), text).unwrap();
    let mut app = App::new(dir.path().to_path_buf(), (150, 40));
    airy(&mut app);
    // Nothing built here and nothing polled, so nothing runs: it waits to be drawn.
    app.built_folder = dir.path().join("built");
    app.open(&dir.path().join("note.md")).unwrap();
    let grid = screen(&app);
    let theme = app.view.theme;
    let foot = thumb_air(&app, &grid);
    // The note, the first ink under the box across its words.
    let note = grid
        .paint
        .iter()
        .find_map(|p| match p {
            Paint::Text { x, y, text, .. } if text.starts_with("Drawing with LaTeX") => {
                Some((*x, *y))
            }
            _ => None,
        })
        .expect("the note");
    let row = (note.1 / UNIT) as u16;
    let first = row.saturating_sub(1);
    let rows = picture(&grid, first..row + 1);
    let from = px(note.0) as usize;
    let ground = theme.text.bg;
    let ink = (0..rows.len())
        .map(|line| row_top(first) + line as f32)
        .zip(&rows)
        .filter(|(at, _)| *at >= foot)
        .find(|(_, pixels)| pixels[from..from + 120].iter().any(|p| apart(*p, ground)))
        .map(|(at, _)| at)
        .expect("the note's words");
    let under = ink - foot;
    assert!((under - 16.0).abs() <= 1.5, "{under} px under the box");
}

/// A misspelt word in a table's cell has its dots inside the cell, 8 px or more over the
/// line under it: at the row's foot they lay on the cell's line (0.12.0's release review,
/// finding 4 of its first half, "Minimap" in 160 and 161).
#[test]
fn a_misspelt_word_in_a_tables_cell_keeps_its_dots_off_the_cells_line() {
    let dir = tempfile::tempdir().unwrap();
    let text = "Before it.\n\n| Setting | Value |\n|---------|-------|\n| Minimapp | on |\n\n\
        After it.\n";
    fs::write(dir.path().join("note.md"), text).unwrap();
    let mut app = App::new(dir.path().to_path_buf(), (150, 40));
    airy(&mut app);
    app.open(&dir.path().join("note.md")).unwrap();
    let start = text.find("Minimapp").unwrap();
    let editor = &mut app.editors[0];
    let issue = cellix_doc::prose::Issue {
        start,
        end: start + "Minimapp".len(),
        message: "Unknown word".to_string(),
        fixes: Vec::new(),
        spelling: true,
    };
    editor.issues = (editor.buffer.revision(), vec![issue]);
    let grid = screen(&app);
    let theme = app.view.theme;
    let (word, y) = (grid.paint.iter())
        .find_map(|p| match p {
            Paint::Text { x, y, text, .. } if text.starts_with("Minimapp") => {
                Some((px(*x) as usize, (*y / UNIT) as u16))
            }
            _ => None,
        })
        .expect("the cell's word");
    let rows = picture(&grid, y..y + 2);
    let red = theme.deleted();
    let near = |p: Rgb, q: Rgb| {
        p.0.abs_diff(q.0) <= 30 && p.1.abs_diff(q.1) <= 30 && p.2.abs_diff(q.2) <= 30
    };
    let wide = app.view.measure.width("Minimapp", Font::default()) * CELL;
    let across = word..word + wide as usize;
    let reddish = |line: usize| across.clone().any(|x| near(rows[line][x], red));
    let dots: Vec<usize> = (0..rows.len()).filter(|line| reddish(*line)).collect();
    let (first, last) = (dots[0], *dots.last().expect("its dots"));
    // The line under the cell: a row of pixels all across the word that isn't the ground.
    let ground = theme.text.bg;
    let line = (last + 1..rows.len())
        .find(|line| across.clone().all(|x| apart(rows[*line][x], ground)))
        .expect("the cell's line");
    assert!(
        line <= ROW as usize + 2,
        "the line under the cell's own row: {line}"
    );
    assert!(line - last >= 8, "{} px over the cell's line", line - last);
    // Under the word, not through its letters' middle.
    let inked = |line: usize| {
        (across.clone()).any(|x| apart(rows[line][x], ground) && !near(rows[line][x], red))
    };
    let ink: Vec<usize> = (0..first).filter(|line| inked(*line)).collect();
    assert!(!ink.is_empty(), "the word over its dots");
    let middle = (ink[0] + ink[ink.len() - 1]) / 2;
    assert!(
        first > middle,
        "its dots at {first}, the word's middle at {middle}"
    );
}

/// A tip is a layer over what's under it, and covers it whole or clears it: the rail's tip
/// is 10 px under the bar's line and 8 px round its words, so its foot lands on the heading
/// row's top, where it touched the branch's mark and cut the name beside it (0.39's
/// 27-hover-rail, #157). Its box takes in what it would touch.
#[test]
fn a_tip_takes_in_the_heading_row_it_would_touch_or_leaves_it_alone() {
    let (_dir, mut app) = project((136, 46));
    app.branch = Some("main".to_string());
    let rail = app.activity_area();
    assert!(app.views_on_top(), "the views across the sidebar's top");
    for (view, name) in RAIL_NAMES.iter().enumerate() {
        let x = app.view_x(view, rail);
        app.handle(mouse(MouseKind::Move, x + 1, rail.y));
        let grid = screen(&app);
        let (at, layer) = grid
            .paint
            .iter()
            .enumerate()
            .rev()
            .find_map(|(at, p)| match p {
                Paint::Panel {
                    bounds,
                    shadow: true,
                    ..
                } => Some((at, *bounds)),
                _ => None,
            })
            .unwrap_or_else(|| panic!("{name}: a tip"));
        let touched = grid.foot_ink(&*app.view.measure, layer, at);
        assert!(
            touched.is_none(),
            "{name}: its foot touches or cuts ink to {touched:?}"
        );
        let hurt = grid.words_hurt(&*app.view.measure, layer, at);
        assert_eq!(hurt, 0, "{name}: its edges cut or touch {hurt} names");
        app.handle(mouse(MouseKind::Move, 60, 20));
    }
}

/// A menu over text a person scrolls opens exactly where it opens over none: such text is a
/// surface a menu floats over, as in VS Code, and over dense text no place is free, so the
/// rule that slides a menu clear of Cellix's own labels never moves it for words of a file
/// or a program's output (#157).
#[test]
fn a_menu_over_a_full_screen_of_text_opens_at_its_usual_place() {
    let (dir, mut app) = project((136, 46));
    let full: String = (0..60)
        .map(|n| format!("let word_{n} = other_{n} + another_{n} * yet_another_{n} - more_{n};\n"))
        .collect();
    let long = dir.path().join("long.rs");
    fs::write(&long, full).unwrap();
    let blank = dir.path().join("blank.rs");
    fs::write(&blank, "\n").unwrap();
    let opened_at = |app: &mut App, file: &PathBuf| {
        app.open(file).unwrap();
        // Over the text, away from the edges.
        for (x, y) in [(50u16, 10u16), (63, 17), (80, 25)] {
            app.handle(mouse(MouseKind::Right, x, y));
            let Overlay::Menu(menu) = &app.view.overlay else {
                panic!("a press on the text opens a menu: {}", screen(app).text())
            };
            let at = menu.area();
            app.handle(Event::Key(cellix_input::KeyEvent::plain(
                cellix_input::Key::Esc,
            )));
            assert!(!matches!(app.view.overlay, Overlay::Menu(_)));
            let _ = at;
        }
        let mut places = Vec::new();
        for (x, y) in [(50u16, 10u16), (63, 17), (80, 25)] {
            app.handle(mouse(MouseKind::Right, x, y));
            let Overlay::Menu(menu) = &app.view.overlay else {
                panic!("a menu")
            };
            places.push(menu.area());
            app.handle(Event::Key(cellix_input::KeyEvent::plain(
                cellix_input::Key::Esc,
            )));
        }
        places
    };
    let over_text = opened_at(&mut app, &long);
    let over_none = opened_at(&mut app, &blank);
    assert_eq!(over_text, over_none, "the same menus, in the same places");
    for (place, (x, _)) in over_text.iter().zip([(50u16, 10u16), (63, 17), (80, 25)]) {
        assert_eq!(place.x, x, "its left edge is on the press: {place:?}");
    }
}

/// A program opened on frames keeps its PTY when the same sized state
/// window takes the keyboard, beside a file and maximized.
#[test]
fn the_side_split_and_program_size_match_frames() {
    use crate::server::{
        Core,
        state_harness::{StateClient, settle},
    };
    for size in [(150, 44), (128, 36)] {
        for cell in [None, Some((19u16, 56u16))] {
            let (dir, mut app) = project(size);
            let measure: Rc<dyn cellix_render::Measure> = match cell {
                None => Rc::new(CellMeasure),
                Some((w, h)) => Rc::new(FontMeasure::new(w.into(), h.into()).with_type_row(40)),
            };
            app.set_measure(measure.clone());
            app.open(&dir.path().join("alpha.txt")).unwrap();
            app.start_stand_in("Stand-in", "echo ready; cat");
            let id = app.state_shell().programs[0].id;
            let reference = |app: &mut App| {
                app.fit_dock();
                let pane = app.dock_area().unwrap();
                let pty = app.state_session(id).unwrap().size();
                assert_eq!(Some(pty), app.session_size());
                (pane.x, app.dock_screen().unwrap().x, pty)
            };
            let beside = reference(&mut app);
            let x = match (size.0, cell.is_some()) {
                (150, false) => 97,
                (150, true) => 95,
                (_, false) => 85,
                (_, true) => 83,
            };
            assert_eq!(beside.0, x);
            assert_eq!(beside.2, if size.0 == 150 { (52, 42) } else { (42, 34) });
            app.toggle_maximized(Maximized::Pane);
            let full = reference(&mut app);
            app.toggle_maximized(Maximized::Pane);
            assert_eq!(reference(&mut app), beside);
            let mut core = Core::new(app, None);
            let mut c = StateClient::attach_with_cell(&mut core, size, cellix_wire::MINOR, cell);
            c.measure = measure.clone();
            settle(&mut core, &mut [&mut c]);
            for (maximized, expected) in [(false, beside), (true, full), (false, beside)] {
                if c.state.window.side.maximized != maximized {
                    let out = c
                        .state
                        .window
                        .command(&mut c.state.replica, Command::MaximizePane, &*measure)
                        .unwrap();
                    c.out(out);
                    settle(&mut core, &mut [&mut c]);
                }
                let area = c.state.window.layout().side.unwrap();
                assert_eq!(area.divider.w, u16::from(!maximized));
                assert_eq!(
                    (area.divider.x, area.body.x, (area.body.w, area.body.h)),
                    expected,
                    "{size:?} {cell:?} {maximized}"
                );
                for kind in [cellix_wire::MouseKind::Left, cellix_wire::MouseKind::Up] {
                    c.input(cellix_wire::Input::Mouse {
                        kind,
                        x: f32::from(area.body.x) + 0.5,
                        y: 2.5,
                        steps: 1,
                        mods: Default::default(),
                    });
                }
                c.typed("x");
                settle(&mut core, &mut [&mut c]);
                assert!(c.state.window.side.focused);
                assert_eq!(core.app().state_session(id).unwrap().size(), expected.2);
            }
        }
    }
}

/// The pane cut into groups gives each program the size and place frames give it, on cells and
/// in pixels, as a chosen layout, split again by hand, and with one group zoomed.
#[test]
fn a_state_windows_groups_give_each_program_the_size_frames_do() {
    use crate::server::{
        Core,
        state_harness::{StateClient, settle},
    };
    let size = (170, 48);
    for cell in [None, Some((17u16, 36u16))] {
        let (dir, mut app) = project(size);
        let measure: Rc<dyn cellix_render::Measure> = match cell {
            None => Rc::new(CellMeasure),
            Some((w, h)) => Rc::new(FontMeasure::new(w.into(), h.into()).with_type_row(40)),
        };
        app.set_measure(measure.clone());
        app.open(&dir.path().join("alpha.txt")).unwrap();
        for name in ["One", "Two", "Three"] {
            app.start_stand_in(name, "echo ready; cat");
        }
        let ids: Vec<_> = app.state_shell().programs.iter().map(|p| p.id).collect();
        app.dock.active = Some(0);
        let steps = [
            Command::Layout(1),
            Command::SplitSideRight,
            Command::ZoomSplit,
            Command::ZoomSplit,
            Command::Layout(0),
        ];
        // Frames' own: which programs show, and the size each has.
        let mut frames = Vec::new();
        for step in steps {
            app.run(step);
            app.fit_dock();
            let groups = app.group_rects();
            let shown: Vec<_> = if groups.is_empty() {
                vec![app.dock.active.unwrap()]
            } else {
                (groups.iter())
                    .filter_map(|(g, _)| app.visible_tab(*g))
                    .collect()
            };
            let sizes: Vec<_> = (shown.into_iter())
                .map(|i| (ids[i], app.dock.sessions[i].size()))
                .collect();
            frames.push((step, sizes));
        }
        assert_eq!(frames[0].1.len(), 2, "two groups, each with a program");
        assert_eq!(frames[2].1.len(), 1, "the one zoomed");

        let mut core = Core::new(app, None);
        let mut c = StateClient::attach_with_cell(&mut core, size, cellix_wire::MINOR, cell);
        c.measure = measure.clone();
        settle(&mut core, &mut [&mut c]);
        for (step, expected) in frames {
            let out = (c.state.window)
                .command(&mut c.state.replica, step, &*measure)
                .unwrap();
            c.out(out);
            settle(&mut core, &mut [&mut c]);
            // Typing makes this the window that sizes the programs.
            c.typed("x");
            settle(&mut core, &mut [&mut c]);
            for (id, size) in expected {
                let now = core.app().state_session(id).unwrap().size();
                assert_eq!(now, size, "{cell:?} {step:?} program {id}");
            }
            // The window's ground shows between the file and the pane, as on frames.
            let gap = c.state.window.layout().side.unwrap().divider;
            let ground = c.state.window.theme.activity.bg;
            for y in [0, gap.h / 2, gap.h - 1] {
                let at = c.grid.cell(gap.x, y).style.bg;
                assert_eq!(at, ground, "{cell:?} {step:?} row {y}");
            }
        }
    }
}

/// Nothing of a corner card shows over its own top line: painted a little under its rows, it left
/// a strip of its ground there 5 px tall, square behind its rounded corners (the review of 0.42).
#[test]
fn a_corner_card_leaves_no_strip_over_its_top_line() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("Main.java"), "class Main {}\n").unwrap();
    let mut app = App::new(dir.path().to_path_buf(), (150, 40));
    airy(&mut app);
    app.server_install = Some("exit 0".to_string());
    app.open(&dir.path().join("Main.java")).unwrap();
    app.run(Command::ListAgents);
    app.servers.clear();
    app.note_missing("Java");
    for title in [
        "Install Java support?",
        "Agents here stop when you disconnect",
    ] {
        let grid = screen(&app);
        let words = words_at(&grid, title);
        let (at, card) = (grid.paint.iter().enumerate().rev())
            .find_map(|(at, p)| match p {
                Paint::Panel {
                    bounds,
                    shadow: true,
                    ..
                } if px(bounds.x) <= words && words < px(bounds.x + bounds.w) => {
                    Some((at, *bounds))
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("{title}'s card"));
        // Two pixels over its line, half way along it: what was painted there last, or the cell.
        let (x, y) = (card.x + card.w / 2, card.y - UNIT * 2 / 50);
        let painted = grid.paint[..at].iter().rev().find_map(|p| match p {
            Paint::Panel {
                bounds,
                fill: Some(fill),
                ..
            } if (bounds.x..bounds.x + bounds.w).contains(&x)
                && (bounds.y..bounds.y + bounds.h).contains(&y) =>
            {
                Some(*fill)
            }
            _ => None,
        });
        let under = grid.cell((x / UNIT) as u16, (y / UNIT) as u16).style.bg;
        let shown = painted.unwrap_or(under);
        assert_ne!(
            shown, app.view.theme.popup,
            "{title}: a strip over its line"
        );
        app.not_now.push("Java".to_string());
        app.linger = Linger::Offered;
    }
}
