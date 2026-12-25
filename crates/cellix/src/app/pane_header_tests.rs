//! The side pane's header where it is the window's top row, under 80 columns: maximized, or
//! in a window too short to stand the pane under the file (#289). Read off the drawn grid.

use std::fs;
use std::rc::Rc;

use cellix_input::{Command, Event, Key, KeyEvent, Mods, MouseEvent, MouseKind};
use cellix_render::{FontMeasure, Grid, Icon, Paint, UNIT};
use tempfile::TempDir;

use super::{App, Overlay};
use crate::dock::{Front, TabHit};

const LEAD: [Icon; 5] = [
    Icon::Comment,
    Icon::Terminal,
    Icon::Globe,
    Icon::Agents,
    Icon::Layout,
];

fn project(size: (u16, u16), pictures: bool, theme: &str) -> (TempDir, App) {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("alpha.txt"), "first line\n").unwrap();
    let mut app = App::new(dir.path().to_path_buf(), size);
    app.use_desktop(theme.into());
    if pictures {
        app.set_measure(Rc::new(FontMeasure::new(17, 50).with_type_row(36)));
    } else {
        app.set_measure(Rc::new(cellix_render::CellMeasure));
    }
    (dir, app)
}

fn screen(app: &App) -> Grid {
    let mut grid = Grid::new(app.size().0, app.size().1, app.background());
    app.draw(&mut grid);
    grid
}

fn click(app: &mut App, x: u16, y: u16) {
    for kind in [MouseKind::Left, MouseKind::Up] {
        app.handle(Event::Mouse(MouseEvent {
            kind,
            x,
            y,
            fine_x: f32::from(x) + 0.5,
            fine_y: f32::from(y) + 0.5,
            mods: Mods::default(),
        }));
    }
}

/// The icons painted on a row, each with the columns it spans.
fn icons(grid: &Grid, y: u16) -> Vec<(Icon, f32, f32)> {
    let unit = UNIT as f32;
    let mut found: Vec<_> = grid
        .paint_on_row(y)
        .filter_map(|paint| match paint {
            Paint::Icon { bounds, icon, .. } => Some((
                *icon,
                bounds.x as f32 / unit,
                (bounds.x + bounds.w) as f32 / unit,
            )),
            _ => None,
        })
        .collect();
    found.sort_by(|a, b| a.1.total_cmp(&b.1));
    found
}

/// Views with a tab each, as many as asked, with Agents in front.
fn open_tabs(app: &mut App, many: usize) {
    app.run(Command::ListAgents);
    app.dock.comments_tab = many > 1;
    app.dock.problems = many > 2;
    app.dock.ports = many > 3;
    if many > 4 {
        app.dock.log = vec!["built".into()];
    }
    app.dock.front = Front::Agents;
}

fn top_row_pane(size: (u16, u16), pictures: bool, theme: &str, many: usize) -> (TempDir, App) {
    let (dir, mut app) = project(size, pictures, theme);
    open_tabs(&mut app, many);
    if app.dock_area().unwrap().y > 0 || app.dock_area().unwrap().w < size.0 {
        app.run(Command::MaximizePane);
    }
    assert_eq!(app.dock_area().unwrap().y, 0, "the header is the top row");
    (dir, app)
}

#[test]
fn a_pane_on_the_top_row_keeps_its_icons_at_the_right_end_at_every_width() {
    for width in [40, 60, 79, 80, 100, 140] {
        for theme in ["dark", "light"] {
            for many in [1, 5] {
                let at = format!("{width} columns, {theme}, {many} tabs");
                let (_dir, app) = top_row_pane((width, 40), true, theme, many);
                let grid = screen(&app);
                let drawn = icons(&grid, 0);
                for pair in drawn.windows(2) {
                    assert!(pair[0].2 <= pair[1].1, "{at}: one over another, {drawn:?}");
                }
                // The five and the button that hides the pane end the row, in order.
                let last: Vec<Icon> = drawn.iter().rev().take(6).rev().map(|i| i.0).collect();
                assert_eq!(last[..5], LEAD, "{at}");
                assert_eq!(last[5], Icon::HidePane, "{at}");
                assert!(
                    drawn.iter().all(|i| i.0 != Icon::Panel),
                    "{at}: two toggles"
                );
                assert!(drawn[drawn.len() - 1].2 > f32::from(width) - 4.0, "{at}");
                // The tabs start where the pane does, not after a run of icons.
                let title = app.title_of(app.dock_area().unwrap());
                assert!(title.x <= app.dock_area().unwrap().x + 1, "{at}: {title:?}");
                // One ground from the first tab to the end of the row.
                let ground = app.theme().tab.bg;
                for (cell, ..) in app.pane_actions() {
                    for x in cell.x..cell.right() {
                        assert_eq!(grid.cell(x, 0).style.bg, ground, "{at}: column {x}");
                    }
                }
            }
        }
    }
}

#[test]
fn on_cells_a_pane_on_the_top_row_has_one_ground_and_its_icons_at_the_right() {
    for width in [40, 60, 79, 100] {
        let (_dir, app) = top_row_pane((width, 40), false, "dark", 1);
        let grid = screen(&app);
        let actions = app.pane_actions();
        assert_eq!(actions.len(), LEAD.len(), "{width}");
        assert!(
            actions.iter().all(|a| a.2 != Command::TogglePanel),
            "{width}: {actions:?}"
        );
        // From the pane's own left edge: on cells the views' rail may stand before it.
        let pane = app.dock_area().unwrap().x;
        let row: Vec<char> = grid.row_text(0).chars().skip(pane.into()).collect();
        let row: String = row.into_iter().collect();
        let lead = row.split("Agents").next().unwrap();
        assert!(
            row.contains("Agents") && lead.chars().count() < 6,
            "{width}: its tab leads: {row}"
        );
        assert!(actions[4].0.right() >= width - 6, "{width}: {actions:?}");
        for (cell, ..) in &actions {
            assert_eq!(grid.cell(cell.x, 0).style.bg, app.theme().tab.bg, "{width}");
        }
    }
}

#[test]
fn a_press_at_the_end_of_a_top_row_pane_hides_it_and_its_icons_work() {
    for width in [45, 60, 75] {
        presses_reach_what_shows(width);
    }
}

fn presses_reach_what_shows(width: u16) {
    let (_dir, mut app) = top_row_pane((width, 40), true, "dark", 1);
    let _ = screen(&app);
    let area = app.title_of(app.dock_area().unwrap());
    // The sidebar's button isn't on this row, so nothing of it takes the first tab's press.
    click(&mut app, area.x + 1, 0);
    assert!(!app.view.drawer, "{width}: no sidebar over the pane");
    assert_eq!(
        app.dock_area().unwrap().w,
        width,
        "{width}: still maximized"
    );
    // One control at the row's end: the pane's own, with no other under the same press.
    assert_eq!(app.action_at(area.right() - 2, 0), None, "{width}");
    let comments = app.pane_actions()[0];
    assert_eq!(comments.2, Command::ShowComments);
    click(&mut app, comments.0.x + 1, 0);
    assert!(app.dock.showing(Front::Comments));
    // Brought forward, it has a tab of its own, as in a wide window.
    let _ = screen(&app);
    let area = app.title_of(app.dock_area().unwrap());
    click(&mut app, area.right() - 2, 0);
    assert!(!app.dock.open, "the one control there hides the pane");
}

#[test]
fn a_short_window_gives_the_pane_the_top_row_and_its_icons_the_right_end() {
    let (_dir, mut app) = project((75, 14), true, "dark");
    app.run(Command::ListAgents);
    assert!(app.view.maximized.is_none());
    assert_eq!(app.dock_area().unwrap().y, 0);
    let drawn = icons(&screen(&app), 0);
    for pair in drawn.windows(2) {
        assert!(pair[0].2 <= pair[1].1, "one over another, {drawn:?}");
    }
    let last: Vec<Icon> = drawn.iter().rev().take(6).rev().map(|i| i.0).collect();
    assert_eq!(last[..5], LEAD, "{drawn:?}");
    assert_eq!(last[5], Icon::HidePane, "{drawn:?}");
}

/// The room's last step: one tab needs 14 columns beside the icons, so under 31 columns the
/// five go together. The one control that hides the pane never does.
#[test]
fn under_31_columns_the_five_icons_go_together_and_the_hide_button_stays() {
    for (width, wanted) in [(31, LEAD.len()), (30, 0), (24, 0)] {
        let (_dir, app) = top_row_pane((width, 40), true, "dark", 1);
        let drawn = icons(&screen(&app), 0);
        assert_eq!(app.pane_actions().len(), wanted, "{width}: {drawn:?}");
        assert_eq!(
            drawn.last().unwrap().0,
            Icon::HidePane,
            "{width}: {drawn:?}"
        );
        let panels = drawn.iter().filter(|i| LEAD[..3].contains(&i.0)).count();
        assert_eq!(panels, wanted.min(3), "{width}: {drawn:?}");
    }
}

/// Under the file it keeps the header the docked pane has: the icons lead it, on its own
/// ground, and nothing is drawn over anything else on either row.
#[test]
fn a_docked_pane_under_the_file_draws_each_icon_once_on_its_rows_ground() {
    for width in [40, 60, 79] {
        let (_dir, mut app) = project((width, 40), true, "dark");
        app.run(Command::ListAgents);
        let pane = app.dock_area().unwrap();
        assert!(pane.y > 0);
        let grid = screen(&app);
        for y in [0, pane.y] {
            let drawn = icons(&grid, y);
            for pair in drawn.windows(2) {
                assert!(pair[0].2 <= pair[1].1, "{width}: row {y}, {drawn:?}");
            }
        }
        for (cell, ..) in app.pane_actions() {
            let ground = grid.cell(cell.x, cell.y).style.bg;
            assert_eq!(ground, app.theme().tab.bg, "{width}: {cell:?}");
        }
    }
}

/// The pane with the window to itself, on the side Settings names, on pictures or cells.
fn full_width(size: (u16, u16), side: &str, pictures: bool, maximize: bool) -> (TempDir, App) {
    let (dir, mut app) = project(size, pictures, "dark");
    app.settings.side_pane = Some(side.into());
    app.run(Command::ListAgents);
    if maximize {
        app.run(Command::MaximizePane);
    }
    assert_eq!(app.main_area().w, 0, "the file has no room at {size:?}");
    assert_eq!(app.dock_area().unwrap().y, 0);
    (dir, app)
}

/// The button that hides the pane is drawn once in the corner's three columns, after all else
/// on the row, and a press on any of the three hides the pane.
fn hide_is_drawn_and_pressed(size: (u16, u16), side: &str, pictures: bool, maximize: bool) {
    let at = format!("{size:?}, {side}, pictures {pictures}, maximized {maximize}");
    let hide = size.0 - 4;
    let (_dir, app) = full_width(size, side, pictures, maximize);
    let grid = screen(&app);
    if pictures {
        let drawn = icons(&grid, 0);
        for pair in drawn.windows(2) {
            assert!(pair[0].2 <= pair[1].1, "{at}: one over another, {drawn:?}");
        }
        let hides = [Icon::HidePane, Icon::HidePaneLeft];
        let found: Vec<_> = drawn.iter().filter(|i| hides.contains(&i.0)).collect();
        assert_eq!(found.len(), 1, "{at}: {drawn:?}");
        assert!(found[0].1 >= f32::from(hide), "{at}: {drawn:?}");
    } else {
        let row: Vec<char> = grid.row_text(0).chars().collect();
        let corner: String = row[hide.into()..].iter().collect();
        assert_eq!(corner.trim().chars().count(), 1, "{at}: {corner:?}");
    }
    for x in hide..hide + 3 {
        let (_dir, mut app) = full_width(size, side, pictures, maximize);
        let _ = screen(&app);
        click(&mut app, x, 0);
        assert!(!app.dock.open, "{at}: a press at column {x} hides the pane");
    }
}

/// With the window to itself the pane has no side: its header stands where it does on the
/// right, with the five icons and one button that hides it.
fn the_same_on_either_side(size: (u16, u16)) {
    for pictures in [true, false] {
        let cells = |side: &str| {
            let (_dir, app) = full_width(size, side, pictures, false);
            let title = app.title_of(app.dock_area().unwrap());
            let actions = app.pane_actions();
            (title, actions.iter().map(|a| a.0).collect::<Vec<_>>())
        };
        let (left, right) = (cells("left"), cells("right"));
        assert_eq!(right.1.len(), LEAD.len(), "{size:?}, pictures {pictures}");
        assert_eq!(left, right, "{size:?}, pictures {pictures}");
        for side in ["left", "right"] {
            hide_is_drawn_and_pressed(size, side, pictures, false);
        }
    }
}

#[test]
fn a_short_docked_windows_pane_has_the_same_header_on_either_side() {
    the_same_on_either_side((75, 14));
}

/// Past 80 columns the window isn't docked, but a short one still has no room for both.
#[test]
fn a_short_window_past_80_columns_has_the_same_header_on_either_side() {
    the_same_on_either_side((82, 14));
}

#[test]
fn a_maximized_pane_too_narrow_for_the_five_can_be_hidden_on_either_side() {
    for width in [24, 30] {
        for pictures in [true, false] {
            for side in ["left", "right"] {
                let (_dir, app) = full_width((width, 40), side, pictures, true);
                assert!(app.pane_actions().is_empty(), "{width}, {side}");
                hide_is_drawn_and_pressed((width, 40), side, pictures, true);
            }
        }
    }
}

/// At the left beside a file dragged too narrow for the five, the button that hides the pane
/// stays in the corner, and the file's tabs stop short of it.
#[test]
fn a_left_pane_beside_a_narrow_file_can_still_be_hidden() {
    for pictures in [true, false] {
        let (_dir, mut app) = project((120, 40), pictures, "dark");
        app.settings.side_pane = Some("left".into());
        app.run(Command::ListAgents);
        app.dock.width = Some(120);
        assert!(app.pane_on_left() && app.pane_actions().is_empty());
        let grid = screen(&app);
        if pictures {
            let drawn = icons(&grid, 0);
            let last = drawn.last().expect("an icon in the corner");
            assert!(last.0 == Icon::HidePaneLeft && last.1 >= 116.0, "{drawn:?}");
        } else {
            let row: Vec<char> = grid.row_text(0).chars().collect();
            let corner: String = row[116..].iter().collect();
            assert_eq!(corner.trim().chars().count(), 1, "{corner:?}");
        }
        assert!(app.tabs_area().right() < 116, "{pictures}");
        click(&mut app, 117, 0);
        assert!(!app.dock.open, "pictures {pictures}");
    }
}

/// Two windows of one server share the pane: a press in one is read by its own header, though
/// the other's was drawn last. On its tab it shows the tab, on the + it opens the menu, and
/// only on its × does it close anything.
#[test]
fn a_press_is_read_by_its_own_windows_header_after_another_was_drawn() {
    for pictures in [true, false] {
        for stacked_first in [true, false] {
            let at = format!("pictures {pictures}, stacked first {stacked_first}");
            let (_dir, mut app) = project((40, 40), pictures, "dark");
            let sh = ["sh".to_string()];
            let root = app.workspace.root().to_path_buf();
            app.start_session(crate::agents::SHELL.0, &sh, &[], &root);
            let stacked = app.views.current;
            let full = app.add_view_sized((40, 40));
            app.with_view(full, |app| {
                app.dock.open = true;
                app.view.maximized = Some(super::Maximized::Pane);
            });
            let (here, other) = if stacked_first {
                (stacked, full)
            } else {
                (full, stacked)
            };
            let mut grid = Grid::new(1, 1, cellix_render::Style::default());
            // What each column of the header does, as its own window has just drawn it.
            let read = |app: &mut App| {
                app.with_view(here, |app| {
                    let title = app.title_of(app.dock_area().unwrap());
                    let hits: Vec<_> = (title.x..title.right())
                        .map(|x| (x, app.dock.hit(title, x)))
                        .collect();
                    (title, app.dock.plus_x(title), hits)
                })
            };
            app.draw_view(here, &mut grid);
            let own = read(&mut app);
            app.draw_view(other, &mut grid);
            let theirs = app.with_view(other, |app| app.title_of(app.dock_area().unwrap()));
            assert_ne!(own.0, theirs, "{at}: the two headers differ");
            assert_eq!(read(&mut app), own, "{at}");

            let column = |is: fn(&TabHit) -> bool| {
                let found = own.2.iter().find(|(_, hit)| hit.as_ref().is_some_and(is));
                found.unwrap_or_else(|| panic!("{at}: {:?}", own.2)).0
            };
            let tab = column(|hit| matches!(hit, TabHit::Tab(0)));
            let plus = column(|hit| matches!(hit, TabHit::New));
            let close = column(|hit| matches!(hit, TabHit::Close(0)));
            let y = own.0.y;
            for x in tab..close {
                app.draw_view(other, &mut grid);
                app.with_view(here, |app| {
                    app.view.last_click = None;
                    click(app, x, y);
                });
                assert_eq!(app.dock.sessions.len(), 1, "{at}: column {x} is the tab");
                let asked = app.with_view(here, |app| !matches!(app.view.overlay, Overlay::None));
                assert!(!asked, "{at}: column {x} asks nothing");
            }
            app.draw_view(other, &mut grid);
            app.with_view(here, |app| click(app, plus, y));
            let menu = app.with_view(here, |app| {
                let menu = matches!(app.view.overlay, Overlay::Menu(_));
                app.view.overlay = Overlay::None;
                menu
            });
            assert!(menu, "{at}: the + opens its menu");
            app.draw_view(other, &mut grid);
            app.with_view(here, |app| click(app, close, y));
            let asked = app.with_view(here, |app| !matches!(app.view.overlay, Overlay::None));
            assert!(
                asked || app.dock.sessions.iter().all(|s| !s.tabbed),
                "{at}: the × closes its tab, or asks"
            );
        }
    }
}

/// The Comments tab counts the open comments on the file its own window has in front, and the
/// tabs and the + after it stand by that count's width: a press in one window goes by its own
/// file's, though a window on another file was drawn last.
#[test]
fn a_press_goes_by_its_own_windows_count_of_comments_after_another_was_drawn() {
    for pictures in [true, false] {
        for counted_first in [true, false] {
            let at = format!("pictures {pictures}, counted first {counted_first}");
            let (dir, mut app) = project((140, 40), pictures, "dark");
            let beta = dir.path().join("beta.txt");
            fs::write(&beta, "second file\n").unwrap();
            app.open(&dir.path().join("alpha.txt")).unwrap();
            app.run(Command::SplitPane);
            app.open(&beta).unwrap();
            app.run(Command::AddComment);
            for key in "why".chars().map(Key::Char).chain([Key::Enter]) {
                let mods = Mods::default();
                app.handle(Event::Key(KeyEvent { key, mods }));
            }
            assert_eq!(app.threads.len(), 1, "{at}: one comment, on beta");
            let sh = ["sh".to_string()];
            let root = app.workspace.root().to_path_buf();
            app.start_session(crate::agents::SHELL.0, &sh, &[], &root);
            app.dock.comments_tab = true;
            let window = |app: &mut App, focus: usize| {
                let view = app.add_view_sized((75, 40));
                app.with_view(view, |app| {
                    app.dock.open = true;
                    app.view.focus = focus;
                    app.view.maximized = Some(super::Maximized::Pane);
                });
                view
            };
            let (none, one) = (window(&mut app, 0), window(&mut app, 1));
            let (here, other) = if counted_first {
                (one, none)
            } else {
                (none, one)
            };
            let mut grid = Grid::new(1, 1, cellix_render::Style::default());
            let read = |app: &mut App, view| {
                app.with_view(view, |app| {
                    let title = app.title_of(app.dock_area().unwrap());
                    let hits: Vec<_> = (title.x..title.right())
                        .map(|x| app.dock.hit(title, x))
                        .collect();
                    (app.dock.comment_count.get(), app.dock.plus_x(title), hits)
                })
            };
            app.draw_view(here, &mut grid);
            let own = read(&mut app, here);
            app.draw_view(other, &mut grid);
            let theirs = read(&mut app, other);
            assert_eq!(own.0, usize::from(counted_first), "{at}: its own count");
            assert_eq!(theirs.0, usize::from(!counted_first), "{at}: the other's");
            assert_ne!(own.1, theirs.1, "{at}: the + stands elsewhere there");
            app.draw_view(other, &mut grid);
            assert_eq!(read(&mut app, here), own, "{at}");
            for x in own.1..own.1 + 3 {
                app.draw_view(other, &mut grid);
                app.with_view(here, |app| {
                    app.view.last_click = None;
                    click(app, x, 0);
                    let menu = matches!(app.view.overlay, Overlay::Menu(_));
                    assert!(menu, "{at}: column {x} is the +");
                    app.view.overlay = Overlay::None;
                });
                let kept = app.dock.sessions.iter().filter(|s| s.tabbed).count();
                assert_eq!(kept, 1, "{at}: the shell's tab stays");
            }
        }
    }
}
