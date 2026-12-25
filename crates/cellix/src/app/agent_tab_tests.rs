//! An agent's tab in the side pane: its program's mark, the name its own title gives it, how
//! full its context is, and what it's doing, driven through the app and read off the grid.

use std::fs;
use std::path::Path;
use std::time::{Duration, Instant};

use cellix_agent::{AgentEvent, AgentState, Request};
use cellix_input::{Event, Key, KeyEvent, Mods, MouseEvent, MouseKind};
use cellix_render::Grid;
use tempfile::TempDir;

use super::App;
use crate::dock::Front;

fn project() -> (TempDir, App) {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("alpha.txt"), "first line\n").unwrap();
    let mut app = App::new(dir.path().to_path_buf(), (131, 30));
    // As a window on the folder reads what was kept before it writes.
    app.restore_state();
    (dir, app)
}

fn screen(app: &App) -> Grid {
    let mut grid = Grid::new(app.size().0, app.size().1, app.background());
    app.draw(&mut grid);
    grid
}

fn mouse(kind: MouseKind, x: u16, y: u16) -> Event {
    Event::Mouse(MouseEvent {
        kind,
        x,
        y,
        fine_x: x as f32,
        fine_y: y as f32 + 0.5,
        mods: Mods::default(),
    })
}

/// A stand-in for an agent's program that names itself in its terminal's title, as Claude
/// Code does with what it's working on, and waits.
fn stand_in(dir: &Path, title: &str) -> String {
    let fake = dir.join("fake-agent");
    let script = format!("#!/bin/sh\nprintf '\\033]0;{title}\\007'\nexec sleep 30\n");
    crate::test_program::write_program(&fake, script).unwrap();
    fake.display().to_string()
}

/// Starts the stand-in as Claude Code in the side pane, and waits for its title.
fn start(dir: &Path, app: &mut App, title: &str) -> usize {
    app.agent_program = Some(stand_in(dir, title));
    app.open_agent("claude");
    let index = app.dock.sessions.len() - 1;
    let deadline = Instant::now() + Duration::from_secs(30);
    while app.dock.sessions[index].title.is_none() {
        assert!(Instant::now() < deadline, "the stand-in never named itself");
        app.poll();
        std::thread::sleep(Duration::from_millis(20));
    }
    index
}

fn said(state: AgentState, detail: &str) -> Request {
    Request::Agent(AgentEvent {
        session: "s1".into(),
        agent: "Claude Code".into(),
        state,
        detail: detail.into(),
        folder: "/w".into(),
        pid: None,
        transcript: String::new(),
        name: String::new(),
        prompt: String::new(),
        by: None,
    })
}

/// The pane's tab row, and where a word stands on it.
fn tab_row(app: &App) -> (Grid, u16) {
    let grid = screen(app);
    let y = app.dock_area().unwrap().y;
    (grid, y)
}

fn column_of(grid: &Grid, y: u16, symbol: &str) -> Option<u16> {
    (0..grid.width()).find(|x| grid.cell(*x, y).symbol == symbol)
}

#[test]
#[cfg(unix)]
fn an_agents_tab_shows_its_mark_its_own_name_and_what_it_is_doing() {
    let (dir, mut app) = project();
    app.turn_at = Some(3);
    let index = start(dir.path(), &mut app, "✳ pricing page");
    let (grid, y) = tab_row(&app);
    let row = grid.row_text(y);
    // Claude Code's mark, one letter on cells, and the name its title gives it.
    assert!(row.contains("✻ pricing page"), "{row}");
    assert!(!row.contains("Claude Code"), "{row}");
    assert!(!grid.spinning, "idle: nothing after its name");

    // Working: the spinner, in the accent, between its name and its ×.
    app.serve(said(AgentState::Working, "Working"));
    let (grid, y) = tab_row(&app);
    let spin = column_of(&grid, y, "⠸").expect("the fourth braille frame");
    let close = column_of(&grid, y, "×").expect("its ×");
    let name = grid.row_text(y).find("pricing page").unwrap() as u16;
    assert!(name < spin && spin < close, "{}", grid.row_text(y));
    assert_eq!(grid.cell(spin, y).style.fg, app.theme().accent);
    assert!(grid.spinning, "and it asks for its next step");

    // Asking for leave: a ring round a dot in approval's amber (#127).
    app.serve(said(AgentState::NeedsYou, "Allow Bash?"));
    let (grid, y) = tab_row(&app);
    let dot = column_of(&grid, y, "◉").expect("a ring round a dot");
    assert_eq!(grid.cell(dot, y).style.fg, app.theme().approval);
    assert!(!grid.spinning);

    // Finished with its tab in front: it's been seen, and nothing shows.
    app.serve(said(AgentState::Working, "Working"));
    app.serve(said(AgentState::Idle, "Finished"));
    let (grid, y) = tab_row(&app);
    assert_eq!(column_of(&grid, y, "✓"), None, "{}", grid.row_text(y));

    // Finished behind another tab: a green tick, until its tab is in front.
    app.open_agent(crate::agents::SHELL.1);
    app.serve(said(AgentState::Working, "Working"));
    app.serve(said(AgentState::Idle, "Finished"));
    let (grid, y) = tab_row(&app);
    let dot = column_of(&grid, y, "✓").expect("done, not yet seen");
    assert_eq!(grid.cell(dot, y).style.fg, app.theme().inserted());
    app.dock.active = Some(index);
    app.dock.front = Front::Session;
    app.poll();
    let (grid, y) = tab_row(&app);
    assert_eq!(column_of(&grid, y, "✓"), None, "seen once it's in front");

    // Working out of sight asks for nothing.
    app.serve(said(AgentState::Working, "Working"));
    assert!(screen(&app).spinning);
    app.dock.open = false;
    assert!(
        !screen(&app).spinning,
        "a hidden pane's spinner isn't drawn"
    );
}

#[test]
#[cfg(unix)]
fn a_tab_renamed_keeps_its_name_over_its_title() {
    let (dir, mut app) = project();
    let index = start(dir.path(), &mut app, "⠙ pricing page");
    assert_eq!(app.dock.sessions[index].label(), "pricing page");
    // The tab's menu has Rename, which asks with the name it has.
    let area = app.dock_area().unwrap();
    let (grid, y) = tab_row(&app);
    let x = grid.row_text(y).find("pricing").unwrap() as u16;
    app.handle(mouse(MouseKind::Right, x, area.y));
    assert!(screen(&app).text().contains("Rename…"));
    app.rename_session(index);
    for _ in 0.."pricing page".len() {
        app.handle(Event::Key(KeyEvent::plain(Key::Backspace)));
    }
    for c in "billing".chars() {
        app.handle(Event::Key(KeyEvent::plain(Key::Char(c))));
    }
    app.handle(Event::Key(KeyEvent::plain(Key::Enter)));
    assert_eq!(app.dock.sessions[index].label(), "billing");
    let (grid, y) = tab_row(&app);
    assert!(
        grid.row_text(y).contains("✻ billing"),
        "{}",
        grid.row_text(y)
    );
    // What the program calls itself after doesn't change it.
    app.dock.sessions[index].title = Some("✶ checkout".into());
    assert_eq!(app.dock.sessions[index].label(), "billing");
    // Named nothing, it takes its own name again; and from the palette as well.
    app.run(cellix_input::Command::RenamePaneTab);
    for _ in 0.."billing".len() {
        app.handle(Event::Key(KeyEvent::plain(Key::Backspace)));
    }
    app.handle(Event::Key(KeyEvent::plain(Key::Enter)));
    assert_eq!(app.dock.sessions[index].label(), "checkout");
}

/// The name is kept with the pane's other state, by the session's host, so the tab has it
/// again when the next run joins it.
#[test]
#[cfg(unix)]
fn a_tabs_name_is_kept_for_the_next_run() {
    let (dir, mut app) = project();
    let folder = crate::hold::folder_of(dir.path());
    let aside = folder.join("stopped");
    fs::create_dir_all(&aside).unwrap();
    let job = crate::hold::Job {
        name: "Codex".to_string(),
        argv: vec!["codex".to_string()],
        env: Vec::new(),
        folder: dir.path().to_path_buf(),
        size: (80, 24),
        pixels: (0, 0),
        member: None,
    };
    fs::write(aside.join("1-5.json"), serde_json::to_vec(&job).unwrap()).unwrap();
    fs::write(aside.join("1-5.log"), "said\r\n").unwrap();
    app.rejoin_sessions();
    assert_eq!(app.dock.sessions.len(), 1);
    app.dock.sessions[0].renamed = Some("refunds".into());
    app.keep_state().unwrap();
    let mut next = App::new(dir.path().to_path_buf(), (130, 30));
    next.restore_state();
    next.rejoin_sessions();
    let name = next.dock.sessions.first().map(|s| s.label());
    let _ = fs::remove_dir_all(&folder);
    assert_eq!(name.as_deref(), Some("refunds"));
}

/// A pane too narrow for every tab whole cuts those behind the one in front to their mark
/// and what they're doing, not to three letters and a "…".
#[test]
#[cfg(unix)]
fn a_narrow_pane_keeps_each_agents_mark_and_state() {
    let (dir, mut app) = project();
    app.turn_at = Some(0);
    let first = start(dir.path(), &mut app, "✳ pricing page");
    app.serve(said(AgentState::NeedsYou, "Allow Bash?"));
    app.open_agent(crate::agents::SHELL.1);
    app.open_agent(crate::agents::SHELL.1);
    app.dock.width = Some(30);
    app.handle(Event::Resize(130, 30));
    let (grid, y) = tab_row(&app);
    let row = grid.row_text(y);
    assert!(
        app.dock.fit(app.title_of(app.dock_area().unwrap())) == crate::dock::Fit::Cut,
        "{row}"
    );
    let mark = column_of(&grid, y, "✻").expect("its mark");
    let dot = column_of(&grid, y, "◉").expect("and that it's asking");
    assert!(dot > mark && dot - mark <= 3, "{row}");
    assert!(!row.contains("pri…"), "no letters cut short: {row}");
    assert_eq!(first, 0);
}

/// The workspace's tile says the most urgent thing its tabs say. A tab asking stood beside a
/// tile that said "done just now", with no badge and no message, once another agent's news
/// from the same process had taken the asking one's place among the agents (m1-agent-tabs).
#[test]
#[cfg(unix)]
fn the_tile_says_what_the_most_urgent_tab_says() {
    use super::TileState;
    let (dir, mut app) = project();
    start(dir.path(), &mut app, "✳ pricing page");
    // From the tab's own program, where a real agent's hooks say they run (#367).
    let pid = app.dock.sessions[0].program_pid();
    assert!(pid.is_some(), "its program's process");
    let news = |session: &str, agent: &str, state, detail: &str| {
        Request::Agent(AgentEvent {
            session: session.into(),
            agent: agent.into(),
            state,
            detail: detail.into(),
            folder: "/w".into(),
            pid,
            transcript: String::new(),
            name: String::new(),
            prompt: String::new(),
            by: None,
        })
    };
    app.serve(news(
        "s1",
        "Claude Code",
        AgentState::NeedsYou,
        "Allow Bash?",
    ));
    assert_eq!(app.tile_state(), TileState::NeedsYou);
    // Another agent's news from the same process, which works and then finishes.
    app.serve(news("s2", "Gemini CLI", AgentState::Working, "Working"));
    app.serve(news("s2", "Gemini CLI", AgentState::Idle, "Finished"));
    assert_eq!(app.agents.needing_you(), 0, "its news is gone");
    let (grid, y) = tab_row(&app);
    let dot = column_of(&grid, y, "◉").expect("the tab still asks");
    assert_eq!(grid.cell(dot, y).style.fg, app.theme().approval);
    assert_eq!(
        app.tile_state(),
        TileState::NeedsYou,
        "and so does the tile"
    );
    assert_eq!(app.needing_you(), 1, "for the badge and the status bar too");
    // Once it's answered, working is what the tile says while its tab turns.
    app.serve(news("s1", "Claude Code", AgentState::Working, "Working"));
    assert_eq!(app.tile_state(), TileState::Working);
}

/// The Agents list shows what a press acts on: an agent with a tab here, which a press brings
/// forward. One running outside Cellix, idle or asking, whether its hooks report or a look at
/// the folder found it, isn't listed, counted, rung for or noted in the bell (the user, 19
/// November: "There are idle agents session list in the agents tab but they are not
/// actionable"). It still hears about comments.
#[test]
#[cfg(unix)]
fn the_agents_list_shows_only_agents_with_a_tab_here() {
    use super::TileState;
    let (dir, mut app) = project();
    let news = |session: &str, agent: &str, state, detail: &str| {
        Request::Agent(AgentEvent {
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
        })
    };
    // In other terminals: Codex idle and Gemini CLI asking, by their hooks, and OpenCode,
    // which a look at the folder found and which says nothing.
    app.serve(news("outside-idle", "Codex", AgentState::Idle, "Ready"));
    app.serve(news(
        "outside-asking",
        "Gemini CLI",
        AgentState::NeedsYou,
        "Allow Bash?",
    ));
    app.agents
        .found_by_looking(&["Codex", "Gemini CLI", "OpenCode"]);
    assert!(app.agent_rows().is_empty(), "nothing here to act on");
    assert_eq!(app.needing_you(), 0, "nor for the badge or the status bar");
    assert!(app.inbox_listed().is_empty(), "nor the bell");
    // A finished turn outside doesn't make the tile say done.
    app.serve(news("outside-idle", "Codex", AgentState::Idle, "Finished"));
    assert_eq!(app.tile_state(), TileState::Nothing);
    assert!(app.inbox_listed().is_empty());
    // Who hears about comments is unchanged: an agent working on this project outside.
    let outside = app.agents.outside();
    assert!(
        matches!(outside.as_deref(), Some("Codex" | "Gemini CLI")),
        "{outside:?}"
    );
    app.run(cellix_input::Command::ListAgents);
    let text = screen(&app).text();
    assert!(
        text.contains("HOW IT WORKS"),
        "an empty list says what it's for: {text}"
    );

    // Beside an agent with a tab here, whose hooks report for it.
    let tab = start(dir.path(), &mut app, "✳ pricing page");
    app.serve(said(AgentState::Working, "Working"));
    let rows = app.agent_rows();
    assert_eq!(
        rows.len(),
        1,
        "the one with a tab: {:?}",
        rows.iter().map(|r| &r.name).collect::<Vec<_>>()
    );
    assert_eq!(rows[0].session, "s1");
    assert_eq!(
        app.tile_state(),
        TileState::Working,
        "not the asking one outside"
    );
    app.run(cellix_input::Command::ListAgents);
    let grid = screen(&app);
    let text = grid.text();
    assert!(text.contains("WORKING"), "{text}");
    assert!(!text.contains("NEEDS YOU"), "{text}");
    assert!(!text.contains("IDLE"), "{text}");
    // With an agent listed, how it works still stands at the foot.
    assert!(text.contains("HOW IT WORKS"), "{text}");
    assert!(!text.contains("An agent needs you"), "{text}");
    // Its row brings its tab forward.
    let heading = (0..grid.height())
        .find(|y| grid.row_text(*y).contains("WORKING"))
        .unwrap();
    let row = grid.row_text(heading + 1);
    assert!(row.contains("pricing page"), "{row}");
    let x = row
        .find("pricing")
        .map(|at| row[..at].chars().count() as u16)
        .unwrap();
    app.handle(mouse(MouseKind::Left, x, heading + 1));
    assert_eq!(app.dock.active, Some(tab));
    assert_eq!(app.dock.front, Front::Session);
}

/// Agents' tabs whose own titles say only which program they are go by their conversation's
/// title, which Claude Code keeps in its transcript, or else by the first thing asked of them,
/// cut short, with the whole name in the tab's tip; the Agents list calls them the same. Two
/// that would still read alike are told apart. A real title and a Rename still win (the user,
/// 20 November: "All the tabs say claude code and it's hard to distinguish them").
#[test]
#[cfg(unix)]
fn agents_tabs_with_no_title_go_by_their_topic_or_what_was_asked() {
    let (dir, mut app) = project();
    app.dock.width = Some(100);
    app.handle(Event::Resize(130, 30));
    let first = start(dir.path(), &mut app, "✳ Claude Code");
    let second = start(dir.path(), &mut app, "Claude Code");
    let third = start(dir.path(), &mut app, "claude");
    let shown = |app: &App| -> Vec<String> {
        let names = app.dock.session_names().into_iter();
        names.map(|(shown, _)| shown).collect()
    };
    assert_eq!(
        shown(&app),
        ["Claude Code", "Claude Code (2)", "Claude Code (3)"],
        "told apart before anything names them"
    );
    // The tab in front whole; one behind cut short keeps its number, and has the whole in
    // its tip.
    let (grid, y) = tab_row(&app);
    assert!(
        grid.row_text(y).contains("Claude Code (3)"),
        "{}",
        grid.row_text(y)
    );
    assert!(grid.row_text(y).contains("… (2)"), "{}", grid.row_text(y));
    let title = app.title_of(app.dock_area().unwrap());
    let tips: Vec<String> = (title.x..title.right())
        .filter_map(|x| app.dock.cut_name(title, x))
        .collect();
    assert!(
        tips.iter().any(|tip| tip == "Claude Code (2)"),
        "{tips:?} {}",
        grid.row_text(y)
    );

    // Each linked to its own session, as the hooks link them.
    for (index, id) in [(first, "s1"), (second, "s2"), (third, "s3")] {
        app.dock.sessions[index].agent_session = Some(id.into());
    }
    let transcript = dir.path().join("s1.jsonl");
    fs::write(
        &transcript,
        "{\"type\":\"ai-title\",\"aiTitle\":\"Refund route and its tests\",\"sessionId\":\"s1\"}\n",
    )
    .unwrap();
    let asked = |session: &str, prompt: &str, transcript: &Path| {
        Request::Agent(AgentEvent {
            session: session.into(),
            agent: "Claude Code".into(),
            state: AgentState::Working,
            detail: "Working".into(),
            folder: "/w".into(),
            pid: None,
            transcript: transcript.display().to_string(),
            name: String::new(),
            prompt: prompt.into(),
            by: None,
        })
    };
    let nowhere = Path::new("");
    app.serve(asked("s1", "Add a refund route", &transcript));
    app.serve(asked(
        "s2",
        "Fix the login redirect after a password reset, and add a test for it",
        nowhere,
    ));
    app.serve(asked(
        "s3",
        "Fix the login redirect after a password change",
        nowhere,
    ));
    // Only the first prompt names a tab.
    app.serve(asked("s2", "And the logout too", nowhere));
    // The transcript is read away from the screen, a little at a time.
    let deadline = Instant::now() + Duration::from_secs(20);
    while app.dock.sessions[first].topic.is_none() {
        assert!(
            Instant::now() < deadline,
            "the transcript's title was never read"
        );
        app.follow_transcripts();
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(
        shown(&app),
        [
            "Refund route and its tests",
            "Fix the login redirect…",
            "Fix the login redirect… (2)",
        ]
    );

    // The tab's tip has its whole name.
    let area = app.dock_area().unwrap();
    let title = app.title_of(area);
    let whole = "Fix the login redirect after a password reset, and add a test for it";
    let x = (title.x..title.right())
        .find(|&x| app.dock.cut_name(title, x).as_deref() == Some(whole))
        .expect("the second tab's tip has its whole name");
    app.handle(mouse(MouseKind::Move, x, area.y));
    let text = screen(&app).text();
    assert!(text.contains("password reset"), "{text}");

    // The Agents list calls each what its tab does.
    app.run(cellix_input::Command::ListAgents);
    let text = screen(&app).text();
    assert!(text.contains("Refund route and its tests"), "{text}");
    assert!(text.contains("Fix the login redirect… (2)"), "{text}");

    // A title that says what it works on wins over both, and a Rename over that.
    app.dock.sessions[first].title = Some("✳ pricing page".into());
    assert_eq!(app.dock.sessions[first].label(), "pricing page");
    app.dock.sessions[second].renamed = Some("login".into());
    assert_eq!(shown(&app)[1], "login");
    assert_eq!(
        shown(&app)[2],
        "Fix the login redirect…",
        "nothing reads like it now"
    );
}

/// While an agent asks, a line at the top of its pane says what it asks, and its tab's tip says
/// what it's doing in a word (to-do 64): a red dot alone didn't say the agent was waiting. A
/// turn the API cut short says Failed until the agent goes on.
#[test]
#[cfg(unix)]
fn a_waiting_agent_says_so_in_its_tab_and_its_pane() {
    let (dir, mut app) = project();
    // A pane wide enough for the whole line: a narrow one cuts it short with its end.
    app.handle(Event::Resize(240, 30));
    app.turn_at = Some(3);
    start(dir.path(), &mut app, "✳ pricing page");
    // The tab's tip, with the pointer on its name.
    let tip = |app: &App| {
        let (grid, y) = tab_row(app);
        let row = grid.row_text(y);
        let at = row.find("pricing").expect("its name");
        let x = row[..at].chars().count() as u16;
        let title = app.title_of(app.dock_area().unwrap());
        app.dock.context_tip(title, x).unwrap_or_default()
    };
    app.serve(said(AgentState::Working, "Working"));
    assert_eq!(tip(&app), "Running");

    app.serve(said(
        AgentState::NeedsYou,
        "Claude Code asks to run cargo publish",
    ));
    assert_eq!(tip(&app), "Needs you");
    // The pane's first row says what it asks, on the attention colour's wash.
    let (grid, y) = tab_row(&app);
    let line = grid.row_text(y + 1);
    assert!(
        line.contains("Claude Code is asking to run cargo publish"),
        "{line}\n{}",
        grid.text()
    );
    let at = line.find("Claude Code is asking").unwrap();
    let x = line[..at].chars().count() as u16;
    assert_ne!(
        grid.cell(x, y + 1).style.bg,
        app.theme().sidebar.bg,
        "on its wash"
    );
    // With pictures its wash runs from the sheet's line to the pane's end, as the program
    // under it now stands a column further in: it started 27 px in and ran flush to the
    // right (ui-expert, the 7 px inset's review).
    app.set_measure(std::rc::Rc::new(
        cellix_render::FontMeasure::new(17, 50).with_type_row(36),
    ));
    let pane = app.dock_area().unwrap();
    let ground = crate::theme::mix(app.theme().sidebar.bg, app.theme().attention, 0.22);
    let mut grid = Grid::new(app.size().0, app.size().1, app.background());
    app.draw(&mut grid);
    let band = (grid.paint.iter())
        .find_map(|p| match p {
            cellix_render::Paint::Panel {
                bounds,
                fill: Some(fill),
                ..
            } if *fill == ground => Some(*bounds),
            _ => None,
        })
        .expect("the wash");
    let unit = cellix_render::UNIT as f32;
    let left = f32::from(pane.x) + super::SHEET_EDGE;
    assert_eq!(band.x as f32 / unit, left, "from the sheet's line");
    assert_eq!(
        (band.x + band.w) as f32 / unit,
        f32::from(pane.right()),
        "to the pane's end"
    );
    // And it starts as far under the tabs' line as the program's own first row does, not flush
    // with the line (the tour's air finding, 250-layout-agents): LINE_AIR of 50 px a row.
    let row_top = (y + 1) as f32 * unit;
    let under_line = (band.y as f32 - row_top) / unit * 50.0;
    assert!(
        under_line >= crate::measures::LINE_AIR,
        "the wash starts {under_line} px into its row, under the line's air"
    );
    // Its first cell is the wash's colour to the top of its row, where the band starts below
    // the tabs' line: that strip is the pane's ground, not a notch of the wash 19 by 8 px at
    // the band's corner (the ui-expert's review of 0.39, m1-agent-tab-asking).
    let first = (f32::from(pane.x) + 1.0 + 0.5) * unit;
    let strip = (grid.paint.iter()).any(|p| match p {
        cellix_render::Paint::Image { bounds, color, .. } => {
            *color == app.theme().sidebar.bg
                && (bounds.x as f32) <= first
                && first <= (bounds.x + bounds.w) as f32
                && bounds.y as f32 <= row_top + 1.0
                && row_top + 2.0 <= (bounds.y + bounds.h) as f32
        }
        _ => false,
    });
    assert!(
        strip,
        "the first cell's top, over the wash, is the pane's ground"
    );
    app.set_measure(std::rc::Rc::new(cellix_render::CellMeasure));

    // Answered, it goes, and the tab says it's at work again.
    app.serve(said(AgentState::Working, "Working"));
    let (grid, _) = tab_row(&app);
    assert!(!grid.text().contains("is asking"), "{}", grid.text());
    assert_eq!(tip(&app), "Running");

    // Cut short by the API: Failed, until it goes on.
    app.serve(said(AgentState::Idle, "Stopped: rate limit"));
    assert_eq!(tip(&app), "Failed");
    app.serve(said(AgentState::Working, "Working"));
    assert_eq!(tip(&app), "Running");
}

/// The words that say what a waiting agent asks stand in the middle of their wash, a capital's
/// top as far under its top as the baseline over its foot, and their tails clear of it, on
/// every row with room (ui-expert, 0.41: 7 px over them and 18 under).
#[test]
#[cfg(unix)]
fn the_asking_lines_words_stand_in_the_middle_of_their_wash() {
    use cellix_render::{FontMeasure, Rasterizer, Rgb, SoftwareRasterizer};
    let (dir, mut app) = project();
    app.handle(Event::Resize(240, 30));
    app.turn_at = Some(3);
    start(dir.path(), &mut app, "✳ pricing page");
    app.serve(said(
        AgentState::NeedsYou,
        "Claude Code asks to run cargo publish",
    ));
    let (grid, y) = tab_row(&app);
    let line = grid.row_text(y + 1);
    let at = line.find("Claude Code is asking").expect("what it asks");
    let x = line[..at].chars().count();
    for (wide, tall, set) in [(17, 50, 36), (19, 56, 40), (17, 54, 36)] {
        app.set_measure(std::rc::Rc::new(
            FontMeasure::new(wide, tall).with_type_row(set),
        ));
        let (grid, y) = tab_row(&app);
        let mut raster = SoftwareRasterizer::new(wide, tall)
            .expect("fonts are in the binary")
            .with_type_row(set);
        let image = raster.row(&grid, y + 1);
        let pixel = |x: usize, y: usize| {
            let i = (y * image.width + x) * 3;
            Rgb(image.rgb[i], image.rgb[i + 1], image.rgb[i + 2])
        };
        let near = |a: Rgb, b: Rgb| {
            a.0.abs_diff(b.0) <= 6 && a.1.abs_diff(b.1) <= 6 && a.2.abs_diff(b.2) <= 6
        };
        let ground = crate::theme::mix(app.theme().sidebar.bg, app.theme().attention, 0.22);
        // Between the dot and the words there's only the wash.
        let bare = x * wide - 4;
        let wash: Vec<usize> = (0..image.height)
            .filter(|y| near(pixel(bare, *y), ground))
            .collect();
        let (top, foot) = (wash[0], wash[wash.len() - 1]);
        let inked = |from: usize, to: usize| {
            let rows: Vec<usize> = (top..=foot)
                .filter(|y| (from..to).any(|x| pixel(x, *y).0.abs_diff(ground.0) > 90))
                .collect();
            (rows[0], rows[rows.len() - 1])
        };
        // "C" alone, then the whole line, whose "g" has the lowest tail.
        let (cap, base) = inked(x * wide, x * wide + wide * 3 / 4);
        let (over, under) = (cap - top, foot - base);
        assert!(
            over.abs_diff(under) <= 2,
            "{over} over, {under} under at {tall}"
        );
        let (_, tail) = inked(x * wide, (x + 40) * wide);
        assert!(
            tail > base && foot - tail >= 4,
            "{} under a tail at {tall}",
            foot - tail
        );
    }
}

/// The Agents list says how full each agent's context is and what its session used, and as
/// its context passes 80% Notifications warns that it compacts soon, once, until it's under
/// again; Claude Code's PreCompact says it's compacting (to-do 27).
#[test]
#[cfg(unix)]
fn usage_shows_per_agent_and_a_compaction_is_warned_of() {
    use crate::inbox::Kind;
    let (dir, mut app) = project();
    let index = start(dir.path(), &mut app, "✳ pricing page");
    app.dock.sessions[index].agent_session = Some("s1".into());
    app.serve(said(AgentState::Idle, "Ready"));
    let usage = |context| crate::transcript::Usage {
        context,
        window: 1_000_000,
        input: 1_200_000,
        output: 84_000,
        model: "claude-opus-5-5".to_string(),
    };
    app.dock.sessions[index].usage = Some(usage(620_000));
    app.warn_of_compaction();
    assert!(app.inbox.items.iter().all(|w| w.kind != Kind::Context));
    app.dock.show_list();
    let text = screen(&app).text();
    assert!(text.contains("USAGE"), "{text}");
    assert!(text.contains("62% · 1.2M in · 84k out"), "{text}");

    app.dock.sessions[index].usage = Some(usage(860_000));
    app.warn_of_compaction();
    app.warn_of_compaction();
    let warned: Vec<_> = (app.inbox.items.iter())
        .filter(|w| w.kind == Kind::Context)
        .collect();
    assert_eq!(warned.len(), 1, "once: {warned:?}");
    assert!(
        warned[0].title.contains("86% full: it compacts soon"),
        "{warned:?}"
    );
    assert!(!warned[0].kind.needs_you(), "news, not needs you");
    assert!(screen(&app).text().contains("86%, compacts soon"));
    // Compacted, it's under again, and the warning goes.
    app.dock.sessions[index].usage = Some(usage(90_000));
    app.warn_of_compaction();
    assert!(app.inbox.items.iter().all(|w| w.kind != Kind::Context));
    // PreCompact: it says it's compacting.
    app.serve(said(AgentState::Working, cellix_agent::hook::COMPACTING));
    let told = (app.inbox.items.iter()).find(|w| w.kind == Kind::Context);
    assert!(
        told.is_some_and(|w| w.title.ends_with("is compacting its context")),
        "{told:?}"
    );
}

/// HOW IT WORKS points to Start in words true wherever it stands: with nothing listed the
/// steps lead, over Start; with an agent listed they stand at the foot, under it. It said
/// "Start an agent below" there too. Its steps are captions, in the quiet colour, not rows to
/// press.
#[test]
#[cfg(unix)]
fn how_it_works_points_to_start_where_it_stands_and_reads_as_captions() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("alpha.txt"), "first line\n").unwrap();
    let mut app = App::new(dir.path().to_path_buf(), (131, 60));
    app.open(&dir.path().join("alpha.txt")).unwrap();
    app.run(cellix_input::Command::ListAgents);
    let row_of = |grid: &Grid, words: &str| {
        (0..grid.height())
            .find(|y| grid.row_text(*y).contains(words))
            .unwrap_or_else(|| panic!("{words}: {}", grid.text()))
    };
    let quiet = app.view.theme.gutter.fg;
    let colour_of = |grid: &Grid, words: &str| {
        (0..grid.height())
            .flat_map(|y| grid.paint_on_row(y))
            .find_map(|paint| match paint {
                cellix_render::Paint::Text { text, color, .. } if text.starts_with(words) => {
                    Some(*color)
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("{words}: not painted"))
    };
    let grid = screen(&app);
    let step = row_of(&grid, "Pick an agent under Start");
    assert!(step < row_of(&grid, "START"), "{}", grid.text());
    for words in [
        "Pick an agent under Start",
        "Click a file on the left",
        "Ask or comment on selected text",
    ] {
        assert_eq!(colour_of(&grid, words), quiet, "{words}: a caption");
    }
    assert_ne!(colour_of(&grid, "Terminal"), quiet, "what's pressed isn't");

    app.set_measure(std::rc::Rc::new(cellix_render::FontMeasure::new(17, 36)));
    assert_eq!(colour_of(&screen(&app), "Ask in the agent"), quiet);
    app.set_measure(std::rc::Rc::new(cellix_render::CellMeasure));

    start(dir.path(), &mut app, "✳ pricing page");
    app.serve(said(AgentState::Working, "Working"));
    assert_eq!(app.agent_rows().len(), 1, "an agent listed");
    app.run(cellix_input::Command::ListAgents);
    let grid = screen(&app);
    let text = grid.text();
    assert!(!text.contains("below") && !text.contains("above"), "{text}");
    let step = row_of(&grid, "Pick an agent under Start");
    assert!(step > row_of(&grid, "START"), "at the foot: {text}");
    assert_eq!(colour_of(&grid, "Pick an agent under Start"), quiet);
}

#[test]
fn the_shell_warning_explains_missing_agents_in_a_narrow_pane() {
    let (dir, mut app) = project();
    app.handle(Event::Resize(120, 44));
    app.open(&dir.path().join("alpha.txt")).unwrap();
    app.agents
        .pretend_env("/usr/bin:/bin", Some("failed: no PATH"));
    app.agents.pretend_installed(&[]);
    app.run(cellix_input::Command::ListAgents);
    let text = screen(&app).text();
    let mut lines = text
        .lines()
        .skip_while(|line| !line.contains("Couldn't read your shell's PATH"));
    assert!(lines.next().is_some(), "{text}");
    assert!(
        lines
            .next()
            .unwrap()
            .ends_with("Agents from nvm may be missing"),
        "{text}"
    );
}

/// With no agent Cellix knows on PATH, Start says what it looked for and where, rather than
/// that none are turned on, and a press copies it whole for a report. Where the login shell's
/// PATH couldn't be read, it says so plainly under the list (0.36.0: Desktop opened from the
/// Dock found neither Claude Code nor Codex, and said nothing of why).
#[test]
fn with_no_agent_found_start_says_where_it_looked_and_that_the_shells_path_was_missing() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("alpha.txt"), "first line\n").unwrap();
    let mut app = App::new(dir.path().to_path_buf(), (150, 60));
    app.open(&dir.path().join("alpha.txt")).unwrap();
    let path = "/usr/bin:/bin:/usr/sbin:/sbin:/opt/homebrew/bin";
    let said = "failed: /bin/zsh didn't answer in 5 seconds";
    app.agents.pretend_env(path, Some(said));
    app.agents.pretend_installed(&[]);
    app.run(cellix_input::Command::ListAgents);
    let grid = screen(&app);
    let text = grid.text();
    let row_of = |words: &str| {
        (0..grid.height())
            .find(|y| grid.row_text(*y).contains(words))
            .unwrap_or_else(|| panic!("{words}: {text}"))
    };
    // Cut with a "…" short of "copy" at its end, in a pane this narrow.
    let none = row_of("No claude, codex or other agent in /usr");
    assert!(grid.row_text(none).contains("…"), "{text}");
    assert!(!text.contains("No agents turned on"), "{text}");
    let note = row_of("Couldn't read your shell's PATH");
    assert!(grid.row_text(none).trim_end().ends_with("copy"), "{text}");
    assert_eq!(
        row_of("Agents installed by nvm or similar may be missing"),
        note + 1
    );
    assert!(row_of("START") < none && none < note, "{text}");

    // A press copies what was looked for and where, whole.
    let row = grid.row_text(none);
    let x = row[..row.find("No claude").unwrap()].chars().count() as u16 + 2;
    app.handle(mouse(MouseKind::Left, x, none));
    assert_eq!(
        app.clipboard,
        format!(
            "Cellix looked for claude, codex, gemini, opencode, copilot, cursor-agent, kiro-cli \
             in PATH: {path}. Your shell's PATH couldn't be read (/bin/zsh didn't answer in 5 \
             seconds)."
        )
    );

    // Its PATH read, and an agent there: the agents are listed, and neither line is.
    app.agents.pretend_env(path, Some("read"));
    app.agents.pretend_installed(&["claude"]);
    let text = screen(&app).text();
    assert!(text.contains("Claude Code"), "{text}");
    assert!(
        !text.contains("No claude") && !text.contains("Couldn't read"),
        "{text}"
    );
}

/// With the side pane holding the keys, Ctrl and a number walk its tabs, not the file's.
#[test]
fn ctrl_and_a_number_walks_the_side_panes_tabs_when_it_has_focus() {
    let (dir, mut app) = project();
    app.open(&dir.path().join("alpha.txt")).unwrap();
    let first = start(dir.path(), &mut app, "one");
    let second = start(dir.path(), &mut app, "two");
    assert!(app.dock.focused);
    let press = |app: &mut App, n: u8| {
        app.handle(Event::Key(KeyEvent {
            key: Key::Number(n),
            mods: Mods {
                ctrl: true,
                ..Mods::default()
            },
        }));
    };
    // The tabs are counted as the row shows them: the views, then the sessions.
    let number_of = |app: &App, tab| {
        app.dock
            .every_tab()
            .iter()
            .position(|(t, ..)| *t == crate::dock::PaneTab::Session(tab))
            .map(|at| at as u8 + 1)
            .unwrap()
    };
    let (one, two) = (number_of(&app, first), number_of(&app, second));
    assert_eq!(two, one + 1);
    press(&mut app, one);
    assert_eq!(app.dock.active, Some(first));
    assert!(app.dock.focused, "a session's own tab keeps the keys");
    press(&mut app, two);
    assert_eq!(app.dock.active, Some(second));
    press(&mut app, one);
    assert_eq!(app.dock.active, Some(first));
    press(&mut app, 9);
    let last = app.dock.every_tab().len() - 1;
    assert_eq!(app.dock.every_tab().iter().position(|t| t.2), Some(last));
    assert_eq!(
        app.dock.active,
        Some(second),
        "the last tab is the newest session"
    );
    // Eight tabs are not there: nothing moves.
    press(&mut app, 8);
    assert_eq!(app.dock.every_tab().iter().position(|t| t.2), Some(last));
    assert_eq!(app.active(), 0, "the file's tabs were not walked");
}

/// A tab's menu, and the Rename it asks with, act on the tab it was opened on when another
/// tab before it closes meanwhile: an agent that ended, or one closed from another window.
#[test]
#[cfg(unix)]
fn a_tabs_menu_and_its_rename_keep_to_their_tab_when_one_before_it_closes() {
    let (dir, mut app) = project();
    for title in ["⠙ one", "⠙ two", "⠙ three"] {
        start(dir.path(), &mut app, title);
    }
    let area = app.dock_area().unwrap();
    // Two's tab, wherever the tabs' room has put it: their words may be cut short.
    let open_menu = |app: &mut App| {
        let two = (app.dock.sessions.iter())
            .position(|s| s.label() == "two")
            .unwrap();
        let title = app.title_of(area);
        let x = (title.x..title.right())
            .find(|x| app.dock.hit(title, *x) == Some(crate::dock::TabHit::Tab(two)))
            .expect("two's tab");
        app.handle(mouse(MouseKind::Right, x, area.y));
    };
    let press = |app: &mut App, words: &str| {
        let grid = screen(app);
        let y = (0..grid.height())
            .find(|y| grid.row_text(*y).contains(words))
            .unwrap_or_else(|| panic!("no {words}: {}", grid.text()));
        let row = grid.row_text(y);
        let x = row[..row.find(words).unwrap()].chars().count() as u16;
        app.handle(mouse(MouseKind::Left, x + 1, y));
    };

    open_menu(&mut app);
    press(&mut app, "Rename…");
    assert!(app.dock.close(0), "one closes while the name is typed");
    for _ in 0.."two".len() {
        app.handle(Event::Key(KeyEvent::plain(Key::Backspace)));
    }
    for c in "billing".chars() {
        app.handle(Event::Key(KeyEvent::plain(Key::Char(c))));
    }
    app.handle(Event::Key(KeyEvent::plain(Key::Enter)));
    let labels: Vec<String> = app.dock.sessions.iter().map(|s| s.label()).collect();
    assert_eq!(labels, ["billing", "three"]);

    start(dir.path(), &mut app, "⠙ two");
    // billing, three, two: two's menu, then billing closes from elsewhere.
    open_menu(&mut app);
    assert!(app.dock.close(0));
    press(&mut app, "Close Tab");
    // It's working, so it asks first; Stop closes two.
    assert!(app.asking.is_some(), "{}", screen(&app).text());
    app.press_button("Stop");
    let labels: Vec<String> = app.dock.sessions.iter().map(|s| s.label()).collect();
    assert_eq!(labels, ["three"]);
}
