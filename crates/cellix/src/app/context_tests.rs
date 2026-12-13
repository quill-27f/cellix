//! What reaches an agent's input: a file dragged from the Explorer onto its tab is given to it
//! as `@path`, and messages sent while it works stand as chips until it takes them up.

use std::time::{Duration, Instant};

use cellix_input::{Event, Key, KeyEvent, Mods, MouseEvent, MouseKind};
use cellix_render::Grid;

use super::App;
use crate::dock::{Doing, TabHit};

fn agent_app() -> (tempfile::TempDir, App) {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("alpha.txt"), "first\n").unwrap();
    let mut app = App::new(dir.path().to_path_buf(), (150, 40));
    let root = app.workspace.root().to_path_buf();
    // A stand-in that echoes what it is sent, as an agent's prompt does.
    let argv = ["sh".to_string(), "-c".to_string(), "cat".to_string()];
    app.start_session("Claude Code", &argv, &[], &root);
    (dir, app)
}

fn text(app: &App) -> String {
    let mut grid = Grid::new(app.size().0, app.size().1, app.background());
    app.draw(&mut grid);
    grid.text()
}

fn mouse(app: &mut App, kind: MouseKind, x: u16, y: u16) {
    app.handle(Event::Mouse(MouseEvent {
        kind,
        x,
        y,
        fine_x: f32::from(x),
        fine_y: f32::from(y) + 0.5,
        mods: Mods::default(),
    }));
}

fn type_line(app: &mut App, words: &str) {
    let session = &mut app.dock.sessions[0];
    for c in words.chars() {
        session.key(KeyEvent::plain(Key::Char(c)));
    }
    session.key(KeyEvent::plain(Key::Enter));
}

#[test]
fn messages_sent_while_an_agent_works_stand_as_chips_until_its_turn_ends() {
    let (_dir, mut app) = agent_app();
    type_line(&mut app, "sent at rest");
    assert!(app.dock.sessions[0].queued().is_empty());
    app.dock.sessions[0].set_doing(Doing::Working);
    type_line(&mut app, "fix the tests");
    type_line(&mut app, "then update the docs");
    let shown = text(&app);
    assert!(shown.contains("Queued"), "{shown}");
    assert!(shown.contains("fix the tests"), "{shown}");
    assert!(shown.contains("then update the docs"), "{shown}");
    assert!(
        !shown.contains("sent at rest\u{2026}") && app.dock.sessions[0].queued().len() == 2,
        "only what was sent while it worked"
    );
    app.dock.sessions[0].set_doing(Doing::Idle);
    let shown = text(&app);
    assert!(!shown.contains("Queued"), "the agent took them up: {shown}");
}

#[test]
fn a_file_dragged_from_the_explorer_onto_an_agents_tab_is_given_to_it_as_context() {
    let (_dir, mut app) = agent_app();
    let area = app.sidebar_area().expect("the explorer");
    let at = app
        .explorer
        .entries
        .iter()
        .position(|e| e.name == "alpha.txt")
        .expect("the file");
    let (x, y) = (area.x + 4, area.y + 1 + at as u16);
    let pane = app.dock_area().expect("the pane");
    let title = app.title_of(pane);
    let tab = (pane.x..pane.right())
        .find(|x| app.dock.hit(title, *x) == Some(TabHit::Tab(0)))
        .expect("the agent's tab");
    mouse(&mut app, MouseKind::Left, x, y);
    mouse(&mut app, MouseKind::Drag, tab, pane.y);
    assert!(
        app.message
            .borrow()
            .contains("Drop to give alpha.txt to Claude Code"),
        "{}",
        app.message.borrow()
    );
    mouse(&mut app, MouseKind::Up, tab, pane.y);
    assert!(
        app.message
            .borrow()
            .contains("Gave alpha.txt to Claude Code")
    );
    let until = Instant::now() + Duration::from_secs(5);
    while !text(&app).contains("@alpha.txt") && Instant::now() < until {
        app.poll();
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(text(&app).contains("@alpha.txt"), "{}", text(&app));
}

#[test]
fn a_file_let_go_anywhere_but_on_an_agent_is_not_given_and_a_plain_click_still_opens_it() {
    let (_dir, mut app) = agent_app();
    let area = app.sidebar_area().expect("the explorer");
    let at = app
        .explorer
        .entries
        .iter()
        .position(|e| e.name == "alpha.txt")
        .unwrap();
    let (x, y) = (area.x + 4, area.y + 1 + at as u16);
    mouse(&mut app, MouseKind::Left, x, y);
    mouse(&mut app, MouseKind::Up, x, y);
    assert_eq!(
        app.active_text().as_deref(),
        Some("first\n"),
        "opened by the click"
    );
    mouse(&mut app, MouseKind::Left, x, y);
    mouse(&mut app, MouseKind::Drag, 60, 20);
    mouse(&mut app, MouseKind::Up, 60, 20);
    assert!(
        !app.message.borrow().contains("Gave"),
        "{}",
        app.message.borrow()
    );
}
