//! Settings' Side pane: the pane at the window's left, then the sidebar, then the file, for
//! someone used to the chat on the left. Chosen on Appearance as a person would, and read
//! off the grid: where the pane and the file stand, the pane's edge dragged from its right,
//! its maximize, its button that hides it and the one that brings it back, the drawer of a
//! crowded window, and presses into it.

use std::fs;
use std::rc::Rc;

use cellix_input::{Command, Event, Key, KeyEvent, Mods, MouseEvent, MouseKind};
use cellix_render::{FontMeasure, Grid, Icon, Paint, Rect};
use tempfile::TempDir;

use super::{App, Maximized};
use crate::dock::TabHit;
use crate::settings_page::Control;

fn project(size: (u16, u16)) -> (TempDir, App) {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("alpha.txt"), "first line\n").unwrap();
    let app = App::new(dir.path().to_path_buf(), size);
    (dir, app)
}

/// The tour's terminal: columns of 17 px, rows of 50, words sized for a line of 36.
fn pictures(app: &mut App) {
    app.set_measure(Rc::new(FontMeasure::new(17, 50).with_type_row(36)));
}

fn screen(app: &App) -> Grid {
    let mut grid = Grid::new(app.size().0, app.size().1, app.background());
    app.draw(&mut grid);
    grid
}

fn mouse(app: &mut App, kind: MouseKind, x: u16, y: u16) {
    app.handle(Event::Mouse(MouseEvent {
        kind,
        x,
        y,
        fine_x: f32::from(x) + 0.5,
        fine_y: f32::from(y) + 0.5,
        mods: Mods::default(),
    }));
}

fn click(app: &mut App, x: u16, y: u16) {
    mouse(app, MouseKind::Left, x, y);
    mouse(app, MouseKind::Up, x, y);
}

fn place(app: &App, control: Control) -> Rect {
    let area = app.sheet_area();
    let page = app.settings_page.as_ref().expect("Settings is open");
    let spots = page.controls(area);
    spots
        .iter()
        .find(|(_, c)| *c == control)
        .map(|(rect, _)| *rect)
        .unwrap_or_else(|| panic!("{control:?} is on the page"))
}

/// Opens Settings, presses one of Side pane's choices, and goes back to the file.
fn choose(app: &mut App, dir: &TempDir, side: &'static str) {
    if app.settings_page.is_none() {
        app.run(Command::OpenSettings);
    }
    let at = place(app, Control::SidePane(side));
    click(app, at.x + 2, at.y);
    app.open(&dir.path().join("alpha.txt")).unwrap();
}

/// The column the first `words` on row `y` start at.
fn column_of(grid: &Grid, y: u16, words: &str) -> u16 {
    let row = grid.row_text(y);
    let at = row
        .find(words)
        .unwrap_or_else(|| panic!("{words:?} on row {y}: {row}"));
    row[..at].chars().count() as u16
}

fn with_a_shell(app: &mut App) {
    let sh = ["sh".to_string()];
    let root = app.workspace.root().to_path_buf();
    app.start_session(crate::agents::SHELL.0, &sh, &[], &root);
    app.dock.focused = false;
}

/// Appearance has Side pane under Interface size: Left and Right in a row at the page's
/// right, Right until another is chosen. A press on Left keeps it for the machine.
#[test]
fn side_pane_is_chosen_on_appearance() {
    let (dir, mut app) = project((120, 50));
    pictures(&mut app);
    app.run(Command::OpenSettings);
    let text = screen(&app).text();
    assert!(text.contains("Side pane"), "{text}");
    assert!(
        text.contains("Agents, terminals and comments at the window's left or right."),
        "{text}"
    );
    let left = place(&app, Control::SidePane("left"));
    let right = place(&app, Control::SidePane("right"));
    let size = place(&app, Control::InterfaceSize(100));
    let smooth = place(&app, Control::SmoothScroll);
    assert_eq!(left.y, right.y, "one row");
    assert!(left.x < right.x, "Left stands on the left");
    assert!(left.y > size.y && left.y < smooth.y, "under Interface size");
    assert!(!app.pane_side_left(), "on the right until chosen");

    choose(&mut app, &dir, "left");
    assert_eq!(app.settings.side_pane.as_deref(), Some("left"));
    assert!(app.pane_side_left());
    choose(&mut app, &dir, "right");
    assert_eq!(app.settings.side_pane.as_deref(), Some("right"));
    assert!(!app.pane_side_left());
}

/// Searching Settings for "layout" finds the row, and its choices work from there.

#[test]
fn searching_settings_finds_side_pane() {
    let (_dir, mut app) = project((120, 40));
    app.run(Command::OpenSettings);
    for c in "layout".chars() {
        app.handle(Event::Key(KeyEvent::plain(Key::Char(c))));
    }
    let text = screen(&app).text();
    assert!(text.contains("Side pane"), "{text}");
    let left = place(&app, Control::SidePane("left"));
    click(&mut app, left.x + 2, left.y);
    assert_eq!(app.settings.side_pane.as_deref(), Some("left"));
}

/// On the left, the pane stands at the window's left edge, the sidebar after it and the file
/// after that, to the window's right edge; its tabs are drawn there, and the file's after the
/// sidebar. Back on the right, it is as it always was. On cells, with the rail after the pane.
#[test]
fn on_the_left_the_pane_comes_first_then_the_sidebar_then_the_file() {
    let (dir, mut app) = project((140, 40));
    choose(&mut app, &dir, "left");
    app.run(Command::ShowComments);
    let pane = app.dock_area().expect("the pane is open");
    let rail = app.rail();
    let sidebar = app.sidebar_frame().expect("the sidebar shows");
    let main = app.main_area();
    assert_eq!(pane.x, 0, "the pane at the window's left");
    assert_eq!(rail.x, pane.right(), "the rail after it");
    assert_eq!(sidebar.x, rail.right(), "the sidebar after that");
    assert_eq!(main.x, sidebar.right(), "and the file");
    assert_eq!(main.right(), 140, "to the window's right edge");
    let grid = screen(&app);
    let comments = column_of(&grid, 0, "Comments");
    let file = column_of(&grid, 0, "alpha.txt");
    assert!(comments < pane.right(), "the pane's tab at the left");
    assert!(file >= main.x, "the file's tab at the right");
    // The explorer lists the file between them.
    let listed = (1..sidebar.bottom()).find(|y| grid.row_text(*y).contains("alpha.txt"));
    let listed = listed.expect("the explorer lists it");
    let at = column_of(&grid, listed, "alpha.txt");
    assert!(at > pane.right() && at < main.x, "in the sidebar: {at}");

    choose(&mut app, &dir, "right");
    let pane = app.dock_area().unwrap();
    assert_eq!(pane.right(), 140, "back at the right");
    assert_eq!(app.rail().x, 0);
    assert!(app.main_area().right() <= pane.x);
}

/// Where there are pictures the views run across the sidebar's top: the sidebar stands right
/// after the pane, and with it hidden, a column of the frame parts the pane's sheet from the
/// file's. The button that hides the pane stands at the top right, where the one that brings
/// it back does, the window with its left part filled and then in outline, each with a
/// chevron that tells it from the sidebar's own; pressed, the pane comes back at the left.
#[test]
fn on_the_left_with_pictures_the_frame_parts_the_sheets_and_the_buttons_mirror() {
    let (dir, mut app) = project((140, 40));
    pictures(&mut app);
    choose(&mut app, &dir, "left");
    with_a_shell(&mut app);
    let pane = app.dock_area().unwrap();
    let sidebar = app.sidebar_frame().unwrap();
    assert_eq!((pane.x, sidebar.x), (0, pane.right()));
    assert_eq!(app.main_area().x, sidebar.right());
    let icons = |app: &App| -> Vec<Icon> {
        let grid = screen(app);
        let icons = grid.paint.iter().filter_map(|p| match p {
            Paint::Icon { icon, .. } => Some(*icon),
            _ => None,
        });
        icons.collect()
    };
    let drawn = icons(&app);
    assert!(drawn.contains(&Icon::HidePaneLeft), "{drawn:?}");
    assert!(!drawn.contains(&Icon::HidePane));

    app.run(Command::ToggleSidebar);
    assert!(app.sidebar_frame().is_none(), "the sidebar hidden");
    let pane = app.dock_area().unwrap();
    assert_eq!(pane.x, 0);
    assert_eq!(
        app.main_area().x,
        pane.right() + 1,
        "a column of the frame between"
    );
    assert_eq!(app.main_area().right(), 140);

    // The button that hides it stands at the top right, after the icons, and nothing at the
    // end of the pane's own row does: there it stood beside the sidebar's own.
    let title = app.title_of(pane);
    let end = title.right() - 1;
    click(&mut app, end, title.y);
    assert!(
        app.dock.open,
        "nothing at the end of the pane's row hides it"
    );
    let hide = app.show_pane().expect("a button at the top right hides it");
    let last_icon = app.pane_actions().last().unwrap().0;
    assert_eq!(hide.y, 0);
    assert!(hide.x > last_icon.x, "after the icons");
    assert!(hide.right() > 140 - 4, "in the corner");
    click(&mut app, hide.x, hide.y);
    assert!(!app.dock.open, "hidden");
    assert_eq!(app.main_area().x, 0, "the file has the window");
    let drawn = icons(&app);
    assert!(drawn.contains(&Icon::ShowPaneLeft), "{drawn:?}");
    let show = app.show_pane().expect("a button brings it back");
    assert_eq!(show, hide, "where the one that hid it stood");
    click(&mut app, show.x, show.y);
    assert!(app.dock.open);
    assert_eq!(app.dock_area().unwrap().x, 0, "back at the left");

    // Maximized, it keeps the same button, the window with its left part filled.
    app.run(Command::MaximizePane);
    assert_eq!(app.view.maximized, Some(Maximized::Pane));
    let drawn = icons(&app);
    assert!(drawn.contains(&Icon::HidePaneLeft), "{drawn:?}");
    assert!(!drawn.contains(&Icon::HidePane), "{drawn:?}");
    assert_eq!(app.show_pane(), Some(hide));
}

/// The pane's edge at the left is its right one: pressed there and dragged, the pane is as
/// wide as the pointer is from the window's left, and the file has the rest.
#[test]
fn the_panes_edge_at_the_left_drags_from_its_right() {
    let (dir, mut app) = project((140, 40));
    choose(&mut app, &dir, "left");
    with_a_shell(&mut app);
    let pane = app.dock_area().unwrap();
    assert!(app.on_dock_edge(pane.right(), 12), "the column after it");
    assert!(app.on_dock_edge(pane.right() - 1, 12), "and its last");
    assert!(!app.on_dock_edge(pane.x, 12), "not the window's edge");
    mouse(&mut app, MouseKind::Left, pane.right(), 12);
    mouse(&mut app, MouseKind::Drag, 70, 12);
    mouse(&mut app, MouseKind::Up, 70, 12);
    let wide = app.dock_area().unwrap();
    assert_eq!((wide.x, wide.w), (0, 70), "dragged to the right");
    let sidebar = app.sidebar_frame().unwrap();
    assert_eq!(app.rail().x, 70);
    assert_eq!(app.main_area().x, sidebar.right());
    assert_eq!(app.main_area().right(), 140);
    mouse(&mut app, MouseKind::Left, wide.right(), 12);
    mouse(&mut app, MouseKind::Drag, 45, 12);
    mouse(&mut app, MouseKind::Up, 45, 12);
    assert_eq!(app.dock_area().unwrap().w, 45, "and back");
    // The program in it is told the pane's width.
    let screen_w = app.dock_screen().unwrap().w;
    assert_eq!(app.session_size().unwrap().0, screen_w);
}

/// Maximized from its own tab row, the pane has the window, as on the right; restored, it
/// stands at the left again.
#[test]
fn the_pane_at_the_left_maximizes_and_comes_back_there() {
    let (dir, mut app) = project((140, 40));
    pictures(&mut app);
    choose(&mut app, &dir, "left");
    with_a_shell(&mut app);
    let pane = app.dock_area().unwrap();
    let title = app.title_of(pane);
    let button = (title.x..title.right())
        .find(|x| app.dock.hit(title, *x) == Some(TabHit::Maximize))
        .expect("the button that maximizes it");
    click(&mut app, button, title.y);
    assert_eq!(app.view.maximized, Some(Maximized::Pane));
    let whole = app.dock_area().unwrap();
    assert_eq!((whole.x, whole.right()), (0, 140), "the window");
    assert_eq!(app.main_area().w, 0);
    let title = app.title_of(whole);
    let button = (title.x..title.right())
        .find(|x| app.dock.hit(title, *x) == Some(TabHit::Maximize))
        .expect("the button that restores it");
    click(&mut app, button, title.y);
    assert_eq!(app.view.maximized, None);
    assert_eq!(app.dock_area(), Some(pane), "at the left as it was");
}

/// A press in the pane at the left gives it the keyboard, and one on the file takes it back.
#[test]
fn presses_in_the_pane_at_the_left_reach_it() {
    let (dir, mut app) = project((140, 40));
    choose(&mut app, &dir, "left");
    with_a_shell(&mut app);
    let screen_area = app.dock_screen().unwrap();
    click(&mut app, screen_area.x + 4, screen_area.y + 4);
    assert!(app.dock.focused, "the pane has the keyboard");
    let main = app.main_area();
    click(&mut app, main.x + 10, main.y + 3);
    assert!(!app.dock.focused, "the file has it back");
}

/// Between 70 and 119 columns the sidebar stands aside; a view comes as a drawer over the file,
/// from the pane's edge at the left to the window's right.
#[test]
fn a_crowded_windows_drawer_stands_after_the_pane_at_the_left() {
    let (dir, mut app) = project((110, 40));
    pictures(&mut app);
    choose(&mut app, &dir, "left");
    with_a_shell(&mut app);
    let pane = app.dock_area().unwrap();
    assert_eq!(pane.x, 0);
    assert!(app.sidebar_frame().is_none(), "the sidebar stands aside");
    assert_eq!(app.main_area().x, pane.right() + 1);
    app.run(Command::ToggleSidebar);
    let drawer = app.sidebar_frame().expect("a drawer");
    assert!(app.in_drawer());
    assert_eq!(
        (drawer.x, drawer.right()),
        (pane.right(), 110),
        "from the pane to the window's right"
    );
    assert_eq!(app.dock_area(), Some(pane), "the pane stays");
}

/// Dragged under the file, a tab of the pane put back beside it lands on the window's left
/// edge, where Settings has it, and the status bar says so.
#[test]
fn a_stacked_pane_goes_back_to_the_left() {
    let (dir, mut app) = project((140, 40));
    choose(&mut app, &dir, "left");
    app.run(Command::ShowComments);
    app.dock.under = true;
    assert!(app.dock_under());
    let pane = app.dock_area().unwrap();
    let title = app.title_of(pane);
    let tab = column_of(&screen(&app), title.y, "Comments");
    mouse(&mut app, MouseKind::Left, tab + 1, title.y);
    mouse(&mut app, MouseKind::Drag, tab + 4, title.y - 3);
    mouse(&mut app, MouseKind::Drag, 2, 10);
    let said = screen(&app).row_text(app.size().1 - 1);
    assert!(
        said.contains("Drop to put the pane back on the left"),
        "{said}"
    );
    mouse(&mut app, MouseKind::Up, 2, 10);
    assert!(!app.dock_under());
    assert_eq!(
        app.dock_area().unwrap().x,
        0,
        "beside the file, at the left"
    );
}
