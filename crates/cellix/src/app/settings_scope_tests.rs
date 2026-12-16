use super::App;
use crate::settings::Settings;
use cellix_input::{Command, Event, Key, KeyEvent, Mods, MouseEvent, MouseKind};
use cellix_render::Grid;
use std::fs;

fn screen(app: &App) -> String {
    let mut grid = Grid::new(app.size().0, app.size().1, app.background());
    app.draw(&mut grid);
    grid.text()
}

fn press(app: &mut App, label: &str) {
    let text = screen(app);
    let (x, y) = text
        .lines()
        .enumerate()
        .find_map(|(y, line)| {
            let start = line.split_once(label)?.0;
            Some((start.chars().count() as u16 + 1, y as u16))
        })
        .unwrap_or_else(|| panic!("missing {label} in\n{text}"));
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

#[test]
fn settings_split_by_scope_and_save_in_the_right_workspace() {
    for (size, desktop) in [((140, 50), false), ((140, 50), true), ((84, 36), false)] {
        let home = tempfile::tempdir().unwrap();
        let file = home.path().join("settings.json");
        let legacy = r#"{"auto_save":"after_delay","review_agent":"claude","extra":42}"#;
        fs::write(&file, legacy).unwrap();
        let project = tempfile::tempdir().unwrap();
        let mut app = App::new(project.path().to_owned(), size);
        app.view.desktop = desktop;
        app.settings_file = Some(file.clone());
        app.settings = Settings::load_with(Some(&file), project.path());
        app.run(Command::OpenSettings);
        press(&mut app, "This machine");
        let text = screen(&app);
        assert!(
            text.contains("rust-analyzer") && !text.contains("Auto save"),
            "{text}"
        );
        press(&mut app, "This window");
        let text = screen(&app);
        assert!(
            text.contains(if desktop { "Desktop Settings" } else { "Theme" })
                && !text.contains("Auto save"),
            "{text}"
        );
        press(&mut app, "This workspace");
        for c in "Auto save".chars() {
            app.handle(Event::Key(KeyEvent::plain(Key::Char(c))));
        }
        press(&mut app, "On leaving");
        assert_eq!(app.settings.auto_save.as_deref(), Some("on_focus_change"));
        let saved = Settings::load_with(Some(&file), project.path());
        assert_eq!(saved.auto_save, app.settings.auto_save);
        assert_eq!(saved.review_agent.as_deref(), Some("claude"));
        let other = Settings::load_with(Some(&file), home.path());
        assert_eq!(other.auto_save.as_deref(), Some("after_delay"));
        assert_eq!(fs::read_to_string(file).unwrap(), legacy);
    }
}

#[test]
fn every_setting_has_an_owner_and_legacy_agent_choices_survive() {
    use crate::settings::{Scope, scope_of};
    let fields = serde_json::to_value(Settings::default()).unwrap();
    for key in fields.as_object().unwrap().keys() {
        assert!(scope_of(key).is_some(), "{key}");
    }
    let dir = tempfile::tempdir().unwrap();
    let user = dir.path().join("settings.json");
    let root = dir.path().join("checkout");
    let project = root.join(".cellix/settings.json");
    fs::create_dir_all(project.parent().unwrap()).unwrap();
    fs::write(&project, r#"{"default_agent":"claude","extra":81}"#).unwrap();
    assert_eq!(
        Settings::load_with(Some(&user), &root).ask_agent.as_deref(),
        Some("claude")
    );
    for (key, value, owner) in [
        ("ask_agent", "codex", Scope::Workspace),
        ("review_agent", "gemini", Scope::Workspace),
        ("theme", "light", Scope::Window),
        ("remote_docs_mcp", "docs", Scope::Machine),
    ] {
        assert_eq!(scope_of(key), Some(owner));
        Settings::store_scoped(&user, &root, key, value.into()).unwrap();
    }
    let local = crate::integrations::read_settings(&user).unwrap();
    let shared = crate::integrations::read_settings(&project).unwrap();
    assert_eq!(local["theme"], "light");
    assert_eq!(local["remote_docs_mcp"], "docs");
    assert_eq!(
        local["_cellix_owned_keys"],
        serde_json::json!(["theme", "remote_docs_mcp"])
    );
    assert_eq!(local.len(), 3);
    assert_eq!(shared["extra"], 81);
    assert_eq!(shared.len(), 3);
    let read = Settings::load_with(Some(&user), &root);
    assert_eq!(read.ask_agent.as_deref(), Some("codex"));
    assert_eq!(read.review_agent.as_deref(), Some("gemini"));
}

#[cfg(unix)]
#[test]
fn workspace_settings_do_not_write_through_links() {
    use std::os::unix::fs::symlink;
    let home = tempfile::tempdir().unwrap();
    let user = home.path().join("settings.json");
    fs::write(&user, "{}").unwrap();
    let root = tempfile::tempdir().unwrap();
    let folder = root.path().join(".cellix");
    let save = || Settings::store_scoped(&user, root.path(), "word_wrap", true.into());
    symlink(home.path(), &folder).unwrap();
    assert!(save().is_err());
    fs::remove_file(&folder).unwrap();
    fs::create_dir(&folder).unwrap();
    symlink(&user, folder.join("settings.json")).unwrap();
    assert!(save().is_err());
    fs::remove_file(folder.join("settings.json")).unwrap();
    symlink(&user, folder.join("settings.cellix-new")).unwrap();
    save().unwrap();
    assert_eq!(fs::read_to_string(user).unwrap(), "{}");
}

#[test]
fn legacy_project_preferences_survive_until_the_window_chooses() {
    let dir = tempfile::tempdir().unwrap();
    let user = dir.path().join("settings.json");
    fs::write(&user, r#"{"theme":"dark","motion":true}"#).unwrap();
    let root = dir.path().join("checkout");
    let project = root.join(".cellix/settings.json");
    fs::create_dir_all(project.parent().unwrap()).unwrap();
    let legacy = r#"{"theme":"auto","motion":false,"word_wrap":true}"#;
    fs::write(&project, legacy).unwrap();
    let open = || Settings::load_with(Some(&user), &root);
    assert_eq!(open().theme.as_deref(), Some("auto"));
    Settings::store_scoped(&user, &root, "theme", "light".into()).unwrap();
    assert_eq!(open().theme.as_deref(), Some("light"));
    assert_eq!(open().word_wrap, Some(true));
    assert_eq!(open().motion, Some(false));
    assert_eq!(fs::read_to_string(&project).unwrap(), legacy);
}
