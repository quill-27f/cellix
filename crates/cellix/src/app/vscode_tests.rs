//! VS Code's settings and keybindings come across from the welcome page's row or the palette:
//! what Cellix has an equal for is kept and the rest is counted, and the row is gone once
//! they have.

use std::fs;

use cellix_input::{Command, Event, Key, KeyEvent, Mods, MouseEvent, MouseKind};
use cellix_render::Grid;

use super::App;

/// A home folder with VS Code's user files in it, and an app over an empty project.
fn with_vscode() -> (tempfile::TempDir, tempfile::TempDir, App) {
    let home = tempfile::tempdir().unwrap();
    let user = home.path().join(".config/Code/User");
    fs::create_dir_all(&user).unwrap();
    fs::write(
        user.join("settings.json"),
        "{\n // mine\n \"editor.wordWrap\": \"on\",\n \"editor.minimap.enabled\": false,\n \"editor.fontSize\": 15,\n}",
    )
    .unwrap();
    fs::write(
        user.join("keybindings.json"),
        r#"[{"key": "ctrl+shift+o", "command": "workbench.action.gotoSymbol"}]"#,
    )
    .unwrap();
    crate::settings::TEST_HOME.with(|h| *h.borrow_mut() = Some(home.path().to_path_buf()));
    let project = tempfile::tempdir().unwrap();
    let app = App::new(project.path().to_path_buf(), (150, 44));
    (home, project, app)
}

fn screen(app: &App) -> Grid {
    let mut grid = Grid::new(app.size().0, app.size().1, app.background());
    app.draw(&mut grid);
    grid
}

#[test]
fn the_welcome_page_offers_vs_codes_settings_and_the_press_brings_them_across() {
    let (_home, _project, mut app) = with_vscode();
    assert!(
        !screen(&app).text().contains("Import VS Code Settings"),
        "not offered until VS Code's folder was found"
    );
    app.vscode_found = true;
    assert!(screen(&app).text().contains("Import VS Code Settings"));
    let rows = app.welcome_rows();
    let (y, ..) = rows
        .iter()
        .find(|row| row.1 == "Import VS Code Settings")
        .expect("the row");
    let x = app.welcome_box().x + 1;
    let y = *y;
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
    assert_eq!(app.settings.word_wrap, Some(true), "the wrap came across");
    assert_eq!(app.settings.minimap, Some(false));
    let keys = KeyEvent {
        key: Key::Char('o'),
        mods: Mods {
            ctrl: true,
            shift: true,
            ..Mods::default()
        },
    };
    assert_eq!(
        app.workflow.keys.command(keys),
        Some(Command::GoToSymbol),
        "the key does what VS Code's did"
    );
    let said = app.message.borrow().clone();
    assert!(
        said.contains("Imported 2 settings and 1 keybindings") && said.contains("1 with nothing"),
        "{said}"
    );
    assert!(
        !screen(&app).text().contains("Import VS Code Settings"),
        "no longer offered once done"
    );
    crate::settings::TEST_HOME.with(|h| *h.borrow_mut() = None);
}

#[test]
fn importing_with_no_vs_code_says_so_and_changes_nothing() {
    let home = tempfile::tempdir().unwrap();
    crate::settings::TEST_HOME.with(|h| *h.borrow_mut() = Some(home.path().to_path_buf()));
    let project = tempfile::tempdir().unwrap();
    let mut app = App::new(project.path().to_path_buf(), (150, 44));
    app.run(Command::ImportVsCode);
    let said = app.message.borrow().clone();
    assert!(said.contains("No VS Code settings"), "{said}");
    assert_eq!(app.settings.word_wrap, None);
    crate::settings::TEST_HOME.with(|h| *h.borrow_mut() = None);
}
