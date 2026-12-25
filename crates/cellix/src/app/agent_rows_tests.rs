//! The Agents list's rows act on their agents (#199): a press on any row, under Usage too,
//! opens that agent where it can be read and typed to, after a restart and in a maximized pane
//! too; each row shows the name other agents reach it by, then its conversation's title; and a
//! right click offers Open, Open in Tab, Send to Background, Rename and Stop.

use std::fs;
use std::path::Path;
use std::time::{Duration, Instant};

use cellix_agent::{AgentEvent, AgentState, Request};
use cellix_input::{Command, Event, Mods, MouseEvent, MouseKind};
use cellix_render::Grid;
use tempfile::TempDir;

use super::App;
use crate::dock::Front;

fn project() -> (TempDir, App) {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("alpha.txt"), "first line\n").unwrap();
    let mut app = App::new(dir.path().to_path_buf(), (131, 30));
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

fn press(app: &mut App, kind: MouseKind, (x, y): (u16, u16)) {
    app.handle(mouse(kind, x, y));
    if kind == MouseKind::Left {
        app.handle(mouse(MouseKind::Up, x, y));
    }
}

/// Where `words` start on the screen: the last row that has them, as the list is lower down
/// than anything else that may say them.
fn at(app: &App, words: &str) -> Option<(u16, u16)> {
    let grid = screen(app);
    (0..grid.height()).rev().find_map(|y| {
        let row = grid.row_text(y);
        let before = row.find(words)?;
        Some((row[..before].chars().count() as u16 + 1, y))
    })
}

/// Where `words` start, as `at` finds them, or a failure that shows the screen.
fn row_at(app: &App, words: &str) -> (u16, u16) {
    at(app, words).unwrap_or_else(|| panic!("no row says {words:?}:\n{}", screen(app).text()))
}

/// A stand-in for an agent's program: it names itself in its terminal's title as Claude Code
/// does, says `words`, and writes what it's sent to `heard`. Its file isn't named by those
/// words: the Explorer lists it, and a test that looks for them on the screen found them there
/// with the agent's own screen never shown.
fn stand_in(dir: &Path, title: &str, words: &str, heard: &Path) -> String {
    let fake = dir.join(format!("fake-{}", words.trim_end_matches("-ready")));
    assert!(
        !fake.ends_with(format!("fake-{words}")),
        "the Explorer would say {words}"
    );
    let script = format!(
        "#!/bin/sh\nprintf '\\033]0;{title}\\007'\necho {words}\nstty raw -echo 2>/dev/null\nexec cat > '{}'\n",
        heard.display()
    );
    crate::test_program::write_program(&fake, script).unwrap();
    fake.display().to_string()
}

/// Starts the stand-in as Claude Code in the side pane, as an agent called `name` that `parent`
/// started, linked to the conversation `session` as its hooks link it.
fn start(
    dir: &Path,
    app: &mut App,
    (name, parent, session): (&str, Option<&str>, &str),
    (title, words): (&str, &str),
) -> usize {
    let heard = dir.join(format!("{name}.heard"));
    app.agent_program = Some(stand_in(dir, title, words, &heard));
    app.open_agent("claude");
    let index = app.dock.sessions.len() - 1;
    let deadline = Instant::now() + Duration::from_secs(30);
    let shown = |app: &App| {
        let session = &app.dock.sessions[index];
        session.title.is_some() && session.lines().iter().any(|l| l.contains(words))
    };
    while !shown(app) {
        assert!(Instant::now() < deadline, "the stand-in never started");
        app.poll();
        std::thread::sleep(Duration::from_millis(20));
    }
    let tab = &mut app.dock.sessions[index];
    tab.member = Some(crate::hold::Member {
        name: name.into(),
        kind: "claude".into(),
        parent: parent.map(str::to_string),
        outlive: true,
        away: None,
        role: None,
        parent_key: None,
        formerly: Vec::new(),
        under: None,
        lead: Default::default(),
    });
    tab.tabbed = parent.is_none();
    tab.agent_session = Some(session.to_string());
    app.serve(said(session.to_string(), AgentState::Working));
    index
}

fn said(session: String, state: AgentState) -> Request {
    Request::Agent(AgentEvent {
        session,
        agent: "Claude Code".into(),
        state,
        detail: String::new(),
        folder: "/w".into(),
        pid: None,
        transcript: String::new(),
        name: String::new(),
        prompt: String::new(),
        by: None,
    })
}

/// What the stand-in heard, once it has `words`.
fn heard(dir: &Path, name: &str, words: &str) {
    let file = dir.join(format!("{name}.heard"));
    let deadline = Instant::now() + Duration::from_secs(10);
    while !fs::read_to_string(&file)
        .unwrap_or_default()
        .contains(words)
    {
        assert!(Instant::now() < deadline, "{name} never heard {words:?}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// A few turns of the app's loop, as between the person's presses: what the agents here are
/// to one another is worked out again, a helper whose starter has gone included.
fn settle(app: &mut App) {
    for _ in 0..3 {
        app.poll();
        app.handle(Event::Tick);
    }
}

/// Whether the agent's own words show on the screen, where the person can read them.
fn shows(app: &App, words: &str) -> bool {
    screen(app).text().contains(words)
}

/// The person's case (#199): agents another agent started to outlive it, that agent gone, and
/// the Agents list in front in the maximized side pane beside the one tab left. A press on a
/// row, in Working and in Usage, opens that agent where its words show and what's typed
/// reaches it.
#[test]
#[cfg(unix)]
fn a_row_whose_starter_is_gone_opens_its_agent_in_a_maximized_pane() {
    let (dir, mut app) = project();
    start(
        dir.path(),
        &mut app,
        ("claude-1", None, "lead"),
        ("✳ Release autonomously", "lead-ready"),
    );
    start(
        dir.path(),
        &mut app,
        ("claude-gate", Some("claude-2"), "gate"),
        ("✳ Cellix terminal restart handover", "gate-ready"),
    );
    settle(&mut app);
    app.run(Command::ListAgents);
    app.run(Command::MaximizePane);
    settle(&mut app);
    assert!(!shows(&app, "gate-ready"), "not shown before the press");

    let row = row_at(&app, "Cellix terminal restart handover");
    press(&mut app, MouseKind::Left, row);
    settle(&mut app);
    assert!(
        shows(&app, "gate-ready"),
        "a press on its row shows it:\n{}",
        screen(&app).text()
    );
    for c in "ping".chars() {
        app.handle(Event::Key(cellix_input::KeyEvent::plain(
            cellix_input::Key::Char(c),
        )));
    }
    heard(dir.path(), "claude-gate", "ping");

    // Back to the list, its row in Usage opens it the same way.
    app.close_peek();
    app.dock.show_list();
    settle(&mut app);
    // What its transcript would say it used, which each turn of the app reads again: set
    // after them, as the stand-in has none.
    app.dock.sessions[1].usage = Some(crate::transcript::Usage {
        context: 150_000,
        window: 1_000_000,
        input: 559_000_000,
        output: 1_700_000,
        model: "claude-opus-5-5".to_string(),
    });
    let usage = row_at(&app, "559");
    press(&mut app, MouseKind::Left, usage);
    settle(&mut app);
    assert!(
        shows(&app, "gate-ready"),
        "a press on its usage row shows it:\n{}",
        screen(&app).text()
    );
}

/// As the person had it after a restart (#199): the helper's starter gone and the Agents list
/// the pane's only tab, maximized. A press on its row opens it where its words show.
#[test]
#[cfg(unix)]
fn a_row_opens_its_agent_when_the_list_is_the_pane_s_only_tab() {
    // As wide as the PTY test's window, too narrow for the agents layout: the pane filling the
    // window drew its tabs, the bar and any card, but not peek, so the press opened peek and
    // nothing showed it (#199).
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("alpha.txt"), "first line\n").unwrap();
    let mut app = App::new(dir.path().to_path_buf(), (100, 30));
    app.restore_state();
    start(
        dir.path(),
        &mut app,
        ("kid", Some("lead"), "kid"),
        ("✳ Kid at work", "kid-ready"),
    );
    settle(&mut app);
    // As it comes back after a restart: its starter ended before, so nothing ends now that
    // would give it a tab, and only peek can show it.
    app.dock.sessions[0].tabbed = false;
    settle(&mut app);
    assert!(!app.dock.sessions[0].tabbed, "no tab of its own");
    app.run(Command::ListAgents);
    app.run(Command::MaximizePane);
    settle(&mut app);
    assert!(!app.agents_layout(), "the side pane, not the agents layout");
    assert_eq!(app.view.maximized, Some(super::Maximized::Pane));
    assert!(!shows(&app, "kid-ready"), "not shown before the press");
    let row = row_at(&app, "kid ");
    press(&mut app, MouseKind::Left, row);
    settle(&mut app);
    assert_eq!(app.peek.as_deref(), Some("kid"), "it opens in peek");
    assert!(
        shows(&app, "kid-ready"),
        "a press on its row shows it: {:?}, peek {:?}\n{}",
        row,
        app.peek,
        screen(&app).text()
    );
}

/// What's drawn over the window, in a picture's paint as well as its cells.
fn painted(app: &App) -> String {
    let grid = screen(app);
    let mut text = grid.text();
    for paint in &grid.paint {
        if let cellix_render::Paint::Text { text: words, .. } = paint {
            text.push('\n');
            text.push_str(words);
        }
    }
    text
}

/// A window of `size` with a helper, "kid", untabbed as after a restart, and the list of
/// agents in the side pane, laid out by `lay`.
fn with_the_list(size: (u16, u16), lay: impl FnOnce(&mut App)) -> (TempDir, App) {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("alpha.txt"), "first line\n").unwrap();
    let mut app = App::new(dir.path().to_path_buf(), size);
    app.restore_state();
    start(
        dir.path(),
        &mut app,
        ("kid", Some("lead"), "kid"),
        ("✳ Kid at work", "kid-ready"),
    );
    settle(&mut app);
    app.dock.sessions[0].tabbed = false;
    app.run(Command::ListAgents);
    lay(&mut app);
    settle(&mut app);
    (dir, app)
}

/// Goes through what stands over the window where `app` is laid out as `place` says: a row's
/// menu, the question one of its items asks, peek, a tip, and the card saying agents stop at
/// logout. Desktop's rail, which has no menu, goes from the question.
fn stands_over(app: &mut App, place: &str) {
    // Under a drawer a press beside it puts it away, as it should, so there the question and
    // peek are opened as the row's press and its menu's item open them.
    let drawer = app.in_drawer();
    if app.own_rail() || drawer {
        // Desktop's rail has no menu on its rows: the question as its item would ask it.
        app.ask_stop_session(0);
    } else {
        let at = row_at(app, "kid ");
        press(app, MouseKind::Right, at);
        let menu = painted(app);
        assert!(
            menu.contains("Open in Tab") && !menu.contains("Send to Background"),
            "{place}, the menu:\n{menu}"
        );
        let at = row_at(app, "Stop…");
        press(app, MouseKind::Left, at);
    }
    assert_eq!(
        app.in_drawer(),
        drawer,
        "{place}, laid out the same as it asks"
    );
    let asked = painted(app);
    assert!(
        asked.contains("Stop kid?") && asked.contains("Cancel"),
        "{place}, the question:\n{asked}"
    );
    let at = row_at(app, "Cancel");
    press(app, MouseKind::Left, at);
    assert!(!painted(app).contains("Stop kid?"), "{place}, answered");
    assert_eq!(
        app.in_drawer(),
        drawer,
        "{place}, laid out the same after the question"
    );

    if drawer {
        app.look_at_agent("kid");
    } else {
        let at = row_at(app, "kid ");
        press(app, MouseKind::Left, at);
    }
    settle(app);
    assert_eq!(app.peek.as_deref(), Some("kid"), "{place}, peek is open");
    assert!(
        shows(app, "kid-ready"),
        "{place}, peek:\n{}",
        screen(app).text()
    );
    app.close_peek();
    assert_eq!(
        app.in_drawer(),
        drawer,
        "{place}, laid out the same after peek"
    );

    // The tip on the button that maximizes the pane or restores it, or in the agents layout,
    // which has none, on its layouts' button.
    let full = app.dock_area().expect("the pane");
    let (at, says) = if app.agents_layout() {
        let button = app.layouts_button();
        ((button.x, button.y), "Layouts (")
    } else {
        (
            (app.dock.maximize_button(full) + 1, full.y),
            "double-click the tab",
        )
    };
    app.handle(mouse(MouseKind::Move, at.0, at.1));
    let tip = painted(app);
    assert!(tip.contains(says), "{place}, the tip:\n{tip}");
    assert_eq!(
        app.in_drawer(),
        drawer,
        "{place}, laid out the same with the tip"
    );
    app.handle(mouse(MouseKind::Move, 1, full.bottom().saturating_sub(2)));

    app.linger = super::Linger::Offered;
    let card = painted(app);
    assert!(
        card.contains("Agents here stop when you disconnect"),
        "{place}, the card:\n{card}"
    );
    app.linger = super::Linger::Settled;
    assert_eq!(
        app.in_drawer(),
        drawer,
        "{place}, laid out the same all through"
    );
}

/// Asks, as the folder's broker asks a window it's attached to, whether an agent may start
/// another, where `app` is laid out as `place` says, and answers it: the card shows whole, a
/// press before it can have been read does nothing, and Allow once it has, tells the broker so,
/// with the window laid out as it was. Card `card` of this window's.
fn consent_over(app: &mut App, place: &str, card: u32) {
    use super::team::TOLD_BROKER;
    use cellix_agent::route::Word;
    let clock = app.stop_clock();
    app.arm_dialogs();
    app.team.remote = true;
    app.client_windows = true;
    let drawer = app.in_drawer();
    let start = crate::team_core::Start {
        name: "helper".into(),
        kind: "codex".into(),
        program: vec!["codex".into()],
        folder: app.workspace.root().to_path_buf(),
        task: Some("Read the queue".into()),
        task_arg: false,
        parent: None,
        outlive: false,
        by: "Claude Code".into(),
        tab: None,
        place: None,
        env: Vec::new(),
        role: None,
        note: None,
    };
    let key = format!("start:helper#{card}");
    app.broker_note(cellix_agent::route::Note::Consent {
        key: key.clone(),
        title: "wants to start helper".into(),
        detail: String::new(),
        session: "claude-1".into(),
        caller: None,
        start: serde_json::to_value(&start).unwrap(),
    });
    // Drawn, and that draw shown: the press goes by what the window showed.
    let grid = screen(app);
    let number = app.draw_number();
    app.draw_made(number, true);
    app.draw_shown(app.views.current, number);
    let text = grid.text();
    assert!(
        text.contains("as helper") && text.contains("[Always Allow"),
        "{place}, the card:\n{text}"
    );
    let allow = (0..grid.height())
        .rev()
        .find_map(|y| {
            let row = grid.row_text(y);
            let at = row.find("[Allow]")?;
            Some((row[..at].chars().count() as u16 + 2, y))
        })
        .unwrap_or_else(|| panic!("{place}, no Allow:\n{text}"));
    let told = || TOLD_BROKER.with(|told| told.borrow().clone());
    TOLD_BROKER.with(|told| told.borrow_mut().clear());
    let press = |app: &mut App| {
        for kind in [MouseKind::Left, MouseKind::Up] {
            app.handle(Event::Mouse(MouseEvent {
                kind,
                x: allow.0,
                y: allow.1,
                fine_x: f32::from(allow.0) + 0.5,
                fine_y: f32::from(allow.1) + 0.5,
                mods: Mods::default(),
            }));
        }
    };
    // Too soon to have been read: nothing, and the card stays.
    press(app);
    assert!(
        told().is_empty(),
        "{place}, answered too soon: {:?}",
        told()
    );
    assert_eq!(
        app.message.borrow().as_str(),
        super::team::CARD_JUST_CAME,
        "{place}, the press too soon"
    );
    assert!(
        app.asking_consent(),
        "{place}, the card went at a press too soon"
    );
    assert_eq!(
        app.in_drawer(),
        drawer,
        "{place}, laid out the same after it"
    );
    // Read now.
    clock.advance(super::DIALOG_ARM);
    press(app);
    let allowed = told().iter().any(
        |word| matches!(word, Word::Consent { key: k, choice } if *k == key && choice == "Allow"),
    );
    assert!(
        allowed,
        "{place}, Allow told the broker nothing: {:?}",
        told()
    );
    assert_eq!(
        app.in_drawer(),
        drawer,
        "{place}, laid out the same when answered"
    );
}

/// What stands over the window shows over every way the window is laid out: a row's menu, a
/// question, peek, a tip, the card saying agents stop at logout, the card asking to start an
/// agent, which answers a press once it can have been read, and Notifications. Peek wasn't
/// drawn over the pane filling the window, and the person's press on a row opened nothing they
/// could see (#199); the agents layout had no corner card, and a drawer over the page no peek,
/// card or tip. One function draws them all now, and every way `draw` goes ends in it.
#[test]
#[cfg(unix)]
fn what_stands_over_the_window_shows_over_every_layout() {
    let (_dir, mut app) = with_the_list((140, 40), |_| {});
    assert!(app.view.maximized.is_none() && !app.in_drawer());
    stands_over(&mut app, "beside the file");
    consent_over(&mut app, "beside the file", 1);

    // Its list is Desktop's, the rail beside the panes.
    let (_dir, mut app) = with_the_list((140, 40), |app| {
        app.view.desktop = true;
        app.view.direct_desktop = true;
        app.run(Command::Layout(2));
    });
    assert!(app.agents_layout() && app.own_rail(), "the agents layout");
    stands_over(&mut app, "in the agents layout");
    consent_over(&mut app, "in the agents layout", 1);

    let (_dir, mut app) = with_the_list((110, 40), |app| app.run(Command::ToggleSidebar));
    assert!(app.in_drawer(), "a drawer over the page");
    stands_over(&mut app, "under a drawer over the page");
    consent_over(&mut app, "under a drawer over the page", 1);

    let (_dir, mut app) = with_the_list((100, 30), |app| app.run(Command::MaximizePane));
    assert_eq!(app.view.maximized, Some(super::Maximized::Pane));
    assert!(!app.agents_layout());
    stands_over(&mut app, "with the pane filling the window");
    consent_over(&mut app, "with the pane filling the window", 1);

    // Notifications, on Desktop, over the pane filling the window.
    app.view.desktop = true;
    app.desktop_page(crate::above::Tab::Notifications);
    let mut grid = Grid::new(1, 1, app.background());
    let current = app.views.current;
    app.draw_view(current, &mut grid);
    assert!(
        grid.text().contains("Notifications"),
        "Notifications:\n{}",
        grid.text()
    );
}

/// The card asking whether an agent may start another shows over every page that takes the
/// window, and answers there: Manage harness drew its page and returned before the card, so a
/// lead asked from it to start the harness waited on a card the person couldn't see
/// (claude-harness, #198). Settings, Compass, the harness's page, Review and the task page each end
/// in what stands over the window now, as the layouts do.
#[test]
#[cfg(unix)]
fn the_card_asking_to_start_an_agent_answers_over_every_page() {
    type Open = fn(&mut App);
    type Shown = fn(&App) -> bool;
    let pages: [(&str, Open, Shown); 5] = [
        (
            "over Settings",
            |app| app.run(Command::OpenSettings),
            |app| app.settings_page.is_some(),
        ),
        (
            "over Compass",
            |app| app.compass_page = Some(crate::compass_view::Page::all(Default::default())),
            |app| app.compass_page.is_some(),
        ),
        // The harness's page, as Set up opens it in a folder with none: Manage harness draws
        // the same page (`draw_setup_page`), which role_link_tests proves with a harness.
        (
            "over the harness's page",
            |app| app.open_setup_page(false),
            |app| app.setup_page.is_some(),
        ),
        (
            "over Review",
            |app| app.show_review(app.new_review(app.workspace.root().to_path_buf())),
            |app| app.review.is_some(),
        ),
        (
            "over the task page",
            |app| app.show_task_page(),
            |app| app.task_shown(),
        ),
    ];
    for (place, open, shown) in pages {
        let (_dir, mut app) = with_the_list((140, 40), |_| {});
        open(&mut app);
        settle(&mut app);
        assert!(shown(&app), "{place}: not open\n{}", screen(&app).text());
        consent_over(&mut app, place, 1);
        assert!(shown(&app), "{place}: closed by the answer");
    }
}

/// Each row shows the name other agents reach it by, which `cellix agent send` takes, then
/// its conversation's title, quieter: the rows said only the title, and after a restart no row
/// said which agent was which (#199).
#[test]
#[cfg(unix)]
fn each_row_shows_the_name_agents_reach_it_by_then_its_title() {
    let (dir, mut app) = project();
    start(
        dir.path(),
        &mut app,
        ("claude-1", None, "lead"),
        ("✳ Release autonomously", "lead-ready"),
    );
    start(
        dir.path(),
        &mut app,
        ("claude-gate", Some("claude-2"), "gate"),
        ("✳ Cellix terminal restart handover", "gate-ready"),
    );
    settle(&mut app);
    app.run(Command::ListAgents);
    let grid = screen(&app);
    let row = (0..grid.height())
        .map(|y| grid.row_text(y))
        .find(|row| row.contains("claude-gate "))
        .unwrap_or_else(|| {
            let rows: Vec<_> = (app.agent_rows().iter())
                .map(|r| (r.name.clone(), r.title.clone(), r.session.clone()))
                .collect();
            let labels: Vec<_> = (0..app.dock.sessions.len())
                .map(|i| {
                    (
                        app.dock.session_label(i),
                        app.dock.sessions[i].title.clone(),
                    )
                })
                .collect();
            panic!(
                "no row says its name: rows {rows:?}, tabs {labels:?}\n{}",
                grid.text()
            )
        });
    // Its title is cut to the room there is, its start kept. The name is followed by a space,
    // which tells its row from the stand-ins' files the Explorer lists, "claude-1.heard".
    // The start page beside it says "Cellix" too, so the title is looked for after the name.
    let after = row.split_once("claude-gate ").map(|(_, after)| after);
    assert!(
        after.is_some_and(|after| after.trim_start().starts_with("Cellix ter")),
        "the name, then the title: {row:?}"
    );
    let lead = (0..grid.height())
        .map(|y| grid.row_text(y))
        .find(|row| row.contains("claude-1 "))
        .unwrap_or_default();
    assert!(lead.contains("Release"), "the lead's row too: {lead:?}");
}

/// A right click on a row offers what can be done with that agent; Send to Background takes
/// its tab away while it runs on and its row stays, says where it went, and a press on the
/// row brings it back: over the pane, as peek, whose × puts it back. Given a tab again, Send to
/// Background on that tab's menu takes it away again, and the row still opens it (#199).
#[test]
#[cfg(unix)]
fn send_to_background_takes_its_tab_away_and_its_row_brings_it_back() {
    // Its row, by its name and the title after it: the line saying where it went names it too.
    const ROW: &str = "claude-gate Cellix";
    let (dir, mut app) = project();
    start(
        dir.path(),
        &mut app,
        ("claude-gate", None, "gate"),
        ("✳ Cellix terminal restart handover", "gate-ready"),
    );
    settle(&mut app);
    app.run(Command::ListAgents);
    let row = row_at(&app, ROW);
    press(&mut app, MouseKind::Right, row);
    let text = screen(&app).text();
    for item in ["Open", "Send to Background", "Rename…", "Stop…"] {
        assert!(text.contains(item), "{item}: {text}");
    }
    // Open in Tab is for one with no tab, and isn't there for one that has one.
    assert!(
        !text.contains("Open in Tab"),
        "it has a tab already: {text}"
    );
    // The row its menu is for stays lit while the menu is open, as under the pointer.
    let lit = |app: &App, y: u16| {
        let band = app.theme().row_hover;
        super::strip_tests::picture(&screen(app), y)[9].contains(&band)
    };
    assert!(lit(&app, row.1), "the row its menu is for is lit");
    let item = row_at(&app, "Send to Background");
    press(&mut app, MouseKind::Left, item);
    settle(&mut app);
    let index = (app.dock.sessions.iter())
        .position(|s| s.called() == Some("claude-gate"))
        .expect("it runs on");
    assert!(!app.dock.sessions[index].tabbed, "its tab went");
    let text = screen(&app).text();
    assert!(
        text.contains("claude-gate runs on; it's in Agents"),
        "it says where it went: {text}"
    );
    assert!(at(&app, ROW).is_some(), "its row stays: {text}");
    // Its row opens it over the pane, with no tab: peek. The × puts it back, running.
    let row = row_at(&app, ROW);
    press(&mut app, MouseKind::Left, row);
    settle(&mut app);
    assert_eq!(
        app.peek.as_deref(),
        Some("claude-gate"),
        "{}",
        screen(&app).text()
    );
    assert!(shows(&app, "gate-ready"), "{}", screen(&app).text());
    let card = app.peek_card().expect("peek's card");
    let close = app.peek_buttons(card).1;
    press(&mut app, MouseKind::Left, (close, card.y));
    settle(&mut app);
    let back = |app: &App| {
        let session = &app.dock.sessions[index];
        app.peek.is_none() && !session.tabbed && !session.exited
    };
    assert!(back(&app), "back where it was, running with no tab");
    // Open in Tab, from its row, gives it a tab; Send to Background on that tab's own menu
    // takes it away again, and its row still opens it (the person's "sending them to
    // background again").
    let row = row_at(&app, ROW);
    press(&mut app, MouseKind::Right, row);
    let text = screen(&app).text();
    assert!(
        !text.contains("Send to Background"),
        "it has no tab to take away: {text}"
    );
    let item = row_at(&app, "Open in Tab");
    press(&mut app, MouseKind::Left, item);
    settle(&mut app);
    assert!(app.dock.sessions[index].tabbed, "a tab of its own");
    let area = app.dock_area().expect("the pane");
    let tabs = screen(&app).row_text(area.y);
    let on_tab = (tabs.find("Cellix term")).unwrap_or_else(|| panic!("its tab: {tabs}"));
    let on_tab = tabs[..on_tab].chars().count() as u16;
    press(&mut app, MouseKind::Right, (on_tab + 1, area.y));
    let item = row_at(&app, "Send to Background");
    press(&mut app, MouseKind::Left, item);
    settle(&mut app);
    assert!(back(&app), "sent to the background again");
    // With no tab left the list shows; closed, the pane doesn't show the one sent away.
    assert!(app.dock.showing(Front::Agents), "the list in its place");
    app.run(Command::ListAgents);
    assert_ne!(
        app.dock.active,
        Some(index),
        "its screen came back with no tab"
    );
    app.run(Command::ListAgents);
    assert!(!shows(&app, "gate-ready"), "not shown before the press");
    let row = row_at(&app, ROW);
    press(&mut app, MouseKind::Left, row);
    settle(&mut app);
    assert_eq!(
        app.peek.as_deref(),
        Some("claude-gate"),
        "its row opens it still: {}",
        screen(&app).text()
    );
    assert!(
        shows(&app, "gate-ready"),
        "its row opens it still: {}",
        screen(&app).text()
    );
}

/// Sets the job the session at `index` runs in, as joining its host does, and what it is
/// among the agents here.
fn as_job(app: &mut App, index: usize, job: &str, edit: impl FnOnce(&mut crate::hold::Member)) {
    let session = &mut app.dock.sessions[index];
    session.kept_for_test = Some(job.to_string());
    edit(session.member.as_mut().expect("a member"));
}

fn parent_name(app: &App, index: usize) -> Option<String> {
    let parent = crate::team_core::parent_index(&app.dock.sessions, index)?;
    app.dock.sessions[parent].called().map(str::to_string)
}

/// A lead that starts another conversation in the same job, with /clear, keeps its helpers:
/// while its job runs, the job is what they stand under, whatever it holds (#199).
#[test]
#[cfg(unix)]
fn a_lead_that_clears_its_conversation_keeps_its_helpers() {
    let (dir, mut app) = project();
    let lead = start(
        dir.path(),
        &mut app,
        ("claude-1", None, "first"),
        ("✳ Lead", "lead-ready"),
    );
    let helper = start(
        dir.path(),
        &mut app,
        ("claude-gate", Some("claude-1"), "gate"),
        ("✳ Gate", "gate-ready"),
    );
    as_job(&mut app, lead, "1-1", |_| {});
    as_job(&mut app, helper, "2-2", |m| {
        m.parent_key = Some("1-1".into())
    });
    assert_eq!(parent_name(&app, helper).as_deref(), Some("claude-1"));
    // /clear: its hooks say another conversation, in the same job.
    app.dock.sessions[lead].agent_session = Some("second".into());
    app.serve(said("second".into(), AgentState::Working));
    settle(&mut app);
    assert_eq!(parent_name(&app, helper).as_deref(), Some("claude-1"));
    assert!(
        !app.dock.sessions[helper].tabbed,
        "still its helper, with no tab of its own"
    );
}

/// An agent that takes the name of a lead that has gone doesn't take its helpers: they were
/// started by that lead's job, which it isn't (#199).
#[test]
#[cfg(unix)]
fn a_stranger_taking_a_gone_leads_name_gets_none_of_its_helpers() {
    let (dir, mut app) = project();
    let helper = start(
        dir.path(),
        &mut app,
        ("claude-gate", Some("claude-2"), "gate"),
        ("✳ Gate", "gate-ready"),
    );
    let stranger = start(
        dir.path(),
        &mut app,
        ("claude-2", None, "other"),
        ("✳ Other", "other-ready"),
    );
    as_job(&mut app, helper, "2-2", |m| {
        m.parent_key = Some("1-1".into())
    });
    as_job(&mut app, stranger, "3-3", |_| {});
    settle(&mut app);
    assert_eq!(parent_name(&app, helper), None);
    assert!(app.dock.sessions[helper].tabbed, "on its own, with a tab");
}

/// A lead brought back, in a job of its own and under another name, has its helpers back:
/// it remembers the job it was. Where two were resumed from it, they stand under the one
/// resumed first, always that one (#199).
#[test]
#[cfg(unix)]
fn a_lead_resumed_under_a_new_name_has_its_own_helpers_back() {
    let (dir, mut app) = project();
    let helper = start(
        dir.path(),
        &mut app,
        ("claude-gate", Some("claude-2"), "gate"),
        ("✳ Gate", "gate-ready"),
    );
    let first = start(
        dir.path(),
        &mut app,
        ("claude-7", None, "lead"),
        ("✳ Lead", "lead-ready"),
    );
    let second = start(
        dir.path(),
        &mut app,
        ("claude-8", None, "lead2"),
        ("✳ Lead again", "again-ready"),
    );
    as_job(&mut app, helper, "2-2", |m| {
        m.parent_key = Some("1-1".into())
    });
    as_job(&mut app, first, "4-4", |m| m.formerly = vec!["1-1".into()]);
    as_job(&mut app, second, "5-5", |m| m.formerly = vec!["1-1".into()]);
    settle(&mut app);
    for _ in 0..3 {
        assert_eq!(parent_name(&app, helper).as_deref(), Some("claude-7"));
    }
    let list = app.team.team_list(&app.dock.sessions);
    let gate = list
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["name"] == "claude-gate");
    assert_eq!(
        gate.map(|a| a["parent"].clone()),
        Some("claude-7".into()),
        "{list}"
    );
    // #137's rule finds it the same way: its starter stands, so it isn't said to be out of
    // reach. (Its tab, given while it had no key to be found by, stays: it's given once.)
    assert!(
        !app.dock.sessions[helper].parent_unreached,
        "its starter was found"
    );
}

/// A helper whose starter was resumed, and that one then closed by the person, ends with
/// it as with the starter itself: the record of an agent gone is found by the job it was
/// resumed from too (#199, with #137's rule).
#[test]
#[cfg(unix)]
fn a_helper_ends_with_its_starter_resumed_then_closed() {
    let (dir, mut app) = project();
    let helper = start(
        dir.path(),
        &mut app,
        ("claude-gate", Some("claude-2"), "gate"),
        ("✳ Gate", "gate-ready"),
    );
    as_job(&mut app, helper, "2-2", |m| {
        m.parent_key = Some("1-1".into());
        m.outlive = false;
    });
    settle(&mut app);
    assert!(
        !app.dock.sessions[helper].exited,
        "its starter's end isn't proven yet"
    );
    let resumed = crate::hold::Member {
        name: "claude-7".into(),
        kind: "claude".into(),
        parent: None,
        outlive: false,
        away: None,
        role: None,
        parent_key: None,
        formerly: vec!["1-1".into()],
        under: None,
        lead: Default::default(),
    };
    let gone = crate::dock::Gone {
        member: resumed,
        lines: Vec::new(),
        transcript: None,
        exited: false,
        ended: true,
        key: Some("4-4".into()),
    };
    app.team.gone.insert("claude-7".into(), gone);
    let deadline = Instant::now() + Duration::from_secs(10);
    while !app.dock.sessions[helper].exited {
        assert!(
            Instant::now() < deadline,
            "it didn't end with its starter resumed"
        );
        settle(&mut app);
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// A helper from an older job, which names its starter only by name, stands under an agent
/// of that name only if that one started first; otherwise it's on its own, and its row
/// still opens it (#199).
#[test]
#[cfg(unix)]
fn a_helper_from_an_older_job_still_opens() {
    let (dir, mut app) = project();
    let helper = start(
        dir.path(),
        &mut app,
        ("claude-gate", Some("claude-2"), "gate"),
        ("✳ Cellix terminal restart handover", "gate-ready"),
    );
    std::thread::sleep(Duration::from_millis(20));
    start(
        dir.path(),
        &mut app,
        ("claude-2", None, "other"),
        ("✳ Other", "other-ready"),
    );
    settle(&mut app);
    assert_eq!(
        parent_name(&app, helper),
        None,
        "the later claude-2 isn't its starter"
    );
    app.send_to_background(helper);
    app.dock.show_list();
    settle(&mut app);
    assert!(!shows(&app, "gate-ready"), "not shown before the press");
    // Its row, by its name and the title after it: the line saying it runs on names it too.
    let row = row_at(&app, "claude-gate Cellix");
    press(&mut app, MouseKind::Left, row);
    settle(&mut app);
    let text = screen(&app).text();
    assert_eq!(app.peek.as_deref(), Some("claude-gate"), "{text}");
    assert!(shows(&app, "gate-ready"), "{text}");
}

/// A row that needs the person opens on what it asks, though its screen had been scrolled
/// back through what it said before (#199).
#[test]
#[cfg(unix)]
fn a_row_that_needs_you_opens_on_its_question() {
    let (dir, mut app) = project();
    // Lines enough to scroll back through, then the question at the foot.
    let fake = dir.path().join("fake-asks");
    let script = "#!/bin/sh\nprintf '\\033]0;\u{2733} Cellix terminal restart handover\\007'\n\
                  i=0; while [ $i -lt 200 ]; do echo line $i; i=$((i+1)); done\n\
                  printf 'gate-ready\\nAllow Bash: rm -rf target? (y/n)'\nexec sleep 30\n";
    crate::test_program::write_program(&fake, script).unwrap();
    app.agent_program = Some(fake.display().to_string());
    app.open_agent("claude");
    let index = app.dock.sessions.len() - 1;
    let deadline = Instant::now() + Duration::from_secs(30);
    while !app.dock.sessions[index]
        .lines()
        .iter()
        .any(|l| l.contains("rm -rf target"))
    {
        assert!(Instant::now() < deadline, "the stand-in never asked");
        app.poll();
        std::thread::sleep(Duration::from_millis(20));
    }
    let tab = &mut app.dock.sessions[index];
    tab.member = Some(crate::hold::Member {
        name: "claude-gate".into(),
        kind: "claude".into(),
        ..Default::default()
    });
    tab.agent_session = Some("gate".into());
    tab.scroll_lines(-150);
    app.serve(said("gate".into(), AgentState::NeedsYou));
    app.dock.show_list();
    settle(&mut app);
    assert!(
        !shows(&app, "Allow Bash: rm -rf target?"),
        "not shown before the press"
    );
    let row = row_at(&app, "claude-gate");
    press(&mut app, MouseKind::Left, row);
    settle(&mut app);
    assert!(
        shows(&app, "Allow Bash: rm -rf target?"),
        "{}",
        screen(&app).text()
    );
}

/// A lead's place taken by another agent (to-do #250): three helpers whose records name a lead
/// that has ended, by its name alone as before 0.40, each under a host of its own. Nothing puts
/// them under another by itself, a later agent of the ended one's name included. The person's
/// Put All from one helper's menu shows all three under claude-1, and it's kept beside each
/// host, so the next Cellix shows them there too. It's for showing only: what started them
/// stays as recorded, `cellix agent ls` says the same, and claude-1 closed ends none of them.
#[test]
#[cfg(unix)]
fn put_under_shows_an_ended_leads_helpers_under_another_and_only_shows_them() {
    use super::tests::{current_host, killed};
    let (dir, mut app) = project();
    let job = |name: &str, parent: Option<&str>| crate::hold::Job {
        name: name.to_string(),
        argv: vec!["agent".to_string()],
        env: Vec::new(),
        folder: dir.path().to_path_buf(),
        size: (80, 24),
        pixels: (0, 0),
        member: Some(crate::hold::Member {
            name: name.to_string(),
            kind: "command".to_string(),
            parent: parent.map(str::to_string),
            outlive: false,
            away: None,
            role: None,
            parent_key: None,
            formerly: Vec::new(),
            under: None,
            lead: Default::default(),
        }),
    };
    const HELPERS: [&str; 3] = ["gate", "ports", "desk"];
    let lead = current_host(dir.path(), "1-1", &job("claude-1", None), None);
    let helpers: Vec<_> = (HELPERS.iter().zip(["2-2", "3-3", "4-4"]))
        .map(|(name, host)| current_host(dir.path(), host, &job(name, Some("claude-2")), None))
        .collect();
    // Named as the ended one was, and started after its helpers.
    let _later = current_host(dir.path(), "9-9", &job("claude-2", None), None);
    app.rejoin_sessions();
    settle(&mut app);
    let of = |app: &App, name: &str| {
        (app.dock.sessions.iter())
            .position(|s| s.called() == Some(name))
            .unwrap_or_else(|| panic!("{name} runs here"))
    };
    let shown = |app: &App, name: &str| {
        crate::team_core::shown_under(&app.dock.sessions, of(app, name))
            .and_then(|i| app.dock.sessions[i].called().map(str::to_string))
    };
    let said = |app: &App| app.team.team_list(&app.dock.sessions);
    let parents = |app: &App| {
        let list = said(app);
        let list = list.as_array().expect("a list").clone();
        (list.iter())
            .map(|a| (a["name"].clone(), a["parent"].clone()))
            .collect::<Vec<_>>()
    };
    let before = parents(&app);
    for name in HELPERS {
        assert_eq!(shown(&app, name), None, "{name} stands on its own");
    }

    // From one helper's row, all three.
    app.run(Command::ListAgents);
    let row = row_at(&app, "gate helper");
    press(&mut app, MouseKind::Right, row);
    let item = row_at(&app, "Put All 3 from claude-2 Under");
    press(&mut app, MouseKind::Left, item);
    let menu = screen(&app).text();
    let (_, y) = item;
    // Its list starts on its own row, to whichever side has the room.
    let lead_item = (y..y + 4)
        .find_map(|at_y| {
            let row = screen(&app).row_text(at_y);
            let at = row.find("claude-1")?;
            Some((row[..at].chars().count() as u16, at_y))
        })
        .unwrap_or_else(|| panic!("the agents running here: {menu}"));
    press(&mut app, MouseKind::Left, lead_item);
    settle(&mut app);
    for name in HELPERS {
        assert_eq!(shown(&app, name).as_deref(), Some("claude-1"), "{name}");
        assert_eq!(parent_name(&app, of(&app, name)), None, "{name}'s record");
        let row = (app.agent_rows().into_iter())
            .find(|r| r.name == name)
            .expect("its row");
        assert_eq!(row.parent.as_deref(), Some("member:claude-1"), "{name}");
    }
    assert_eq!(parents(&app), before, "what `agent ls` says is as it was");

    // The next Cellix, from what's kept beside each host.
    let mut next = App::new(dir.path().to_path_buf(), (131, 30));
    next.rejoin_sessions();
    settle(&mut next);
    for name in HELPERS {
        assert_eq!(shown(&next, name).as_deref(), Some("claude-1"), "{name}");
    }
    // Taken out in that window, one is on its own again there and in this one.
    let gate = of(&next, "gate");
    next.put_under(&[gate], None);
    assert_eq!(shown(&next, "gate"), None);
    crate::team_core::reread_roles(&mut app.dock.sessions);
    assert_eq!(shown(&app, "gate"), None, "this window follows");
    assert_eq!(shown(&app, "ports").as_deref(), Some("claude-1"));

    // claude-1 closed: it ends, and none of those shown under it.
    let index = of(&app, "claude-1");
    app.dock.close(index);
    for _ in 0..40 {
        app.poll();
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(killed(&lead), "claude-1 was closed");
    for (heard, name) in helpers.iter().zip(HELPERS) {
        assert!(
            !killed(heard),
            "{name} ended with one it was only shown under"
        );
        assert_eq!(shown(&app, name), None, "{name} is on its own again");
    }
    let _ = fs::remove_dir_all(crate::hold::folder_of(dir.path()));
}

/// Put Under never makes a ring: an agent isn't offered under one that stands under it, and
/// where two windows kept both ways round, each stands where its record says (to-do #250).
#[test]
#[cfg(unix)]
fn put_under_never_puts_an_agent_under_one_of_its_own() {
    use crate::team_core::{reaches, shown_under};
    let (dir, mut app) = project();
    let one = start(
        dir.path(),
        &mut app,
        ("claude-1", None, "one"),
        ("✳ One", "one-ready"),
    );
    let two = start(
        dir.path(),
        &mut app,
        ("claude-2", None, "two"),
        ("✳ Two", "two-ready"),
    );
    as_job(&mut app, one, "1-1", |_| {});
    as_job(&mut app, two, "2-2", |_| {});
    app.put_under(&[two], Some(one));
    assert_eq!(shown_under(&app.dock.sessions, two), Some(one));
    assert!(reaches(&app.dock.sessions, two, one));
    app.put_under(&[one], Some(two));
    assert_eq!(
        shown_under(&app.dock.sessions, one),
        None,
        "not under its own"
    );
    // Both kept, as from two windows at once.
    as_job(&mut app, one, "1-1", |m| m.under = Some("2-2".into()));
    assert_eq!(shown_under(&app.dock.sessions, one), None);
    assert_eq!(shown_under(&app.dock.sessions, two), None);
    assert_eq!(
        crate::agents::ordered(&app.agent_rows()).len(),
        2,
        "both listed"
    );
    // The one it's put under resumed, in a job of its own: it follows.
    as_job(&mut app, one, "7-7", |m| {
        m.under = None;
        m.formerly = vec!["1-1".into()];
    });
    assert_eq!(shown_under(&app.dock.sessions, two), Some(one));
}

/// A menu moves the agents it named as it opened, or none: with one of them moved, or ended,
/// while it stood open, its Take All or Put All took along or left out agents by what the
/// group had become (codex-review on #250).
#[test]
#[cfg(unix)]
fn put_under_moves_the_agents_its_menu_named_or_none() {
    use crate::team_core::shown_under;
    let (dir, mut app) = project();
    let mut at = Vec::new();
    for (i, name) in ["lead-a", "lead-b", "gate", "ports", "desk"]
        .iter()
        .enumerate()
    {
        let index = start(
            dir.path(),
            &mut app,
            (name, None, name),
            ("✳ Tab", "up-ready"),
        );
        as_job(&mut app, index, &format!("{i}-{i}"), |m| {
            if i > 1 {
                m.parent = Some("gone".into());
                m.parent_key = Some("9-9".into());
            }
        });
        at.push(index);
    }
    let (a, b, helpers) = (at[0], at[1], [at[2], at[3], at[4]]);
    let action = |app: &App, index: usize, label: &str, inside: Option<&str>| {
        let items = app.put_under_items(index);
        let item =
            (items.iter().find(|i| i.label == label)).unwrap_or_else(|| panic!("no {label:?}"));
        let item = inside.map_or(item, |name| {
            (item.sub.iter().find(|i| i.label == name)).expect("the lead")
        });
        item.action.clone().expect("what it does")
    };
    let under = |app: &App| helpers.map(|i| shown_under(&app.dock.sessions, i));

    // All three, from the ended one's line; one is put elsewhere while the menu is open.
    let all = action(
        &app,
        helpers[0],
        "Put All 3 from gone Under",
        Some("lead-a"),
    );
    app.put_under(&[helpers[1]], Some(b));
    app.menu_action(all.clone());
    assert_eq!(under(&app), [None, Some(b), None], "none is moved");
    assert!(
        app.message
            .borrow()
            .contains("changed since the menu opened")
    );
    app.put_under(&[helpers[1]], None);
    app.menu_action(all);
    assert_eq!(under(&app), [Some(a); 3], "the same three again");

    // Take All, with one of them moved to another meanwhile: it and the rest stay.
    let all = action(&app, helpers[0], "Take All 3 Out from Under lead-a", None);
    let one = action(&app, helpers[0], "Take Out from Under lead-a", None);
    app.put_under(&[helpers[0]], Some(b));
    for old in [all, one] {
        app.say("");
        app.menu_action(old);
        assert_eq!(under(&app), [Some(b), Some(a), Some(a)]);
        assert!(
            app.message
                .borrow()
                .contains("changed since the menu opened")
        );
    }
    let all = action(&app, helpers[1], "Take All 2 Out from Under lead-a", None);
    app.menu_action(all);
    assert_eq!(under(&app), [Some(b), None, None]);
}

/// Leads with helpers under them, started here: each lead and helper by name, its lead's name
/// and its job. Gives their places among the tabs.
#[cfg(unix)]
fn families(dir: &Path, app: &mut App, agents: &[(&str, Option<&str>, &str)]) -> Vec<usize> {
    let mut places = Vec::new();
    for (name, lead, job) in agents {
        let ready = format!("{name}-ready");
        // Idle by its title, as Claude Code's says it: what it does comes from its hooks.
        let title = format!("✳ {name}");
        let index = start(dir, app, (name, *lead, name), (&title, &ready));
        let key = lead.and_then(|lead| {
            let (_, _, job) = agents.iter().find(|(name, ..)| *name == lead)?;
            Some((*job).to_string())
        });
        as_job(app, index, job, |m| m.parent_key = key);
        places.push(index);
    }
    crate::team_core::colour_leads(&mut app.dock.sessions);
    places
}

#[cfg(unix)]
fn row_of(app: &App, name: &str) -> crate::agents::Row {
    let mut rows = app.agent_rows().into_iter();
    rows.find(|r| r.name == name)
        .unwrap_or_else(|| panic!("{name}'s row"))
}

/// A lead has a colour of its own from its first helper on, which its helpers' lines and tabs
/// wear at any depth: the next lead takes another, a third the first's again, and none moves
/// as others come and go (#250).
#[test]
#[cfg(unix)]
fn a_lead_keeps_its_colour_as_others_come_and_go() {
    use crate::team_core::{colour_leads, lead_over};
    let (dir, mut app) = project();
    let at = families(
        dir.path(),
        &mut app,
        &[
            ("one", None, "1-1"),
            ("one-a", Some("one"), "1-2"),
            ("one-a-i", Some("one-a"), "1-3"),
            ("alone", None, "4-4"),
            ("two", None, "2-1"),
            ("two-a", Some("two"), "2-2"),
        ],
    );
    let own = |app: &App, name: &str| row_of(app, name).family;
    assert_eq!(own(&app, "one").leads, Some(0));
    assert_eq!(own(&app, "two").leads, Some(1));
    assert_eq!(own(&app, "alone"), crate::agents::Family::default());
    // A helper with one of its own wears the top lead's, and has none itself.
    assert_eq!(own(&app, "one-a").hangs, Some(0));
    assert_eq!(own(&app, "one-a").leads, None);
    assert_eq!(own(&app, "one-a").folded, None, "only the top one folds");
    assert_eq!(own(&app, "one-a-i").hangs, Some(0));
    assert_eq!(lead_over(&app.dock.sessions, at[2]), Some(0));
    assert_eq!(lead_over(&app.dock.sessions, at[0]), None);

    // The first lead's helpers end: the second keeps its own, and so does the first.
    for index in [at[1], at[2]] {
        app.dock.sessions[index].exited = true;
    }
    assert!(!colour_leads(&mut app.dock.sessions), "nothing given again");
    assert_eq!(own(&app, "two").leads, Some(1));
    let kept = |app: &App, i: usize| app.dock.sessions[i].member.as_ref().unwrap().lead.colour;
    assert_eq!(kept(&app, at[0]), Some(0));
    // Another becomes a lead: the colour no lead shown here wears.
    app.put_under(&[at[4]], Some(at[3]));
    colour_leads(&mut app.dock.sessions);
    assert_eq!(own(&app, "alone").leads, Some(0));
    assert_eq!(
        lead_over(&app.dock.sessions, at[5]),
        Some(0),
        "by the top one"
    );
    assert_eq!(
        kept(&app, at[4]),
        Some(1),
        "two's own is kept for when it leads again"
    );
}

/// A press on the chevron after a lead's name folds its helpers away and never opens it; its
/// row then says how many there are and the most urgent of what they say, and a press shows
/// them again (#250).
#[test]
#[cfg(unix)]
fn a_folded_lead_says_how_many_and_the_most_urgent() {
    let (dir, mut app) = project();
    families(
        dir.path(),
        &mut app,
        &[
            ("lead", None, "1-1"),
            ("gate", Some("lead"), "1-2"),
            ("ports", Some("gate"), "1-3"),
        ],
    );
    // Each by its name, as its hooks say it.
    for (name, state) in [
        ("lead", AgentState::Working),
        ("ports", AgentState::NeedsYou),
    ] {
        let Request::Agent(event) = said(name.into(), state) else {
            unreachable!()
        };
        app.serve(Request::Agent(AgentEvent {
            name: name.into(),
            ..event
        }));
    }
    settle(&mut app);
    app.run(Command::ListAgents);
    let listed = |app: &App| {
        let rows = app.agent_rows();
        let order = crate::agents::ordered(&rows);
        order
            .iter()
            .map(|(r, _)| r.name.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(listed(&app), ["lead", "gate", "ports"]);
    let chevron = |app: &App| {
        screen(app);
        let folds = app.agents.folds.borrow();
        assert_eq!(folds.len(), 1, "the top lead's alone: {folds:?}");
        (folds[0].0.x + 1, folds[0].0.y)
    };
    let front = app.dock.active;
    let on = chevron(&app);
    press(&mut app, MouseKind::Left, on);
    assert_eq!(listed(&app), ["lead"]);
    assert_eq!(app.dock.active, front, "nothing was opened");
    let rows = app.agent_rows();
    let shown = crate::agents::as_shown(&row_of(&app, "lead"), &rows);
    assert_eq!(shown.urgency, crate::agents::Urgency::NeedsYou);
    let (_, y) = chevron(&app);
    let said = screen(&app).row_text(y);
    assert!(said.contains("▸ 2"), "how many: {said:?}");
    assert!(
        said.contains(crate::above::approval_word()),
        "what's asked: {said:?}"
    );

    let on = chevron(&app);
    press(&mut app, MouseKind::Left, on);
    assert_eq!(listed(&app), ["lead", "gate", "ports"]);
}

/// Helpers whose starter isn't here stand together under a quiet line that says whose they
/// were, which is no agent: it isn't counted, and a press on it offers whom to put them under
/// (#250).
#[test]
#[cfg(unix)]
fn an_ended_leads_helpers_stand_under_a_line_that_offers_put_under() {
    let (dir, mut app) = project();
    let at = families(
        dir.path(),
        &mut app,
        &[
            ("claude-1", None, "1-1"),
            ("gate", None, "2-2"),
            ("ports", None, "3-3"),
        ],
    );
    for index in [at[1], at[2]] {
        let member = app.dock.sessions[index].member.as_mut().unwrap();
        member.parent = Some("claude-2".into());
        member.parent_key = Some("9-9".into());
    }
    settle(&mut app);
    let rows = app.agent_rows();
    let lines: Vec<_> = rows.iter().filter(|r| r.family.heading).collect();
    assert_eq!(lines.len(), 1, "one for both");
    assert!(lines[0].name.contains("claude-2"), "{}", lines[0].name);
    for name in ["gate", "ports"] {
        let row = row_of(&app, name);
        assert_eq!(row.parent.as_ref(), Some(&lines[0].session));
        assert_eq!(row.family.hangs, None, "in no lead's colour");
        assert!(crate::agents::on_its_own(&row, &rows), "{name} is counted");
    }
    assert!(
        !crate::agents::on_its_own(lines[0], &rows),
        "the line isn't"
    );
    app.run(Command::ListAgents);
    let line = row_at(&app, "Started by claude-2");
    press(&mut app, MouseKind::Left, line);
    // The menu's own row for claude-1, which the list and the Explorer name too.
    let lead = {
        let super::Overlay::Menu(menu) = &app.view.overlay else {
            panic!("the line drops its menu:\n{}", screen(&app).text());
        };
        let labels = menu.labels();
        let item = labels.iter().position(|label| label == "claude-1");
        let item = item.unwrap_or_else(|| panic!("claude-1 isn't offered: {labels:?}"));
        let (area, x) = (menu.area(), menu.area().x + 2);
        let y = (area.y..area.bottom()).find(|y| menu.row_at(x, f32::from(*y) + 0.5) == Some(item));
        (x, y.expect("its row in the menu"))
    };
    press(&mut app, MouseKind::Left, lead);
    settle(&mut app);
    assert_eq!(
        row_of(&app, "gate").family.hangs,
        row_of(&app, "claude-1").family.leads
    );
    assert!(
        !app.agent_rows().iter().any(|r| r.family.heading),
        "the line is gone"
    );
}

/// A lead's colour and whether it's folded are there again in the next Cellix, read back as
/// it picks up what still runs: not given anew, which would have been the first colour, since
/// the lead that wore it has ended by then (#250, claude-1's third note on board A).
#[test]
#[cfg(unix)]
fn a_leads_colour_and_fold_are_there_in_the_next_cellix() {
    use super::tests::current_host;
    let (dir, mut app) = project();
    let job = |name: &str, parent: Option<(&str, &str)>| crate::hold::Job {
        name: name.to_string(),
        argv: vec!["agent".to_string()],
        env: Vec::new(),
        folder: dir.path().to_path_buf(),
        size: (80, 24),
        pixels: (0, 0),
        member: Some(crate::hold::Member {
            name: name.to_string(),
            kind: "command".to_string(),
            parent: parent.map(|(name, _)| name.to_string()),
            parent_key: parent.map(|(_, key)| key.to_string()),
            ..Default::default()
        }),
    };
    let _hosts = [
        current_host(dir.path(), "1-1", &job("one", None), None),
        current_host(dir.path(), "1-2", &job("one-a", Some(("one", "1-1"))), None),
        current_host(dir.path(), "2-1", &job("two", None), None),
        current_host(dir.path(), "2-2", &job("two-a", Some(("two", "2-1"))), None),
    ];
    app.rejoin_sessions();
    settle(&mut app);
    crate::team_core::colour_leads(&mut app.dock.sessions);
    assert_eq!(row_of(&app, "one").family.leads, Some(0));
    let two = row_of(&app, "two");
    assert_eq!(two.family.leads, Some(1));
    app.fold_agent(&two.session);
    assert_eq!(row_of(&app, "two").family.folded, Some(true));
    drop(app);

    // The first lead and its helper end while no Cellix runs.
    let folder = crate::hold::folder_of(dir.path());
    for entry in std::fs::read_dir(&folder).unwrap().flatten() {
        if entry.file_name().to_string_lossy().starts_with("1-") {
            std::fs::remove_file(entry.path()).unwrap();
        }
    }
    let mut next = App::new(dir.path().to_path_buf(), (100, 30));
    next.restore_state();
    next.rejoin_sessions();
    settle(&mut next);
    crate::team_core::colour_leads(&mut next.dock.sessions);
    let two = row_of(&next, "two").family;
    assert_eq!((two.leads, two.folded), (Some(1), Some(true)));
    assert_eq!(row_of(&next, "two-a").family.hangs, Some(1));
    let _ = std::fs::remove_dir_all(folder);
}
