//! What needs the person is counted once, from one list, and every place that says how many
//! reads it: the status bar's "An agent needs you", the bell, the Notifications tab, the
//! workspace's tile and the Agents icon's alert (to-do 65). The bell said 2 beside a bar that
//! said 1, and Notifications 3, each having worked its own count out.

use cellix_agent::{AgentEvent, AgentState, Request};
use cellix_render::Grid;

use super::{App, TileState};

fn news(session: &str, agent: &str, state: AgentState, detail: &str) -> AgentEvent {
    AgentEvent {
        session: session.into(),
        agent: agent.into(),
        state,
        detail: detail.into(),
        folder: "/w".into(),
        pid: None,
        transcript: String::new(),
        name: String::new(),
        prompt: String::new(),
        by: None,
    }
}

fn screen(app: &App) -> Grid {
    let mut grid = Grid::new(app.size().0, app.size().1, app.background());
    app.draw(&mut grid);
    grid
}

/// The bell's number, read off the status bar where it's drawn.
fn bell_says(app: &App) -> String {
    let grid = screen(app);
    let (at, end) = app.status_bell().expect("a bell");
    let row: Vec<char> = grid.row_text(app.size().1 - 1).chars().collect();
    let said: String = row[usize::from(at)..usize::from(end).min(row.len())]
        .iter()
        .filter(|c| c.is_ascii_digit())
        .collect();
    said
}

/// News that reaches the agents and their tabs' marks but not the inbox, as news did when one
/// count was made from the agents and another from the inbox.
fn heard_only(app: &mut App, tab: usize, event: AgentEvent) {
    app.dock.sessions[tab].doing = match event.state {
        AgentState::Working => crate::dock::Doing::Working,
        AgentState::NeedsYou => crate::dock::Doing::NeedsYou,
        _ => crate::dock::Doing::Idle,
    };
    app.agents.update(event);
}

fn bar(app: &App) -> String {
    screen(app).row_text(app.size().1 - 1)
}

#[test]
#[cfg(unix)]
fn needs_you_counts_agree_everywhere() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(dir.path().to_path_buf(), (150, 40));
    let first = app.tab_for("Claude Code", "s1");
    let second = app.tab_for("Codex", "s2");
    // One agent asks, and another finished its turn: one thing needs the person, and one is
    // news.
    app.serve(Request::Agent(news(
        "s1",
        "Claude Code",
        AgentState::NeedsYou,
        "Claude Code asks to run cargo publish",
    )));
    app.serve(Request::Agent(news(
        "s2",
        "Codex",
        AgentState::Idle,
        "Finished",
    )));
    app.poll();
    let listed = app.inbox_listed();
    assert_eq!(app.needing_you(), 1);
    assert_eq!(
        crate::inbox::count(&listed),
        1,
        "the bell's and the tab's: {listed:?}"
    );
    assert_eq!(bell_says(&app), "1", "{}", bar(&app));
    assert!(
        bar(&app).contains("An agent needs you (1)"),
        "{}",
        bar(&app)
    );
    assert_eq!(app.tile_state(), TileState::NeedsYou);

    // The agent goes on without a word Cellix heard as an answer, as when its news only reached
    // the list: on the next poll every count lets go together, and the bell counts the news.
    heard_only(
        &mut app,
        first,
        news("s1", "Claude Code", AgentState::Working, "Working"),
    );
    app.poll();
    assert_eq!(app.needing_you(), 0);
    assert!(!app.inbox.has("ask:s1"), "{:?}", app.inbox.items);
    assert_eq!(bell_says(&app), "1", "the finished turn: {}", bar(&app));
    assert!(!bar(&app).contains("needs you"), "{}", bar(&app));
    assert_ne!(app.tile_state(), TileState::NeedsYou);

    // And news of an ask the inbox hasn't had is counted at once, and noted on the next poll,
    // where it's the bell's too.
    heard_only(
        &mut app,
        second,
        news(
            "s2",
            "Codex",
            AgentState::NeedsYou,
            "Codex asks to run rm -rf target",
        ),
    );
    assert_eq!(app.needing_you(), 1, "counted before it's noted");
    app.poll();
    assert!(app.inbox.has("ask:s2"));
    assert_eq!(app.needing_you(), 1, "not twice once it's noted");
    assert_eq!(bell_says(&app), "1");
    let title = &app
        .inbox
        .items
        .iter()
        .find(|w| w.key == "ask:s2")
        .unwrap()
        .title;
    assert_eq!(title, "Codex asks to run rm -rf target");

    // Let go of with its ×, it stays out while that ask lasts, and the counts go with it.
    app.inbox.dismiss("ask:s2");
    app.poll();
    assert!(!app.inbox.has("ask:s2"), "not brought back");
    assert_eq!(app.needing_you(), 0);
    // A new ask after it went on is news again.
    heard_only(
        &mut app,
        second,
        news("s2", "Codex", AgentState::Working, "Working"),
    );
    app.poll();
    heard_only(
        &mut app,
        second,
        news("s2", "Codex", AgentState::NeedsYou, "Codex asks again"),
    );
    app.poll();
    assert!(app.inbox.has("ask:s2"));
    assert_eq!(app.needing_you(), 1);
}

/// A reattached tab can show its waiting mark before the agent's hook
/// supplies the details. That is still just one question.
#[test]
#[cfg(unix)]
fn the_agents_question_replaces_the_waiting_mark_from_its_rejoined_tab() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(dir.path().to_path_buf(), (150, 40));
    let tab = app.tab_for("Claude Code", "s1");
    app.dock.sessions[tab].doing = crate::dock::Doing::NeedsYou;
    app.poll();
    assert_eq!(bell_says(&app), "1");
    let key = format!("ask:tab:{}", app.dock.sessions[tab].tab_key());
    assert!(app.inbox.has(&key));
    assert_eq!(app.inbox.take_fresh().len(), 1);
    app.serve(Request::Agent(news(
        "s1",
        "Claude Code",
        AgentState::NeedsYou,
        "Claude Code asks to run cargo publish",
    )));
    app.poll();
    assert_eq!(bell_says(&app), "1", "{:?}", app.inbox.items);
    assert!(!app.inbox.has(&key));
    assert!(app.inbox.has("ask:s1"));
    assert!(
        app.inbox.take_fresh().is_empty(),
        "the details replace the generic ask silently"
    );
}

#[test]
#[cfg(unix)]
fn a_dead_agent_does_not_send_a_second_notification_from_its_tab() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(dir.path().to_path_buf(), (150, 40));
    let tab = app.tab_for("Claude Code", "s1");
    let event = news(
        "s1",
        "Claude Code",
        AgentState::NeedsYou,
        "Run the command?",
    );
    app.serve(Request::Agent(event.clone()));
    app.poll();
    assert_eq!(bell_says(&app), "1");
    assert_eq!(app.inbox.take_fresh().len(), 1);
    app.serve(Request::Agent(event));
    app.poll();
    assert!(
        app.inbox.take_fresh().is_empty(),
        "a repeated hook describes the same question"
    );
    app.agents
        .running
        .iter_mut()
        .find(|a| a.session == "s1")
        .unwrap()
        .pid = Some(u32::MAX);
    app.tick();
    app.poll();
    assert!(
        app.inbox.take_fresh().is_empty(),
        "a stale mark must not revive the question"
    );
    assert_eq!(app.needing_you(), 0);
    assert!(!app.dock.sessions[tab].exited);
}
