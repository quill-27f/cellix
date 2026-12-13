//! Icon-only controls say what they are. The layouts button no longer wears the table's
//! icon, and the bar's Workspaces, Compass and bell icons are named under the pointer as the
//! rail's and the top right's are.

use cellix_input::{Event, Mods, MouseEvent, MouseKind};
use cellix_render::{Grid, Icon};

use super::App;

fn app() -> (tempfile::TempDir, App) {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("alpha.txt"), "first line\n").unwrap();
    let app = App::new(dir.path().to_path_buf(), (150, 40));
    (dir, app)
}

fn hover(app: &mut App, x: u16, y: u16) {
    app.handle(Event::Mouse(MouseEvent {
        kind: MouseKind::Move,
        x,
        y,
        fine_x: f32::from(x),
        fine_y: f32::from(y) + 0.5,
        mods: Mods::default(),
    }));
}

fn text(app: &App) -> String {
    let mut grid = Grid::new(app.size().0, app.size().1, app.background());
    app.draw(&mut grid);
    grid.text()
}

#[test]
fn the_layouts_button_has_an_icon_of_its_own_and_is_not_the_tables() {
    let (_dir, app) = app();
    let actions = app.pane_actions();
    let layout = actions
        .iter()
        .find(|(_, _, command, _)| *command == cellix_input::Command::LayoutMenu)
        .expect("the layouts button");
    assert_eq!(layout.1, Icon::Layout);
    assert!(
        actions.iter().all(|(_, icon, ..)| *icon != Icon::Table),
        "nothing at the top right reads as the document's table"
    );
}

#[test]
fn the_bars_workspaces_and_bell_icons_are_named_under_the_pointer() {
    let (_dir, mut app) = app();
    let y = app.size().1 - 1;
    let (at, end) = app.status_workspaces().expect("Workspaces in the bar");
    assert!(
        !text(&app).contains("Workspaces"),
        "unhovered, just an icon"
    );
    hover(&mut app, (at + end) / 2, y);
    assert!(text(&app).contains("Workspaces"), "named when pointed at");
    let (at, end) = app.status_bell().expect("the bell");
    hover(&mut app, (at + end) / 2, y);
    assert!(text(&app).contains("Notifications"), "the bell is named");
}
