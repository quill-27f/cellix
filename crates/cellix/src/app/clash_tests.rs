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
    // News: no agent stands still over it until the person acts (24 December 2026).
    assert!(!item.kind.needs_you(), "nothing waits on the person");
    assert_eq!(app.needing_you(), 0);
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
/// on each one's row with the other's name and the file, quietly, and nowhere else, as there's
/// nothing for the person to do ("These things are not really waiting for me", 24 December
/// 2026). Three of them had the bar say "An agent needs you (3)" (#287).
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
    app.run(Command::ListAgents);
    wait(&mut app, "the file's clash", |app| {
        let text = screen(app).text();
        text.contains("Writes shop.sqlite, as Codex does")
            && text.contains("Writes shop.sqlite, as Claude Code does")
    });
    assert!(app.inbox.items.is_empty(), "{:?}", app.inbox.items);
    assert_eq!(app.needing_you(), 0);
    let bar = screen(&app).row_text(app.size().1 - 1);
    assert!(
        !bar.contains("needs you") && !bar.contains("shop.sqlite"),
        "{bar}"
    );
    assert!(app.agent_rows().iter().all(|row| !row.warn), "quietly");
}

/// An agent that meets others in several places says the first on its row, a port before a
/// file, and how many more: one line had hidden the third of three (#287).
#[test]
fn an_agent_in_several_clashes_says_how_many_more() {
    use crate::clash::Clash;
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(dir.path().to_path_buf(), (150, 44));
    let who = |name: &str| (name.to_string(), "python3".to_string());
    let file = |name: &str| Clash::File {
        path: dir.path().join(name),
        first: who("Claude Code"),
        second: who("Codex"),
    };
    app.clashes.now = vec![file("a.db"), file("b.db")];
    let line = |app: &App, name: &str| app.clash_line(name).unwrap();
    assert_eq!(
        line(&app, "Codex"),
        ("Writes a.db, as Claude Code does and 1 more".into(), false)
    );
    app.clashes.now.push(Clash::Wants {
        port: 3000,
        holder: who("Claude Code"),
        wants: who("Codex"),
    });
    assert_eq!(
        line(&app, "Codex"),
        (
            "Wants port 3000, which Claude Code holds and 2 more".into(),
            true
        )
    );
}

/// A port's clash is that port, how the two meet and who they are. Another agent in the place
/// of one, or both listening now, is a new one in the old one's row, though that was let go of;
/// the same look again, or the two named the other way round, says nothing (codex-review,
/// #287: the row went on naming the agent that had left).
#[test]
fn a_ports_clash_is_new_when_who_meets_or_how_changes() {
    use crate::clash::Clash;
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(dir.path().to_path_buf(), (150, 44));
    let who = |name: &str| (name.to_string(), "python3".to_string());
    let wants = |holder: &str, wants: &str| Clash::Wants {
        port: 3000,
        holder: who(holder),
        wants: who(wants),
    };
    let both = |first: &str, second: &str| Clash::Port {
        port: 3000,
        first: who(first),
        second: who(second),
    };
    let row = |app: &App| {
        let found: Vec<_> = app.inbox.items.iter().collect();
        assert!(found.len() <= 1, "{found:?}");
        found.first().map(|w| (w.title.clone(), w.occurrence))
    };
    app.take_clashes(vec![wants("Claude Code", "Codex")]);
    let (title, first) = row(&app).unwrap();
    assert_eq!(title, "Codex and Claude Code both want port 3000");
    assert!(
        !app.take_clashes(vec![wants("Claude Code", "Codex")]),
        "quiet"
    );
    assert_eq!(row(&app).unwrap().1, first);
    // Now Codex holds it and Claude Code wants it: other words, and another to go to, whether
    // or not the first was let go of.
    for let_go in [false, true] {
        app.take_clashes(vec![wants("Claude Code", "Codex")]);
        let before = row(&app).unwrap().1;
        if let_go {
            app.inbox.dismiss("clash:port:3000");
        }
        assert!(app.take_clashes(vec![wants("Codex", "Claude Code")]));
        let (title, after) = row(&app).unwrap();
        assert_eq!(title, "Claude Code and Codex both want port 3000");
        assert_ne!(after, before);
        let to = &app.inbox.items[0].target;
        assert!(matches!(to, crate::inbox::Target::Session(name) if name == "Claude Code"));
    }
    app.take_clashes(vec![wants("Claude Code", "Codex")]);
    let first = row(&app).unwrap().1;
    // Codex went, and Gemini wants it.
    assert!(app.take_clashes(vec![wants("Claude Code", "Gemini")]));
    let (title, second) = row(&app).unwrap();
    assert_eq!(title, "Gemini and Claude Code both want port 3000");
    assert_ne!(second, first, "unread again");
    // Let go of, it stays out until it's another.
    app.inbox.dismiss("clash:port:3000");
    app.take_clashes(vec![wants("Claude Code", "Gemini")]);
    assert_eq!(row(&app), None);
    app.take_clashes(vec![both("Claude Code", "Gemini")]);
    let (title, third) = row(&app).unwrap();
    assert_eq!(title, "Claude Code and Gemini both listen on port 3000");
    app.take_clashes(vec![both("Gemini", "Claude Code")]);
    assert_eq!(row(&app).unwrap().1, third, "the same two");
    app.take_clashes(Vec::new());
    assert_eq!(row(&app), None);
}
