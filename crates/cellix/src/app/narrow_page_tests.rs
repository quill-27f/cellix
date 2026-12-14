//! A page of the app's own in a narrow window hides the sidebar behind its button, as a file
//! does in a window narrower still, instead of keeping a quarter of the window for it.

use cellix_input::{Command, Event, Mods, MouseEvent, MouseKind};
use cellix_render::Grid;

use super::App;

fn app_at(width: u16) -> (tempfile::TempDir, App) {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("alpha.txt"), "first line\n").unwrap();
    let app = App::new(dir.path().to_path_buf(), (width, 40));
    (dir, app)
}

fn text(app: &App) -> String {
    let mut grid = Grid::new(app.size().0, app.size().1, app.background());
    app.draw(&mut grid);
    grid.text()
}

#[test]
fn pages_hide_the_sidebar_in_a_narrow_window_and_keep_it_in_a_wide_one() {
    for page in [Command::OpenSettings, Command::ShowCompass] {
        let (_dir, mut app) = app_at(72);
        assert!(
            app.sidebar_beside().is_some(),
            "a file at 72 columns keeps the sidebar beside it"
        );
        app.run(page);
        if app.on_page_view() {
            assert!(
                app.sidebar_beside().is_none() && app.sidebar_button(),
                "{page:?} at 72 columns hides the sidebar behind its button"
            );
            app.handle(Event::Resize(120, 40));
            assert!(
                app.sidebar_beside().is_some(),
                "{page:?} at 120 columns keeps the sidebar"
            );
        }
    }
    let (_dir, mut app) = app_at(72);
    app.run(Command::OpenSettings);
    assert!(app.on_page_view(), "Settings is a page");
}

#[test]
fn settings_at_72_columns_gives_the_page_the_window_and_a_button_opens_the_sidebar() {
    let (_dir, mut app) = app_at(72);
    app.run(Command::OpenSettings);
    assert!(
        !text(&app).contains("alpha.txt"),
        "the files are not beside the page"
    );
    let x = app.main_area().x + 1;
    assert!(
        app.sidebar_button() && app.on_tabs_button(x),
        "the button stands at {x}"
    );
    app.handle(Event::Mouse(MouseEvent {
        kind: MouseKind::Left,
        x,
        y: 0,
        fine_x: f32::from(x),
        fine_y: 0.5,
        mods: Mods::default(),
    }));
    assert!(
        app.sidebar_area().is_some(),
        "the button opens the sidebar: drawer {}",
        app.view.drawer
    );
    let shown = text(&app);
    assert!(
        shown.contains("alpha.txt"),
        "the sidebar opens over the page: {shown}"
    );
}
