//! What turns, and what asks for frames: the spinner as the app places it, driven through the
//! app and read off the drawn grid.

use std::fs;

use cellix_input::{Command, Event, Mods, MouseEvent, MouseKind};
use cellix_render::Grid;
use tempfile::TempDir;

use super::App;
use crate::settings_page::Control;

fn project() -> (TempDir, App) {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("alpha.txt"), "first line\nsecond line\n").unwrap();
    let app = App::new(dir.path().to_path_buf(), (120, 36));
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
            fine_x: x as f32,
            fine_y: y as f32 + 0.5,
            mods: Mods::default(),
        }));
    }
}

/// With nothing under way, a frame asks for no other: the loop waits as it always did, and
/// nothing is drawn or sent until something happens.
#[test]
fn nothing_under_way_asks_for_no_frames() {
    let (dir, mut app) = project();
    app.open(&dir.path().join("alpha.txt")).unwrap();
    app.run(Command::ShowAgents);
    let grid = screen(&app);
    assert!(grid.turn.is_some(), "motion is on unless turned off");
    assert!(!grid.spinning, "but nothing turns");
}

/// Inside Claude Code's pane nothing turns: the mod keeps only the pictures on screen, so
/// each step would be its row's picture crossing again, or by file the whole pane's.
#[test]
fn inside_claude_codes_pane_a_spinner_stands_still() {
    let (_dir, mut app) = project();
    assert!(app.turn().is_some());
    app.view.in_pane = true;
    assert_eq!(app.turn(), None);
    let mut grid = screen(&app);
    grid.spinner(4.0, 3, 0.65, cellix_render::Rgb(1, 2, 3), app.background());
    assert!(!grid.spinning, "so the pane asks for no frames");
}

/// Motion is a switch on Settings' Appearance page. Off, every spinner is a still dot: the
/// grid has no step for one to stand at, and nothing on it turns.
#[test]
fn motion_is_a_switch_in_settings() {
    let (_dir, mut app) = project();
    // Appearance now lists the layouts between Side pane and the switches.
    app.handle(Event::Resize(120, 42));
    app.run(Command::OpenSettings);
    let text = screen(&app).text();
    assert!(text.contains("Motion"), "{text}");
    let area = app.sheet_area();
    let spot = |app: &App| {
        let page = app.settings_page.as_ref().unwrap();
        let spots = page.controls(area);
        spots.iter().find(|(_, c)| *c == Control::Motion).unwrap().0
    };
    let switch = spot(&app);
    assert!(app.turn().is_some());
    click(&mut app, switch.x + 1, switch.y);
    assert_eq!(app.settings.motion, Some(false));
    assert_eq!(app.turn(), None);
    let mut grid = screen(&app);
    assert_eq!(grid.turn, None);
    // A spinner placed now is a still dot, on cells as on pictures, and asks for nothing.
    let style = app.background();
    grid.spinner(4.0, 3, 0.65, cellix_render::Rgb(1, 2, 3), style);
    assert_eq!(grid.cell(4, 3).symbol, cellix_render::spinner::STILL);
    assert!(!grid.spinning);
    click(&mut app, switch.x + 1, switch.y);
    assert_eq!(app.settings.motion, Some(true));
    let mut grid = screen(&app);
    grid.spinner(4.0, 3, 0.65, cellix_render::Rgb(1, 2, 3), style);
    assert!(grid.spinning, "on again, it turns");
    let step = grid.turn.unwrap();
    assert_eq!(
        grid.cell(4, 3).symbol,
        cellix_render::spinner::FRAMES[step as usize]
    );
}

#[test]
fn switching_motion_off_is_local_to_the_client() {
    use cellix_wire::{ClientKind, ClientMsg, Display, Hello, Pipe, ServerMsg};
    use std::time::Instant;
    let (_dir, app) = project();
    let mut core = crate::server::Core::new(app, None);
    let mut connect = |desktop: bool| {
        let (server, mut client) = Pipe::pair();
        client
            .send(&ClientMsg::Hello(Hello {
                major: cellix_wire::MAJOR,
                minor: cellix_wire::MINOR,
                client: if desktop {
                    ClientKind::Desktop
                } else {
                    ClientKind::Terminal
                },
                version: "test".into(),
                runtime: None,
                display: Display {
                    tier: if desktop {
                        cellix_wire::Tier::Desktop
                    } else {
                        cellix_wire::Tier::Cells
                    },
                    theme: Some(if desktop { "light" } else { "dark" }.into()),
                    font: Some(cellix_render::CodeFont::new(
                        Some(if desktop { "Menlo" } else { "Monaco" }),
                        Some(if desktop { 17 } else { 12 }),
                    )),
                    interface_size: if desktop { 125 } else { 90 },
                    motion: Some(true),
                    cols: 120,
                    rows: 42,
                    ..Display::default()
                },
                caps: Default::default(),
            }))
            .unwrap();
        core.connect(server).unwrap();
        let Some(ServerMsg::Welcome(w)) = client.try_recv() else {
            panic!("missing welcome")
        };
        let Some(ServerMsg::Display(d)) = client.try_recv() else {
            panic!("missing initial settings")
        };
        assert_eq!(d.motion, Some(true));
        (w.view, client)
    };
    let (a, mut first) = connect(false);
    let (b, mut second) = connect(true);
    core.app_mut().with_view(a, |app| {
        app.run(Command::OpenSettings);
        let area = app.sheet_area();
        let (rect, _) = app
            .settings_page
            .as_ref()
            .unwrap()
            .controls(area)
            .into_iter()
            .find(|(_, c)| *c == Control::Motion)
            .unwrap();
        click(app, rect.x + 1, rect.y);
    });
    core.step(Instant::now());
    for (window, expected) in [(&mut first, Some(false)), (&mut second, None)] {
        let mut motion = None;
        while let Some(message) = window.try_recv() {
            if let ServerMsg::Display(d) = message {
                motion = d.motion;
            }
        }
        assert_eq!(motion, expected);
    }
    for (id, desktop) in [(b, true), (a, false)] {
        core.app_mut().with_view(id, |app| {
            assert_eq!(app.settings.motion != Some(false), desktop);
            assert_eq!(
                app.settings.code_font().family,
                if desktop { "Menlo" } else { "Monaco" }
            );
            assert_eq!(
                app.settings.code_font().points,
                if desktop { 17 } else { 12 }
            );
            assert_eq!(
                app.settings.interface_size,
                Some(if desktop { 125 } else { 90 })
            );
            assert_eq!(app.theme().is_light(), desktop);
            if desktop {
                assert!(app.settings_page.is_none());
                app.run(Command::OpenSettings);
                let places = app
                    .settings_page
                    .as_ref()
                    .unwrap()
                    .controls(app.sheet_area());
                assert!(!places.iter().any(|(_, c)| matches!(
                    c,
                    Control::FontFamily
                        | Control::SmoothScroll
                        | Control::Motion
                        | Control::InterfaceSize(_)
                        | Control::RowHeight(_)
                )));
                let (r, _) = places
                    .iter()
                    .find(|(_, c)| *c == Control::DesktopSettings)
                    .unwrap();
                click(app, r.x + 1, r.y);
            }
        });
    }
    core.step(Instant::now());
    assert!(
        std::iter::from_fn(|| second.try_recv())
            .any(|m| matches!(m,ServerMsg::Display(d) if d.open_settings==Some(true)))
    );
}
