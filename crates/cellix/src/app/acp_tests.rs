//! An agent that speaks the Agent Client Protocol, hosted in a side-pane tab Cellix draws:
//! added by its command line as any of the person's agents is, driven through the app against
//! a stand-in agent speaking real JSON-RPC over its standard input and output
//! (`tests/fixtures/fake_acp.py`), and read off the grid.

use std::fs;
use std::path::Path;
use std::time::{Duration, Instant};

use cellix_input::{Event, Key, KeyEvent, Mods, MouseEvent, MouseKind};
use cellix_render::Grid;
use tempfile::TempDir;

use super::App;
use crate::dock::TabMark;

/// The stand-in agent's command line.
fn fake_command() -> String {
    let script = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/fake_acp.py");
    format!("python3 -I {script}")
}

/// A project with notes for the agent to read, a git repository so its turns take
/// checkpoints, and the stand-in added as the person's own agent that speaks ACP.
fn project() -> (TempDir, App) {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("notes.txt"), "remember the milk\n").unwrap();
    let git = |args: &[&str]| {
        std::process::Command::new("git")
            .args(args)
            .current_dir(dir.path())
            .output()
            .unwrap()
    };
    git(&["init", "-q"]);
    git(&["-c", "user.email=t@t", "-c", "user.name=t", "add", "."]);
    git(&[
        "-c",
        "user.email=t@t",
        "-c",
        "user.name=t",
        "commit",
        "-qm",
        "start",
    ]);
    let mut app = App::new(dir.path().to_path_buf(), (131, 34));
    app.settings.agents = vec![crate::settings::CustomAgent {
        name: "Fake ACP".to_string(),
        command: fake_command(),
        like: crate::agents::ACP.1.to_string(),
    }];
    let path = std::env::var_os("PATH").unwrap_or_default();
    let added = app.settings.agents.clone();
    app.agents.look_for_agents(&added, &[], &path);
    (dir, app)
}

fn screen(app: &App) -> Grid {
    let mut grid = Grid::new(app.size().0, app.size().1, app.background());
    app.draw(&mut grid);
    grid
}

fn key(app: &mut App, key: Key) {
    app.handle(Event::Key(KeyEvent::plain(key)));
}

fn type_in(app: &mut App, text: &str) {
    for c in text.chars() {
        key(app, Key::Char(c));
    }
}

fn press(app: &mut App, x: u16, y: u16) {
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

/// Polls until the screen shows `words`, or fails saying what it showed.
fn until_shown(app: &mut App, words: &str) -> Grid {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        app.poll();
        let grid = screen(app);
        if grid.text().contains(words) {
            return grid;
        }
        assert!(
            Instant::now() < deadline,
            "never showed {words:?}:\n{}",
            grid.text()
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Where `label` stands as a whole word on the screen, its last showing, as (x, y).
fn place_of(grid: &Grid, label: &str) -> (u16, u16) {
    for y in (0..grid.height()).rev() {
        let row = grid.row_text(y);
        let mut from = 0;
        let mut found = None;
        while let Some(at) = row[from..].find(label) {
            let start = from + at;
            let before = row[..start].chars().last();
            let after = row[start + label.len()..].chars().next();
            let alone = before.is_none_or(|c| !c.is_alphanumeric())
                && after.is_none_or(|c| !c.is_alphanumeric());
            if alone {
                found = Some(start);
            }
            from = start + label.len();
        }
        if let Some(start) = found {
            let x = row[..start].chars().count() as u16;
            return (x + 1, y);
        }
    }
    panic!("no {label:?} on screen:\n{}", grid.text());
}

/// Starts the stand-in from the + menu's action, as a press on its row does, and waits for it
/// to be ready.
fn start(app: &mut App) -> usize {
    app.open_agent(&fake_command());
    let index = app.dock.sessions.len() - 1;
    assert!(
        app.dock.sessions[index].acp.is_some(),
        "a conversation tab, not a terminal"
    );
    until_shown(app, "Enter to send");
    index
}

fn send(app: &mut App, text: &str) {
    type_in(app, text);
    key(app, Key::Enter);
}

fn task_log(root: &Path) -> String {
    fs::read_to_string(root.join(".cellix/tasks.jsonl")).unwrap_or_default()
}

#[test]
#[cfg(unix)]
fn an_acp_agent_added_by_its_command_line_opens_as_a_conversation_tab_and_streams_a_turn() {
    let (dir, mut app) = project();
    let index = start(&mut app);
    let grid = screen(&app);
    assert_eq!(app.dock.sessions[index].name, "Fake ACP");
    // Its tab, under the name it was added by, and the box to write in, which has the keys.
    let tabs = grid.row_text(app.dock_area().unwrap().y);
    assert!(tabs.contains("Fake ACP"), "{tabs}");
    assert!(grid.text().contains("Message Fake ACP"), "{}", grid.text());
    send(&mut app, "What do the notes say?");
    let grid = until_shown(&mut app, "Done.");
    let text = grid.text();
    // What was asked, the reply's chunks joined, the tool call ticked with what it read
    // through Cellix, and the plan.
    assert!(text.contains("▎ What do the notes say?"), "{text}");
    assert!(text.contains("Looking at it."), "{text}");
    assert!(text.contains("✓ Read notes.txt"), "{text}");
    assert!(text.contains("first line: remember the milk"), "{text}");
    assert!(text.contains("PLAN"), "{text}");
    assert!(text.contains("✓ Read the notes"), "{text}");
    // The turn is logged under the agent's name with its checkpoint, as a hook logs one.
    let log = task_log(dir.path());
    assert!(log.contains("\"agent\":\"Fake ACP\""), "{log}");
    assert!(log.contains("What do the notes say?"), "{log}");
    assert!(
        log.contains("\"commit\":\""),
        "the turn took a checkpoint: {log}"
    );
    // It finished: the Agents list's news says so.
    let news = app
        .agents
        .running
        .iter()
        .find(|a| a.agent == "Fake ACP")
        .unwrap();
    assert_eq!(news.detail, "Finished");
}

#[test]
#[cfg(unix)]
fn a_stacked_permission_card_leaves_the_stop_button_clear() {
    let (_dir, mut app) = project();
    app.view.direct_desktop = true;
    app.set_measure(std::rc::Rc::new(
        cellix_render::FontMeasure::new(18, 56).with_type_row(40),
    ));
    app.handle(Event::Resize(106, 21));
    app.dock.under = true;
    start(&mut app);
    send(&mut app, "please edit the notes");
    let grid = until_shown(&mut app, "Fake ACP wants to edit notes.txt");
    let (_, allow) = place_of(&grid, "Allow");
    let (_, stop) = place_of(&grid, "Stop");
    assert!(stop >= allow + 2, "Stop touches the card: {}", grid.text());
}

#[test]
#[cfg(unix)]
fn an_acp_permission_is_answered_on_its_card_and_the_edit_goes_through_cellix() {
    let (dir, mut app) = project();
    let index = start(&mut app);
    send(&mut app, "please edit the notes");
    let grid = until_shown(&mut app, "Fake ACP wants to edit notes.txt");
    // It needs the person, everywhere that counts: the tab's mark, the one count, and a row
    // in Notifications that can answer it.
    assert_eq!(
        app.dock.sessions[index].mark(),
        Some(TabMark::NeedsYou { question: false })
    );
    assert_eq!(app.needing_you(), 1);
    let key = format!(
        "ask:{}",
        super::acp_tab::session_id(&app.dock.sessions[index])
    );
    assert!(app.inbox.items.iter().any(|w| w.key == key));
    assert!(app.answerable(&key));
    let text = grid.text();
    assert!(text.contains("Deny"), "{text}");
    assert!(text.contains("Always Allow"), "{text}");
    let (x, y) = place_of(&grid, "Allow");
    press(&mut app, x + 1, y);
    let grid = until_shown(&mut app, "Done.");
    assert!(grid.text().contains("✓ Edit notes.txt"), "{}", grid.text());
    assert_eq!(
        fs::read_to_string(dir.path().join("notes.txt")).unwrap(),
        "remember the milk\nedited by the fake agent\n"
    );
    assert_eq!(app.needing_you(), 0);
    assert!(!app.inbox.items.iter().any(|w| w.key == key));
    // The write is logged as this agent's change, and the turn it fell in is its own: Review
    // puts the file down to it.
    let log = task_log(dir.path());
    assert!(log.contains("\"kind\":\"change\""), "{log}");
    let events = cellix_review::tasks::load(dir.path());
    let authors = cellix_review::tasks::authors(dir.path(), &events, None);
    let notes = authors
        .iter()
        .find(|(path, _)| path.ends_with("notes.txt"))
        .map(|(_, who)| who.clone());
    assert_eq!(notes, Some(vec!["Fake ACP".to_string()]), "{authors:?}");
}

#[test]
#[cfg(unix)]
fn an_acp_permission_denied_from_notifications_leaves_the_file() {
    let (dir, mut app) = project();
    let index = start(&mut app);
    send(&mut app, "please edit the notes");
    until_shown(&mut app, "Fake ACP wants to edit notes.txt");
    let key = format!(
        "ask:{}",
        super::acp_tab::session_id(&app.dock.sessions[index])
    );
    app.answer_from_list(&key, false);
    let grid = until_shown(&mut app, "Not allowed, so I left it.");
    assert!(grid.text().contains("✗ Edit notes.txt"), "{}", grid.text());
    assert_eq!(
        fs::read_to_string(dir.path().join("notes.txt")).unwrap(),
        "remember the milk\n"
    );
}

#[test]
#[cfg(unix)]
fn esc_stops_an_acp_turn() {
    let (_dir, mut app) = project();
    let index = start(&mut app);
    send(&mut app, "a slow one");
    let grid = until_shown(&mut app, "Think for a long while");
    assert!(grid.text().contains("Esc to stop"), "{}", grid.text());
    assert!(grid.text().contains("Stop"), "{}", grid.text());
    assert_eq!(app.dock.sessions[index].mark(), Some(TabMark::Working));
    key(&mut app, Key::Esc);
    let grid = until_shown(&mut app, "Stopped.");
    assert!(grid.text().contains("Enter to send"), "{}", grid.text());
    let news = app
        .agents
        .running
        .iter()
        .find(|a| a.agent == "Fake ACP")
        .unwrap();
    assert_eq!(news.detail, "Cancelled");
    assert_eq!(app.dock.sessions[index].mark(), None);
}

#[test]
#[cfg(unix)]
fn an_acp_agents_commands_run_through_cellix() {
    let (_dir, mut app) = project();
    start(&mut app);
    send(&mut app, "run something");
    let grid = until_shown(&mut app, "Done.");
    let text = grid.text();
    assert!(text.contains("✓ Run echo"), "{text}");
    assert!(text.contains("It printed: hello from a command"), "{text}");
}

#[test]
#[cfg(unix)]
fn an_acp_agent_that_ends_says_why_is_failed_and_starts_again() {
    let (_dir, mut app) = project();
    let index = start(&mut app);
    send(&mut app, "die now");
    let grid = until_shown(&mut app, "fake agent fell over");
    assert!(grid.text().contains("exit code 3"), "{}", grid.text());
    assert_eq!(app.dock.sessions[index].state_word(), Some("Failed"));
    let news = app
        .agents
        .running
        .iter()
        .find(|a| a.agent == "Fake ACP")
        .unwrap();
    assert!(news.detail.starts_with("Stopped:"), "{}", news.detail);
    let (x, y) = place_of(&grid, "Start Again");
    press(&mut app, x + 1, y);
    let grid = until_shown(&mut app, "Started again.");
    until_shown(&mut app, "Enter to send");
    assert!(
        grid.text().contains("fell over"),
        "what it said before stays"
    );
    send(&mut app, "hello again");
    until_shown(&mut app, "Done.");
}

/// An ACP agent that has ended, its conversation kept open in its tab, runs nothing: a server
/// whose folder went stayed for it for good, as it counted as running (Codex's noend review, 3).
#[test]
#[cfg(unix)]
fn an_acp_tab_whose_agent_ended_runs_nothing() {
    let (_dir, mut app) = project();
    let index = start(&mut app);
    let name = app.dock.sessions[index].name.clone();
    assert!(app.sessions_running().contains(&name), "a live agent runs");
    send(&mut app, "die now");
    until_shown(&mut app, "fake agent fell over");
    assert!(
        !app.sessions_running().contains(&name),
        "its agent ended, but the tab counts as running"
    );
}

#[test]
#[cfg(unix)]
fn a_message_sent_while_an_acp_turn_runs_waits_for_it() {
    let (_dir, mut app) = project();
    let index = start(&mut app);
    send(&mut app, "a slow one");
    until_shown(&mut app, "Think for a long while");
    // Sent as Cellix or another agent sends to a tab.
    app.dock.sessions[index].send_line("and then this");
    until_shown(&mut app, "1 message waits");
    key(&mut app, Key::Esc);
    let grid = until_shown(&mut app, "▎ and then this");
    assert!(grid.text().contains("Stopped."), "{}", grid.text());
    until_shown(&mut app, "Done.");
}

#[test]
#[cfg(unix)]
fn the_add_agent_dialog_offers_an_acp_agent() {
    let (_dir, mut app) = project();
    app.open_agent_form(None);
    let grid = screen(&app);
    assert!(grid.text().contains("ACP agent"), "{}", grid.text());
    let (x, y) = place_of(&grid, "ACP agent");
    press(&mut app, x, y);
    let grid = screen(&app);
    assert!(
        grid.text()
            .contains("Cellix speaks the Agent Client Protocol to it"),
        "{}",
        grid.text()
    );
}

#[test]
#[cfg_attr(not(unix), ignore = "the test adapter requires Python on Unix")]
fn a_browser_comment_reaches_the_agent_without_submitting_the_persons_draft() {
    #[cfg(unix)]
    {
        let (dir, mut app) = project();
        let index = start(&mut app);
        type_in(&mut app, "private draft");
        app.view.native_browser = true;
        app.element_comment(
            "https://orchard.example/harvest?token=sample",
            "#shipment",
            "Show the basket count",
        );
        until_shown(&mut app, "Done.");
        let tab = app.dock.sessions[index].acp.as_ref().unwrap();
        assert_eq!(tab.input.text(), "private draft");
        let log = task_log(dir.path());
        assert!(log.contains("Review the web element #shipment on https://orchard.example/harvest. Show the basket count"),"{log}");
        assert!(!log.contains("private draft") && !log.contains("token=sample"));
    }
}

#[test]
#[cfg_attr(not(unix), ignore = "the test adapter requires Python on Unix")]
fn the_acp_tab_sends_attached_files_and_lets_the_person_review_the_actual_edit() {
    #[cfg(unix)]
    for keep in [false, true] {
        let (dir, mut app) = project();
        let path = dir.path().join("notes.txt");
        app.open(&path).unwrap();
        let index = start(&mut app);
        let hit = |app: &mut App, word: &str| {
            let (x, y) = place_of(&screen(app), word);
            press(app, x, y);
        };
        hit(&mut app, "+ File");
        let (_, row) = place_of(&screen(&app), "+ File");
        assert!(screen(&app).row_text(row).contains("notes.txt ×"));
        hit(&mut app, "notes.txt ×");
        assert!(!screen(&app).row_text(row).contains("notes.txt ×"));
        assert!(
            app.dock.sessions[index]
                .acp
                .as_ref()
                .unwrap()
                .context
                .is_empty(),
            "{}",
            screen(&app).text()
        );
        hit(&mut app, "+ File");
        send(&mut app, "edit notes");
        until_shown(&mut app, "Always Allow");
        let tab = app.dock.sessions[index].acp.as_ref().unwrap();
        assert!(tab.asked.as_deref().unwrap().ends_with("@notes.txt"));
        assert!(tab.context.is_empty());
        hit(&mut app, "Allow");
        let grid = until_shown(&mut app, "Done.");
        assert!(
            grid.text().contains("+ edited by the fake agent"),
            "{}",
            grid.text()
        );
        hit(&mut app, if keep { "Keep" } else { "Discard" });
        assert!(
            screen(&app)
                .text()
                .contains(if keep { "Kept" } else { "Discarded" })
        );
        let wanted = if keep {
            "remember the milk\nedited by the fake agent\n"
        } else {
            "remember the milk\n"
        };
        assert_eq!(fs::read_to_string(&path).unwrap(), wanted);
    }
}

#[test]
#[cfg_attr(not(unix), ignore = "the test adapter requires Python on Unix")]
fn the_acp_conversation_and_its_review_survive_a_view_leaving() {
    #[cfg(unix)]
    {
        let (dir, mut app) = project();
        let path = dir.path().join("notes.txt");
        app.open(&path).unwrap();
        start(&mut app);
        send(&mut app, "edit notes");
        let question = until_shown(&mut app, "Always Allow");
        let (x, y) = place_of(&question, "Allow");
        press(&mut app, x, y);
        until_shown(&mut app, "Done.");
        let other = app.add_view_sized((155, 42));
        app.with_view(other, |app| app.view.direct_desktop = true);
        app.remove_view(0);
        let mut grid = Grid::new(1, 1, cellix_render::Style::default());
        app.draw_view(other, &mut grid);
        assert!(
            grid.text().contains("edited by the fake agent"),
            "{}",
            grid.text()
        );
        for kind in [
            cellix_render::RegionKind::Card,
            cellix_render::RegionKind::Field,
        ] {
            assert!(
                grid.regions().iter().any(|r| r.kind == kind),
                "missing {kind:?}"
            );
        }
        let (x, y) = place_of(&grid, "Discard");
        assert_eq!(grid.cell(x, y).style.bg, app.view.theme.sidebar.bg);
        let editor = app
            .editors
            .iter_mut()
            .find(|e| e.buffer.path().is_some_and(|p| p.ends_with("notes.txt")))
            .unwrap();
        editor.set_all_text("unsaved work");
        app.with_view(other, |app| press(app, x, y));
        assert!(
            fs::read_to_string(path)
                .unwrap()
                .contains("edited by the fake agent")
        );
        assert!(
            app.editors
                .iter()
                .any(|e| e.buffer.text() == "unsaved work")
        );
        app.draw_view(other, &mut grid);
        assert!(grid.text().contains("Discard"), "{}", grid.text());
    }
}

#[test]
#[cfg_attr(not(unix), ignore = "the test adapter requires Python on Unix")]
fn the_agents_icon_signals_a_waiting_question_without_covering_its_antenna() {
    #[cfg(unix)]
    {
        use cellix_render::{Icon, Paint};
        let (_dir, mut app) = project();
        start(&mut app);
        send(&mut app, "edit notes");
        let cells = until_shown(&mut app, "Always Allow");
        let attention = app.view.theme.attention;
        let (button, ..) = app
            .pane_actions()
            .into_iter()
            .find(|(_, icon, ..)| *icon == Icon::Agents)
            .unwrap();
        assert_eq!(cells.cell(button.x + 1, button.y).style.fg, attention);
        app.set_measure(std::rc::Rc::new(cellix_render::FontMeasure::new(17, 36)));
        let question = screen(&app);
        let lit = |grid: &Grid| {
            grid.paint_on_row(0)
                .any(|p| matches!(p,Paint::Icon{icon:Icon::Agents,color,..} if *color == attention))
        };
        assert!(lit(&question));
        let (x, y) = place_of(&question, "Deny");
        press(&mut app, x, y);
        until_shown(&mut app, "Not allowed, so I left it.");
        assert!(!lit(&screen(&app)));
    }
}

#[test]
#[cfg(unix)]
fn command_arrows_show_the_selection_in_an_agent_message() {
    let (_dir, mut app) = project();
    start(&mut app);
    type_in(&mut app, "check orchard");
    let before = screen(&app);
    let point = place_of(&before, "orchard");
    let background = |grid: &Grid| grid.cell(point.0, point.1).style.bg;
    let mut left = KeyEvent::plain(Key::Left).with_command();
    left.mods.shift = true;
    app.handle(Event::Key(left));
    let selected = screen(&app);
    assert_ne!(background(&selected), background(&before));
    type_in(&mut app, "check harvest");
    let replaced = screen(&app).text();
    assert!(
        replaced.contains("check harvest") && !replaced.contains("orchard"),
        "{replaced}"
    );
}
