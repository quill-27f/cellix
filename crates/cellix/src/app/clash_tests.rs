//! Two agents meeting on a port or a file, with real processes: two tabs of the pane, each a
//! shell that starts a Python standing in for what an agent runs (a server bound to a real
//! port, a dev server whose command names that port, a program holding a database open to
//! write). The app finds them in its own look, says so on the bar and in the inbox with both
//! names, and on each one's row in the Agents list, and takes it back once it's over.

use std::fs;
use std::time::{Duration, Instant};

use cellix_agent::{AgentEvent, AgentState, Request};
use cellix_input::Command;
use cellix_render::Grid;

use super::App;

fn screen(app: &App) -> Grid {
    let mut grid = Grid::new(app.size().0, app.size().1, app.background());
    app.draw(&mut grid);
    grid
}

/// A port nothing listens on now.
fn free_port() -> u16 {
    let socket = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    socket.local_addr().unwrap().port()
}

/// Looks again and again until `done`, as the app's own look does every few seconds.
fn wait(app: &mut App, what: &str, done: impl Fn(&App) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(40);
    while !done(app) {
        assert!(
            Instant::now() < deadline,
            "never: {what}\n{}",
            screen(app).text()
        );
        app.look_for_clashes_now();
        app.poll();
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// A tab for `agent` whose shell starts `python` and waits, linked as its hooks link it.
fn agent(app: &mut App, agent: &str, session: &str, python: &str) -> usize {
    let script = format!("python3 -c '{python}' & wait");
    app.start_stand_in(crate::agents::tab_name(agent), &script);
    let index = app.dock.sessions.len() - 1;
    app.dock.sessions[index].agent_session = Some(session.to_string());
    app.serve(Request::Agent(AgentEvent {
        session: session.into(),
        agent: agent.into(),
        state: AgentState::Idle,
        detail: String::new(),
        folder: app.workspace.root().display().to_string(),
        pid: None,
        transcript: String::new(),
        name: String::new(),
        prompt: String::new(),
        by: None,
    }));
    index
}

/// Claude Code's server listens on a port; Codex's dev server is started on the same one.
/// Both are named, with the port, on the bar, in the inbox and on each one's row, before
/// Codex's server says anything; once Claude Code's server stops, it's taken back.
#[test]
fn a_port_one_agent_holds_and_another_wants_is_said_with_both_names() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(dir.path().to_path_buf(), (150, 44));
    let port = free_port();
    let serve = format!(
        "import socket,time; s=socket.socket(); s.bind((\"127.0.0.1\",{port})); s.listen(); \
         time.sleep(120)"
    );
    let holder = agent(&mut app, "Claude Code", "s-claude", &serve);
    let wants = "import sys,time; time.sleep(120)";
    agent(
        &mut app,
        "Codex",
        "s-codex",
        &format!("{wants}' --port '{port}"),
    );
    let key = format!("clash:port:{port}");
    wait(&mut app, "the port's clash", |app| {
        app.inbox.items.iter().any(|w| w.key == key)
    });
    let item = app.inbox.items.iter().find(|w| w.key == key).unwrap();
    assert_eq!(
        item.title,
        format!("Codex and Claude Code both want port {port}")
    );
    assert!(
        item.detail.to_lowercase().contains("python"),
        "{}",
        item.detail
    );
    assert!(item.kind.needs_you(), "it's the person's to sort out");
    assert!(screen(&app).text().contains(&item.title), "said on the bar");
    app.run(Command::ListAgents);
    let text = screen(&app).text();
    assert!(
        text.contains(&format!("Wants port {port}, which Claude Code holds")),
        "Codex's row: {text}"
    );
    assert!(
        text.contains(&format!("Holds port {port}, which Codex wants")),
        "Claude Code's row: {text}"
    );
    // Its server stopped, the port is free and it's over.
    app.dock.close(holder);
    wait(&mut app, "the clash to end", |app| {
        !app.inbox.items.iter().any(|w| w.key == key)
    });
}

/// Two agents' programs hold one SQLite file open to write, outside both their folders: said
/// with both names and the file.
#[test]
fn a_database_two_agents_write_is_said_with_its_name() {
    let dir = tempfile::tempdir().unwrap();
    let shared = tempfile::tempdir().unwrap();
    let db = dunce::canonicalize(shared.path())
        .unwrap()
        .join("shop.sqlite");
    fs::write(&db, "").unwrap();
    let mut app = App::new(dir.path().to_path_buf(), (150, 44));
    let write = format!(
        "import time; f=open(\"{}\",\"a\"); time.sleep(120)",
        db.display()
    );
    agent(&mut app, "Claude Code", "s-claude", &write);
    agent(&mut app, "Codex", "s-codex", &write);
    let key = format!("clash:file:{}", db.display());
    wait(&mut app, "the file's clash", |app| {
        app.inbox.items.iter().any(|w| w.key == key)
    });
    let item = app.inbox.items.iter().find(|w| w.key == key).unwrap();
    assert_eq!(item.title, "Claude Code and Codex both write shop.sqlite");
    assert!(item.detail.contains("shop.sqlite"), "{}", item.detail);
}
