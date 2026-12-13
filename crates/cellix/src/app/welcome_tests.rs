//! The first run shows what makes Cellix different: the welcome page's walkthrough has a
//! button for each step, agents found on the machine start in one press, and an empty
//! folder's sidebar says what to press next.

use cellix_input::{Event, Mods, MouseEvent, MouseKind};
use cellix_render::Grid;

use super::App;

fn empty_app() -> (tempfile::TempDir, App) {
    let dir = tempfile::tempdir().unwrap();
    let app = App::new(dir.path().to_path_buf(), (150, 44));
    (dir, app)
}

fn press(app: &mut App, x: u16, y: u16) {
    for kind in [MouseKind::Left, MouseKind::Up] {
        app.handle(Event::Mouse(MouseEvent {
            kind,
            x,
            y,
            fine_x: f32::from(x),
            fine_y: f32::from(y) + 0.5,
            mods: Mods::default(),
        }));
    }
}

fn screen(app: &App) -> Grid {
    let mut grid = Grid::new(app.size().0, app.size().1, app.background());
    app.draw(&mut grid);
    grid
}

#[test]
fn the_welcome_walkthrough_has_a_button_for_each_step_and_they_work() {
    let (_dir, mut app) = empty_app();
    let text = screen(&app).text();
    for step in [
        "GET STARTED",
        "Open a folder",
        "Start an agent beside your files",
        "Leave a comment",
        "Set up a harness",
        "Track every project in Compass",
    ] {
        assert!(text.contains(step), "{step}: {text}");
    }
    let walk = app.welcome_walk();
    let (y, ..) = walk
        .iter()
        .find(|row| row.1.contains("Set up a harness"))
        .expect("the harness step");
    let x = app.welcome_box().x + 1;
    press(&mut app, x, *y);
    assert!(
        app.setup_page.is_some(),
        "the harness step opens the Project setup page"
    );
}

#[test]
fn the_compass_step_opens_compass_and_the_agents_step_opens_the_pane() {
    let (_dir, mut app) = empty_app();
    let x = app.welcome_box().x + 1;
    let walk = app.welcome_walk();
    let (y, ..) = walk
        .iter()
        .find(|row| row.1.contains("Start an agent"))
        .unwrap();
    press(&mut app, x, *y);
    assert!(app.dock.open, "the agent step opens the pane");
    let (_dir, mut app) = empty_app();
    let walk = app.welcome_walk();
    let (y, ..) = walk.iter().find(|row| row.1.contains("Compass")).unwrap();
    press(&mut app, x, *y);
    assert!(
        app.compass_page.is_some() || app.sidebar_view == super::SidebarView::Compass,
        "the Compass step shows Compass"
    );
}

#[test]
fn an_agent_found_on_the_machine_gets_a_row_that_starts_it() {
    let (_dir, mut app) = empty_app();
    assert!(
        !screen(&app).text().contains("Start Claude Code"),
        "nothing found, nothing offered"
    );
    app.agents.pretend_installed(&["claude", "codex"]);
    let text = screen(&app).text();
    assert!(text.contains("Start Claude Code"), "{text}");
    assert!(text.contains("Start Codex"), "{text}");
}

#[test]
fn an_empty_folders_sidebar_says_what_to_press_next() {
    let (_dir, mut app) = empty_app();
    let grid = screen(&app);
    let text = grid.text();
    assert!(text.contains("This folder is empty."), "{text}");
    // The sidebar's own rows: the first 60 columns, where the page's rows aren't.
    let side = |y: u16| grid.row_text(y).chars().take(60).collect::<String>();
    assert!(
        (0..grid.height()).any(|y| side(y).contains("New Document") && side(y).contains("Ctrl+N")),
        "a row to start a document with its key: {text}"
    );
    let y_agent = (0..grid.height())
        .find(|y| side(*y).contains("Start an Agent"))
        .expect("a row to start an agent");
    press(&mut app, 4, y_agent);
    assert!(app.dock.open, "the row starts what it says");
}
