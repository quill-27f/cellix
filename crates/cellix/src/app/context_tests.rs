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

fn status(app: &App) -> String {
    app.route
        .window(|w| w.said.clone().unwrap_or_default())
        .unwrap_or_else(|| app.message.borrow().clone())
}

fn shown(app: &App, label: &str) -> (u16, u16) {
    let mut grid = Grid::new(app.size().0, app.size().1, app.background());
    app.draw(&mut grid);
    (0..grid.height())
        .find_map(|y| {
            let row = grid.row_text(y);
            row.find(label)
                .map(|pos| (row[..pos].chars().count() as u16, y))
        })
        .unwrap_or_else(|| panic!("missing {label} in {}", grid.text()))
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
    let (x, y) = if app.route.enabled() {
        shown(&app, "alpha.txt")
    } else {
        (x, y)
    };
    mouse(&mut app, MouseKind::Left, x, y);
    let (tab, row) = if app.route.enabled() {
        shown(&app, "Claude Code")
    } else {
        (tab, pane.y)
    };
    mouse(&mut app, MouseKind::Drag, tab, row);
    assert!(
        status(&app).contains("Drop to give alpha.txt to Claude Code"),
        "{}",
        status(&app)
    );
    mouse(&mut app, MouseKind::Up, tab, row);
    assert!(status(&app).contains("Sent alpha.txt to Claude Code"));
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
    assert!(!app.message.borrow().contains("Gave"), "{}", status(&app));
}

/// A file dragged from the Explorer as the window's cells come to be of another size is let go
/// of: the place it's dropped at is another agent's tab by then, and it went to that one. It
/// can be dragged again (#316, codex-review on c96f51605, 4).
#[test]
fn a_file_dragged_as_the_cells_change_size_goes_to_no_agent() {
    use std::rc::Rc;
    let (_dir, mut app) = agent_app();
    let root = app.workspace.root().to_path_buf();
    let argv = ["sh".to_string(), "-c".to_string(), "cat".to_string()];
    app.start_session("Codex", &argv, &[], &root);
    app.set_measure(Rc::new(cellix_render::FontMeasure::new(19, 40)));
    let place = |app: &App| {
        if app.route.enabled() {
            // In the tree: the press opened the file, so its tab says its name now too.
            let mut grid = Grid::new(app.size().0, app.size().1, app.background());
            app.draw(&mut grid);
            let row = (1..grid.height()).find_map(|y| {
                let row = grid.row_text(y);
                let at = row[..row.find("alpha.txt")?].chars().count() as u16;
                (at < cellix_components::tree::WIDTH / 2).then_some((at, y))
            });
            return row.expect("the file's row in the tree");
        }
        let area = app.sidebar_area().expect("the explorer");
        let at = (app.explorer.entries.iter())
            .position(|e| e.name == "alpha.txt")
            .expect("the file");
        (area.x + 4, area.y + 1 + at as u16)
    };
    let tab = |app: &App, index| {
        if app.route.enabled() {
            return shown(app, if index == 0 { "Claude Code" } else { "Codex" });
        }
        let pane = app.dock_area().expect("the pane");
        let title = app.title_of(pane);
        let x = (pane.x..pane.right())
            .find(|x| app.dock.hit(title, *x) == Some(TabHit::Tab(index)))
            .expect("the agent's tab");
        (x, pane.y)
    };
    let (x, y) = place(&app);
    mouse(&mut app, MouseKind::Left, x, y);
    let (x, y) = tab(&app, 0);
    mouse(&mut app, MouseKind::Drag, x, y);
    assert!(
        status(&app).contains("Drop to give alpha.txt"),
        "{}",
        status(&app)
    );
    app.set_measure(Rc::new(cellix_render::FontMeasure::new(21, 40)));
    let _ = text(&app);
    assert_eq!(status(&app), super::LET_GO);
    let (x, y) = tab(&app, 1);
    mouse(&mut app, MouseKind::Drag, x, y);
    mouse(&mut app, MouseKind::Up, x, y);
    let said = status(&app);
    assert!(!said.contains("Gave"), "{said}");
    let until = Instant::now() + Duration::from_millis(500);
    while Instant::now() < until {
        app.poll();
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(!text(&app).contains("@alpha.txt"), "{}", text(&app));

    // Again, with nothing changing.
    let (x, y) = place(&app);
    mouse(&mut app, MouseKind::Left, x, y);
    let (x, y) = tab(&app, 1);
    mouse(&mut app, MouseKind::Drag, x, y);
    mouse(&mut app, MouseKind::Up, x, y);
    let said = status(&app);
    assert!(said.contains("Sent alpha.txt to Codex"), "{said}");
}

/// A selection being dragged past the text's edge as the cells change size stands as it is, and
/// scrolls on no more; the button let go ends it (#316, codex-review on c96f51605, 3).
#[test]
fn a_selection_stands_as_the_cells_change_size() {
    use std::rc::Rc;
    let (dir, mut app) = agent_app();
    let long: String = (0..200).map(|n| format!("line {n}\n")).collect();
    let path = dir.path().join("long.txt");
    std::fs::write(&path, long).unwrap();
    app.open(&path).unwrap();
    app.set_measure(Rc::new(cellix_render::FontMeasure::new(19, 40)));
    let area = app.focused_area();
    mouse(&mut app, MouseKind::Left, area.x + 12, area.y + 3);
    mouse(&mut app, MouseKind::Drag, area.x + 12, area.bottom());
    assert!(app.view.autoscroll.is_some(), "it scrolls");
    let selected = |app: &App| app.editors[app.active()].selections.primary();
    let before = selected(&app);
    app.set_measure(Rc::new(cellix_render::FontMeasure::new(21, 40)));
    assert!(app.view.autoscroll.is_none());
    app.step_autoscroll(Instant::now() + Duration::from_secs(2));
    assert_eq!(selected(&app), before);
    mouse(&mut app, MouseKind::Up, 3, 3);
    assert!(app.view.drag == super::Drag::None);
    assert_eq!(selected(&app), before);
}
