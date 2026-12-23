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
    // Listed, and answered on its card only, in 0.39.2 (`above::LISTS_ANSWER`).
    assert!(!app.answerable(&key));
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

/// An ACP agent's write never lands on a change it didn't read: the file changed on disk
/// while its card waited, as when the person saves it then, so the write is refused, the change
/// stays, and the agent is told to read again.
#[test]
#[cfg(unix)]
fn an_acp_write_never_erases_a_change_made_since_the_agent_read_the_file() {
    let (dir, mut app) = project();
    let notes = dir.path().join("notes.txt");
    start(&mut app);
    send(&mut app, "please edit the notes");
    let grid = until_shown(&mut app, "Fake ACP wants to edit notes.txt");
    // Read by the agent as "remember the milk"; then someone else writes it.
    fs::write(&notes, "remember the eggs\n").unwrap();
    let (x, y) = place_of(&grid, "Allow");
    press(&mut app, x + 1, y);
    until_shown(&mut app, "Done.");
    assert_eq!(fs::read_to_string(&notes).unwrap(), "remember the eggs\n");
}

/// A save the moment after the agent was handed the file is one it never saw: its write is
/// refused all the same, so what Cellix keeps of the read comes from the read itself.
#[test]
#[cfg(unix)]
fn an_acp_write_never_erases_a_save_made_just_after_the_agent_read_the_file() {
    let (dir, mut app) = project();
    let notes = dir.path().join("notes.txt");
    let saved = notes.clone();
    super::acp_tab::AFTER_READ.with(|hook| {
        *hook.borrow_mut() = Some(Box::new(move || {
            fs::write(&saved, "remember the eggs\n").unwrap();
        }));
    });
    start(&mut app);
    send(&mut app, "please edit the notes");
    let grid = until_shown(&mut app, "Fake ACP wants to edit notes.txt");
    let (x, y) = place_of(&grid, "Allow");
    press(&mut app, x + 1, y);
    until_shown(&mut app, "Done.");
    assert_eq!(fs::read_to_string(&notes).unwrap(), "remember the eggs\n");
}

/// Two writes in a row, with no read between, to a file with Windows line endings that's open
/// in the editor: the second lands on the first, as Cellix keeps the first as it landed.
#[test]
#[cfg(unix)]
fn an_acp_agent_writes_a_crlf_file_twice_in_a_row() {
    let (dir, mut app) = project();
    let notes = dir.path().join("notes.txt");
    fs::write(&notes, "remember the milk\r\n").unwrap();
    app.open(&notes).unwrap();
    start(&mut app);
    send(&mut app, "please edit the notes twice");
    let grid = until_shown(&mut app, "Fake ACP wants to edit notes.txt");
    let (x, y) = place_of(&grid, "Allow");
    press(&mut app, x + 1, y);
    until_shown(&mut app, "Done.");
    let now = fs::read_to_string(&notes).unwrap();
    assert!(
        now.ends_with("edited by the fake agent\nand again\n"),
        "{now:?}"
    );
}

/// Words the person typed into the open file after the agent read it are never lost under
/// its write: the write is refused, the buffer keeps them, and the file on disk stays.
#[test]
#[cfg(unix)]
fn an_acp_write_never_erases_words_typed_since_the_agent_read_the_file() {
    let (dir, mut app) = project();
    let notes = dir.path().join("notes.txt");
    app.open(&notes).unwrap();
    start(&mut app);
    send(&mut app, "please edit the notes");
    let grid = until_shown(&mut app, "Fake ACP wants to edit notes.txt");
    let editor = (app.editors.iter_mut())
        .find(|e| e.buffer.path() == Some(notes.as_path()))
        .expect("notes.txt open");
    editor.set_all_text("remember the milk and bread\n");
    let (x, y) = place_of(&grid, "Allow");
    press(&mut app, x + 1, y);
    until_shown(&mut app, "Done.");
    for _ in 0..5 {
        app.poll();
        app.handle(Event::Tick);
    }
    let editor = (app.editors.iter())
        .find(|e| e.buffer.path() == Some(notes.as_path()))
        .expect("notes.txt still open");
    assert_eq!(editor.buffer.text(), "remember the milk and bread\n");
    assert_eq!(fs::read_to_string(&notes).unwrap(), "remember the milk\n");
}

/// An ACP agent's permission isn't answered from its Notifications row in 0.39.2
/// (`above::LISTS_ANSWER`): an Answer naming it, as a window of before would send, leaves the
/// file; the row's Open shows the tab, whose card answers it.
#[test]
#[cfg(unix)]
fn an_acp_permission_opens_from_notifications_and_is_answered_on_its_card() {
    let (dir, mut app) = project();
    let index = start(&mut app);
    send(&mut app, "please edit the notes");
    until_shown(&mut app, "Fake ACP wants to edit notes.txt");
    let (key, _) = app.acp_ask_for_test(index);
    let listed = app.listed_key(&key);
    let row = app
        .inbox_listed()
        .into_iter()
        .find(|r| r.item.key == listed);
    assert!(row.is_some_and(|r| !r.answerable), "listed, not answerable");
    app.answer_from_list(&listed, false);
    app.answer_from_list(&listed, true);
    settle(&mut app);
    assert!(app.acp_ask_for_test(index).1, "still asks");
    app.attend(&listed);
    let grid = screen(&app);
    let (x, y) = place_of(&grid, "Deny");
    press(&mut app, x + 1, y);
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

/// Polls until `done`, or fails saying `what` never came.
fn until(app: &mut App, what: &str, done: impl Fn(&App) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(30);
    while !done(app) {
        assert!(Instant::now() < deadline, "{what} never came");
        app.poll();
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Polls a while, for what an answer sent might have done to show.
fn settle(app: &mut App) {
    for _ in 0..10 {
        app.poll();
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// The ACP tab's own Allow answers the request its card showed, or nothing: once that one
/// was answered elsewhere and the agent asked again, a press on the card still on screen
/// approves nothing; drawn, the new card takes no press in its first `DIALOG_ARM`, and then
/// its Allow approves it (claude-5, for 0.39.2).
#[test]
#[cfg(unix)]
fn an_acp_cards_allow_answers_only_the_request_it_showed() {
    let (dir, mut app) = project();
    let clock = app.stop_clock();
    app.arm_dialogs();
    let index = start(&mut app);
    let notes = || fs::read_to_string(dir.path().join("notes.txt")).unwrap();
    send(&mut app, "please edit the notes");
    let grid = until_shown(&mut app, "Fake ACP wants to edit notes.txt");
    let (x, y) = place_of(&grid, "Allow");
    clock.advance(super::DIALOG_ARM);
    // Answered in another window, and asked again, with no frame drawn between.
    app.answer_acp(index, crate::acp::Answer::Deny);
    until(&mut app, "the answer", |app| !app.acp_ask_for_test(index).1);
    send(&mut app, "please edit the notes");
    until(&mut app, "the next ask", |app| {
        app.acp_ask_for_test(index).1
    });
    press(&mut app, x + 1, y);
    settle(&mut app);
    assert!(app.acp_ask_for_test(index).1, "the next still asks");
    assert_eq!(app.message.borrow().as_str(), super::team::CARD_CHANGED);
    // Drawn, 100 ms on: not yet.
    let grid = screen(&app);
    assert_eq!(place_of(&grid, "Allow"), (x, y), "{}", grid.text());
    clock.advance(Duration::from_millis(100));
    press(&mut app, x + 1, y);
    settle(&mut app);
    assert!(app.acp_ask_for_test(index).1, "not 100 ms after it came");
    assert_eq!(app.message.borrow().as_str(), super::team::CARD_JUST_CAME);
    assert_eq!(notes(), "remember the milk\n");
    clock.advance(super::DIALOG_ARM);
    screen(&app);
    press(&mut app, x + 1, y);
    until(&mut app, "the edit", |_| notes() != "remember the milk\n");
}

/// codex-106's case for 0.39.2, on an ACP agent's card: shown and stood, then laid out at
/// another width before a frame of that is shown. A press where the window showed Deny is
/// Deny, though the new layout has Always Allow or Allow there, and the file stays as it was
/// (claude-5, a).
#[test]
#[cfg(unix)]
fn an_acp_card_takes_the_button_the_shown_frame_had_under_the_pointer() {
    let (dir, mut app) = project();
    let clock = app.stop_clock();
    app.arm_dialogs();
    let index = start(&mut app);
    let notes = || fs::read_to_string(dir.path().join("notes.txt")).unwrap();
    send(&mut app, "please edit the notes");
    until_shown(&mut app, "Fake ACP wants to edit notes.txt");
    // Drawn as a server's window draws from here: shown once acknowledged.
    app.shown_on_ack = true;
    let shown = screen(&app);
    let number = app.draw_number();
    app.draw_made(number, true);
    app.draw_shown(app.views.current, number);
    let deny = place_of(&shown, "[Deny]");
    clock.advance(super::DIALOG_ARM);
    let button_at = |grid: &Grid, (x, y): (u16, u16)| {
        let row = grid.row_text(y);
        ["[Always Allow]", "[Allow]", "[Deny]"]
            .into_iter()
            .find(|label| {
                row.find(label).is_some_and(|at| {
                    let from = row[..at].chars().count() as u16;
                    (from..from + label.chars().count() as u16).contains(&x)
                })
            })
    };
    let h = app.size().1;
    let other = (80..app.size().0).rev().find_map(|w| {
        app.view.size = (w, h);
        let grid = screen(&app);
        button_at(&grid, (deny.0 + 1, deny.1)).filter(|b| *b != "[Deny]")
    });
    let other = other.unwrap_or_else(|| panic!("no width puts another button where Deny was"));
    press(&mut app, deny.0 + 1, deny.1);
    settle(&mut app);
    until(&mut app, "the answer", |app| !app.acp_ask_for_test(index).1);
    settle(&mut app);
    assert_eq!(notes(), "remember the milk\n", "{other} took it");
}

/// An ACP agent's card whose words the consent card covers grants nothing, though its own
/// buttons show below it: the person never saw all it asks. The press says how to see it
/// (codex-106 and claude-1, for 0.39.2).
#[test]
#[cfg(unix)]
fn an_acp_card_under_the_consent_card_grants_nothing() {
    let (dir, mut app) = project();
    let clock = app.stop_clock();
    app.arm_dialogs();
    let index = start(&mut app);
    let notes = || fs::read_to_string(dir.path().join("notes.txt")).unwrap();
    send(&mut app, "please edit the notes");
    until_shown(&mut app, "Fake ACP wants to edit notes.txt");
    // A card asking to start another, as the folder's broker tells its windows of one.
    app.team.remote = true;
    let start = crate::team_core::Start {
        name: "helper".into(),
        kind: "codex".into(),
        program: vec!["codex".into()],
        folder: dir.path().to_path_buf(),
        task: Some("Read the queue and say which tests are slow".into()),
        task_arg: false,
        parent: None,
        outlive: false,
        by: "Claude Code".into(),
        tab: None,
        place: None,
        env: Vec::new(),
    };
    app.broker_note(cellix_agent::route::Note::Consent {
        key: "start:helper#1".into(),
        title: "wants to start helper".into(),
        detail: String::new(),
        session: "claude-1".into(),
        caller: None,
        start: serde_json::to_value(&start).unwrap(),
    });
    // A height at which the consent card stands over the ACP card's words, its buttons below.
    let w = app.size().0;
    let covered = |grid: &Grid| {
        let text = grid.text();
        text.contains("wants to start")
            && !text.contains("Fake ACP wants to edit notes.txt")
            && text.contains("[Always Allow]")
    };
    let h = (8..60).find(|h| {
        app.handle(Event::Resize(w, *h));
        covered(&screen(&app))
    });
    let h = h.unwrap_or_else(|| {
        panic!("no height puts the consent card over the ACP card's words alone")
    });
    app.shown_on_ack = true;
    let grid = screen(&app);
    let number = app.draw_number();
    app.draw_made(number, true);
    app.draw_shown(app.views.current, number);
    clock.advance(super::DIALOG_ARM);
    let always = place_of(&grid, "[Always Allow]");
    let allow = place_of(&grid, "[Allow]");
    assert_eq!(
        allow.1,
        always.1,
        "{h} rows: the ACP card's Allow:\n{}",
        grid.text()
    );
    for (x, y) in [always, allow] {
        press(&mut app, x + 1, y);
        settle(&mut app);
        assert_eq!(app.message.borrow().as_str(), super::team::CARD_HIDDEN);
        app.message.borrow_mut().clear();
    }
    assert!(app.acp_ask_for_test(index).1, "the ask was answered");
    assert_eq!(notes(), "remember the milk\n");
}

/// An ACP agent's card in a narrow pane shows its title cut with "…", never a bare start of it
/// that reads as all it asks (claude-1, for 0.39.2).
#[test]
#[cfg(unix)]
fn an_acp_cards_title_ends_in_an_ellipsis_where_it_is_cut() {
    let (_dir, mut app) = project();
    let _index = start(&mut app);
    send(&mut app, "please edit the notes");
    let title = "Fake ACP wants to edit notes.txt";
    until_shown(&mut app, title);
    let (mut cut, mut whole) = (0, 0);
    for w in (20..131).rev() {
        app.handle(Event::Resize(w, 34));
        let grid = screen(&app);
        for y in 0..grid.height() {
            let row = grid.row_text(y);
            let Some(at) = row.find("Fake ACP") else {
                continue;
            };
            // The title as it stands on the card: up to the card's edge or a gap.
            let shown: String = row[at..].split(['│', '┃']).next().unwrap_or("").into();
            let shown = shown.split("  ").next().unwrap_or("").trim_end();
            if !shown.starts_with("Fake ACP wants") {
                continue;
            }
            if shown == title {
                whole += 1;
            } else {
                cut += 1;
                assert!(
                    shown.contains('…'),
                    "{w} columns: the title reads {shown:?}, cut with no \"…\"\n{}",
                    grid.text()
                );
            }
        }
    }
    assert!(
        whole > 0 && cut > 0,
        "{whole} whole, {cut} cut: no width cut the title"
    );
}

/// A row's Open names its ask: once that one was answered and the agent asked again, the
/// old row's Open says it has gone, and the new row's shows the tab (claude-5, for 0.39.2).
#[test]
#[cfg(unix)]
fn an_acp_rows_open_names_its_ask_and_says_when_it_has_gone() {
    let (_dir, mut app) = project();
    let index = start(&mut app);
    send(&mut app, "please edit the notes");
    until(&mut app, "the ask", |app| app.acp_ask_for_test(index).1);
    let (key, _) = app.acp_ask_for_test(index);
    let first = app.listed_key(&key);
    app.answer_acp(index, crate::acp::Answer::Deny);
    until(&mut app, "the answer", |app| !app.acp_ask_for_test(index).1);
    send(&mut app, "please edit the notes");
    until(&mut app, "the next ask", |app| {
        app.acp_ask_for_test(index).1
    });
    let next = app.listed_key(&key);
    assert_ne!(next, first, "the next ask is another");
    app.attend(&first);
    assert_eq!(app.message.borrow().as_str(), crate::inbox::GONE);
    app.message.borrow_mut().clear();
    app.attend(&next);
    assert_ne!(app.message.borrow().as_str(), crate::inbox::GONE);
    assert!(
        screen(&app)
            .text()
            .contains("Fake ACP wants to edit notes.txt")
    );
}

/// On Desktop's Notifications, an ACP agent's permission offers no Allow or Deny in 0.39.2,
/// hovered or not: its button opens the tab, where its card is (claude-5, for 0.39.2).
#[test]
#[cfg(unix)]
fn an_acp_row_on_desktops_notifications_offers_open_not_allow() {
    let (_dir, mut app) = project();
    app.use_desktop("dark".into());
    let index = start(&mut app);
    assert!(app.acp_prompt_for_test(index, "please edit the notes"));
    until(&mut app, "the ask", |app| app.acp_ask_for_test(index).1);
    app.desktop_page(crate::above::Tab::Notifications);
    let shown = app.listed_key(&app.acp_ask_for_test(index).0);
    let laid = app.draw_desktop_page(None);
    let row = laid.spots.iter().find_map(|(rect, hit)| match hit {
        crate::above::Hit::Attend(row) if row.key == shown => Some(*rect),
        _ => None,
    });
    let row = row.unwrap_or_else(|| panic!("its row isn't listed"));
    app.handle(Event::Mouse(MouseEvent {
        kind: MouseKind::Move,
        x: row.x + 2,
        y: row.y,
        fine_x: f32::from(row.x) + 2.5,
        fine_y: f32::from(row.y) + 0.5,
        mods: Mods::default(),
    }));
    let mut grid = Grid::new(1, 1, app.background());
    app.draw_view(app.sizing_view(), &mut grid);
    let laid = app.draw_desktop_page(None);
    let answers = (laid.spots.iter()).any(|(_, hit)| matches!(hit, crate::above::Hit::Answer(..)));
    assert!(!answers, "no Allow or Deny:\n{}", grid.text());
    let row_text = grid.row_text(row.y);
    assert!(row_text.contains("Go to Tab"), "{row_text:?}");
    let (x, y) = place_of(&grid, "Go to Tab");
    press(&mut app, x + 1, y);
    assert!(
        screen(&app)
            .text()
            .contains("Fake ACP wants to edit notes.txt")
    );
}
