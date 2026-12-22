//! Settings on the bar at the foot. They're Cellix's, over every workspace, so the button that
//! opens them stands on the frame with the bell and the button that quits, and not at the end
//! of one sidebar's row of views, where it was (the person, 10 December: "Settings should be
//! bottom right icon since it's an overarching settings among all the workspaces").

use std::fs;
use std::rc::Rc;

use cellix_input::{Command, Event, Key, KeyEvent, Mods, MouseEvent, MouseKind};
use cellix_render::{Grid, Icon, Paint};
use tempfile::TempDir;

use super::{App, SETTINGS_MARK, SETTINGS_TIP};

fn project(size: (u16, u16)) -> (TempDir, App) {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("alpha.txt"), "first line\n").unwrap();
    let app = App::new(dir.path().to_path_buf(), size);
    (dir, app)
}

fn pictures(app: &mut App) {
    app.set_measure(Rc::new(cellix_render::FontMeasure::new(17, 37)));
}

fn screen(app: &App) -> Grid {
    let mut grid = Grid::new(app.size().0, app.size().1, app.background());
    app.draw(&mut grid);
    grid
}

fn mouse(app: &mut App, kind: MouseKind, (x, y): (u16, u16)) {
    app.handle(Event::Mouse(MouseEvent {
        kind,
        x,
        y,
        fine_x: f32::from(x) + 0.5,
        fine_y: f32::from(y) + 0.5,
        mods: Mods::default(),
    }));
}

fn press(app: &mut App, at: (u16, u16)) {
    mouse(app, MouseKind::Left, at);
    mouse(app, MouseKind::Up, at);
}

/// Where the sliders are drawn, in columns and rows from the window's top left, and in what
/// colour.
fn sliders(grid: &Grid) -> Vec<(f32, f32, cellix_render::Rgb)> {
    let unit = cellix_render::UNIT as f32;
    (grid.paint.iter())
        .filter_map(|p| match p {
            Paint::Icon {
                icon: Icon::Settings,
                bounds,
                color,
            } => Some((
                (bounds.x as f32 + bounds.w as f32 / 2.0) / unit,
                (bounds.y as f32 + bounds.h as f32 / 2.0) / unit,
                *color,
            )),
            _ => None,
        })
        .collect()
}

/// The column the gear is in on a row, where there are no pictures.
fn gear_in(grid: &Grid, y: u16) -> Option<u16> {
    let row = grid.row_text(y);
    let at = row.find(SETTINGS_MARK)?;
    Some(row[..at].chars().count() as u16)
}

/// With pictures: the sliders are on the foot, after the bell and before the line and the
/// power mark, and nowhere in the views' row across the top of the sidebar. Pointed at, the
/// button is named on the row over the bar and takes the hand; pressed, Settings opens, and
/// it's in the accent while they're open; pressed again, they close, as the view's icon did.
#[test]
fn settings_stand_on_the_foot_between_the_bell_and_quit() {
    let (_dir, mut app) = project((150, 40));
    pictures(&mut app);
    assert!(app.views_on_top(), "the views across the sidebar's top");
    let foot = app.size().1 - 1;
    let (at, end) = app.status_settings().expect("on the foot");
    let (_, bell_end) = app.status_bell().expect("the bell");
    let quit = app.quit_button().expect("the button that quits");
    // Placed by pixels, one gap from the bell's ink and the line's (`STATUS_ITEM_GAP`,
    // measured in the_bar_items_lit_chip_shows_and_fits_what_it_holds): after the bell's
    // cells, and before the line and the power mark's.
    assert!(bell_end <= at, "after the bell: {bell_end} {at}");
    // A press finds the button that quits by its chip, where the mark stands at the bar's
    // end; its cell started a column after Settings' before the mark moved there.
    let quit_at = (0..app.size().0)
        .find(|x| app.on_quit(*x, quit.y))
        .expect("a press finds it");
    assert!(
        end + 1 < quit_at,
        "before the line and the power mark: {end} {quit_at}"
    );
    let grid = screen(&app);
    let drawn = sliders(&grid);
    assert_eq!(drawn.len(), 1, "once, on the foot: {drawn:?}");
    let (x, y, color) = drawn[0];
    assert!(y > f32::from(foot) && y < f32::from(foot) + 1.0, "{y}");
    assert!(
        x > f32::from(at) && x < f32::from(end),
        "in its columns: {x}"
    );
    assert_eq!(color, app.view.theme.status.fg, "quiet, as the bell is");
    // The views' row holds the views and the button that hides the sidebar, and nothing
    // after the last view is one.
    let row = app.activity_area();
    let views: Vec<Option<usize>> = (row.x..row.right()).map(|x| app.view_at(x, 0)).collect();
    let last = views.iter().flatten().max().copied();
    assert_eq!(last, Some(super::ACTIVITY.len() - 1));
    assert!(
        super::RAIL_NAMES.iter().all(|name| *name != "Settings"),
        "Settings isn't a view"
    );

    // Pointed at: named, a chip behind it, and the hand.
    mouse(&mut app, MouseKind::Move, (at + 1, foot));
    let grid = screen(&app);
    let said: String = (grid.paint.iter())
        .filter_map(|p| match p {
            Paint::Text { text, .. } => Some(text.as_str()),
            _ => None,
        })
        .collect();
    assert!(said.contains(SETTINGS_TIP), "named: {said}");
    assert_eq!(
        sliders(&grid)[0].2,
        app.view.theme.text.fg,
        "lit under the pointer"
    );
    assert_eq!(app.pointer(), "pointer");

    // Pressed: Settings, with its button lit.
    press(&mut app, (at + 1, foot));
    assert!(app.settings_page.is_some(), "Settings opened");
    let grid = screen(&app);
    assert!(grid.text().contains("Appearance"), "{}", grid.text());
    mouse(&mut app, MouseKind::Move, (60, 20));
    // The page's tab has the sliders too; the button's are the ones on the foot.
    let on_foot = sliders(&screen(&app))
        .into_iter()
        .find(|(_, y, _)| *y > f32::from(foot))
        .expect("on the foot");
    assert_eq!(on_foot.2, app.view.theme.accent, "in the accent while open");
    // Pressed again, they close.
    press(&mut app, (at + 1, foot));
    assert!(app.settings_page.is_none(), "closed");
}

/// Where there are no pictures, the button is the gear on the foot, before Quit, and a press
/// on it opens Settings. The rail down the left has the views and the sidebar's button only.
#[test]
fn settings_are_the_gear_on_the_foot_where_there_are_no_pictures() {
    let (_dir, mut app) = project((120, 40));
    assert!(!app.views_on_top(), "a rail of cells");
    let foot = app.size().1 - 1;
    let grid = screen(&app);
    let x = gear_in(&grid, foot).expect("the gear on the foot");
    let (at, end) = app.status_settings().unwrap();
    assert!(x >= at && x < end, "in its columns");
    let row = grid.row_text(foot);
    let after = &row[row.find(SETTINGS_MARK).unwrap()..];
    assert!(after.trim_end().ends_with("Quit"), "before Quit: {row}");
    let rail = app.activity_area();
    for y in rail.y..rail.bottom() {
        assert_eq!(
            gear_in(&grid, y).filter(|x| *x < rail.right()),
            None,
            "row {y}"
        );
    }
    // Named on the row over the bar.
    mouse(&mut app, MouseKind::Move, (x, foot));
    let named = screen(&app);
    assert!(
        named.row_text(foot - 1).contains(SETTINGS_TIP),
        "{}",
        named.text()
    );
    press(&mut app, (x, foot));
    assert!(app.settings_page.is_some(), "Settings opened");
    assert!(screen(&app).text().contains("Appearance"));
}

/// The bar gives way in a narrow window, and Settings stay on it with Quit: at 64 columns,
/// where the window is compact, and at the narrowest that keeps Quit. Narrower, the two go
/// together, the bell ends the bar a column from the window's edge, and the hint keeps its
/// words.
#[test]
fn settings_stay_on_the_foot_of_a_narrow_window() {
    for width in [super::QUIT_FROM - 1, 30] {
        let (_dir, app) = project((width, 30));
        assert_eq!(app.quit_button(), None, "at {width}");
        assert_eq!(app.status_settings(), None, "at {width}");
        let (_, bell_end) = app.status_bell().expect("the bell");
        assert_eq!(bell_end, width - 1, "at {width}");
        assert!(
            !screen(&app).row_text(29).contains(SETTINGS_MARK),
            "at {width}"
        );
        assert!(
            screen(&app).row_text(29).contains("Ctrl+P open"),
            "at {width}"
        );
    }
    for width in [64, super::QUIT_FROM] {
        let (_dir, mut app) = project((width, 30));
        pictures(&mut app);
        let foot = app.size().1 - 1;
        let (at, end) = app.status_settings().expect("on the foot");
        let quit = app.quit_button().expect("Quit");
        // Placed by pixels, from the power mark at the bar's end: a column free between
        // Settings' cells and where a press finds Quit, so one meant for one can't land on
        // the other.
        let quit_at = (0..width)
            .find(|x| app.on_quit(*x, quit.y))
            .expect("a press finds Quit");
        assert!(end < quit_at, "at {width}: {end} {quit_at}");
        let (bell, _) = app.status_bell().expect("the bell");
        assert!(bell < at, "the bell before them at {width}");
        let drawn = sliders(&screen(&app));
        assert_eq!(drawn.len(), 1, "drawn at {width}");
        assert!(drawn[0].1 > f32::from(foot), "on the foot at {width}");
        press(&mut app, (at + 1, foot));
        assert!(app.settings_page.is_some(), "opened at {width}");
    }
}

/// Settings keep their way in from the keyboard: the palette's Preferences: Open Settings.
#[test]
fn the_palette_still_opens_settings() {
    let (_dir, mut app) = project((120, 40));
    app.run(Command::CommandPalette);
    for c in "open settings".chars() {
        app.handle(Event::Key(KeyEvent::plain(Key::Char(c))));
    }
    assert!(screen(&app).text().contains("Preferences: Open Settings"));
    app.handle(Event::Key(KeyEvent::plain(Key::Enter)));
    assert!(app.settings_page.is_some(), "Settings opened");
}
