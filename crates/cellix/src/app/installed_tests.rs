//! A newer Cellix installed is offered on the bar at the foot, and a press restarts the
//! workspace's server from it (#116).

use std::fs;
use std::path::Path;
use std::time::{Duration, Instant};

use cellix_input::{Event, Mods, MouseEvent, MouseKind};
use cellix_render::Grid;

use super::App;

fn screen(app: &App) -> Grid {
    let mut grid = Grid::new(app.size().0, app.size().1, app.background());
    app.draw(&mut grid);
    grid
}

fn foot(app: &App) -> String {
    screen(app).row_text(app.size().1 - 1)
}

fn press(app: &mut App, (x, y): (u16, u16)) {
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

/// A stand-in Cellix: it says it's `version`, and writes what else it's asked to do beside
/// itself.
fn install(program: &Path, version: &str) {
    let script = format!(
        "#!/bin/sh\nif [ \"$1\" = --version ]; then echo 'cellix {version}'; exit 0; fi\necho \"$@\" > \"$0.ran\"\n"
    );
    // Another file, as an installer leaves: the one before may still be running.
    let fresh = program.with_extension("new");
    fs::write(&fresh, script).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&fresh, fs::Permissions::from_mode(0o755)).unwrap();
    }
    fs::rename(&fresh, program).unwrap();
}

/// Ticks until the version asked has come back.
fn settle(app: &mut App) {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        for _ in 0..super::EXPLORER_REFRESH_TICKS {
            app.handle(Event::Tick);
        }
        app.poll();
        if !app.installed.asking() {
            return;
        }
        assert!(Instant::now() < deadline, "the version was never told");
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn a_newer_cellix_installed_is_offered_and_restarts_the_server() {
    let dir = tempfile::tempdir().unwrap();
    let project = dir.path().join("project");
    fs::create_dir(&project).unwrap();
    let program = dir.path().join("cellix");
    install(&program, env!("CARGO_PKG_VERSION"));
    let mut app = App::new(project.clone(), (140, 30));
    app.installed.program = Some(program.clone());
    settle(&mut app);
    assert!(!foot(&app).contains("installed"), "{}", foot(&app));

    // The same version again, or an older one, offers nothing.
    install(&program, env!("CARGO_PKG_VERSION"));
    settle(&mut app);
    install(&program, "0.1.0");
    settle(&mut app);
    assert!(!foot(&app).contains("installed"), "{}", foot(&app));

    install(&program, "99.0.0");
    settle(&mut app);
    let said = foot(&app);
    assert!(
        said.contains("Cellix 99.0.0 installed · Restart Server"),
        "{said}"
    );
    let (at, end) = app.status_update().unwrap();
    assert!(
        app.status_tail() == Some(at),
        "it's first of the bar's own items"
    );
    // It holds its words, and what's before it stops short of it.
    let row: Vec<char> = said.chars().collect();
    let chip: String = row[usize::from(at)..usize::from(end)].iter().collect();
    assert!(
        chip.contains("Cellix 99.0.0 installed · Restart Server"),
        "{chip:?}"
    );
    assert_eq!(row[usize::from(at) - 1], ' ', "{said}");

    let y = app.size().1 - 1;
    app.view.hover = Some((at + 2, y));
    assert_eq!(app.pointer(), "pointer");
    press(&mut app, (end - 2, y));
    let ran = program.with_extension("ran");
    let deadline = Instant::now() + Duration::from_secs(10);
    while !ran.exists() {
        assert!(Instant::now() < deadline, "the restart never started");
        std::thread::sleep(Duration::from_millis(20));
    }
    std::thread::sleep(Duration::from_millis(100));
    let text = fs::read_to_string(&ran).unwrap();
    let root = text.trim().strip_prefix("server restart ").expect(&text);
    assert_eq!(
        Path::new(root).canonicalize().unwrap(),
        project.canonicalize().unwrap()
    );
}
