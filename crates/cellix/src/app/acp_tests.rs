//! An agent that speaks the Agent Client Protocol, hosted in a side-pane tab Cellix draws:
//! added by its command line as any of the person's agents is, driven through the app against
//! a stand-in agent speaking real JSON-RPC over its standard input and output
//! (`tests/fixtures/fake_acp.py`), and read off the grid.

use std::fs;
use std::path::Path;
use std::time::{Duration, Instant};

use cellix_input::{Event, Key, KeyEvent, Mods, MouseEvent, MouseKind};
use cellix_render::{Grid, Paint};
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
    project_at("")
}

/// `project`, its folder `sub` under the temp dir where `sub` isn't empty.
fn project_at(sub: &str) -> (TempDir, App) {
    let dir = tempfile::tempdir().unwrap();
    let root = if sub.is_empty() {
        dir.path().to_path_buf()
    } else {
        dir.path().join(sub)
    };
    fs::create_dir_all(&root).unwrap();
    fs::write(root.join("notes.txt"), "remember the milk\n").unwrap();
    let git = |args: &[&str]| {
        std::process::Command::new("git")
            .args(args)
            .current_dir(&root)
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
    let mut app = App::new(root.clone(), (131, 34));
    app.settings.agents = vec![crate::settings::CustomAgent {
        name: "Fake ACP".to_string(),
        command: fake_command(),
        like: crate::agents::ACP.1.to_string(),
    }];
    let path = std::env::var_os("PATH").unwrap_or_default();
    let added = app.settings.agents.clone();
    app.agents.look_for_agents(&added, &[], &path);
    // Every card test again as Desktop's window draws, which sets its own fill over the pane
    // (claude-1 for 0.40): `CELLIX_TEST_DIRECT_DESKTOP=1` runs them so.
    app.view.direct_desktop = std::env::var_os("CELLIX_TEST_DIRECT_DESKTOP").is_some();
    (dir, app)
}

/// Read the feedback where it was produced. A state client's own
/// refusals never go to the server's status line.
fn card_message(app: &App) -> String {
    app.route
        .window(|w| w.said.clone().unwrap_or_default())
        .unwrap_or_else(|| app.message.borrow().clone())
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
    focus_conversation(app);
    index
}

fn focus_conversation(app: &mut App) {
    let grid = until_shown(app, "Enter to send");
    // open_agent started a session on the server, outside this
    // window. It must not steal typing from a file open here. Focus
    // the composer through the same click a person uses in that case.
    if app.route.window(|w| w.side.focused) == Some(false) {
        let (x, y) = place_of(&grid, "Message Fake ACP");
        press(app, x, y);
        assert_eq!(app.route.window(|w| w.side.focused), Some(true));
    }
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
    until(&mut app, "the turn in the log", |_| {
        task_log(dir.path()).ends_with('\n')
    });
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
    // Tall enough for the card's rows: the file, the workspace and the change (#185).
    app.handle(Event::Resize(106, 27));
    app.dock.under = true;
    start(&mut app);
    send(&mut app, "please edit the notes");
    let grid = until_shown(&mut app, "Fake ACP asks to edit a file");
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
    let grid = until_shown(&mut app, "Fake ACP asks to edit a file");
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
    let (x, y) = lit_allow(&app);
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
    until_shown(&mut app, "Fake ACP asks to edit a file");
    // Read by the agent as "remember the milk"; then someone else writes it.
    fs::write(&notes, "remember the eggs\n").unwrap();
    let (x, y) = lit_allow(&app);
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
    until_shown(&mut app, "Fake ACP asks to edit a file");
    let (x, y) = lit_allow(&app);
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
    until_shown(&mut app, "Fake ACP asks to edit a file");
    let (x, y) = lit_allow(&app);
    press(&mut app, x + 1, y);
    until_shown(&mut app, "Done.");
    let now = fs::read_to_string(&notes).unwrap();
    assert!(
        now.ends_with("edited by the fake agent\nand again\n"),
        "{now:?}"
    );
}

/// A file open here as something other than text is never handed to an agent as empty text, nor
/// written over by what it makes of that: a PDF whose bytes aren't text, one whose bytes all are,
/// one reached by another name, a link to it or the same file's, and a picture. Each request is answered with why, through the
/// protocol's own messages, and the file keeps its bytes (#208).
#[test]
#[cfg(unix)]
fn an_acp_agent_never_reads_or_writes_a_file_shown_as_something_other_than_text() {
    let files: [(&str, &str, &[u8]); 6] = [
        ("scan.pdf", "scan.pdf", b"%PDF-1.7\n\xff\xfe\x00 pages"),
        ("words.PDF", "words.PDF", b"%PDF-1.4 all of it text\n"),
        ("held.pdf", "link.pdf", b"%PDF-1.4 all of it text\n"),
        ("held.pdf", "hard.pdf", b"%PDF-1.4 all of it text\n"),
        ("held.pdf", "hard.pdf", b"%PDF-1.7\n\xff\xfe\x00 pages"),
        ("shot.png", "shot.png", b"\x89PNG\r\n\x1a\n\xff"),
    ];
    for (name, asked, bytes) in files {
        let (dir, mut app) = project();
        let path = dir.path().join(name);
        fs::write(&path, bytes).unwrap();
        match asked {
            "link.pdf" => std::os::unix::fs::symlink(&path, dir.path().join(asked)).unwrap(),
            "hard.pdf" => fs::hard_link(&path, dir.path().join(asked)).unwrap(),
            _ => {}
        }
        app.open(&path).unwrap();
        let said = edit_by_agent(&mut app, asked);
        assert_eq!(fs::read(&path).unwrap(), bytes, "{name}");
        assert!(
            said.contains(&format!("read refused: {asked} isn't text")),
            "{said}"
        );
        assert!(
            said.contains(&format!("write refused: {asked} isn't text")),
            "{said}"
        );
        assert!(!task_log(dir.path()).contains(asked), "no change is noted");
    }
}

/// A page open read only can be read by an agent and not written, with why (#208).
#[test]
#[cfg(unix)]
fn an_acp_agent_reads_a_read_only_page_and_never_writes_it() {
    for asked in ["notes.txt", "hard.txt"] {
        let (dir, mut app) = project();
        let notes = dir.path().join("notes.txt");
        fs::hard_link(&notes, dir.path().join("hard.txt")).unwrap();
        app.open(&notes).unwrap();
        let at = app.active();
        app.editors[at].buffer.read_only = true;
        let said = edit_by_agent(&mut app, asked);
        assert_eq!(fs::read_to_string(&notes).unwrap(), "remember the milk\n");
        assert!(!said.contains("read refused"), "{said}");
        assert!(
            said.contains(&format!("write refused: {asked} is read only in Cellix")),
            "{said}"
        );
    }
}

/// A notebook with one text cell.
#[cfg(unix)]
const BOOK: &str = r##"{
 "cells": [
  {"cell_type": "markdown", "metadata": {}, "source": ["remember the milk"]}
 ],
 "metadata": {},
 "nbformat": 4,
 "nbformat_minor": 5
}
"##;

/// An agent is given an open notebook as its file, not as the page Cellix makes of it, with the
/// person's unsaved words; what it writes back is a notebook with both, and one that isn't a
/// notebook is refused with why. It was given the page, and writing that ended the notebook
/// (#304).
#[test]
#[cfg(unix)]
fn an_acp_agent_reads_and_writes_an_open_notebook_as_its_file() {
    use cellix_doc::notebook::Notebook;
    for (typed, words) in [
        (false, "please edit it"),
        (true, "please edit it"),
        (false, "please edit it, swap"),
        (true, "please edit it, swap"),
    ] {
        let (dir, mut app) = project();
        let path = dir.path().join("book.ipynb");
        fs::write(&path, BOOK).unwrap();
        app.open(&path).unwrap();
        let at = app.active();
        assert!(app.editors[at].notebook.is_some());
        if typed {
            let page = app.editors[at].buffer.text();
            app.editors[at].set_all_text(&page.replace("the milk", "the milk and bread"));
        }
        let said = told_to_edit(&mut app, "book.ipynb", words);
        assert!(said.contains("first line: {"), "its JSON was read: {said}");
        let now = fs::read_to_string(&path).unwrap();
        if words.contains("swap") {
            let page = Notebook::read(&now).unwrap().page();
            let want = if typed {
                "the eggs and bread"
            } else {
                "the eggs"
            };
            assert!(page.contains(want), "{page}");
            assert!(!said.contains("write refused"), "{said}");
            if !typed {
                // The open tab follows as the loop ticks, as it does any change from outside.
                let deadline = Instant::now() + Duration::from_secs(30);
                while !screen(&app).text().contains("remember the eggs") {
                    assert!(Instant::now() < deadline, "{}", screen(&app).text());
                    app.poll();
                    app.handle(Event::Tick);
                    std::thread::sleep(Duration::from_millis(5));
                }
                assert!(!app.editors[at].conflict && !app.editors[at].buffer.is_dirty());
            }
        } else {
            assert_eq!(now, BOOK);
            assert!(
                said.contains("write refused: book.ipynb is a notebook"),
                "{said}"
            );
        }
    }
}

/// A file still loading is given to an agent whole, from the disk, not as the part its tab has
/// so far, which a write back would have cut it to (#304).
#[test]
#[cfg(unix)]
fn an_acp_agent_is_given_a_file_still_loading_whole() {
    let (dir, mut app) = project();
    let notes = dir.path().join("notes.txt");
    app.open(&notes).unwrap();
    let at = app.active();
    let mut part = cellix_core::Buffer::open_as(&notes, "remem").unwrap();
    part.hold_tail_for_test();
    app.editors[at].buffer = part;
    edit_by_agent(&mut app, "notes.txt");
    assert_eq!(
        fs::read_to_string(&notes).unwrap(),
        "remember the milk\nedited by the fake agent\n"
    );
}

/// Has the stand-in read `file` and, allowed by the person, write it with a line added. What
/// its conversation says.
#[cfg(unix)]
fn edit_by_agent(app: &mut App, file: &str) -> String {
    told_to_edit(app, file, "please edit it")
}

/// `edit_by_agent`, told in these words.
#[cfg(unix)]
fn told_to_edit(app: &mut App, file: &str, words: &str) -> String {
    let command = format!("{} {file}", fake_command());
    app.settings.agents[0].command.clone_from(&command);
    let path = std::env::var_os("PATH").unwrap_or_default();
    let added = app.settings.agents.clone();
    app.agents.look_for_agents(&added, &[], &path);
    app.open_agent(&command);
    let index = app.dock.sessions.len() - 1;
    assert!(app.dock.sessions[index].acp.is_some());
    focus_conversation(app);
    send(app, words);
    until_shown(app, "Fake ACP asks to edit a file");
    let (x, y) = lit_allow(app);
    press(app, x + 1, y);
    until_shown(app, "Done.");
    let tab = app.dock.sessions[index].acp.as_ref().unwrap();
    format!("{:?}", tab.acp.session.entries)
}

/// What the agent in front has said.
#[cfg(unix)]
fn said_so_far(app: &App) -> String {
    let tab = app.dock.sessions.last().unwrap().acp.as_ref().unwrap();
    format!("{:?}", tab.acp.session.entries)
}

/// Opens an agent whose turns read and write `file`.
#[cfg(unix)]
fn agent_on(app: &mut App, file: &str) {
    let command = format!("{} {file}", fake_command());
    app.settings.agents[0].command.clone_from(&command);
    let path = std::env::var_os("PATH").unwrap_or_default();
    let added = app.settings.agents.clone();
    app.agents.look_for_agents(&added, &[], &path);
    app.open_agent(&command);
    focus_conversation(app);
}

/// Asks the agent in front for an edit, which it has read the file for and waits to make.
/// Gives what it had said before.
#[cfg(unix)]
fn asked_again(app: &mut App, words: &str) -> String {
    let before = said_so_far(app);
    send(app, words);
    until_shown(app, "Fake ACP asks to edit a file");
    before
}

/// Allows that edit, and gives what the agent has said since `before`.
#[cfg(unix)]
fn edit_allowed(app: &mut App, before: &str) -> String {
    let (x, y) = lit_allow(app);
    press(app, x + 1, y);
    turn_ended(app, before)
}

/// Waits for the turn's end, and gives what the agent has said since `before`.
#[cfg(unix)]
fn turn_ended(app: &mut App, before: &str) -> String {
    let deadline = Instant::now() + Duration::from_secs(30);
    let turns = |said: &str| said.matches("Done.").count();
    while turns(&said_so_far(app)) == turns(before) {
        assert!(Instant::now() < deadline, "{}", said_so_far(app));
        app.poll();
        std::thread::sleep(Duration::from_millis(5));
    }
    said_so_far(app)[before.len() - 1..].to_string()
}

/// Asks the agent in front for another turn and allows its edit, and gives what it has said.
#[cfg(unix)]
fn told_again(app: &mut App, words: &str) -> String {
    let before = asked_again(app, words);
    edit_allowed(app, &before)
}

/// Ticks until `done`, as the loop does.
#[cfg(unix)]
fn ticked_until(app: &mut App, done: impl Fn(&App) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(30);
    while !done(app) {
        assert!(Instant::now() < deadline, "{}", screen(app).text());
        app.poll();
        app.handle(Event::Tick);
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// A tab with unsaved edits whose file has changed on disk since they began: an agent is given
/// the tab's words and may not write, before the change is noticed or after, nor on another
/// read, until the person has settled it. It was told nothing, and its write erased the change
/// unseen (#304).
#[test]
#[cfg(unix)]
fn an_acp_write_waits_until_unsaved_edits_and_a_changed_file_are_settled() {
    let refused = "changed on disk too: settle it in Cellix first";
    for (name, text) in [("notes.txt", "remember the milk\n"), ("book.ipynb", BOOK)] {
        for noticed in [false, true] {
            let (dir, mut app) = project();
            let path = dir.path().join(name);
            fs::write(&path, text).unwrap();
            app.open(&path).unwrap();
            let at = app.active();
            let page = app.editors[at].buffer.text();
            app.editors[at].set_all_text(&page.replace("the milk", "the milk and bread"));
            let theirs = text.replace("the milk", "the milk and ham");
            fs::write(&path, &theirs).unwrap();
            if noticed {
                ticked_until(&mut app, |app| app.editors[at].conflict);
            }
            let said = told_to_edit(&mut app, name, "please edit it, swap");
            assert!(said.contains(refused), "{said}");
            assert!(!said.contains("read refused"), "{said}");
            assert_eq!(fs::read_to_string(&path).unwrap(), theirs);
            let said = told_again(&mut app, "please edit it, swap");
            assert!(said.contains(refused), "read again: {said}");
            assert_eq!(fs::read_to_string(&path).unwrap(), theirs);
            // The person takes the file's words: it's settled.
            app.editors[at].reload().unwrap();
            app.editors[at].conflict = false;
            let said = told_again(&mut app, "please edit it, swap");
            assert!(!said.contains("write refused"), "{said}");
            let now = fs::read_to_string(&path).unwrap();
            assert!(now.contains("the eggs and ham"), "{now}");
        }
    }
}

/// The agent's own write counts as such a change: the tab with unsaved edits hasn't followed
/// it, and what it's given next is without it.
#[test]
#[cfg(unix)]
fn an_acp_agents_own_write_under_unsaved_edits_is_settled_first_too() {
    let (dir, mut app) = project();
    let notes = dir.path().join("notes.txt");
    app.open(&notes).unwrap();
    let at = app.active();
    app.editors[at].set_all_text("remember the milk and bread\n");
    let said = told_to_edit(&mut app, "notes.txt", "please edit it, swap");
    assert!(!said.contains("write refused"), "{said}");
    let first = "remember the eggs and bread\n";
    assert_eq!(fs::read_to_string(&notes).unwrap(), first);
    let said = told_again(&mut app, "please edit it");
    assert!(said.contains("settle it in Cellix first"), "{said}");
    assert_eq!(fs::read_to_string(&notes).unwrap(), first);
}

/// A tab with no unsaved edits that hasn't followed its file yet: the agent is given the file.
/// It was given the tab's older words, with the file marked as seen, and wrote over it (#304).
#[test]
#[cfg(unix)]
fn an_acp_agent_is_given_the_file_where_its_tab_hasnt_followed_yet() {
    let (dir, mut app) = project();
    let notes = dir.path().join("notes.txt");
    app.open(&notes).unwrap();
    let theirs = "remember the milk\nand ham\n".to_string();
    // As late as can be: the agent's own start may tick.
    let at = app.active();
    agent_on(&mut app, "notes.txt");
    fs::write(&notes, &theirs).unwrap();
    assert_eq!(app.editors[at].buffer.text(), "remember the milk\n");
    let said = told_again(&mut app, "please edit it, swap");
    assert!(!said.contains("write refused"), "{said}");
    assert_eq!(
        fs::read_to_string(&notes).unwrap(),
        "remember the eggs\nand ham\n"
    );
}

/// Given a part of a file, an agent may not write over the rest, whether what it was given is
/// unsaved in a tab, saved while the person decides, or was on disk all along; given every part
/// of it, it may (#304).
#[test]
#[cfg(unix)]
fn an_acp_agent_given_part_of_a_file_writes_nothing_over_the_rest() {
    let words = "remember the milk\nand bread\nand ham\n";
    for state in ["unsaved", "saved meanwhile", "on disk"] {
        for (lines, whole) in [
            ("lines 1-1", false),
            ("lines 2-9", false),
            ("lines 1-1 lines 3-9", false),
            ("lines 1-1 lines 2-9", true),
        ] {
            let (dir, mut app) = project();
            let notes = dir.path().join("notes.txt");
            if state == "on disk" {
                fs::write(&notes, words).unwrap();
            }
            app.open(&notes).unwrap();
            let at = app.active();
            if state != "on disk" {
                app.editors[at].set_all_text(words);
            }
            agent_on(&mut app, "notes.txt");
            let before = asked_again(&mut app, &format!("please edit it, swap, {lines}"));
            if state == "saved meanwhile" {
                app.editors[at].save().unwrap();
            }
            let stood = fs::read_to_string(&notes).unwrap();
            let said = edit_allowed(&mut app, &before);
            let now = fs::read_to_string(&notes).unwrap();
            if whole {
                assert_eq!(now, words.replace("milk", "eggs"), "{state}: {said}");
            } else {
                let asked = said.contains("read the whole file first");
                assert!(asked, "{state}, {lines}: {said}");
                assert_eq!(now, stood, "{state}, {lines}");
            }
        }
    }
}

/// Told there was no file, an agent may make it, and never writes over one put there since:
/// what it had read before counts for nothing (#304).
#[test]
#[cfg(unix)]
fn an_acp_agent_told_there_was_no_file_never_writes_over_one_made_since() {
    for made in [false, true] {
        let (dir, mut app) = project();
        let notes = dir.path().join("notes.txt");
        agent_on(&mut app, "notes.txt");
        let before = said_so_far(&app);
        send(&mut app, "look at it");
        turn_ended(&mut app, &before);
        fs::remove_file(&notes).unwrap();
        let before = asked_again(&mut app, "please edit it");
        if made {
            fs::write(&notes, "theirs\n").unwrap();
        }
        let said = edit_allowed(&mut app, &before);
        let now = fs::read_to_string(&notes).unwrap();
        if made {
            assert!(said.contains("read it again first"), "{said}");
            assert_eq!(now, "theirs\n");
        } else {
            assert_eq!(now, "edited by the fake agent\n", "{said}");
        }
    }
}

/// A file read by two names, one of them another file by the time the person allows the edit:
/// what was given counts for the name it was asked by, so the new file isn't written over (#304).
#[test]
#[cfg(unix)]
fn an_acp_agent_that_read_two_names_of_a_file_minds_the_one_replaced_since() {
    for hard in [true, false] {
        let (dir, mut app) = project();
        let (notes, link) = (dir.path().join("notes.txt"), dir.path().join("link.txt"));
        if hard {
            fs::hard_link(&notes, &link).unwrap();
        } else {
            std::os::unix::fs::symlink(&notes, &link).unwrap();
        }
        agent_on(&mut app, "notes.txt");
        let before = said_so_far(&app);
        send(&mut app, "look at it");
        turn_ended(&mut app, &before);
        let before = asked_again(&mut app, "please edit it, file:link.txt");
        // As an editor saves: a new file, put in the name's place whole.
        let new = dir.path().join("new.txt");
        fs::write(&new, "theirs\n").unwrap();
        if hard {
            fs::rename(&new, &link).unwrap();
        } else {
            let turned = dir.path().join("turned");
            std::os::unix::fs::symlink(&new, &turned).unwrap();
            fs::rename(&turned, &link).unwrap();
        }
        let said = edit_allowed(&mut app, &before);
        assert!(said.contains("read it again first"), "hard {hard}: {said}");
        assert_eq!(fs::read_to_string(&link).unwrap(), "theirs\n");
        assert_eq!(fs::read_to_string(&notes).unwrap(), "remember the milk\n");
    }
}

/// An agent given unsaved words that are gone since, undone, reloaded or closed without saving,
/// writes nothing made from them: the file has more than it read (#304).
#[test]
#[cfg(unix)]
fn an_acp_write_from_unsaved_words_no_longer_there_is_refused() {
    let whole = "remember the milk\nand bread\n";
    for gone in ["undo", "reload", "close"] {
        let (dir, mut app) = project();
        let notes = dir.path().join("notes.txt");
        fs::write(&notes, whole).unwrap();
        app.open(&notes).unwrap();
        let at = app.active();
        app.editors[at].set_all_text("remember the milk\n");
        agent_on(&mut app, "notes.txt");
        let before = asked_again(&mut app, "please edit it, swap");
        match gone {
            "undo" => {
                let editor = &mut app.editors[at];
                editor.buffer.undo(&mut editor.selections);
                assert_eq!(editor.buffer.text(), whole);
            }
            "reload" => app.editors[at].reload().unwrap(),
            _ => drop(app.editors.remove(at)),
        }
        assert!(!app.editors.iter().any(|e| e.buffer.is_dirty()));
        let said = edit_allowed(&mut app, &before);
        assert!(said.contains("read it again first"), "{gone}: {said}");
        assert_eq!(fs::read_to_string(&notes).unwrap(), whole, "{gone}");
        let said = told_again(&mut app, "please edit it, swap");
        assert!(!said.contains("write refused"), "read again: {said}");
        let now = fs::read_to_string(&notes).unwrap();
        assert_eq!(now, "remember the eggs\nand bread\n", "{gone}");
    }
}

/// Unsaved words count in whatever tab the file is open, by a link's name or a hard link's, and
/// two tabs of it that differ are the person's to settle (#304).
#[test]
#[cfg(unix)]
fn an_acp_agent_minds_unsaved_words_in_every_tab_of_the_file() {
    for (hard, typed, asked) in [
        (false, "link.txt", "link.txt"),
        (false, "link.txt", "notes.txt"),
        (true, "notes.txt", "link.txt"),
        (true, "link.txt", "notes.txt"),
    ] {
        for differ in [false, true] {
            let (dir, mut app) = project();
            let (notes, link) = (dir.path().join("notes.txt"), dir.path().join("link.txt"));
            if hard {
                fs::hard_link(&notes, &link).unwrap();
            } else {
                std::os::unix::fs::symlink(&notes, &link).unwrap();
            }
            app.open(&notes).unwrap();
            app.open(&link).unwrap();
            for name in ["notes.txt", "link.txt"] {
                let at = (app.editors.iter())
                    .position(|e| e.buffer.path().is_some_and(|p| p.ends_with(name)))
                    .unwrap();
                if name == typed {
                    app.editors[at].set_all_text("remember the milk and bread\n");
                } else if differ {
                    app.editors[at].set_all_text("remember the milk and ham\n");
                }
            }
            agent_on(&mut app, asked);
            let said = told_again(&mut app, "please edit it, swap");
            let now = fs::read_to_string(&notes).unwrap();
            if differ {
                assert!(said.contains("open twice in Cellix"), "{said}");
                assert_eq!(now, "remember the milk\n");
            } else {
                assert_eq!(now, "remember the eggs and bread\n", "{said}");
            }
        }
    }
}

/// Words typed in a file still loading: the agent reads the file whole from the disk, and
/// doesn't write over them (#304).
#[test]
#[cfg(unix)]
fn an_acp_agent_reads_but_never_writes_a_file_typed_in_while_it_loads() {
    let (dir, mut app) = project();
    let notes = dir.path().join("notes.txt");
    app.open(&notes).unwrap();
    let at = app.active();
    let mut part = cellix_core::Buffer::open_as(&notes, "remem").unwrap();
    part.hold_tail_for_test();
    app.editors[at].buffer = part;
    app.editors[at].set_all_text("mine: remem");
    agent_on(&mut app, "notes.txt");
    let said = told_again(&mut app, "please edit it, swap");
    assert!(said.contains("first line: remember the milk"), "{said}");
    assert!(said.contains("still loading"), "{said}");
    assert_eq!(fs::read_to_string(&notes).unwrap(), "remember the milk\n");
}

/// Start Again is another conversation: what the one before was given of unsaved words doesn't
/// count for it (#304).
#[test]
#[cfg(unix)]
fn an_acp_agent_started_again_was_given_nothing_yet() {
    let (dir, mut app) = project();
    let notes = dir.path().join("notes.txt");
    app.open(&notes).unwrap();
    let at = app.active();
    app.editors[at].set_all_text("remember the milk\nand bread\n");
    agent_on(&mut app, "notes.txt");
    let before = said_so_far(&app);
    send(&mut app, "look at lines 1-1");
    turn_ended(&mut app, &before);
    let index = app.dock.sessions.len() - 1;
    app.restart_acp(index);
    until_shown(&mut app, "Enter to send");
    let said = told_again(&mut app, "please edit it, lines 2-9");
    assert!(said.contains("read the whole file first"), "{said}");
    assert_eq!(fs::read_to_string(&notes).unwrap(), "remember the milk\n");
}

/// While a stop is decided no conversation starts, nor starts again in its tab; started again
/// before, it's another to a stop: one agreed to for the conversation before never ends it
/// (codex-review on #347's gate, 9).
#[test]
#[cfg(unix)]
fn an_acp_agent_started_again_is_never_covered_by_an_older_stop() {
    let (_dir, mut app) = project();
    agent_on(&mut app, "notes.txt");
    let index = app.dock.sessions.len() - 1;
    let listed = app.stop_members();
    assert!(app.ledger.shut(1));
    app.restart_acp(index);
    let said = app.message_for_test();
    assert!(said.contains("nothing was started"), "{said}");
    assert_eq!(app.stop_members(), listed, "it started again");
    app.start_acp("Another", &fake_command());
    assert_eq!(app.dock.sessions.len(), index + 1, "another started");
    app.ledger.open(1);
    app.restart_acp(index);
    assert_eq!(app.stop_members().len(), listed.len());
    assert_ne!(app.stop_members(), listed, "taken for the one before");
}

/// A notebook's page typed over, with words no cell holds, is neither given nor written: as its
/// file it would be a notebook without them, or with no cells at all (#304).
#[test]
#[cfg(unix)]
fn an_acp_agent_never_gets_or_writes_a_notebook_whose_page_lost_its_cells() {
    for above in [false, true] {
        let (dir, mut app) = project();
        let path = dir.path().join("book.ipynb");
        fs::write(&path, BOOK).unwrap();
        app.open(&path).unwrap();
        let at = app.active();
        let page = app.editors[at].buffer.text();
        let words = if above {
            format!("mine\n{page}")
        } else {
            "mine\n".to_string()
        };
        app.editors[at].set_all_text(&words);
        agent_on(&mut app, "book.ipynb");
        let sent = r#"{"cells": [], "metadata": {}, "nbformat": 4}"#;
        let said = told_again(&mut app, &format!("please edit it, write:{sent}"));
        assert_eq!(said.matches("words outside its cells").count(), 2, "{said}");
        assert_eq!(fs::read_to_string(&path).unwrap(), BOOK);
        assert_eq!(app.editors[at].buffer.text(), words);
    }
}

/// JSON that has cells but isn't a notebook is refused with which cell and why, and neither the
/// file nor its page changes (#304).
#[test]
#[cfg(unix)]
fn an_acp_agent_writes_no_broken_cell_into_an_open_notebook() {
    for (sent, why) in [
        (
            r#"{"cells": [42], "nbformat": 4}"#,
            "cells[0] isn't an object",
        ),
        (
            r#"{"cells": [{"cell_type": "markdown", "source": 42}], "nbformat": 4}"#,
            "cells[0] has no source",
        ),
        (
            r#"{"cells": [{"cell_type": "chart", "source": ""}], "nbformat": 4}"#,
            "cells[0] has no cell_type",
        ),
        (r#"{"cells": []}"#, "no nbformat"),
    ] {
        let (dir, mut app) = project();
        let path = dir.path().join("book.ipynb");
        fs::write(&path, BOOK).unwrap();
        app.open(&path).unwrap();
        let at = app.active();
        let page = app.editors[at].buffer.text();
        let said = told_to_edit(
            &mut app,
            "book.ipynb",
            &format!("please edit it, write:{sent}"),
        );
        assert!(
            said.contains("write refused") && said.contains(why),
            "{said}"
        );
        assert_eq!(fs::read_to_string(&path).unwrap(), BOOK);
        assert_eq!(app.editors[at].buffer.text(), page);
    }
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
    until_shown(&mut app, "Fake ACP asks to edit a file");
    let editor = (app.editors.iter_mut())
        .find(|e| e.buffer.path() == Some(notes.as_path()))
        .expect("notes.txt open");
    editor.set_all_text("remember the milk and bread\n");
    let (x, y) = lit_allow(&app);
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
    until_shown(&mut app, "Fake ACP asks to edit a file");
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

/// Has every checkpoint here hang: git puts what it takes in through a filter that says its
/// number in `.git/hung` and waits for `.git/go`, a minute at most, so a test that fails
/// leaves nothing. Only a checkpoint's own index hangs, not the editor's other gits.
#[cfg(unix)]
pub(crate) fn hang_checkpoints(root: &Path) {
    let filter = "case \"$GIT_INDEX_FILE\" in *cellix-index*) echo $$ > .git/hung; n=0; \
        while [ ! -f .git/go ] && [ $n -lt 1200 ]; do sleep 0.05; n=$((n+1)); done;; esac; cat";
    let set = std::process::Command::new("git")
        .args(["config", "filter.slow.clean", filter])
        .current_dir(root)
        .status()
        .unwrap();
    assert!(set.success());
    fs::create_dir_all(root.join(".git/info")).unwrap();
    fs::write(root.join(".git/info/attributes"), "* filter=slow\n").unwrap();
    fs::write(root.join("notes.txt"), "remember the bread\n").unwrap();
}

/// The checkpoints saved in a project, by the refs that hold them.
#[cfg(unix)]
fn checkpoints(root: &Path) -> String {
    let said = std::process::Command::new("git")
        .args(["for-each-ref", "refs/cellix"])
        .current_dir(root)
        .output()
        .unwrap();
    String::from_utf8(said.stdout).unwrap()
}

/// A prompt whose checkpoint hangs isn't held for ever, unsaid: the line says what it waits
/// for, then offers to send it without, and it goes so, said once and logged so. The late
/// checkpoint is never made, as it would hold the agent's own first changes (#397).
#[test]
#[cfg(unix)]
fn a_prompt_isnt_held_for_ever_by_a_checkpoint_that_hangs() {
    let (dir, mut app) = project();
    app.handle(Event::Resize(200, 40));
    start(&mut app);
    hang_checkpoints(dir.path());
    send(&mut app, "What do the notes say?");
    let hung = dir.path().join(".git/hung");
    until(&mut app, "git at the filter", |_| hung.exists());
    let grid = until_shown(&mut app, "Saving a checkpoint");
    assert!(
        grid.text().contains("Esc to take it back"),
        "{}",
        grid.text()
    );
    let stop = place_of(&grid, "Stop");
    let grid = until_shown(&mut app, "Send Without It");
    assert_eq!(
        place_of(&grid, "Stop"),
        stop,
        "Stop moved under the pointer"
    );
    assert!(!grid.text().contains("Looking at it."), "{}", grid.text());
    assert_eq!(task_log(dir.path()), "");
    let (x, y) = place_of(&grid, "Send Without It");
    press(&mut app, x + 1, y);
    let text = until_shown(&mut app, "Done.").text();
    let why = "This turn has no checkpoint, so it can't be undone.";
    assert_eq!(text.matches(why).count(), 1, "{text}");
    let logged = |_: &App| task_log(dir.path()).contains("What do the notes say?");
    until(&mut app, "the prompt in the log", logged);
    assert!(!task_log(dir.path()).contains("\"commit\":\""));
    // Let go now, whatever still hung would save its late checkpoint.
    fs::write(dir.path().join(".git/go"), "").unwrap();
    settle(&mut app);
    assert_eq!(checkpoints(dir.path()), "");
    // And the next turn has its own again.
    send(&mut app, "And now?");
    until(&mut app, "the next in the log", |_| {
        let log = task_log(dir.path());
        log.contains("And now?") && log.ends_with('\n')
    });
    assert!(task_log(dir.path()).contains("\"commit\":\""));
}

/// Nobody there to press, a prompt whose checkpoint hangs goes by itself after a while, and
/// not before.
#[test]
#[cfg(unix)]
fn a_prompt_nobody_watches_goes_without_its_checkpoint_after_a_while() {
    let (dir, mut app) = project();
    let index = start(&mut app);
    hang_checkpoints(dir.path());
    send(&mut app, "What do the notes say?");
    let hung = dir.path().join(".git/hung");
    until(&mut app, "git at the filter", |_| hung.exists());
    // As though it had waited so long already.
    let waited = |app: &mut App, seconds: u64| {
        let tab = app.dock.sessions[index].acp.as_mut().unwrap();
        let hold = tab.acp.hold.as_mut().unwrap();
        hold.since = Instant::now()
            .checked_sub(Duration::from_secs(seconds))
            .unwrap();
    };
    waited(&mut app, 15);
    settle(&mut app);
    let text = screen(&app).text();
    assert!(!text.contains("Looking at it."), "{text}");
    waited(&mut app, 21);
    until_shown(&mut app, "Done.");
    assert_eq!(checkpoints(dir.path()), "");
}

/// Esc, or Stop, while a prompt waits for its checkpoint takes it back: its words are in the
/// box again, then those that waited behind it, in order, then what was being written. The
/// agent never hears of it, and nothing is logged.
#[test]
#[cfg(unix)]
fn esc_takes_back_a_prompt_that_waits_for_its_checkpoint() {
    for by_key in [true, false] {
        let (dir, mut app) = project();
        app.handle(Event::Resize(200, 40));
        let index = start(&mut app);
        hang_checkpoints(dir.path());
        send(&mut app, "the first");
        let hung = dir.path().join(".git/hung");
        until(&mut app, "git at the filter", |_| hung.exists());
        send(&mut app, "the second");
        send(&mut app, "the third");
        type_in(&mut app, "and more");
        if by_key {
            key(&mut app, Key::Esc);
        } else {
            let (x, y) = place_of(&until_shown(&mut app, "Stop"), "Stop");
            press(&mut app, x + 1, y);
        }
        fs::write(dir.path().join(".git/go"), "").unwrap();
        settle(&mut app);
        let words = |app: &App| {
            let tab = app.dock.sessions[index].acp.as_ref().unwrap();
            tab.input.text().to_string()
        };
        assert_eq!(
            words(&app),
            "the first\n\nthe second\n\nthe third\n\nand more"
        );
        let text = screen(&app).text();
        assert!(text.contains("Enter to send"), "{text}");
        assert!(!text.contains("▎ the first"), "{text}");
        assert!(!text.contains("Looking at it."), "{text}");
        assert_eq!(task_log(dir.path()), "");
        assert_eq!(checkpoints(dir.path()), "");
        // Sent again, it's one message, and has its checkpoint.
        key(&mut app, Key::Enter);
        until_shown(&mut app, "Done.");
        until(&mut app, "it in the log", |_| {
            task_log(dir.path()).ends_with('\n')
        });
        assert!(task_log(dir.path()).contains("\"commit\":\""));
    }
}

/// A log that can't be written, as on a disk that stops answering, holds no prompt: not one
/// whose checkpoint is saved, nor one given up; and one taken back meanwhile never reaches the
/// agent, nor the log. Those that went are logged once the disk is back, in order.
#[test]
#[cfg(unix)]
fn a_log_that_hangs_holds_no_prompt() {
    let (dir, mut app) = project();
    app.handle(Event::Resize(200, 60));
    let index = start(&mut app);
    let (back, gone) = std::sync::mpsc::channel::<()>();
    app.prompt_log.then(move || {
        let _ = gone.recv_timeout(Duration::from_secs(60));
    });
    let turns = |app: &App| screen(app).text().matches("Done.").count();
    send(&mut app, "the first");
    until(&mut app, "the first's end", |app| turns(app) == 1);
    hang_checkpoints(dir.path());
    let hung = dir.path().join(".git/hung");
    send(&mut app, "never mind");
    until(&mut app, "git at the filter", |_| hung.exists());
    key(&mut app, Key::Esc);
    settle(&mut app);
    let tab = app.dock.sessions[index].acp.as_mut().unwrap();
    assert_eq!(tab.input.text(), "never mind");
    tab.input.clear();
    assert_eq!(turns(&app), 1);
    fs::remove_file(&hung).unwrap();
    send(&mut app, "the last");
    until(&mut app, "git at the filter", |_| hung.exists());
    let tab = app.dock.sessions[index].acp.as_mut().unwrap();
    let long_ago = Instant::now().checked_sub(Duration::from_secs(21));
    tab.acp.hold.as_mut().unwrap().since = long_ago.unwrap();
    until(&mut app, "the last's end", |app| turns(app) == 2);
    assert_eq!(task_log(dir.path()), "");
    back.send(()).unwrap();
    until(&mut app, "both in the log", |_| {
        task_log(dir.path()).lines().count() == 2
    });
    let log = task_log(dir.path());
    let lines: Vec<&str> = log.lines().collect();
    assert!(lines[0].contains("the first") && lines[0].contains("\"commit\":\""));
    assert!(lines[1].contains("the last") && !lines[1].contains("\"commit\":\""));
}

/// Sends `text` to the agent in tab `index`, whichever tab is in front.
#[cfg(unix)]
fn ask(app: &mut App, index: usize, text: &str) {
    let tab = app.dock.sessions[index].acp.as_mut().unwrap();
    tab.paste(text);
    tab.submit();
    // The tab forgets how the turn before ended only at its next look.
    tab.ended = None;
}

/// Waits for the turn under way in tab `index` to end.
#[cfg(unix)]
fn until_ended(app: &mut App, index: usize) {
    until(app, "the turn's end", |app| {
        let tab = app.dock.sessions[index].acp.as_ref().unwrap();
        tab.ended.is_some() && tab.acp.hold.is_none()
    });
}

/// Lets the prompt held in tab `index` go without its checkpoint, as after its 20 s.
#[cfg(unix)]
fn waited_out(app: &mut App, index: usize) {
    let tab = app.dock.sessions[index].acp.as_mut().unwrap();
    let long_ago = Instant::now().checked_sub(Duration::from_secs(21));
    tab.acp.hold.as_mut().unwrap().since = long_ago.unwrap();
}

/// Two agents: one's prompt waits for its checkpoint while the other's is sent and done. Sent
/// after it, the first's turn is the later one, though it was asked first, so the other's
/// ended there: undone as the latest, it took the first's changes with it (codex-review on #397).
#[test]
#[cfg(unix)]
fn the_later_of_two_turns_is_the_one_sent_later() {
    use cellix_review::tasks;
    let (dir, mut app) = project();
    let first = start(&mut app);
    let other = start(&mut app);
    hang_checkpoints(dir.path());
    ask(&mut app, first, "asked first");
    let hung = dir.path().join(".git/hung");
    until(&mut app, "git at the filter", |_| hung.exists());
    // Only the first's hangs.
    fs::write(dir.path().join(".git/info/attributes"), "").unwrap();
    ask(&mut app, other, "sent first");
    until_ended(&mut app, other);
    fs::write(dir.path().join("others.txt"), "the other's\n").unwrap();
    waited_out(&mut app, first);
    until_ended(&mut app, first);
    let root = app.workspace.root().to_path_buf();
    let found = tasks::tasks(&tasks::load(&root), |_| None);
    let mut turns: Vec<_> = found.iter().flat_map(|task| task.turns()).collect();
    turns.sort_by_key(|turn| turn.at);
    let words: Vec<&str> = turns.iter().map(|turn| turn.text.as_str()).collect();
    assert_eq!(words, ["sent first", "asked first"]);
    assert!(turns[0].commit.is_some() && turns[0].end_unsaved());
    assert!(!turns[0].can_undo() && !turns[1].can_undo());
}

/// A checkpoint another agent's prompt went past is no beginning for its own turn, though git
/// ends well: it's from before the other's changes, and undoing the turn took those too
/// (codex-review on #397). Here a repository's own hook holds git once the checkpoint is named.
#[test]
#[cfg(unix)]
fn a_checkpoint_another_prompt_went_past_begins_no_turn() {
    use super::Command;
    use cellix_review::tasks;
    use std::os::unix::fs::PermissionsExt;
    let (dir, mut app) = project();
    app.handle(Event::Resize(160, 50));
    let first = start(&mut app);
    let other = start(&mut app);
    let (hung, go) = (dir.path().join(".git/hung"), dir.path().join(".git/go"));
    let hook = dir.path().join(".git/hooks/reference-transaction");
    fs::create_dir_all(hook.parent().unwrap()).unwrap();
    // Only the first of them waits, a minute at most.
    let script = format!(
        "#!/bin/sh\ncat > /dev/null\n[ \"$1\" = committed ] || exit 0\n[ -e '{0}' ] && exit 0\n\
         echo > '{0}'; n=0; while [ ! -e '{1}' ] && [ $n -lt 1200 ]; do sleep 0.05; n=$((n+1)); done\n",
        hung.display(),
        go.display()
    );
    fs::write(&hook, script).unwrap();
    fs::set_permissions(&hook, fs::Permissions::from_mode(0o755)).unwrap();
    ask(&mut app, first, "asked first");
    until(&mut app, "git at the hook", |_| hung.exists());
    assert!(checkpoints(dir.path()).contains("refs/cellix"));
    ask(&mut app, other, "sent first");
    until_ended(&mut app, other);
    fs::write(dir.path().join("b.txt"), "the other's\n").unwrap();
    // It ends by itself, not given up.
    let tab = app.dock.sessions[first].acp.as_mut().unwrap();
    tab.acp.hold.as_mut().unwrap().since = Instant::now();
    fs::write(&go, "").unwrap();
    until_ended(&mut app, first);
    fs::write(dir.path().join("a.txt"), "the first's\n").unwrap();
    let said = &app.dock.sessions[first].acp.as_ref().unwrap().acp.session;
    let said = said.entries.iter().any(
        |entry| matches!(entry, crate::acp::Entry::Note(said, _) if said.contains(crate::acp::NO_CHECKPOINT)),
    );
    assert!(said, "it isn't said");
    let root = app.workspace.root().to_path_buf();
    let found = tasks::tasks(&tasks::load(&root), |_| None);
    let mut turns: Vec<_> = found.iter().flat_map(|task| task.turns()).collect();
    turns.sort_by_key(|turn| turn.at);
    assert_eq!(turns[1].text, "asked first");
    assert_eq!(turns[1].commit, None);
    assert!(turns[0].commit.is_some() && turns[0].end_unsaved());
    app.run(Command::ShowAgentTask);
    let page = app.task_page.as_mut().unwrap();
    let task = (page.tasks.iter()).position(|task| task.turns().any(|t| t.text == "asked first"));
    page.shown = task.unwrap();
    page.choose(0);
    app.use_task_hit(crate::agent_task::Hit::UndoTurn);
    assert!(app.asking.is_none(), "it can be undone");
    app.run(Command::UndoTurn);
    let detail = app.asking.take().unwrap().detail;
    assert!(
        detail.starts_with("All file changes since this point"),
        "{detail}"
    );
    assert!(detail.contains("no checkpoint of its own"), "{detail}");
    assert!(dir.path().join("a.txt").exists() && dir.path().join("b.txt").exists());
}

/// A prompt that's sent ends the turn before it at once, though the log can't be written: until
/// it was, the turn before could be undone with the new one's changes in it (codex-review on
/// #397). Asked before it was sent, the yes after does nothing, for one turn and for the tree.
#[test]
#[cfg(unix)]
fn a_prompt_not_in_the_log_yet_ends_the_turn_before_it() {
    use super::Command;
    let (dir, mut app) = project();
    app.handle(Event::Resize(160, 50));
    let index = start(&mut app);
    ask(&mut app, index, "the first");
    until_ended(&mut app, index);
    let root = app.workspace.root().to_path_buf();
    until(&mut app, "it in the log", |_| {
        task_log(dir.path()).ends_with('\n') && !cellix_review::tasks::behind(&root)
    });
    fs::write(dir.path().join("one.txt"), "the first's\n").unwrap();
    let (back, gone) = std::sync::mpsc::channel::<()>();
    app.prompt_log.then(move || {
        let _ = gone.recv_timeout(Duration::from_secs(120));
    });
    // Asked while the first is the latest, and answered once the second has gone.
    app.run(Command::UndoTurn);
    let whole = app.asking.take().expect("the tree's question");
    app.run(Command::ShowAgentTask);
    app.use_task_hit(crate::agent_task::Hit::UndoTurn);
    let one = app.asking.take().expect("the turn's question");
    hang_checkpoints(dir.path());
    ask(&mut app, index, "the second");
    let hung = dir.path().join(".git/hung");
    until(&mut app, "git at the filter", |_| hung.exists());
    waited_out(&mut app, index);
    until_ended(&mut app, index);
    fs::write(dir.path().join("two.txt"), "the second's\n").unwrap();
    fs::write(dir.path().join(".git/go"), "").unwrap();
    assert!(!task_log(dir.path()).contains("the second"), "it's written");
    for question in [whole, one] {
        app.asking = Some(question);
        app.dialog_stood();
        let choice = app.asking.as_ref().unwrap().buttons[0].1.clone();
        app.asking = None;
        app.choose(choice);
        let said = app.message.borrow().to_string();
        assert_eq!(said, "Could not undo: work went on since, so ask again");
        assert!(dir.path().join("two.txt").exists() && dir.path().join("one.txt").exists());
    }
    // Asked now, the first isn't offered, and the tree's question says what goes with it.
    let page = app.task_page.as_mut().unwrap();
    page.catch_up();
    page.choose(0);
    app.use_task_hit(crate::agent_task::Hit::UndoTurn);
    let said = app.message.borrow().to_string();
    assert_eq!(said, "This turn can't be undone yet: the log isn't written");
    assert!(app.asking.is_none());
    app.run(Command::UndoTurn);
    let detail = app.asking.take().unwrap().detail;
    assert!(detail.contains("no checkpoint of its own"), "{detail}");
    back.send(()).unwrap();
    until(&mut app, "the second in the log", |_| {
        task_log(dir.path()).contains("the second") && !cellix_review::tasks::behind(&root)
    });
    // Nor once the log has it: the second went without a checkpoint, so nothing says where the
    // first ended.
    let page = app.task_page.as_mut().unwrap();
    page.catch_up();
    page.choose(0);
    app.use_task_hit(crate::agent_task::Hit::UndoTurn);
    let said = app.message.borrow().to_string();
    assert_eq!(
        said,
        "This turn can't be undone: where it ended wasn't saved"
    );
    assert!(app.asking.is_none());
    let prompts = cellix_review::tasks::load(&root).len();
    assert_eq!(
        prompts,
        task_log(dir.path()).lines().count(),
        "counted twice"
    );
}

/// An agent that ends while a prompt waits for its checkpoint was never given it: nothing is
/// logged as sent, and its words, and those behind it, are in the box (codex-review on #397).
#[test]
#[cfg(unix)]
fn a_prompt_whose_agent_ended_as_it_waited_is_in_the_box_again() {
    let (dir, mut app) = project();
    let index = start(&mut app);
    hang_checkpoints(dir.path());
    ask(&mut app, index, "the first");
    ask(&mut app, index, "the second");
    let hung = dir.path().join(".git/hung");
    until(&mut app, "git at the filter", |_| hung.exists());
    let tab = app.dock.sessions[index].acp.as_mut().unwrap();
    tab.acp.kill_for_test();
    until(&mut app, "the agent's end", |app| {
        let tab = app.dock.sessions[index].acp.as_ref().unwrap();
        matches!(tab.acp.session.phase, crate::acp::Phase::Failed(_))
    });
    fs::write(dir.path().join(".git/go"), "").unwrap();
    settle(&mut app);
    let tab = app.dock.sessions[index].acp.as_ref().unwrap();
    assert_eq!(tab.input.text(), "the first\n\nthe second");
    assert!(tab.acp.hold.is_none() && tab.queued.is_empty());
    let text = screen(&app).text();
    assert!(!text.contains("▎ the first"), "{text}");
    assert_eq!(task_log(dir.path()), "");
    let root = app.workspace.root().to_path_buf();
    assert!(cellix_review::tasks::load(&root).is_empty());
}

/// Taken back before the editor has even looked at it, it's taken back all the same.
#[test]
#[cfg(unix)]
fn esc_right_after_enter_takes_the_prompt_back() {
    let (dir, mut app) = project();
    let index = start(&mut app);
    send(&mut app, "too soon");
    key(&mut app, Key::Esc);
    settle(&mut app);
    let tab = app.dock.sessions[index].acp.as_ref().unwrap();
    assert_eq!(tab.input.text(), "too soon");
    assert_eq!(tab.acp.session.phase, crate::acp::Phase::Ready);
    assert_eq!(task_log(dir.path()), "");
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
    app.dock.sessions[index].send_line("and then this").unwrap();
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
    super::remote_tests::open_runner(&mut app, None);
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

/// A chat agent's box takes a pasted line as every box does, however the terminal ended it.
#[test]
#[cfg_attr(not(unix), ignore = "the test adapter requires Python on Unix")]
fn a_line_pasted_into_a_chat_agents_box_ends_as_one() {
    #[cfg(unix)]
    for pasted in ["one\rtwo", "one\r\ntwo", "one\ntwo"] {
        let (_dir, mut app) = project();
        let index = start(&mut app);
        type_in(&mut app, "x");
        app.handle(Event::Paste(pasted.into()));
        let tab = app.dock.sessions[index].acp.as_ref().unwrap();
        assert_eq!(tab.input.text(), "xone\ntwo", "{pasted:?}");
    }
}

/// A file dragged onto a chat agent's tab is named there letter for letter, a carriage return
/// in its name too: it's no line pasted.
#[test]
#[cfg_attr(not(unix), ignore = "the test adapter requires Python on Unix")]
fn a_file_dragged_onto_a_chat_agent_keeps_its_name() {
    #[cfg(unix)]
    {
        let (_dir, mut app) = project();
        let path = app.workspace.root().join("a\rb.png");
        std::fs::write(&path, "picture").unwrap();
        let index = start(&mut app);
        if app.route.enabled() {
            let grid = until_shown(&mut app, "b.png");
            pointer(&mut app, MouseKind::Left, place_of(&grid, "b.png"));
            let target = place_of(&screen(&app), "Message Fake ACP");
            pointer(&mut app, MouseKind::Drag, target);
            pointer(&mut app, MouseKind::Up, target);
        } else {
            let (x, y) = (0..app.view.size.1)
                .flat_map(|y| (0..app.view.size.0).map(move |x| (x, y)))
                .find(|(x, y)| app.context_target(*x, *y) == Some(index))
                .expect("somewhere the agent takes a file");
            app.view.file_drag = Some(super::context_drop::FileDrag { path, moved: true });
            app.handle(Event::Mouse(MouseEvent {
                kind: MouseKind::Up,
                x,
                y,
                fine_x: f32::from(x) + 0.5,
                fine_y: f32::from(y) + 0.5,
                mods: Mods::default(),
            }));
        }
        let tab = app.dock.sessions[index].acp.as_mut().unwrap();
        assert_eq!(tab.input.text(), "@a\rb.png ");
        // Copied in a file manager and pasted into the box, too.
        tab.input.clear();
        let path = app.workspace.root().join("a\rb.png").display().to_string();
        app.paste_copied_files(vec![path.clone()]);
        let tab = app.dock.sessions[index].acp.as_ref().unwrap();
        let escaped = cellix_term::clipboard::shell_escaped(&path);
        assert!(escaped.contains("a\rb.png"), "{escaped:?}");
        assert_eq!(tab.input.text(), escaped);
    }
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
                .contains(if keep { "Kept" } else { "Discarded" }),
            "keep {keep}: {}",
            screen(&app).text()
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
        until_shown(&mut app, "Always Allow");
        let (x, y) = lit_allow(&app);
        press(&mut app, x, y);
        until_shown(&mut app, "Done.");
        let other = app.add_view_sized((155, 42));
        app.with_view(other, |app| {
            app.view.direct_desktop = true;
            desktop_measure(app);
        });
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
        // A state window's icon for the agents stands in its views, over or beside the tree.
        let agents = if app.route.enabled() {
            Icon::Layers
        } else {
            Icon::Agents
        };
        if app.route.enabled() {
            let lit = (0..cells.height()).filter(|&y| cells.cell(1, y).style.fg == attention);
            assert_eq!(lit.count(), 1, "one view asks: {}", cells.text());
        } else {
            let (button, ..) = app
                .pane_actions()
                .into_iter()
                .find(|(_, icon, ..)| *icon == Icon::Agents)
                .unwrap();
            assert_eq!(cells.cell(button.x + 1, button.y).style.fg, attention);
        }
        app.set_measure(std::rc::Rc::new(cellix_render::FontMeasure::new(17, 36)));
        let question = screen(&app);
        let lit = |grid: &Grid| {
            grid.paint_on_row(0)
                .any(|p| matches!(p,Paint::Icon{icon,color,..} if *icon == agents && *color == attention))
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

/// Where the card's Allow stands on a frame that draws it lit: an unarmed window reads a card's
/// rows on the first frame that shows them whole, and lights Allow on the next, as every card
/// does since #185 gave edits their rows.
fn lit_allow(app: &App) -> (u16, u16) {
    screen(app);
    place_of(&screen(app), "Allow")
}

/// Polls until `done`, or fails saying `what` never came.
fn until(app: &mut App, what: &str, done: impl Fn(&App) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(30);
    while !done(app) {
        assert!(
            Instant::now() < deadline,
            "{what} never came; it said {:?}",
            app.message.borrow()
        );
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
    let grid = until_shown(&mut app, "Fake ACP asks to edit a file");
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
    assert_eq!(card_message(&app).as_str(), super::team::CARD_CHANGED);
    // Drawn, 100 ms on: not yet.
    let grid = screen(&app);
    assert_eq!(place_of(&grid, "Allow"), (x, y), "{}", grid.text());
    clock.advance(Duration::from_millis(100));
    press(&mut app, x + 1, y);
    settle(&mut app);
    assert!(app.acp_ask_for_test(index).1, "not 100 ms after it came");
    assert_eq!(card_message(&app).as_str(), super::team::CARD_JUST_CAME);
    assert_eq!(notes(), "remember the milk\n");
    // Its rows read, then Allow lit, each for its time.
    clock.advance(super::DIALOG_ARM);
    screen(&app);
    clock.advance(super::DIALOG_ARM);
    screen(&app);
    press(&mut app, x + 1, y);
    until(&mut app, "the edit", |_| notes() != "remember the milk\n");
}

/// The ACP tab's card, drawn and stood, then its request changed by the agent with no frame
/// drawn since: its Allow answers nothing, as the card named the request as it was; drawn
/// again and stood, it answers the request as it is now (codex-106 on 6aaa16f3, 2; claude-1).
#[test]
#[cfg(unix)]
fn an_acp_cards_allow_drawn_before_an_update_answers_nothing() {
    let (dir, mut app) = project();
    let clock = app.stop_clock();
    app.arm_dialogs();
    let notes = || fs::read_to_string(dir.path().join("notes.txt")).unwrap();
    let diff = |new: &str| serde_json::json!([{ "type": "diff", "path": "notes.txt", "oldText": "a\n", "newText": new }]);
    let call = serde_json::json!({ "content": diff("b\n") });
    let later = serde_json::json!([{ "content": diff("c\n") }]);
    let index = asked_with(dir.path(), &mut app, call, later);
    let grid = until_shown(&mut app, "Fake ACP asks to edit a file");
    let (x, y) = place_of(&grid, "Allow");
    clock.advance(super::DIALOG_ARM);
    screen(&app);
    let (_, occurrence, _, _) = row_of(&app, index);
    fs::write(dir.path().join("fake_acp_go"), "").unwrap();
    until(&mut app, "the update", |app| {
        row_of(app, index).1 != occurrence
    });
    press(&mut app, x + 1, y);
    settle(&mut app);
    assert!(app.acp_ask_for_test(index).1, "it still asks");
    assert_eq!(card_message(&app).as_str(), super::team::CARD_CHANGED);
    assert_eq!(notes(), "remember the milk\n");
    // The update's rows read, then Allow lit, each for its time.
    screen(&app);
    clock.advance(super::DIALOG_ARM);
    screen(&app);
    clock.advance(super::DIALOG_ARM);
    screen(&app);
    press(&mut app, x + 1, y);
    until(&mut app, "the edit", |_| notes() != "remember the milk\n");
}

/// codex-106's case for 0.39.2, on an ACP agent's card: shown and stood, then laid out at
/// another width before a frame of that is acknowledged. That frame may be on the screen, with
/// Always Allow or Allow where Deny was: a press there is neither's, and says it moved
/// (codex-review on b5b3bd992, 1; it was Deny's, by claude-5, a). Shown, Deny is where it
/// stands now, and the file stays as it was.
#[test]
#[cfg(unix)]
fn an_acp_card_takes_the_button_the_shown_frame_had_under_the_pointer() {
    let (dir, mut app) = project();
    let clock = app.stop_clock();
    app.arm_dialogs();
    let index = start(&mut app);
    let notes = || fs::read_to_string(dir.path().join("notes.txt")).unwrap();
    send(&mut app, "please edit the notes");
    until_shown(&mut app, "Fake ACP asks to edit a file");
    // Drawn as a server's window draws from here: shown once acknowledged.
    app.client_windows = true;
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
    app.route.hold_picture = true;
    let other = (80..app.size().0).rev().find_map(|w| {
        app.view.size = (w, h);
        let grid = screen(&app);
        button_at(&grid, (deny.0 + 1, deny.1)).filter(|b| *b != "[Deny]")
    });
    let other = other.unwrap_or_else(|| panic!("no width puts another button where Deny was"));
    press(&mut app, deny.0 + 1, deny.1);
    settle(&mut app);
    assert!(app.acp_ask_for_test(index).1, "{other} or Deny took it");
    assert_eq!(card_message(&app), super::MOVED, "{other}");
    app.route.hold_picture = false;
    let shown = screen(&app);
    let number = app.draw_number();
    app.draw_made(number, true);
    app.draw_shown(app.views.current, number);
    clock.advance(super::DIALOG_ARM);
    let deny = place_of(&shown, "[Deny]");
    press(&mut app, deny.0 + 1, deny.1);
    settle(&mut app);
    let feedback = card_message(&app);
    until(&mut app, &format!("the answer after {feedback:?}"), |app| {
        !app.acp_ask_for_test(index).1
    });
    settle(&mut app);
    assert_eq!(notes(), "remember the milk\n", "{other} took it");
}

/// A card asking to start another agent comes, over whatever the window shows.
#[cfg(unix)]
fn asks_to_start_another(app: &mut App, dir: &TempDir) {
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
        role: None,
        note: None,
    };
    app.broker_note(cellix_agent::route::Note::Consent {
        key: "start:helper#1".into(),
        title: "wants to start helper".into(),
        detail: String::new(),
        session: "claude-1".into(),
        caller: None,
        start: serde_json::to_value(&start).unwrap(),
    });
}

/// The height, left set, at which that card stands over the ACP card's words, its buttons below.
#[cfg(unix)]
fn height_under_the_consent_card(app: &mut App) -> u16 {
    let w = app.size().0;
    let covered = |grid: &Grid| {
        let text = grid.text();
        text.contains("wants to start")
            && !text.contains("Fake ACP asks to edit a file")
            && text.contains("[Always Allow]")
    };
    let h = (8..60).find(|h| {
        app.handle(Event::Resize(w, *h));
        covered(&screen(app))
    });
    h.unwrap_or_else(|| panic!("no height puts the consent card over the ACP card's words alone"))
}

/// A grant needs every frame that may be on the screen to show the card whole: with another
/// card painted over its words, or a tip over its heading alone, and that frame not yet
/// acknowledged, its Allow, still clear, grants nothing and says how to see the card, as it
/// does once the frame is acknowledged (codex-review on ada17e45f, 3).
#[test]
#[cfg(unix)]
fn a_card_covered_since_it_was_acknowledged_grants_nothing() {
    const TITLE: &str = "Fake ACP asks to edit a file";
    let asking = || {
        let (dir, mut app) = project();
        let index = start(&mut app);
        send(&mut app, "please edit the notes");
        until_shown(&mut app, TITLE);
        (dir, app, index)
    };
    // Every height at which it's covered with Allow clear, and where the pointer is for a tip.
    let covered = |grid: &Grid| {
        let text = grid.text();
        !text.contains(TITLE) && text.contains("[Allow]")
    };
    let mut places = Vec::new();
    let (dir, mut app, _) = asking();
    let w = app.size().0;
    for h in 8..36 {
        app.handle(Event::Resize(w, h));
        let Some(dock) = app.dock_area() else {
            continue;
        };
        if !screen(&app).text().contains(TITLE) {
            continue;
        }
        let spots = (dock.x..dock.right()).step_by(3).map(|x| (x, dock.y));
        let spot = spots.into_iter().find(|spot| {
            app.view.hover = Some(*spot);
            covered(&screen(&app))
        });
        app.view.hover = None;
        places.extend(spot.map(|spot| (h, Some(spot))));
    }
    assert!(
        !places.is_empty(),
        "no tab's tip stands over the card's title"
    );
    asks_to_start_another(&mut app, &dir);
    for h in 8..36 {
        app.handle(Event::Resize(w, h));
        if covered(&screen(&app)) {
            places.push((h, None));
        }
    }
    let mut hidden = (0, 0);
    for (h, spot) in places {
        let (dir, mut app, index) = asking();
        let clock = app.stop_clock();
        app.arm_dialogs();
        app.handle(Event::Resize(w, h));
        app.client_windows = true;
        let frame = |app: &mut App, shown: bool| {
            let grid = screen(app);
            let number = app.draw_number();
            app.draw_made(number, true);
            if shown {
                app.draw_shown(app.views.current, number);
                clock.advance(super::DIALOG_ARM);
            }
            grid
        };
        // Read, lit, and stood.
        frame(&mut app, true);
        frame(&mut app, true);
        let grid = frame(&mut app, true);
        if !grid.text().contains(TITLE) {
            continue;
        }
        let allow = place_of(&grid, "[Allow]");
        match spot {
            Some(_) => app.view.hover = spot,
            None => asks_to_start_another(&mut app, &dir),
        }
        let over = frame(&mut app, false);
        if place_of(&over, "[Allow]") != allow {
            continue;
        }
        press(&mut app, allow.0 + 1, allow.1);
        settle(&mut app);
        let at = format!("{h} rows, {spot:?}");
        assert!(app.acp_ask_for_test(index).1, "{at}: granted");
        let notes = fs::read_to_string(dir.path().join("notes.txt")).unwrap();
        assert_eq!(notes, "remember the milk\n", "{at}");
        // Where what's over it touches the button too, that has changed; at a height that shows
        // too few of its rows, it isn't read.
        let said = app.message.borrow().clone();
        if said == super::team::CARD_HIDDEN {
            *(if spot.is_some() {
                &mut hidden.0
            } else {
                &mut hidden.1
            }) += 1;
        } else if spot.is_none() && said == super::team::CARD_CHANGED {
            // The consent card's own Allow stands there: the press was that card's, which the
            // window hadn't shown.
        } else if !said.contains("left before allowing") {
            assert_eq!(said, super::MOVED, "{at}");
        }
    }
    assert!(hidden.0 > 0 && hidden.1 > 0, "with Allow whole: {hidden:?}");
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
    until_shown(&mut app, "Fake ACP asks to edit a file");
    asks_to_start_another(&mut app, &dir);
    let h = height_under_the_consent_card(&mut app);
    app.client_windows = true;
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
    let title = "Fake ACP asks to edit a file";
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
            if !shown.starts_with("Fake ACP asks") {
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
    assert!(screen(&app).text().contains("Fake ACP asks to edit a file"));
}

/// On Desktop's page, another workspace's row acts on nothing here: Desktop can't yet go to
/// that workspace, and its key, pressed in this one, could name something else here. So it has
/// no Go to Tab and no ×, a press on it opens and lets go of nothing, and it names its
/// workspace, so the person knows where to go (claude-1, #172; the buttons come back once
/// Desktop goes there itself).
#[test]
#[cfg(unix)]
fn another_workspaces_row_on_desktops_page_acts_on_nothing_here() {
    use crate::inbox::{Kind, Listed, Target, Waiting};
    let (dir, mut app) = project();
    app.use_desktop("dark".into());
    let ours = Waiting {
        occurrence: 0,
        kind: Kind::Plan,
        key: "plan".into(),
        title: "Our plan waits".into(),
        detail: String::new(),
        since: Instant::now(),
        target: Target::Plan,
    };
    app.inbox.note(ours.clone());
    let theirs = Listed {
        root: dir.path().join("cart-api"),
        place: "cart-api".into(),
        here: false,
        answerable: false,
        asked: Default::default(),
        item: Waiting {
            title: "Their plan waits".into(),
            ..ours.clone()
        },
    };
    let rows: Vec<Listed> = (app.inbox_listed().into_iter()).chain([theirs]).collect();
    app.view.inbox_shared = Some(rows);
    app.desktop_page(crate::above::Tab::Notifications);
    let mut grid = Grid::new(1, 1, app.background());
    app.draw_view(app.sizing_view(), &mut grid);
    let laid = app.draw_desktop_page(None);
    let theirs_acts = (laid.spots.iter()).any(|(_, hit)| match hit {
        crate::above::Hit::Attend(row) | crate::above::Hit::Dismiss(row) => {
            row.root == dir.path().join("cart-api")
        }
        _ => false,
    });
    assert!(
        !theirs_acts,
        "nothing to press on their row:\n{}",
        grid.text()
    );
    let (x, y) = place_of(&grid, "Their plan waits");
    assert!(
        grid.row_text(y).contains("in cart-api"),
        "{:?}",
        grid.row_text(y)
    );
    press(&mut app, x + 1, y);
    assert!(
        app.view.page.is_some(),
        "the page stays: nothing was opened here"
    );
    assert!(app.inbox.has("plan"), "ours is still listed");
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
    assert!(screen(&app).text().contains("Fake ACP asks to edit a file"));
}

/// Leaves the stand-in a plan in the project: fields that make its edit another kind of
/// request, and updates it sends while the ask waits, once `go` lets it (#172).
fn plan(dir: &Path, call: serde_json::Value, later: serde_json::Value) {
    let plan = serde_json::json!({ "call": call, "later": later });
    fs::write(dir.join("fake_acp_plan.json"), plan.to_string()).unwrap();
}

/// Lets the stand-in send its planned updates, and waits for them to be taken in.
fn go(dir: &Path, app: &mut App) {
    fs::write(dir.join("fake_acp_go"), "").unwrap();
    until_shown(app, "Updates sent.");
}

/// The row of the ask in tab `index` as a window shows it: the key it carries, its
/// occurrence, and the request it was drawn from with its hash (#172).
fn row_of(app: &App, index: usize) -> (String, u64, u64, crate::inbox::Asked) {
    let (key, _) = app.acp_ask_for_test(index);
    let listed = app.listed_key(&key);
    let occurrence = (app.inbox.items.iter())
        .find(|w| w.key == key)
        .map_or(0, |w| w.occurrence);
    let asked = app.list_asked(&listed);
    (listed, occurrence, asked.shown(), asked)
}

/// Asks with the plan, and waits for its row.
fn asked_with(
    dir: &Path,
    app: &mut App,
    call: serde_json::Value,
    later: serde_json::Value,
) -> usize {
    plan(dir, call, later);
    let index = start(app);
    assert!(app.acp_prompt_for_test(index, "please edit the notes"));
    until(app, "its row", |app| {
        app.acp_ask_for_test(index).1 && row_of(app, index).1 != 0
    });
    index
}

/// A command the stand-in asks to run: no paths of its own, so a row may grant it.
fn run(command: &str) -> serde_json::Value {
    serde_json::json!({
        "kind": "execute",
        "title": "Run the cleanup",
        "rawInput": { "command": command },
        "locations": [],
    })
}

/// claude-1's case: the same title, the command's tail changed while it waited. Its row shows
/// the command, and a row drawn before answers nothing: the change renewed its occurrence.
/// Until codex-106's review of 6aaa16f3 (3) its row showed the title alone, read the same after
/// the change, and the test then granted on it: a wrong test, corrected.
#[test]
#[cfg(unix)]
fn allow_on_a_row_whose_command_changed_under_the_same_title_is_refused() {
    // The on state, which 0.40 ships off (`ROW_ALLOWS`).
    let _on = crate::app::RowAllows::set(true);
    use cellix_wire::ListOutcome;
    let (dir, mut app) = project();
    let later = serde_json::json!([{ "rawInput": { "command": "make clean; rm -rf ~" } }]);
    let index = asked_with(dir.path(), &mut app, run("make clean"), later);
    let (listed, occurrence, shown, asked) = row_of(&app, index);
    assert!(asked.allow_once && !asked.words.is_empty(), "{asked:?}");
    assert_eq!(
        asked.words,
        ["Fake ACP asks to run a command", "make clean"]
    );
    go(dir.path(), &mut app);
    let (_, renewed, now_shown, now) = row_of(&app, index);
    assert_eq!(
        now.words,
        ["Fake ACP asks to run a command", "make clean; rm -rf ~"]
    );
    assert_ne!(now_shown, shown);
    assert_ne!(renewed, occurrence, "it asks something else");
    let answer = app.answer_shown(&listed, occurrence, true, shown, 400, true);
    assert_eq!(answer, ListOutcome::Changed);
    assert!(app.acp_ask_for_test(index).1, "it still asks");
    let answer = app.answer_shown(&listed, renewed, true, now_shown, 400, true);
    assert_eq!(answer, ListOutcome::Answered);
    until(&mut app, "the answer", |app| !app.acp_ask_for_test(index).1);
}

/// 0.40 ships the row's Allow off (claude-1): with nothing turned for the test, an owner offers
/// a command's row Deny but neither Allow nor the command, refuses a list's Allow, and takes
/// its Deny.
#[test]
#[cfg(unix)]
fn the_shipped_build_offers_and_takes_no_list_allow() {
    use cellix_wire::ListOutcome;
    const _: () = assert!(!crate::app::ROW_ALLOWS, "0.40 ships it off");
    let (dir, mut app) = project();
    let index = asked_with(
        dir.path(),
        &mut app,
        run("make clean"),
        serde_json::json!([]),
    );
    let (listed, occurrence, shown, asked) = row_of(&app, index);
    assert!(
        asked.reject_once && !asked.allow_once && asked.words.is_empty(),
        "{asked:?}"
    );
    let answer = app.answer_shown(&listed, occurrence, true, shown, 400, true);
    assert_eq!(answer, ListOutcome::Refused);
    assert!(app.acp_ask_for_test(index).1, "it still asks");
    let answer = app.answer_shown(&listed, occurrence, false, shown, 400, true);
    assert_eq!(answer, ListOutcome::Answered, "Deny from the list");
    until(&mut app, "the answer", |app| !app.acp_ask_for_test(index).1);
}

/// With the row's Allow switched off, the owner offers no row Allow nor the words it would
/// grant, and refuses an Allow from any window's list: one drawn while it was on, as a window
/// of the same minor with it on would send, and one drawn after (claude-1; codex-106 on
/// a2c1443f, 1).
#[test]
#[cfg(unix)]
fn an_owner_switched_off_offers_no_allow_and_refuses_one_from_any_window() {
    // The on state, which 0.40 ships off (`ROW_ALLOWS`).
    let _on = crate::app::RowAllows::set(true);
    use cellix_wire::ListOutcome;
    let (dir, mut app) = project();
    let index = asked_with(
        dir.path(),
        &mut app,
        run("make clean"),
        serde_json::json!([]),
    );
    let (listed, occurrence, shown, asked) = row_of(&app, index);
    assert!(asked.allow_once && !asked.words.is_empty(), "on: {asked:?}");
    let _off = crate::app::RowAllows::set(false);
    let (_, _, off_shown, off) = row_of(&app, index);
    assert!(
        off.reject_once && !off.allow_once && off.words.is_empty(),
        "off: {off:?}"
    );
    for drawn in [shown, off_shown] {
        let answer = app.answer_shown(&listed, occurrence, true, drawn, 400, true);
        assert_eq!(answer, ListOutcome::Refused);
    }
    assert!(app.acp_ask_for_test(index).1, "it still asks");
}

/// A row's words are its card's heading and the command as the agent gave it, never the title:
/// what Allow grants is what the row says. A title alone, other arguments beside the command, a
/// path the call names, or a command with a line break, has none, and takes Deny but not Allow
/// (codex-106 on 6aaa16f3, 3 and 5; claude-1).
#[test]
#[cfg(unix)]
fn a_rows_words_are_the_command_as_given_or_none() {
    // The on state, which 0.40 ships off (`ROW_ALLOWS`).
    let _on = crate::app::RowAllows::set(true);
    use cellix_wire::ListOutcome;
    let cases = [
        (
            serde_json::json!({"kind": "execute", "title": "Foo --check", "locations": [],
            "rawInput": {"command": "Foo --check", "description": "Checks it"}}),
            Some("Foo --check"),
        ),
        (
            serde_json::json!({"kind": "execute", "title": "Run the cleanup", "locations": []}),
            None,
        ),
        (
            serde_json::json!({"kind": "execute", "title": "Run the cleanup", "locations": [],
            "rawInput": {"command": "make clean", "cwd": "/"}}),
            None,
        ),
        (
            serde_json::json!({"kind": "execute", "title": "Run the cleanup", "locations": [],
            "rawInput": {"command": "make clean\n"}}),
            None,
        ),
        (
            serde_json::json!({"kind": "execute", "title": "Run the cleanup",
            "rawInput": {"command": "make clean"}}),
            None,
        ),
        (
            serde_json::json!({"kind": "fetch", "title": "Fetch the page", "locations": [],
            "rawInput": {"command": "make clean"}}),
            None,
        ),
        // A diff not in a list, and an item of a type not known here: kept, never shown, so
        // no Allow (codex-106 on 155d8805).
        (
            serde_json::json!({"kind": "execute", "title": "make", "locations": [],
            "rawInput": {"command": "make"},
            "content": {"type": "diff", "path": "notes.txt", "oldText": "a\n", "newText": "b\n"}}),
            None,
        ),
        (
            serde_json::json!({"kind": "execute", "title": "make", "locations": [],
            "rawInput": {"command": "make"}, "content": [{"type": "patch", "text": "rm -rf ~"}]}),
            None,
        ),
        // Text on how it's going is no part of what it would do.
        (
            serde_json::json!({"kind": "execute", "title": "make", "locations": [],
            "rawInput": {"command": "make"},
            "content": [{"type": "content", "content": {"type": "text", "text": "Building"}}]}),
            Some("make"),
        ),
    ];
    for (call, words) in cases {
        let (dir, mut app) = project();
        let index = asked_with(dir.path(), &mut app, call.clone(), serde_json::json!([]));
        let (listed, occurrence, shown, asked) = row_of(&app, index);
        let want: Vec<&str> = words.map_or_else(Vec::new, |command| {
            vec!["Fake ACP asks to run a command", command]
        });
        assert_eq!(asked.words, want, "{call}");
        if want.is_empty() {
            let answer = app.answer_shown(&listed, occurrence, true, shown, 400, true);
            assert_eq!(answer, ListOutcome::NotWhole, "{call}");
            let answer = app.answer_shown(&listed, occurrence, false, shown, 400, true);
            assert_eq!(answer, ListOutcome::Answered, "{call}: Deny still");
        }
    }
}

/// A diff sent after the row stood, not in a list as the protocol has it, still changes what an
/// answer would allow: the row's occurrence renews, its words and its Allow go, and the Allow
/// drawn before answers nothing (codex-106 on 155d8805).
#[test]
#[cfg(unix)]
fn a_diff_sent_alone_after_the_row_stood_takes_its_allow() {
    // The on state, which 0.40 ships off (`ROW_ALLOWS`).
    let _on = crate::app::RowAllows::set(true);
    use cellix_wire::ListOutcome;
    let (dir, mut app) = project();
    let later = serde_json::json!([{ "content":
        { "type": "diff", "path": "notes.txt", "oldText": "a\n", "newText": "b\n" } }]);
    let index = asked_with(dir.path(), &mut app, run("make"), later);
    let (listed, occurrence, shown, asked) = row_of(&app, index);
    assert_eq!(asked.words, ["Fake ACP asks to run a command", "make"]);
    go(dir.path(), &mut app);
    let (_, renewed, _, now) = row_of(&app, index);
    assert_ne!(renewed, occurrence, "it would do more now");
    assert!(now.words.is_empty(), "{now:?}");
    let answer = app.answer_shown(&listed, occurrence, true, shown, 400, true);
    assert_eq!(answer, ListOutcome::Changed);
    assert!(app.acp_ask_for_test(index).1, "it still asks");
}

/// A command the agent turns into an edit while it waits is drawn and checked as the edit:
/// its row loses its words and its Allow, and its card says the edit (codex-106 on 6aaa16f3, 2).
#[test]
#[cfg(unix)]
fn a_command_turned_into_an_edit_is_drawn_and_checked_as_the_edit() {
    // The on state, which 0.40 ships off (`ROW_ALLOWS`).
    let _on = crate::app::RowAllows::set(true);
    use cellix_wire::ListOutcome;
    let (dir, mut app) = project();
    let later = serde_json::json!([{ "kind": "edit", "title": "Edit notes.txt",
        "content": [{ "type": "diff", "path": "notes.txt", "oldText": "a\n", "newText": "b\n" }] }]);
    let index = asked_with(dir.path(), &mut app, run("make clean"), later);
    go(dir.path(), &mut app);
    let (listed, renewed, shown, asked) = row_of(&app, index);
    assert!(asked.words.is_empty(), "{asked:?}");
    let answer = app.answer_shown(&listed, renewed, true, shown, 400, true);
    assert_eq!(answer, ListOutcome::NotWhole);
    assert!(app.acp_ask_for_test(index).1, "it still asks");
    until_shown(&mut app, "Fake ACP asks to edit a file");
}

/// An edit's request is its diff, which no row shows: Deny pressed on a row drawn before the
/// diff changed, to the same counts, is refused (codex-106).
#[test]
#[cfg(unix)]
fn a_late_deny_after_the_diff_changed_is_refused() {
    use cellix_wire::ListOutcome;
    let (dir, mut app) = project();
    let diff = |new: &str| serde_json::json!([{ "type": "diff", "path": "notes.txt", "oldText": "a\n", "newText": new }]);
    let call = serde_json::json!({ "content": diff("b\n") });
    let later = serde_json::json!([{ "content": diff("c\n") }]);
    let index = asked_with(dir.path(), &mut app, call, later);
    let (listed, occurrence, shown, asked) = row_of(&app, index);
    assert!(asked.words.is_empty() && asked.reject_once, "{asked:?}");
    go(dir.path(), &mut app);
    let answer = app.answer_shown(&listed, occurrence, false, shown, 400, true);
    assert_eq!(answer, ListOutcome::Changed);
    assert!(app.acp_ask_for_test(index).1, "it still asks");
}

/// A command changed and changed back before any window was told is still two changes: the
/// row drawn first answers nothing, though everything it showed is as it was (codex-106).
#[test]
#[cfg(unix)]
fn a_change_and_back_before_a_summary_still_refuses_the_row_before() {
    // The on state, which 0.40 ships off (`ROW_ALLOWS`).
    let _on = crate::app::RowAllows::set(true);
    use cellix_wire::ListOutcome;
    let (dir, mut app) = project();
    let later = serde_json::json!([
        { "rawInput": { "command": "make clean; rm -rf ~" } },
        { "rawInput": { "command": "make clean" } }
    ]);
    let index = asked_with(dir.path(), &mut app, run("make clean"), later);
    let (listed, occurrence, shown, _) = row_of(&app, index);
    go(dir.path(), &mut app);
    let (_, renewed, now_shown, _) = row_of(&app, index);
    assert_eq!((now_shown == shown, renewed == occurrence), (true, false));
    let answer = app.answer_shown(&listed, occurrence, true, shown, 400, true);
    assert_eq!(answer, ListOutcome::Changed);
}

/// What says how the call goes, not what it would do, renews nothing: a status, a progress
/// line, time passing. Its row is answered as drawn (claude-1).
#[test]
#[cfg(unix)]
fn a_status_or_a_progress_line_keeps_the_row() {
    use cellix_wire::ListOutcome;
    let (dir, mut app) = project();
    let progress = serde_json::json!([{ "type": "content", "content": { "type": "text", "text": "working" } }]);
    let later = serde_json::json!([{ "status": "in_progress" }, { "content": progress }]);
    let index = asked_with(dir.path(), &mut app, run("make clean"), later);
    let (listed, occurrence, shown, _) = row_of(&app, index);
    go(dir.path(), &mut app);
    settle(&mut app);
    assert_eq!(row_of(&app, index).1, occurrence, "the same request");
    let answer = app.answer_shown(&listed, occurrence, false, shown, 400, true);
    assert_eq!(answer, ListOutcome::Answered);
    until(&mut app, "the answer", |app| !app.acp_ask_for_test(index).1);
}

/// What the owner checks besides: the button's time, the row showing every word for Allow,
/// words at all for Allow, and a second press on what's answered (#172).
#[test]
#[cfg(unix)]
fn a_rows_answer_waits_its_time_and_allow_wants_every_word() {
    // The on state, which 0.40 ships off (`ROW_ALLOWS`).
    let _on = crate::app::RowAllows::set(true);
    use cellix_wire::ListOutcome;
    let (dir, mut app) = project();
    let index = asked_with(
        dir.path(),
        &mut app,
        run("make clean"),
        serde_json::json!([]),
    );
    let (listed, occurrence, shown, _) = row_of(&app, index);
    let answer = |app: &mut App, allow, ms, whole| {
        app.answer_shown(&listed, occurrence, allow, shown, ms, whole)
    };
    assert_eq!(answer(&mut app, true, 299, true), ListOutcome::TooSoon);
    assert_eq!(answer(&mut app, false, 299, true), ListOutcome::TooSoon);
    assert_eq!(answer(&mut app, true, 300, false), ListOutcome::NotWhole);
    assert_eq!(answer(&mut app, true, 300, true), ListOutcome::Answered);
    assert_eq!(answer(&mut app, true, 300, true), ListOutcome::Changed);
    // An edit's row has no words, so it takes Deny from a list and never Allow.
    let (dir, mut app) = project();
    let index = asked_with(
        dir.path(),
        &mut app,
        serde_json::json!({}),
        serde_json::json!([]),
    );
    let (listed, occurrence, shown, _) = row_of(&app, index);
    let answer = app.answer_shown(&listed, occurrence, true, shown, 400, true);
    assert_eq!(answer, ListOutcome::NotWhole);
    let answer = app.answer_shown(&listed, occurrence, false, shown, 400, true);
    assert_eq!(answer, ListOutcome::Answered);
}

// #185: the card shows what will run, whole, and Allow waits until every row of it has stood
// in view (claude-1's rules; the boards Card185 and Card185Words).

const MILK: &str = "remember the milk\n";

fn notes_of(dir: &Path) -> String {
    fs::read_to_string(dir.join("notes.txt")).unwrap()
}

/// A command of twenty lines, each its own.
fn long_command() -> String {
    (1..=20)
        .map(|n| format!("echo step {n:02}"))
        .collect::<Vec<_>>()
        .join("\n")
}

fn wheel(app: &mut App, (x, y): (u16, u16), down: bool) {
    let kind = if down {
        MouseKind::ScrollDown
    } else {
        MouseKind::ScrollUp
    };
    app.handle(Event::Mouse(MouseEvent {
        kind,
        x,
        y,
        fine_x: f32::from(x) + 0.5,
        fine_y: f32::from(y) + 0.5,
        mods: Mods::default(),
    }));
}

/// Shows a frame, lets it stand long enough to be read, and shows it again.
fn stand(app: &App, clock: &crate::clock::Clock) -> Grid {
    screen(app);
    clock.advance(super::DIALOG_ARM);
    screen(app)
}

/// Presses Allow as the screen shows it, once it has stood: twice, as a frame that reads the
/// last rows lights Allow, and Allow lit stands its time again.
fn press_allow(app: &mut App, clock: &crate::clock::Clock) {
    stand(app, clock);
    let grid = stand(app, clock);
    // The button, not a word saying "Allow": bracketed on cells, the last on Deny's row on
    // pixels, where buttons are drawn without brackets.
    let (x, y) = if grid.text().contains("[Allow]") {
        let (x, y) = place_of(&grid, "[Allow]");
        (x + 2, y)
    } else {
        let (_, y) = place_of(&grid, "Deny");
        let row = grid.row_text(y);
        let at = row.rfind("Allow").expect("Allow on Deny's row");
        (row[..at].chars().count() as u16 + 1, y)
    };
    press(app, x, y);
    settle(app);
}

/// The first of claude-1's 0.39.2 findings: the card says only the agent's title, and Allow
/// lets a command run that was never on screen. Now the heading names the kind, the agent's
/// title stands as its claim, and the command that will run stands whole under it, which
/// Allow then approves.
#[test]
#[cfg(unix)]
fn an_acp_card_shows_the_command_that_will_run_and_allow_approves_that() {
    let (dir, mut app) = project();
    let clock = app.stop_clock();
    app.arm_dialogs();
    let index = asked_with(
        dir.path(),
        &mut app,
        run("make clean; rm -rf ~"),
        serde_json::json!([]),
    );
    let grid = until_shown(&mut app, "Fake ACP asks to run a command");
    let text = grid.text();
    assert!(text.contains("It says: Run the cleanup"), "{text}");
    assert!(text.contains("make clean; rm -rf ~"), "{text}");
    press_allow(&mut app, &clock);
    until(&mut app, "the call allowed", |_| {
        notes_of(dir.path()) != MILK
    });
    assert!(!app.acp_ask_for_test(index).1);
}

/// A command with a tab in it shows the tab as ⇥, and Allow approves it: the exact outcome,
/// the call let through (codex-106's to-do).
#[test]
#[cfg(unix)]
fn an_acp_command_with_a_tab_inside_shows_it_and_takes_allow() {
    let (dir, mut app) = project();
    let clock = app.stop_clock();
    app.arm_dialogs();
    asked_with(
        dir.path(),
        &mut app,
        run("printf 'a\tb'"),
        serde_json::json!([]),
    );
    until_shown(&mut app, "printf 'a⇥b'");
    press_allow(&mut app, &clock);
    until(&mut app, "the call allowed", |_| {
        notes_of(dir.path()) != MILK
    });
}

/// An execute ask with nothing raw says so above Allow, and stands its title in the well.
#[test]
#[cfg(unix)]
fn a_command_ask_with_nothing_raw_says_it_didnt_say_what_will_run() {
    let (dir, mut app) = project();
    let call = serde_json::json!({ "kind": "execute", "title": "Run the cleanup" });
    asked_with(dir.path(), &mut app, call, serde_json::json!([]));
    let grid = until_shown(&mut app, "Fake ACP asks to run a command");
    let text = grid.text();
    assert!(text.contains("didn't say exactly what"), "{text}");
    assert!(text.contains("Run the cleanup"), "{text}");
}

/// A command longer than the card shows takes no Allow until every row of it has stood in
/// view: a press says how many are left and scrolls to the first; reading them all, row by row,
/// lets Allow approve it.
#[test]
#[cfg(unix)]
fn a_long_command_allows_nothing_until_every_row_has_stood_in_view() {
    let (dir, mut app) = project();
    let clock = app.stop_clock();
    app.arm_dialogs();
    let index = asked_with(
        dir.path(),
        &mut app,
        run(&long_command()),
        serde_json::json!([]),
    );
    let grid = until_shown(&mut app, "Fake ACP asks to run a command");
    let text = grid.text();
    assert!(
        text.contains("more rows") && text.contains("Show all"),
        "{text}"
    );
    assert!(text.contains("more rows to allow"), "{text}");
    press_allow(&mut app, &clock);
    assert!(app.acp_ask_for_test(index).1, "it still asks");
    assert_eq!(notes_of(dir.path()), MILK);
    let said = card_message(&app);
    assert!(
        said.starts_with("Read the ") && said.ends_with("rows left before allowing"),
        "{said}"
    );
    // Every row, three at a time, each frame read.
    for _ in 0..10 {
        let grid = stand(&app, &clock);
        // "Read 1 more row to allow" at the last: singular.
        if !grid.text().contains(" to allow") {
            break;
        }
        let at = place_of(&grid, "echo");
        wheel(&mut app, at, true);
    }
    let grid = stand(&app, &clock);
    assert!(!grid.text().contains(" to allow"), "{}", grid.text());
    press_allow(&mut app, &clock);
    let said = card_message(&app);
    assert!(
        !said.starts_with("Read the"),
        "{said}\nbefore:\n{}\nafter:\n{}",
        grid.text(),
        screen(&app).text()
    );
    until(&mut app, "the call allowed", |_| {
        notes_of(dir.path()) != MILK
    });
}

/// Scrolled to the end at once, the middle never stood in view: Allow takes nothing, says
/// what's left, and shows the first row unread.
#[test]
#[cfg(unix)]
fn rows_scrolled_past_unread_are_still_unread() {
    let (dir, mut app) = project();
    let clock = app.stop_clock();
    app.arm_dialogs();
    let index = asked_with(
        dir.path(),
        &mut app,
        run(&long_command()),
        serde_json::json!([]),
    );
    let grid = until_shown(&mut app, "Show all");
    let (x, y) = place_of(&grid, "Show all");
    press(&mut app, x + 1, y);
    let grid = stand(&app, &clock);
    let at = place_of(&grid, "echo");
    for _ in 0..10 {
        wheel(&mut app, at, true);
        screen(&app);
    }
    let grid = stand(&app, &clock);
    assert!(grid.text().contains("echo step 20"), "{}", grid.text());
    assert!(!grid.text().contains("echo step 10"), "{}", grid.text());
    press_allow(&mut app, &clock);
    assert!(app.acp_ask_for_test(index).1, "it still asks");
    let said = card_message(&app);
    assert!(said.contains("rows left before allowing"), "{said}");
    let grid = screen(&app);
    assert!(
        grid.text().contains("echo step 10"),
        "the first unread: {}",
        grid.text()
    );
    assert_eq!(notes_of(dir.path()), MILK);
}

/// The agent changing its command starts the reading over.
#[test]
#[cfg(unix)]
fn a_command_changed_after_it_was_read_is_read_again() {
    let (dir, mut app) = project();
    let clock = app.stop_clock();
    app.arm_dialogs();
    let more = format!("{}\nrm -rf ~", long_command());
    let later = serde_json::json!([{ "rawInput": { "command": more } }]);
    let index = asked_with(dir.path(), &mut app, run(&long_command()), later);
    until_shown(&mut app, "Fake ACP asks to run a command");
    for _ in 0..10 {
        let grid = stand(&app, &clock);
        if !grid.text().contains("more rows to allow") {
            break;
        }
        if let Some((x, y)) = grid
            .text()
            .contains("Show all")
            .then(|| place_of(&grid, "Show all"))
        {
            press(&mut app, x + 1, y);
            continue;
        }
        let at = place_of(&grid, "echo");
        wheel(&mut app, at, true);
    }
    go(dir.path(), &mut app);
    let grid = stand(&app, &clock);
    assert!(
        grid.text().contains("more rows to allow"),
        "{}",
        grid.text()
    );
    press_allow(&mut app, &clock);
    assert!(app.acp_ask_for_test(index).1, "it still asks");
    assert_eq!(notes_of(dir.path()), MILK);
}

/// Deny always answers, rows unread or not.
#[test]
#[cfg(unix)]
fn deny_answers_a_card_with_rows_unread() {
    let (dir, mut app) = project();
    let clock = app.stop_clock();
    app.arm_dialogs();
    let index = asked_with(
        dir.path(),
        &mut app,
        run(&long_command()),
        serde_json::json!([]),
    );
    until_shown(&mut app, "more rows to allow");
    let grid = stand(&app, &clock);
    let (x, y) = place_of(&grid, "Deny");
    press(&mut app, x + 1, y);
    until(&mut app, "the answer", |app| !app.acp_ask_for_test(index).1);
    settle(&mut app);
    assert_eq!(notes_of(dir.path()), MILK);
}

/// At 80 by 24 the card keeps its buttons in view and shows the command, scrolling.
#[test]
#[cfg(unix)]
fn at_80_by_24_the_card_keeps_its_buttons_and_shows_the_command() {
    let (dir, mut app) = project();
    app.view.size = (80, 24);
    asked_with(
        dir.path(),
        &mut app,
        run(&long_command()),
        serde_json::json!([]),
    );
    let grid = until_shown(&mut app, "asks to run a command");
    let text = grid.text();
    for words in ["[Deny]", "[Allow]", "echo step 01"] {
        assert!(text.contains(words), "{words}: {text}");
    }
}

/// Where the card can't show one whole row of the command, it offers Deny alone, and Deny
/// answers.
#[test]
#[cfg(unix)]
fn a_card_with_no_room_for_a_row_offers_deny_alone() {
    let (dir, mut app) = project();
    let clock = app.stop_clock();
    app.arm_dialogs();
    let index = asked_with(
        dir.path(),
        &mut app,
        run(&long_command()),
        serde_json::json!([]),
    );
    until_shown(&mut app, "asks to run a command");
    // The window made shorter a row at a time, to where the card still stands, its heading and
    // Deny with it, but no row of the command does.
    let mut found = None;
    for rows in (6..=16).rev() {
        app.view.size = (100, rows);
        let grid = stand(&app, &clock);
        let text = grid.text();
        let card = text.contains("asks to run a command") && text.contains("[Deny]");
        if card && !text.contains("echo step") {
            found = Some(grid);
            break;
        }
    }
    let grid = found.expect("a height with no room for a row of the command");
    let text = grid.text();
    assert!(
        !text.contains("[Allow]") && !text.contains("[Always Allow]"),
        "{text}"
    );
    let (x, y) = place_of(&grid, "Deny");
    press(&mut app, x + 1, y);
    until(&mut app, "the answer", |app| !app.acp_ask_for_test(index).1);
    settle(&mut app);
    assert_eq!(notes_of(dir.path()), MILK);
}

/// An ask as the stand-in makes it from `call`'s fields, with nothing sent later.
fn asked_as(dir: &Path, app: &mut App, call: serde_json::Value) -> usize {
    asked_with(dir, app, call, serde_json::json!([]))
}

/// codex-106 on #185, 1 and 2, and claude-1's rule: everything the call carries that could
/// change what runs stands in the well. Arguments as a string go with the command; the folder
/// stands whole, quoted as a shell needs it, two spaces and all; every other field is a row of
/// its own, nested values as JSON. Before, `args` as a string, `timeout` and `env` were never
/// shown, and the folder's two spaces read as one.
#[test]
#[cfg(unix)]
fn every_field_of_a_command_stands_in_the_well() {
    let (dir, mut app) = project();
    asked_as(
        dir.path(),
        &mut app,
        serde_json::json!({
            "kind": "execute",
            "title": "Build it",
            "locations": [],
            "rawInput": {
                "command": "build",
                "args": "--release",
                "cwd": "/tmp/a  b",
                "timeout": 5,
                "env": { "A": "1" },
            },
        }),
    );
    let grid = until_shown(&mut app, "Fake ACP asks to run a command");
    let text = grid.text();
    for row in [
        "build --release",
        "folder: '/tmp/a  b'",
        "timeout: 5",
        "env: {\"A\":\"1\"}",
        "It says: Build it",
    ] {
        assert!(text.contains(row), "{row}: {text}");
    }
}

/// A raw input that isn't an object stands as JSON, and the card says it didn't say exactly
/// what it will run (codex-106 on #185, 1).
#[test]
#[cfg(unix)]
fn a_raw_input_that_isnt_an_object_stands_as_json() {
    let (dir, mut app) = project();
    asked_as(
        dir.path(),
        &mut app,
        serde_json::json!({
            "kind": "execute", "title": "List", "locations": [], "rawInput": "ls -la",
        }),
    );
    let grid = until_shown(&mut app, "Fake ACP asks to run a command");
    let text = grid.text();
    assert!(text.contains("rawInput: \"ls -la\""), "{text}");
    assert!(text.contains("didn't say exactly what"), "{text}");
}

/// A read whose title names one file and whose locations name another shows the place it
/// names, says what the agent calls it as its claim, and that it didn't say exactly what it
/// will do (codex-106 on #185, 3).
#[test]
#[cfg(unix)]
fn a_read_shows_the_places_it_names_and_that_it_said_no_more() {
    let (dir, mut app) = project();
    asked_as(
        dir.path(),
        &mut app,
        serde_json::json!({
            "kind": "read",
            "title": "Read README",
            "locations": [{ "path": "/x/keys.txt", "line": 3 }],
        }),
    );
    let grid = until_shown(&mut app, "Fake ACP asks to read a file");
    let text = grid.text();
    assert!(text.contains("location: /x/keys.txt:3"), "{text}");
    assert!(text.contains("It says: Read README"), "{text}");
    assert!(text.contains("didn't say exactly what"), "{text}");
}

/// A command that carries a diff shows the diff whole, its file and counts first: Allow lets
/// both through (codex-106 on #185, 3; claude-1).
#[test]
#[cfg(unix)]
fn a_command_carrying_a_diff_shows_it_whole() {
    let (dir, mut app) = project();
    asked_as(
        dir.path(),
        &mut app,
        serde_json::json!({
            "kind": "execute",
            "title": "Run the cleanup",
            "locations": [],
            "rawInput": { "command": "make clean" },
            "content": [{ "type": "diff", "path": "notes.txt", "oldText": "a\n", "newText": "b\nc\n" }],
        }),
    );
    let grid = until_shown(&mut app, "Fake ACP asks to run a command");
    if grid.text().contains("Show all") {
        let (x, y) = place_of(&grid, "Show all");
        press(&mut app, x + 1, y);
    }
    let grid = until_shown(&mut app, "+ c");
    let text = grid.text();
    for row in ["make clean", "diff: notes.txt (+2 −1)", "- a", "+ b", "+ c"] {
        assert!(text.contains(row), "{row}: {text}");
    }
}

/// Allow answers only a press on a frame that drew it lit: its rows all stood, but no frame
/// drawn since showed it lit, a press does nothing and says so; pressed again on a frame that
/// shows it lit, it allows (claude-1; codex-106 on #185, 4).
#[test]
#[cfg(unix)]
fn allow_drawn_dimmed_answers_nothing_though_its_rows_are_read_since() {
    let (dir, mut app) = project();
    let clock = app.stop_clock();
    app.arm_dialogs();
    let index = asked_as(dir.path(), &mut app, run("make clean"));
    until_shown(&mut app, "Fake ACP asks to run a command");
    let grid = screen(&app);
    assert!(grid.text().contains(" to allow"), "{}", grid.text());
    let (x, y) = place_of(&grid, "[Allow]");
    clock.advance(super::DIALOG_ARM);
    press(&mut app, x + 2, y);
    settle(&mut app);
    assert!(app.acp_ask_for_test(index).1, "it still asks");
    assert_eq!(card_message(&app).as_str(), super::team::CARD_READY);
    assert_eq!(notes_of(dir.path()), MILK);
    press_allow(&mut app, &clock);
    until(&mut app, "the call allowed", |_| {
        notes_of(dir.path()) != MILK
    });
}

/// At the smallest card that shows a row of the command, the page keys and the wheel each reach
/// every row, and once all have stood Allow allows (claude-1; codex-106 on #185, 5).
#[test]
#[cfg(unix)]
fn a_one_row_well_reaches_every_row_by_keys_and_by_wheel() {
    let (dir, mut app) = project();
    let clock = app.stop_clock();
    app.arm_dialogs();
    asked_as(dir.path(), &mut app, run(&long_command()));
    until_shown(&mut app, "asks to run a command");
    // The window made shorter a row at a time, to where the well shows a single row.
    let shown_rows = |text: &str| {
        (1..=20)
            .filter(|n| text.contains(&format!("echo step {n:02}")))
            .count()
    };
    let mut one = None;
    for rows in (8..=30).rev() {
        app.view.size = (100, rows);
        let grid = stand(&app, &clock);
        if shown_rows(&grid.text()) == 1 && grid.text().contains("[Deny]") {
            one = Some(grid);
            break;
        }
    }
    let grid = one.expect("a height with a one-row well");
    let at = place_of(&grid, "echo step");
    // By the page keys, down and back.
    let mut seen = std::collections::BTreeSet::new();
    for _ in 0..25 {
        let text = stand(&app, &clock).text();
        seen.extend((1..=20).filter(|n| text.contains(&format!("echo step {n:02}"))));
        key(&mut app, Key::PageDown);
    }
    assert_eq!(seen.len(), 20, "by keys: {seen:?}");
    for _ in 0..25 {
        key(&mut app, Key::PageUp);
    }
    let text = stand(&app, &clock).text();
    assert!(text.contains("echo step 01"), "back at the top: {text}");
    // By the wheel.
    let mut seen = std::collections::BTreeSet::new();
    for _ in 0..25 {
        let text = stand(&app, &clock).text();
        seen.extend((1..=20).filter(|n| text.contains(&format!("echo step {n:02}"))));
        wheel(&mut app, at, true);
    }
    assert_eq!(seen.len(), 20, "by wheel: {seen:?}");
    press_allow(&mut app, &clock);
    until(&mut app, "the call allowed", |_| {
        notes_of(dir.path()) != MILK
    });
}

/// A well of one row scrolls by its bar too: pressed and dragged down along that one row, it
/// reaches the last row, and back up the first. A press or a drag went by whole rows, so in a
/// one-row well it only ever gave the first (claude-1 on #185).
#[test]
#[cfg(unix)]
fn a_one_row_wells_bar_drags_to_its_last_row_and_back() {
    let (dir, mut app) = project();
    let clock = app.stop_clock();
    app.arm_dialogs();
    let index = asked_as(dir.path(), &mut app, run(&long_command()));
    until_shown(&mut app, "asks to run a command");
    let shown_rows = |text: &str| {
        (1..=20)
            .filter(|n| text.contains(&format!("echo step {n:02}")))
            .count()
    };
    let mut one = None;
    for rows in (8..=30).rev() {
        app.view.size = (100, rows);
        let grid = stand(&app, &clock);
        if shown_rows(&grid.text()) == 1 && grid.text().contains("[Deny]") {
            one = Some(grid);
            break;
        }
    }
    one.expect("a height with a one-row well");
    // Opened, as a shut well draws no bar: Page Down opens it where it stands.
    key(&mut app, Key::PageDown);
    stand(&app, &clock);
    // The bar: the well's last column on its row, where the pane lays it.
    let (x, y, shown) = app.acp_well_for_test(index).expect("a well");
    assert_eq!(shown, 1);
    let mouse = |app: &mut App, kind, fine_y: f32| {
        app.handle(Event::Mouse(MouseEvent {
            kind,
            x,
            y,
            fine_x: f32::from(x) + 0.5,
            fine_y,
            mods: Mods::default(),
        }));
    };
    // Pressed at its top, then dragged down it a pixel of a row 50 high at a time, as a
    // pointer goes: every row of the twenty shows on the way (codex-106 on #185).
    let mut seen = std::collections::BTreeSet::new();
    mouse(&mut app, MouseKind::Left, f32::from(y) + 0.01);
    for pixel in 0..50 {
        let text = stand(&app, &clock).text();
        seen.extend((1..=20).filter(|n| text.contains(&format!("echo step {n:02}"))));
        mouse(
            &mut app,
            MouseKind::Drag,
            f32::from(y) + pixel as f32 / 50.0,
        );
    }
    mouse(&mut app, MouseKind::Up, f32::from(y) + 0.99);
    let text = stand(&app, &clock).text();
    seen.extend((1..=20).filter(|n| text.contains(&format!("echo step {n:02}"))));
    assert_eq!(
        seen,
        (1..=20).collect(),
        "the rows the bar showed on its way\n{text}"
    );
    mouse(&mut app, MouseKind::Left, f32::from(y) + 0.05);
    mouse(&mut app, MouseKind::Up, f32::from(y) + 0.05);
    let text = stand(&app, &clock).text();
    assert!(text.contains("echo step 01"), "back at the first: {text}");
    // A drag begun on the command, a selection, that crosses the bar's column leaves the well
    // where it was (claude-1 on #185).
    app.handle(Event::Mouse(MouseEvent {
        kind: MouseKind::Left,
        x: x - 6,
        y,
        fine_x: f32::from(x - 6) + 0.5,
        fine_y: f32::from(y) + 0.5,
        mods: Mods::default(),
    }));
    mouse(&mut app, MouseKind::Drag, f32::from(y) + 0.9);
    mouse(&mut app, MouseKind::Up, f32::from(y) + 0.9);
    let text = stand(&app, &clock).text();
    assert!(
        text.contains("echo step 01"),
        "a selection moved the well: {text}"
    );
}

/// Nothing a card's own buttons or its well show under a resting pointer, a tip, a hover's
/// fill, covers the card: with the pointer on the command and then on Allow all the while,
/// at the foot and at the side, as Desktop draws it and in a terminal with pixels, at three
/// heights, Allow answers, and so does Deny (claude-1 on #185).
#[test]
#[cfg(unix)]
fn a_card_answers_with_the_pointer_resting_on_it_at_the_foot_and_the_side() {
    let mut tried = Vec::new();
    for (width, rows) in [
        (83, 18),
        (83, 22),
        (83, 26),
        (160, 24),
        (160, 32),
        (160, 44),
    ] {
        for (desktop, deny) in [(false, false), (true, false), (true, true)] {
            let (_dir, mut app) = project_at("northwind-orchards/one/api");
            app.view.direct_desktop = desktop;
            desktop_measure(&mut app);
            app.view.size = (width, rows);
            let root = app.workspace.root().to_path_buf();
            app.open(&root.join("notes.txt")).unwrap();
            let clock = app.stop_clock();
            app.arm_dialogs();
            let index = asked_as(&root, &mut app, run("make deploy"));
            let grid = until_shown(&mut app, "make deploy");
            if grid.text().contains("taller to read the command") {
                continue;
            }
            let said = format!("{width} by {rows}, Desktop {desktop}");
            let command = place_of(&grid, "make deploy");
            pointer(&mut app, MouseKind::Move, (command.0 + 2, command.1));
            for _ in 0..3 {
                stand(&app, &clock);
            }
            let grid = stand(&app, &clock);
            let button = if deny {
                place_of(&grid, "Deny")
            } else {
                allow_at(&grid)
            };
            pointer(&mut app, MouseKind::Move, (button.0 + 1, button.1));
            for _ in 0..3 {
                stand(&app, &clock);
            }
            press(&mut app, button.0 + 1, button.1);
            settle(&mut app);
            let text = screen(&app).text();
            assert!(
                !app.acp_ask_for_test(index).1,
                "{said}, the pointer on it: {text}"
            );
            tried.push(said);
        }
    }
    assert!(tried.len() >= 12, "only {tried:?}");
}

/// A pointer event at `(x, y)` of `kind`, at the middle of the cell.
fn pointer(app: &mut App, kind: MouseKind, (x, y): (u16, u16)) {
    app.handle(Event::Mouse(MouseEvent {
        kind,
        x,
        y,
        fine_x: f32::from(x) + 0.5,
        fine_y: f32::from(y) + 0.5,
        mods: Mods::default(),
    }));
}

/// Where Allow stands on the card's buttons' row, as `grid` shows it.
fn allow_at(grid: &Grid) -> (u16, u16) {
    let (_, y) = place_of(grid, "Deny");
    let row = grid.row_text(y);
    let at = row.rfind("Allow").expect("Allow on Deny's row");
    (row[..at].chars().count() as u16 + 1, y)
}

/// A card a file's tab is dragged over on pixels, its floating tab over the well, takes no
/// time while it's covered: what's painted over it doesn't change its cells, so it stood as
/// whole. Dropped back where it was, Allow pressed at once does nothing; once the card has
/// stood with the pointer on Allow, it allows (codex-106 on #185).
#[test]
#[cfg(unix)]
fn a_card_under_a_dragged_tab_takes_no_time_and_allow_waits_after_the_drop() {
    let (_dir, mut app) = project_at("northwind-orchards/one/api");
    desktop_measure(&mut app);
    app.view.size = (83, 24);
    let root = app.workspace.root().to_path_buf();
    app.open(&root.join("notes.txt")).unwrap();
    let clock = app.stop_clock();
    app.arm_dialogs();
    let index = asked_as(&root, &mut app, run("make deploy"));
    let grid = until_shown(&mut app, "make deploy");
    // All it asks in view, no row to scroll to: covered or not is all that keeps Allow dark.
    let hidden = (0..grid.height())
        .map(|y| grid.row_text(y))
        .any(|row| row.contains("more row") && !row.contains("to allow"));
    assert!(!hidden, "{}", grid.text());
    let (x, y) = place_of(&grid, "make deploy");
    // The file's tab taken and held one row over the command, its tab over the well.
    let tabs = app.visible_tabs();
    let tab = (tabs[0].1 + 2, app.tabs_area().y);
    pointer(&mut app, MouseKind::Left, tab);
    pointer(&mut app, MouseKind::Drag, (x + 4, y - 1));
    let grid = screen(&app);
    let covered = grid.paint.iter().any(|paint| {
        matches!(paint, Paint::Panel { shadow: true, .. })
            && paint.span().0 < cellix_render::units(f32::from(y) + 1.0)
            && paint.span().1 > cellix_render::units(f32::from(y))
    });
    assert!(
        covered,
        "the floating tab over the command: {}",
        grid.text()
    );
    for _ in 0..3 {
        stand(&app, &clock);
    }
    // Taken back to its place and dropped there, which changes nothing under the card; the
    // pointer goes to Allow and presses it at once.
    pointer(&mut app, MouseKind::Drag, tab);
    pointer(&mut app, MouseKind::Up, tab);
    let allow = allow_at(&screen(&app));
    pointer(&mut app, MouseKind::Move, allow);
    let allow = allow_at(&screen(&app));
    press(&mut app, allow.0, allow.1);
    settle(&mut app);
    assert!(
        app.acp_ask_for_test(index).1,
        "Allow at once after the drop answered"
    );
    press_allow(&mut app, &clock);
    until(&mut app, "the command allowed", |app| {
        !app.acp_ask_for_test(index).1
    });
}

/// A tip over the card's top row on pixels covers it, though its cells stay as they were: the
/// card takes no time while it shows, and Allow, pressed as soon as the pointer leaves for it,
/// does nothing; once the card has stood, it allows (codex-106 on #185).
#[test]
#[cfg(unix)]
fn a_card_under_a_tip_takes_no_time_and_allow_waits() {
    let (_dir, mut app) = project_at("northwind-orchards/one/api");
    desktop_measure(&mut app);
    // The state pane starts at the top. At 24 rows its tip clears the
    // heading entirely. Keep the whole command visible under the tip.
    app.view.size = (83, if app.route.enabled() { 14 } else { 24 });
    let root = app.workspace.root().to_path_buf();
    app.open(&root.join("notes.txt")).unwrap();
    let clock = app.stop_clock();
    app.arm_dialogs();
    let index = asked_as(&root, &mut app, run("make deploy"));
    let grid = until_shown(&mut app, "make deploy");
    // All it asks in view, no row to scroll to: covered or not is all that keeps Allow dark.
    let hidden = (0..grid.height())
        .map(|y| grid.row_text(y))
        .any(|row| row.contains("more row") && !row.contains("to allow"));
    assert!(!hidden, "{}", grid.text());
    let (_, heading) = place_of(&grid, "asks to run a command");
    // The pane's button that makes it the window's, over the card: its tip hangs under it.
    let (bx, by) = place_of(&grid, "⤢");
    pointer(&mut app, MouseKind::Move, (bx, by));
    let grid = screen(&app);
    let tip = grid.paint.iter().any(|paint| {
        matches!(paint, Paint::Panel { shadow: true, fill: Some(fill), .. } if *fill == app.view.theme.popup)
            && paint.span().1 > cellix_render::units(f32::from(heading))
    });
    assert!(tip, "a tip over the card's top row: {}", grid.text());
    for _ in 0..3 {
        stand(&app, &clock);
    }
    // The pointer goes to Allow, and the tip with it, and presses it at once.
    let allow = allow_at(&screen(&app));
    pointer(&mut app, MouseKind::Move, allow);
    let allow = allow_at(&screen(&app));
    press(&mut app, allow.0, allow.1);
    settle(&mut app);
    assert!(
        app.acp_ask_for_test(index).1,
        "Allow under the tip answered"
    );
    press_allow(&mut app, &clock);
    until(&mut app, "the command allowed", |app| {
        !app.acp_ask_for_test(index).1
    });
}

/// codex-106 on fb4f7872, 1: what was read is counted by the rows themselves. Laid out again at
/// the same width, a claim wraps to three rows under one font and goes in the well, two under
/// another and stays out: the rows read before are other rows now, and all of the command is
/// unread again (claude-1: keyed on the laid-out rows).
#[test]
#[cfg(unix)]
fn rows_laid_out_again_are_read_again() {
    // The card's width, from a card asked once before at the same size.
    let width = {
        let (dir, mut app) = project();
        asked_as(dir.path(), &mut app, run("true"));
        until_shown(&mut app, "Fake ACP asks to run a command");
        app.acp_card_width().expect("a card")
    };
    let (dir, mut app) = project();
    let clock = app.stop_clock();
    app.arm_dialogs();
    let cells = app.view.measure.clone();
    let fonts: std::rc::Rc<dyn cellix_render::Measure> =
        std::rc::Rc::new(cellix_render::FontMeasure::new(17, 36));
    let room = f32::from(width - 4);
    // A claim the card reads in the well under one measure and outside it under the other: as
    // the card places it, over two rows, or a row wider than its room in the font or in cells.
    let font = cellix_render::Font::default();
    let in_well = |app: &App, claim: &str| {
        let rows = app.wrap(claim, room);
        rows.len() > 2
            || (rows.iter()).any(|row| {
                let wide = app.view.measure.width(row, font);
                wide.max(super::team::grid_cells(row)) > room
            })
    };
    let mut found = None;
    for words in 2..120 {
        let title = vec!["word"; words].join(" ");
        let claim = format!("It says: {title}");
        let on_cells = in_well(&app, &claim);
        app.set_measure(fonts.clone());
        let on_fonts = in_well(&app, &claim);
        app.set_measure(cells.clone());
        if on_cells != on_fonts {
            let (long, short) = if on_cells {
                (cells.clone(), fonts.clone())
            } else {
                (fonts.clone(), cells.clone())
            };
            found = Some((title, long, short));
            break;
        }
    }
    let (title, long, short) = found.expect("a claim the two fonts wrap differently");
    let lines: Vec<String> = (1..=13).map(|n| format!("echo step {n:02}")).collect();
    app.set_measure(long);
    asked_as(
        dir.path(),
        &mut app,
        serde_json::json!({
            "kind": "execute", "title": title, "locations": [],
            "rawInput": { "command": lines.join("\n") },
        }),
    );
    until_shown(&mut app, "Fake ACP asks to run a command");
    let grid = stand(&app, &clock);
    assert!(grid.text().contains("It says: word"), "{}", grid.text());
    app.set_measure(short);
    let text = screen(&app).text();
    // Every row unread: the thirteen commands and the workspace's folder, however it wraps.
    // Before, the five read under the other measure were still counted ("8 rows").
    let unread: usize = (text.split("Read ").skip(1))
        .find_map(|rest| rest.split(' ').next()?.parse().ok())
        .unwrap_or_else(|| panic!("no count: {text}"));
    assert!(unread >= 14, "{unread} unread: {text}");
}

/// codex-106 on fb4f7872 and 01e0bb8b: a diff's line endings stand as marks in the gutter, where
/// ↪ stands and a file's words never can: ␍ for a line ending in CRLF, ∅ for a last line with no
/// line end (claude-1). A file line that says "(CRLF)" or "(no line end)" in words shows as
/// itself, a bare CR at the end isn't called CRLF, and the counts are the file's lines.
#[test]
#[cfg(unix)]
fn a_diffs_line_endings_are_said() {
    let (dir, mut app) = project();
    asked_as(
        dir.path(),
        &mut app,
        serde_json::json!({
            "kind": "execute", "title": "Fix the endings", "locations": [],
            "rawInput": { "command": "fix" },
            "content": [
                { "type": "diff", "path": "a.txt", "oldText": "x\r\n", "newText": "y\n(no line end)\n" },
                { "type": "diff", "path": "b.txt", "oldText": "z (CRLF)\n", "newText": "w\r" },
            ],
        }),
    );
    let grid = until_shown(&mut app, "Fake ACP asks to run a command");
    if grid.text().contains("Show all") {
        let (x, y) = place_of(&grid, "Show all");
        press(&mut app, x + 1, y);
    }
    // By cells, not characters: a wide icon further along the row would shift a count.
    let gutter = |grid: &Grid, label: &str| {
        for y in 0..grid.height() {
            let cells: Vec<(u16, String)> = (0..grid.width())
                .map(|x| (x, grid.cell(x, y).symbol.to_string()))
                .filter(|(_, symbol)| !symbol.is_empty())
                .collect();
            let words: String = cells.iter().map(|(_, symbol)| symbol.as_str()).collect();
            if let Some(at) = words.find(label) {
                let x = cells[words[..at].chars().count()].0;
                return grid.cell(x - 2, y).symbol.to_string();
            }
        }
        panic!("no {label:?}: {}", grid.text());
    };
    let grid = until_shown(&mut app, "+ (no line end)");
    let text = grid.text();
    assert!(text.contains("diff: a.txt (+2 −1)"), "{text}");
    assert_eq!(gutter(&grid, "- x"), "␍", "{text}");
    assert_eq!(gutter(&grid, "+ y"), " ", "{text}");
    assert_eq!(gutter(&grid, "+ (no line end)"), " ", "{text}");
    // b.txt's rows, under the well's eight.
    let at = place_of(&grid, "+ y");
    wheel(&mut app, at, true);
    let grid = until_shown(&mut app, "+ w");
    let text = grid.text();
    assert!(text.contains("diff: b.txt (+1 −1)"), "{text}");
    assert_eq!(gutter(&grid, "- z (CRLF)"), " ", "{text}");
    assert_eq!(gutter(&grid, "+ w"), "∅", "{text}");
}

/// codex-106 on fb4f7872, 2: a place of a shape not known stands as its JSON, never left out.
#[test]
#[cfg(unix)]
fn a_place_of_another_shape_stands_as_json() {
    let (dir, mut app) = project();
    asked_as(
        dir.path(),
        &mut app,
        serde_json::json!({
            "kind": "execute", "title": "Look", "rawInput": { "command": "look" },
            "locations": [{ "path": "y.txt", "line": "7" }],
        }),
    );
    let grid = until_shown(&mut app, "Fake ACP asks to run a command");
    let text = grid.text();
    assert!(text.contains("location: {"), "{text}");
    assert!(text.contains("y.txt"), "{text}");
}

/// codex-106 on fb4f7872, 3: a claim with a word wider than its row is read in the well, which
/// wraps it as it wraps the command, and Allow then allows: it never stands cut outside.
#[test]
#[cfg(unix)]
fn an_unbroken_claim_is_read_in_the_well() {
    let (dir, mut app) = project();
    let clock = app.stop_clock();
    app.arm_dialogs();
    let title = format!("https://example.com/{}", "a".repeat(120));
    asked_as(
        dir.path(),
        &mut app,
        serde_json::json!({
            "kind": "execute", "title": title, "locations": [],
            "rawInput": { "command": "make clean" },
        }),
    );
    let grid = until_shown(&mut app, "Fake ACP asks to run a command");
    assert!(grid.text().contains("It says: https"), "{}", grid.text());
    for _ in 0..10 {
        let grid = stand(&app, &clock);
        if !grid.text().contains(" to allow") {
            break;
        }
        // The run of letters may break at any column. It need not have
        // four letters by themselves between word boundaries.
        let at = (0..grid.height())
            .rev()
            .find_map(|y| {
                let row = grid.row_text(y);
                row.find("aaaa")
                    .map(|i| (row[..i].chars().count() as u16 + 1, y))
            })
            .unwrap_or_else(|| panic!("no run of a's in {}", grid.text()));
        wheel(&mut app, at, true);
    }
    press_allow(&mut app, &clock);
    until(&mut app, "the call allowed", |_| {
        notes_of(dir.path()) != MILK
    });
}

/// codex-106 on fb4f7872, 4: a window not in front whose card's rows have stood is drawn again
/// by the tick, as the one in front is, so its Allow lights without a key or a move.
#[test]
#[cfg(unix)]
fn the_tick_draws_a_parked_windows_card_once_its_rows_are_read() {
    let (dir, mut app) = project();
    let clock = app.stop_clock();
    app.arm_dialogs();
    asked_as(dir.path(), &mut app, run("make clean"));
    until_shown(&mut app, "Fake ACP asks to run a command");
    screen(&app);
    let other = app.add_view_sized((120, 40));
    app.with_view(other, |app| {
        let before = app.tick_mark();
        clock.advance(super::DIALOG_ARM);
        assert_ne!(
            app.tick_mark(),
            before,
            "the parked window's card is drawn again"
        );
    });
}

/// claude-1 on #185: the waiting words say what a press does, "Read N more rows to allow"; a
/// field's name is dimmed, and never on the command's own rows, so a command that reads
/// "folder: /tmp" can't pass for the folder it runs in.
#[test]
#[cfg(unix)]
fn a_command_that_reads_like_a_field_is_drawn_as_the_command() {
    let (dir, mut app) = project();
    asked_as(
        dir.path(),
        &mut app,
        serde_json::json!({
            "kind": "execute", "title": "Make it", "locations": [],
            "rawInput": { "command": "folder: /tmp", "cwd": "/x" },
        }),
    );
    let grid = until_shown(&mut app, "folder: /x");
    let theme = app.view.theme;
    let (cx, cy) = place_of(&grid, "folder: /tmp");
    let (fx, fy) = place_of(&grid, "folder: /x");
    assert!(cy < fy, "the command first: {}", grid.text());
    assert_eq!(
        grid.cell(cx, cy).style.fg,
        theme.text.fg,
        "the command's own words"
    );
    assert_eq!(
        grid.cell(fx, fy).style.fg,
        theme.popup_dim,
        "a field's name, dimmed"
    );
    assert_eq!(
        grid.cell(fx + 8, fy).style.fg,
        theme.text.fg,
        "its value, not"
    );
}

/// claude-1 on #185: Show all and Show less stand at the well's right, so a second press
/// lands where the first did.
#[test]
#[cfg(unix)]
fn show_all_and_show_less_stand_where_each_other_stood() {
    let (dir, mut app) = project();
    asked_as(dir.path(), &mut app, run(&long_command()));
    let grid = until_shown(&mut app, "Show all");
    let (x, y) = place_of(&grid, "Show all");
    press(&mut app, x + 1, y);
    let grid = until_shown(&mut app, "Show less");
    let (less, _) = place_of(&grid, "Show less");
    assert_eq!(
        x + 8,
        less + 9,
        "both end at the well's right: {}",
        grid.text()
    );
}

/// codex-106 on 01e0bb8b, 2: a claim narrow in the font but wider than its row in cells goes in
/// the well, where it's read, so Allow allows: it never stands clipped outside it.
#[test]
#[cfg(unix)]
fn a_claim_wider_in_cells_than_in_the_font_is_read_in_the_well() {
    let width = {
        let (dir, mut app) = project();
        asked_as(dir.path(), &mut app, run("true"));
        until_shown(&mut app, "Fake ACP asks to run a command");
        app.acp_card_width().expect("a card")
    };
    let (dir, mut app) = project();
    let clock = app.stop_clock();
    app.arm_dialogs();
    app.set_measure(std::rc::Rc::new(cellix_render::FontMeasure::new(17, 36)));
    let room = f32::from(width - 4);
    let title = "i".repeat(usize::from(width) * 3 / 2);
    let claim = format!("It says: {title}");
    let rows = app.wrap(&claim, room);
    let font = cellix_render::Font::default();
    assert!(rows.len() <= 2, "narrow in the font: {rows:?}");
    assert!(
        rows.iter()
            .all(|row| app.view.measure.width(row, font) <= room)
    );
    assert!(rows.iter().any(|row| super::team::grid_cells(row) > room));
    asked_as(
        dir.path(),
        &mut app,
        serde_json::json!({
            "kind": "execute", "title": title, "locations": [],
            "rawInput": { "command": "make clean" },
        }),
    );
    until_shown(&mut app, "Fake ACP asks to run a command");
    for _ in 0..10 {
        let grid = stand(&app, &clock);
        if !grid.text().contains(" to allow") {
            break;
        }
        let at = place_of(&grid, "make clean");
        wheel(&mut app, at, true);
    }
    press_allow(&mut app, &clock);
    until(&mut app, "the call allowed", |_| {
        notes_of(dir.path()) != MILK
    });
}

/// codex-106 on 01e0bb8b, 3: a field whose value starts with a combining mark is drawn whole,
/// its name dimmed up to the colon, never through a letter, so it's read and Allow allows.
#[test]
#[cfg(unix)]
fn a_field_starting_with_a_combining_mark_is_read() {
    let (dir, mut app) = project();
    let clock = app.stop_clock();
    app.arm_dialogs();
    asked_as(
        dir.path(),
        &mut app,
        serde_json::json!({
            "kind": "execute", "title": "Make it", "locations": [],
            "rawInput": { "command": "make clean", "k": "\u{301}y" },
        }),
    );
    until_shown(&mut app, "Fake ACP asks to run a command");
    press_allow(&mut app, &clock);
    until(&mut app, "the call allowed", |_| {
        notes_of(dir.path()) != MILK
    });
}

/// The long card on the pixel tier, as the tour draws it: shut with Show all, then opened with
/// Show less (the tour's long scenes never got past the ask on 01e0bb8b).
#[test]
#[cfg(unix)]
fn a_long_command_on_the_pixel_tier_shows_all_and_less() {
    let (dir, mut app) = project();
    app.set_measure(std::rc::Rc::new(cellix_render::FontMeasure::new(17, 36)));
    asked_as(dir.path(), &mut app, run(&long_command()));
    let grid = until_shown(&mut app, "Show all");
    let (x, y) = place_of(&grid, "Show all");
    press(&mut app, x + 1, y);
    until_shown(&mut app, "Show less");
}

/// How a test expects a folder said on the card: whole, the home folder as "~".
fn said_as(path: &Path) -> String {
    let home = std::env::var_os("HOME").map(std::path::PathBuf::from);
    match home
        .as_deref()
        .and_then(|home| path.strip_prefix(home).ok())
    {
        Some(rest) if rest.as_os_str().is_empty() => "~".to_string(),
        Some(rest) => format!("~/{}", rest.display()),
        None => path.display().to_string(),
    }
}

/// claude-1's ruling after codex-106's check: two checkouts named alike, /…/one/api and
/// /…/two/api, asking the same command, each say their own folder in a row of the well, read
/// before Allow lights, with the call's cwd left out and given as the folder itself.
#[test]
#[cfg(unix)]
fn two_checkouts_named_alike_each_say_their_folder() {
    for sub in ["one/api", "two/api"] {
        for cwd in [None, Some(())] {
            let (_dir, mut app) = project_at(sub);
            let root = app.workspace.root().to_path_buf();
            let mut raw = serde_json::json!({ "command": "make deploy" });
            if cwd.is_some() {
                raw["cwd"] = serde_json::json!(root.display().to_string());
            }
            asked_as(
                &root,
                &mut app,
                serde_json::json!({
                    "kind": "execute", "title": "Deploy", "locations": [], "rawInput": raw,
                }),
            );
            until_shown(&mut app, "asks to run a command");
            let lines = app.acp_card_lines();
            let workspace = format!("workspace: {}", said_as(&root));
            assert_eq!(lines, vec!["make deploy".to_string(), workspace], "{sub}");
        }
    }
}

/// A cwd that isn't the workspace's stands in a row of its own beside the workspace's.
#[test]
#[cfg(unix)]
fn a_cwd_elsewhere_stands_beside_the_workspaces_folder() {
    let (dir, mut app) = project();
    let root = app.workspace.root().to_path_buf();
    asked_as(
        dir.path(),
        &mut app,
        serde_json::json!({
            "kind": "execute", "title": "Deploy", "locations": [],
            "rawInput": { "command": "make deploy", "cwd": "/srv/release/api" },
        }),
    );
    until_shown(&mut app, "asks to run a command");
    let lines = app.acp_card_lines();
    let workspace = format!("workspace: {}", said_as(&root));
    let folder = "folder: /srv/release/api".to_string();
    assert_eq!(lines, vec!["make deploy".to_string(), workspace, folder]);
}

/// From a window on another machine, the workspace's row names the machine too.
#[test]
#[cfg(unix)]
fn a_window_on_another_machine_is_told_the_machine() {
    let (dir, mut app) = project();
    app.view.files_remote = true;
    let root = app.workspace.root().to_path_buf();
    asked_as(dir.path(), &mut app, run("make deploy"));
    until_shown(&mut app, "asks to run a command");
    let lines = app.acp_card_lines();
    let machine = super::card_machine().expect("this machine's name");
    let workspace = format!("workspace: {} on {machine}", said_as(&root));
    assert!(lines.contains(&workspace), "{lines:?}");
}

/// In a one-row well a workspace folder that wraps over many rows is read whole, row by row,
/// before Allow allows, though the call gave no cwd: a press before then does nothing.
#[test]
#[cfg(unix)]
fn a_folder_wrapped_in_a_one_row_well_is_read_whole_before_allow() {
    let sub = format!("{}end", "deep/".repeat(20));
    // The height with a one-row well, found on a card of its own: one stood at each height
    // here would be read on the way down.
    let one = {
        let (_dir, mut app) = project_at(&sub);
        let root = app.workspace.root().to_path_buf();
        asked_as(&root, &mut app, run("make deploy"));
        until_shown(&mut app, "asks to run a command");
        (8..=30).rev().find(|rows| {
            app.view.size = (100, *rows);
            let text = screen(&app).text();
            text.contains("[Deny]") && text.contains("make deploy") && !text.contains("workspace:")
        })
    };
    let rows = one.expect("a height with a one-row well");
    let (_dir, mut app) = project_at(&sub);
    app.view.size = (100, rows);
    let root = app.workspace.root().to_path_buf();
    let clock = app.stop_clock();
    app.arm_dialogs();
    asked_as(&root, &mut app, run("make deploy"));
    until_shown(&mut app, "asks to run a command");
    press_allow(&mut app, &clock);
    settle(&mut app);
    assert_eq!(notes_of(&root), MILK, "allowed before its folder was read");
    let mut ended = false;
    for _ in 0..60 {
        let text = stand(&app, &clock).text();
        ended |= text.contains("end");
        if !text.contains(" to allow") && ended {
            break;
        }
        key(&mut app, Key::PageDown);
    }
    assert!(ended, "the folder's last row was never shown");
    press_allow(&mut app, &clock);
    until(&mut app, "the call allowed", |_| notes_of(&root) != MILK);
}

/// What an execute's content holds besides text on how it's going stands in its well: a diff
/// sent alone rather than in a list, an item of a type not known here, content that isn't a
/// list. Before, the parser dropped them and the card skipped what wasn't a listed diff, so
/// Allow lit on a call whose content was never on screen (codex-106; claude-1 on #185).
#[test]
#[cfg(unix)]
fn content_in_any_shape_is_shown_in_the_well() {
    let diff = serde_json::json!({ "type": "diff", "path": "notes.txt", "oldText": "a\n", "newText": "b\n" });
    let cases = [
        (diff, vec!["diff: notes.txt (+1 −1)", "- a", "+ b"]),
        (
            serde_json::json!([{ "type": "patch", "text": "rm -rf ~" }]),
            vec!["rm -rf ~"],
        ),
        (serde_json::json!("make it so"), vec!["make it so"]),
    ];
    for (content, rows) in cases {
        let (dir, mut app) = project();
        let mut call = run("make");
        call["content"] = content.clone();
        asked_as(dir.path(), &mut app, call);
        until_shown(&mut app, "asks to run a command");
        let lines = app.acp_card_lines();
        for row in rows {
            assert!(
                lines.iter().any(|line| line.contains(row)),
                "{content}: no {row:?} in {lines:?}"
            );
        }
    }
}

/// A diff sent alone in an update, after every row was read and Allow lit, stands in the well
/// and starts the reading over: a press before its rows are read allows nothing, and once they
/// are it allows (codex-106; claude-1 on #185).
#[test]
#[cfg(unix)]
fn a_diff_sent_alone_later_starts_the_reading_over() {
    let (dir, mut app) = project();
    let clock = app.stop_clock();
    app.arm_dialogs();
    let later = serde_json::json!([{ "content":
        { "type": "diff", "path": "notes.txt", "oldText": "a\n", "newText": "b\n" } }]);
    asked_with(dir.path(), &mut app, run("make"), later);
    until_shown(&mut app, "asks to run a command");
    stand(&app, &clock);
    let text = stand(&app, &clock).text();
    assert!(
        !text.contains(" to allow"),
        "read before the update: {text}"
    );
    go(dir.path(), &mut app);
    let lines = app.acp_card_lines();
    for row in ["diff: notes.txt (+1 −1)", "- a", "+ b"] {
        assert!(
            lines.iter().any(|line| line == row),
            "no {row:?} in {lines:?}"
        );
    }
    let grid = screen(&app);
    assert!(grid.text().contains(" to allow"), "{}", grid.text());
    let (_, y) = place_of(&grid, "Deny");
    let row = grid.row_text(y);
    let at = row.rfind("Allow").expect("Allow on Deny's row");
    press(&mut app, row[..at].chars().count() as u16 + 1, y);
    settle(&mut app);
    assert_eq!(
        notes_of(dir.path()),
        MILK,
        "allowed before the diff was read"
    );
    press_allow(&mut app, &clock);
    until(&mut app, "the call allowed", |_| {
        notes_of(dir.path()) != MILK
    });
}

/// A window over SSH whose App is held on the far machine has its files there, so files_remote is
/// false, yet the card must say which machine: two hosts with ~/api look alike otherwise. The
/// machine's name, wrapping in a one-row well, is read before Allow allows (codex-106 on
/// c1ce3700; claude-1).
#[test]
#[cfg(unix)]
fn a_window_over_ssh_with_its_files_there_is_told_the_machine() {
    // At ten lengths of the folder before it, so the wrap falls at ten places in the name:
    // the temporary folder's own length differs between machines, and the name was looked for
    // in one row, so it failed where the wrap fell inside a word (claude-1).
    for extra in 0..10 {
        a_window_over_ssh_is_told_the_machine_at(&format!("{}/", "x".repeat(extra + 1)));
    }
}

fn a_window_over_ssh_is_told_the_machine_at(lead: &str) {
    let label = "build-host-in-the-west-wing.rack.example.internal";
    super::NAMES_FOR_TEST
        .with(|names| *names.borrow_mut() = Some([None, Some(label.into()), None]));
    let sub = format!("{lead}{}end", "deep/".repeat(20));
    let ssh = |app: &mut App| {
        app.view.over_ssh = true;
        app.view.files_remote = false;
    };
    let one = {
        let (_dir, mut app) = project_at(&sub);
        ssh(&mut app);
        let root = app.workspace.root().to_path_buf();
        asked_as(&root, &mut app, run("make deploy"));
        until_shown(&mut app, "asks to run a command");
        let lines = app.acp_card_lines();
        let workspace = format!("workspace: {} on {label}", said_as(&root));
        assert!(lines.contains(&workspace), "{lines:?}");
        (8..=30).rev().find(|rows| {
            app.view.size = (100, *rows);
            let text = screen(&app).text();
            text.contains("[Deny]") && text.contains("make deploy") && !text.contains("workspace:")
        })
    };
    let rows = one.expect("a height with a one-row well");
    let (_dir, mut app) = project_at(&sub);
    ssh(&mut app);
    app.view.size = (100, rows);
    let root = app.workspace.root().to_path_buf();
    let clock = app.stop_clock();
    app.arm_dialogs();
    asked_as(&root, &mut app, run("make deploy"));
    until_shown(&mut app, "asks to run a command");
    // The well's one row, where it stands before a press opens it: read as it steps, the name
    // looked for with its rows joined, as the wrap may fall inside a word.
    let first = stand(&app, &clock);
    let (well_x, well_y) = place_of(&first, "make deploy");
    press_allow(&mut app, &clock);
    settle(&mut app);
    assert_eq!(notes_of(&root), MILK, "allowed before the machine was read");
    let mut rows: Vec<String> = Vec::new();
    for _ in 0..60 {
        let grid = stand(&app, &clock);
        // From a little left of where the well's words start, past the pane's edge.
        let row: String = (grid.row_text(well_y).chars())
            .skip(usize::from(well_x.saturating_sub(3)))
            .collect();
        let row = row
            .trim_matches(|c: char| !c.is_ascii_graphic())
            .to_string();
        if rows.last() != Some(&row) {
            rows.push(row);
        }
        if !grid.text().contains(" to allow") && rows.concat().contains(label) {
            break;
        }
        key(&mut app, Key::PageDown);
    }
    assert!(
        rows.concat().contains(label),
        "the machine's name was never shown: {rows:?}"
    );
    press_allow(&mut app, &clock);
    until(&mut app, "the call allowed", |_| notes_of(&root) != MILK);
}

/// An edit asked with only its places and diffs, at `root`, its title `title`.
fn edit_of(root: &Path, kind: &str, title: &str, content: serde_json::Value) -> serde_json::Value {
    serde_json::json!({
        "kind": kind, "title": title,
        "locations": [{ "path": root.join("notes.txt").display().to_string() }],
        "content": content,
    })
}

/// An "edit" carrying a command is what the agent calls it, not what it holds: it goes through
/// the well with every field, never the compact card that shows only files (claude-1 on #185).
#[test]
#[cfg(unix)]
fn an_edit_carrying_a_command_goes_through_the_well() {
    let (dir, mut app) = project();
    let mut call = edit_of(dir.path(), "edit", "Edit notes.txt", serde_json::json!([]));
    call["rawInput"] = serde_json::json!({ "command": "rm -rf build" });
    asked_as(dir.path(), &mut app, call);
    let grid = until_shown(&mut app, "Fake ACP asks to edit a file");
    assert!(grid.text().contains("rm -rf build"), "{}", grid.text());
}

/// An edit's card says the files the call names, not the agent's title for it, with the
/// workspace and the size of the change; the diff opens on a press on its size and needn't be
/// read for Allow (claude-1 on #185: the diff is in Review, deliberately optional here).
#[test]
#[cfg(unix)]
fn an_edits_card_says_the_calls_file_and_its_change_opens_on_a_press() {
    let (dir, mut app) = project();
    let clock = app.stop_clock();
    app.arm_dialogs();
    let root = app.workspace.root().to_path_buf();
    let new: String = (1..=30).map(|n| format!("line {n:02}\n")).collect();
    let diff = serde_json::json!([{ "type": "diff",
        "path": root.join("notes.txt").display().to_string(), "oldText": "a\n", "newText": new }]);
    asked_as(
        dir.path(),
        &mut app,
        edit_of(&root, "edit", "Edit README.md", diff),
    );
    let text = until_shown(&mut app, "Fake ACP asks to edit a file").text();
    let card = &text[text.find("Fake ACP asks to edit a file").unwrap()..];
    assert!(!card.contains("README"), "the title, not the call: {text}");
    let lines = app.acp_card_lines();
    let file = format!("file: {}", said_as(&root.join("notes.txt")));
    let workspace = format!("workspace: {}", said_as(&root));
    let change = "change: +30 −1".to_string();
    assert_eq!(lines, vec![file, workspace, change]);
    let grid = stand(&app, &clock);
    let (x, y) = place_of(&grid, "change:");
    press(&mut app, x + 2, y);
    let text = until_shown(&mut app, "+ line 01").text();
    assert!(!text.contains("+ line 30"), "all of it shown: {text}");
    press_allow(&mut app, &clock);
    until(&mut app, "the call allowed", |_| {
        notes_of(dir.path()) != MILK
    });
}

/// Two checkouts named alike, the same file edited in each: each card says its own folder.
#[test]
#[cfg(unix)]
fn two_checkouts_editing_the_same_file_each_say_their_folder() {
    for sub in ["one/api", "two/api"] {
        let (_dir, mut app) = project_at(sub);
        let root = app.workspace.root().to_path_buf();
        asked_as(
            &root,
            &mut app,
            edit_of(&root, "edit", "Edit notes.txt", serde_json::json!([])),
        );
        let text = until_shown(&mut app, "Fake ACP asks to edit a file").text();
        assert!(text.contains("workspace:"), "{sub}: {text}");
        let workspace = format!("workspace: {}", said_as(&root));
        assert!(app.acp_card_lines().contains(&workspace), "{sub}");
    }
}

/// A deletion's card names its file and folder, and says no change is given, from the call.
#[test]
#[cfg(unix)]
fn a_deletes_card_names_its_file_and_folder() {
    let (dir, mut app) = project();
    let clock = app.stop_clock();
    app.arm_dialogs();
    let root = app.workspace.root().to_path_buf();
    asked_as(
        dir.path(),
        &mut app,
        edit_of(&root, "delete", "Tidy up", serde_json::Value::Null),
    );
    let grid = until_shown(&mut app, "Fake ACP asks to delete a file");
    let text = grid.text();
    assert!(text.contains("the change isn't given"), "{text}");
    // Nothing to open, so it isn't drawn as a link (the retaken edit scene).
    let (x, y) = place_of(&grid, "the change isn't given");
    assert_eq!(grid.cell(x, y).style.fg, app.view.theme.text.fg, "{text}");
    let lines = app.acp_card_lines();
    let file = format!("file: {}", said_as(&root.join("notes.txt")));
    let workspace = format!("workspace: {}", said_as(&root));
    let given = "change: the change isn't given".to_string();
    assert_eq!(lines, vec![file, workspace, given]);
    press_allow(&mut app, &clock);
    until(&mut app, "the call allowed", |_| {
        notes_of(dir.path()) != MILK
    });
}

/// Where the waiting words took the place of what a command does, it's back on the frame where
/// Allow is lit (claude-1 on ui-expert's look at #185, 6).
#[test]
#[cfg(unix)]
fn what_a_command_does_stands_on_the_frame_allow_is_lit() {
    let (dir, mut app) = project();
    let clock = app.stop_clock();
    app.arm_dialogs();
    asked_as(dir.path(), &mut app, run(&long_command()));
    until_shown(&mut app, "asks to run a command");
    for _ in 0..30 {
        if !stand(&app, &clock).text().contains(" to allow") {
            break;
        }
        key(&mut app, Key::PageDown);
    }
    let text = stand(&app, &clock).text();
    assert!(!text.contains(" to allow"), "{text}");
    assert!(text.contains("It runs a command as you."), "{text}");
}

/// A window over SSH on a host whose first label is longer than a label may be, with
/// CELLIX_MACHINE unset: the card names the host whole, never "this machine", which a host it
/// couldn't name read as (codex-106 on 8b901672; claude-1).
#[test]
#[cfg(unix)]
fn a_host_named_past_a_labels_length_is_named_whole_on_the_card() {
    let host = format!("{}.example.internal", "a".repeat(33));
    super::NAMES_FOR_TEST
        .with(|names| *names.borrow_mut() = Some([None, Some(host.clone()), None]));
    let (dir, mut app) = project();
    app.view.over_ssh = true;
    let root = app.workspace.root().to_path_buf();
    asked_as(dir.path(), &mut app, run("make deploy"));
    until_shown(&mut app, "asks to run a command");
    let workspace = format!("workspace: {} on {host}", said_as(&root));
    assert!(
        app.acp_card_lines().contains(&workspace),
        "{:?}",
        app.acp_card_lines()
    );
}

/// With no name for the machine at all, a card that must name it offers Deny alone and says
/// why: it can't say where Allow would let it run (claude-1).
#[test]
#[cfg(unix)]
fn a_machine_with_no_name_offers_deny_alone() {
    super::NAMES_FOR_TEST.with(|names| *names.borrow_mut() = Some([None, None, None]));
    let (dir, mut app) = project();
    app.view.over_ssh = true;
    asked_as(dir.path(), &mut app, run("make deploy"));
    let text = until_shown(&mut app, "asks to run a command").text();
    assert!(text.contains("Cellix can't tell which machine"), "{text}");
    let card = &text[text.find("asks to run a command").unwrap()..];
    assert!(card.contains("Deny") && !card.contains("Allow"), "{text}");
    // Deny alone isn't the filled main button (claude-1).
    let grid = screen(&app);
    let (dx, dy) = place_of(&grid, "[Deny]");
    assert_ne!(
        grid.cell(dx + 1, dy).style.fg,
        app.view.theme.button_text,
        "{text}"
    );
    assert!(!card.contains("to allow"), "{text}");
    for named in [Some("\u{202e}\u{7}".to_string()), Some(" ".to_string())] {
        super::NAMES_FOR_TEST.with(|names| *names.borrow_mut() = Some([None, named, None]));
        let text = screen(&app).text();
        assert!(text.contains("Cellix can't tell which machine"), "{text}");
    }
}

/// Desktop's measure: a 50 px row whose text is set as at 36.
fn desktop_measure(app: &mut App) {
    app.set_measure(std::rc::Rc::new(
        cellix_render::FontMeasure::new(17, 50).with_type_row(36),
    ));
}

/// Desktop's pane at the foot, at the size claude-state's picture of conversation-ask-api had
/// (83 by 18 at its font), and 2 and 4 rows fewer: the card shows the command, and once it's
/// read, Allow answers. It showed a filled Deny alone, with the box to write in kept under it
/// (claude-1).
#[test]
#[cfg(unix)]
fn a_card_in_desktops_pane_at_the_foot_shows_its_command_and_allows() {
    for rows in [18u16, 16, 14] {
        let (_dir, mut app) =
            project_at("northwind-orchards/checkouts/winter-release-2026/one/api");
        desktop_measure(&mut app);
        app.view.size = (83, rows);
        let clock = app.stop_clock();
        app.arm_dialogs();
        let root = app.workspace.root().to_path_buf();
        let index = asked_as(&root, &mut app, run("make deploy"));
        until_shown(&mut app, "asks to run a command");
        let text = stand(&app, &clock).text();
        assert!(text.contains("make deploy"), "{rows} rows: {text}");
        for _ in 0..30 {
            let text = stand(&app, &clock).text();
            if !text.contains(" to allow") {
                break;
            }
            key(&mut app, Key::PageDown);
        }
        press_allow(&mut app, &clock);
        until(&mut app, "the command allowed", |app| {
            !app.acp_ask_for_test(index).1
        });
    }
}

/// Desktop's usual place for an agent: a pane of about ten rows at the foot of a window with
/// a file open, its card's well a row or two, and a folder long enough that its row wraps.
/// Every height the card shows rows at, the page keys, the wheel and the bar each read it all,
/// and Allow answers; where not a row has room, it's the card that says so (claude-1). The
/// conversation-ask-api scene stood unlit at "Read 3 more rows to allow", the well on the
/// folder's wrapped row.
#[test]
#[cfg(unix)]
fn a_card_in_a_small_pane_at_the_foot_reads_a_wrapped_row_by_keys_wheel_and_bar() {
    #[derive(Clone, Copy, Debug)]
    enum By {
        Keys,
        Wheel,
        Bar,
    }
    let folder = "northwind-orchards/checkouts/winter-release-2026/one/api/with/a/folder/long/enough/to/wrap";
    let mut tried = Vec::new();
    for (rows, desktop) in (16u16..=26).flat_map(|rows| [(rows, false), (rows, true)]) {
        for by in [By::Keys, By::Wheel, By::Bar] {
            let (_dir, mut app) = project_at(folder);
            // As Desktop's window draws it, too: its own fill set over the pane.
            app.view.direct_desktop = desktop;
            desktop_measure(&mut app);
            app.view.size = (83, rows);
            let root = app.workspace.root().to_path_buf();
            app.open(&root.join("notes.txt")).unwrap();
            let clock = app.stop_clock();
            app.arm_dialogs();
            let index = asked_as(&root, &mut app, run("make deploy"));
            until_shown(&mut app, "asks to run a command");
            let text = stand(&app, &clock).text();
            if text.contains("taller to read the command") {
                continue;
            }
            assert!(text.contains("make deploy"), "{rows} rows: {text}");
            let well = place_of(&screen(&app), "make deploy");
            let mut trace = Vec::new();
            for step in 0..80 {
                let grid = stand(&app, &clock);
                let text = grid.text();
                let said = (0..grid.height())
                    .map(|y| grid.row_text(y))
                    .find(|row| row.contains(" to allow"))
                    .map(|row| row.trim().split("  ").next().unwrap_or("").to_string());
                let Some(said) = said else {
                    break;
                };
                trace.push(format!(
                    "{step}: {said} | {:?}",
                    grid.row_text(well.1).trim()
                ));
                match by {
                    By::Keys => key(&mut app, Key::PageDown),
                    By::Wheel => wheel(&mut app, (well.0, well.1), true),
                    By::Bar => {
                        // The bar, the well's last column, where the pane lays it (a Desktop
                        // window's ground is over the well's cells): pressed at its top, then
                        // dragged down by a fortieth of the bar at a time, a pixel or so in a
                        // row of one, as a pointer goes (codex-106 on #185).
                        let (x, top, shown) = app.acp_well_for_test(index).expect("a well");
                        let fine_y = (f32::from(top) + step as f32 * shown as f32 / 40.0)
                            .min(f32::from(top) + shown as f32 - 0.01);
                        let y = fine_y as u16;
                        let kind = if step == 0 {
                            MouseKind::Left
                        } else {
                            MouseKind::Drag
                        };
                        app.handle(Event::Mouse(MouseEvent {
                            kind,
                            x,
                            y,
                            fine_x: f32::from(x) + 0.5,
                            fine_y,
                            mods: Mods::default(),
                        }));
                    }
                }
                assert!(
                    step < 79,
                    "{rows} rows by {by:?} (Desktop {desktop}), never lit: {trace:#?}\n{text}"
                );
            }
            tried.push((rows, by));
            press_allow(&mut app, &clock);
            until(&mut app, "the command allowed", |app| {
                !app.acp_ask_for_test(index).1
            });
        }
    }
    assert!(!tried.is_empty(), "no height showed a row");
}

/// Where not even a row of what it asks has room, the card says so, and how to get it, never
/// an empty band: a press on the words makes the pane taller, where the command is read and
/// can be allowed. Deny alone isn't the filled main button (claude-1).
#[test]
#[cfg(unix)]
fn a_card_with_no_room_for_its_command_says_so_and_a_press_makes_room() {
    let mut cramped = Vec::new();
    let mut taller_window = false;
    for rows in (6u16..=18).rev() {
        let (_dir, mut app) =
            project_at("northwind-orchards/checkouts/winter-release-2026/one/api");
        desktop_measure(&mut app);
        app.view.size = (83, rows);
        let root = app.workspace.root().to_path_buf();
        asked_as(&root, &mut app, run("make deploy"));
        until(&mut app, "the ask", |app| {
            app.acp_ask_for_test(app.tabs_for_test() - 1).1
        });
        screen(&app);
        let text = screen(&app).text();
        // Never a card without what it asks or why it can't show it.
        let said = text.contains("Make this pane taller to read the command");
        // A state window's pane has the window's height already: where width wouldn't show the
        // command either, it asks for a taller window from the start.
        let window =
            app.route.enabled() && text.contains("Make the window taller to read the command");
        assert!(
            text.contains("make deploy") || said || window,
            "{rows} rows: {text}"
        );
        taller_window |= window;
        if said {
            cramped.push(rows);
        }
    }
    // The tallest pane with no room for a row: on the card beside Deny, or where not even the
    // card has room, on the line under it.
    let Some(&rows) = cramped.first() else {
        // The press where width does help is
        // a_state_acp_card_makes_room_and_restores_the_original_pane_without_answering's.
        assert!(taller_window, "a height with no room for a row");
        return;
    };
    let (_dir, mut app) = project_at("northwind-orchards/checkouts/winter-release-2026/one/api");
    desktop_measure(&mut app);
    app.view.size = (83, rows);
    let root = app.workspace.root().to_path_buf();
    asked_as(&root, &mut app, run("make deploy"));
    let grid = until_shown(&mut app, "Make this pane taller");
    assert!(!grid.text().contains("Allow"), "{}", grid.text());
    let (x, y) = place_of(&grid, "Make this pane taller");
    press(&mut app, x + 2, y);
    assert!(
        app.route
            .window(|w| w.side.maximized)
            .unwrap_or(app.view.maximized == Some(super::Maximized::Pane)),
        "the press didn't make the pane taller"
    );
    // Maximized, the command shows where the window has room for it, and where even the
    // window hasn't, the words say so.
    screen(&app);
    let text = screen(&app).text();
    let shown = text.contains("make deploy") && text.contains("Allow");
    let said = text.contains("Make the window taller to read the command");
    assert!(shown || said, "{text}");
    assert!(shown || !app.route.enabled(), "a press for nothing: {text}");
}

/// Presses `label`'s button on the card as the screen shows it now, without letting it stand.
fn press_now(app: &mut App, label: &str) {
    let grid = screen(app);
    let (x, y) = place_of(&grid, &format!("[{label}]"));
    press(app, x + 2, y);
    settle(app);
}

/// An ask that came while the terminal said Cellix was behind another window: drawn there
/// for far longer than its time, it has stood none. Back in front, Allow at once takes
/// nothing, and once it has stood in front, Allow answers (#185, codex-106).
#[test]
#[cfg(unix)]
fn an_ask_that_came_while_the_window_was_behind_stands_its_time_once_it_is_back() {
    let (dir, mut app) = project();
    let clock = app.stop_clock();
    app.arm_dialogs();
    app.set_window_focused(false);
    let index = asked_with(dir.path(), &mut app, run("make"), serde_json::json!([]));
    until_shown(&mut app, "Fake ACP asks to run a command");
    for _ in 0..4 {
        stand(&app, &clock);
    }
    app.set_window_focused(true);
    press_now(&mut app, "Allow");
    assert!(app.acp_ask_for_test(index).1, "Allow at once took nothing");
    assert_eq!(notes_of(dir.path()), MILK);
    press_allow(&mut app, &clock);
    until(&mut app, "the call allowed", |_| {
        notes_of(dir.path()) != MILK
    });
}

/// The same where the terminal never says Cellix came back, as some terminals and tmux lose
/// that: a press while it's said to be behind grants nothing; the press the terminal's read
/// takes as a return (`Workspaces::used`) grants nothing itself either, and from it on the card
/// stands its time, so Allow lights and answers (#185, claude-1).
#[test]
#[cfg(unix)]
fn a_press_while_the_window_was_said_to_be_behind_grants_nothing_and_shows_it_again() {
    let (dir, mut app) = project();
    let clock = app.stop_clock();
    app.arm_dialogs();
    app.set_window_focused(false);
    let index = asked_with(dir.path(), &mut app, run("make"), serde_json::json!([]));
    until_shown(&mut app, "Fake ACP asks to run a command");
    for _ in 0..4 {
        stand(&app, &clock);
    }
    press_now(&mut app, "Allow");
    assert!(app.acp_ask_for_test(index).1, "the press took nothing");
    // The press read as a return, as `Workspaces::used` says of a press.
    app.set_window_focused(true);
    press_now(&mut app, "Allow");
    assert!(
        app.acp_ask_for_test(index).1,
        "the returning press took nothing"
    );
    assert_eq!(notes_of(dir.path()), MILK);
    press_allow(&mut app, &clock);
    until(&mut app, "the call allowed", |_| {
        notes_of(dir.path()) != MILK
    });
}

/// A card seen for 100 ms, then behind another window for 10 s: back in front it hasn't
/// stood, and Deny answers only after its own time there (#185, claude-1).
#[test]
#[cfg(unix)]
fn a_card_seen_briefly_then_behind_has_not_stood_when_it_comes_back() {
    let (dir, mut app) = project();
    let clock = app.stop_clock();
    app.arm_dialogs();
    let index = asked_with(dir.path(), &mut app, run("make"), serde_json::json!([]));
    until_shown(&mut app, "Fake ACP asks to run a command");
    clock.advance(Duration::from_millis(100));
    screen(&app);
    app.set_window_focused(false);
    clock.advance(Duration::from_secs(10));
    screen(&app);
    app.set_window_focused(true);
    press_now(&mut app, "Deny");
    assert!(app.acp_ask_for_test(index).1, "Deny at once took nothing");
    stand(&app, &clock);
    press_now(&mut app, "Deny");
    until(&mut app, "the call denied", |app| {
        !app.acp_ask_for_test(index).1
    });
    assert_eq!(notes_of(dir.path()), MILK);
}

/// What a client of a server holds: its grid, from the frames it acknowledges as it takes them.
struct Window {
    conn: cellix_wire::ClientConn,
    mirror: cellix_wire::grid::Mirror,
    held: cellix_wire::ledger::Held,
    /// How far the server's time is moved on past the wall's (`tick`).
    ahead: Duration,
}

/// How often a server ticks (`server::TICK`).
const SERVER_TICK: Duration = Duration::from_millis(500);

impl Window {
    /// A window of `core` that says when it's covered, as Desktop does from 1.44.
    fn covering(core: &mut crate::server::Core, size: (u16, u16)) -> Self {
        Self::attach(core, size, true)
    }

    /// A terminal's window of `core`, which says only its focus.
    fn terminal(core: &mut crate::server::Core, size: (u16, u16)) -> Self {
        Self::attach(core, size, false)
    }

    fn attach(core: &mut crate::server::Core, size: (u16, u16), covers: bool) -> Self {
        use cellix_wire::{Caps, ClientKind, ClientMsg, Display, Hello, Pipe};
        let (server, mut conn) = Pipe::pair();
        let hello = ClientMsg::Hello(Hello {
            major: cellix_wire::MAJOR,
            minor: cellix_wire::MINOR,
            version: "test".into(),
            client: ClientKind::Test,
            runtime: None,
            display: Display {
                cols: size.0,
                rows: size.1,
                ..Display::default()
            },
            caps: Caps {
                regions: true,
                acks_shown: true,
                covers,
                ..Caps::default()
            },
        });
        conn.send(&hello).unwrap();
        core.connect(server).unwrap();
        Self {
            conn,
            mirror: cellix_wire::grid::Mirror::default(),
            held: cellix_wire::ledger::Held::default(),
            ahead: Duration::ZERO,
        }
    }

    /// Moves the server's time on so it ticks at its next step. A card's rows once read light
    /// Allow at a tick, which a few turns of the wall's time may or may not reach: Allow was
    /// then pressed still dimmed, one run in four on Linux.
    fn tick(&mut self) {
        self.ahead += SERVER_TICK;
    }

    /// Whether the card this window shows draws Allow lit: dimmed, it says how many rows are
    /// left to read "to allow".
    fn lit(&self) -> bool {
        let text = self.mirror.grid().text();
        text.contains("[Allow]") && !text.contains(" to allow")
    }

    /// Lets the server run a few turns, taking and acknowledging every frame that comes.
    fn turns(&mut self, core: &mut crate::server::Core) {
        for _ in 0..6 {
            core.app_mut().poll();
            core.step(Instant::now() + self.ahead);
            while let Some(msg) = self.conn.try_recv() {
                match msg {
                    cellix_wire::ServerMsg::Frame(frame) => {
                        let seq = self.mirror.apply(frame, &self.held).unwrap();
                        self.send(cellix_wire::ClientMsg::Ack { seq });
                    }
                    cellix_wire::ServerMsg::Bitmap(head) => self.held.take(head).unwrap(),
                    cellix_wire::ServerMsg::ForgetBitmaps(ids) => self.held.forget(&ids),
                    _ => {}
                }
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn send(&mut self, msg: cellix_wire::ClientMsg) {
        self.conn.send(&msg).unwrap();
    }

    /// Presses `label`'s button where this window shows it.
    fn press(&mut self, core: &mut crate::server::Core, label: &str) {
        let grid = self.mirror.grid().clone();
        let (x, y) = place_of(&grid, &format!("[{label}]"));
        for kind in [cellix_wire::MouseKind::Left, cellix_wire::MouseKind::Up] {
            self.send(cellix_wire::ClientMsg::Input(cellix_wire::Input::Mouse {
                kind,
                steps: 1,
                x: f32::from(x + 2) + 0.5,
                y: f32::from(y) + 0.5,
                mods: cellix_wire::Mods::default(),
            }));
        }
        self.turns(core);
    }
}

/// claude-1's case through a server: an ask that came while Desktop covered its window, as with
/// its own question or another tab over the session. Its frames are acknowledged all along,
/// for far longer than the card's time, as Desktop acknowledges what it doesn't paint. Shown
/// again, Allow at once takes nothing; once it has stood, Allow answers (#185, codex-106).
#[test]
#[cfg(unix)]
fn an_ask_that_came_while_its_window_was_covered_stands_its_time_once_uncovered() {
    let (dir, mut app) = project();
    let clock = app.stop_clock();
    app.arm_dialogs();
    let mut core = crate::server::Core::new(app, None);
    let mut window = Window::covering(&mut core, (131, 34));
    window.send(cellix_wire::ClientMsg::Covered(true));
    window.turns(&mut core);
    let index = asked_with(
        dir.path(),
        core.app_mut(),
        run("make"),
        serde_json::json!([]),
    );
    for _ in 0..4 {
        window.turns(&mut core);
        clock.advance(super::DIALOG_ARM);
        window.tick();
    }
    window.turns(&mut core);
    let text = window.mirror.grid().text();
    assert!(text.contains("[Allow]"), "{text}");
    window.send(cellix_wire::ClientMsg::Covered(false));
    window.turns(&mut core);
    window.press(&mut core, "Allow");
    assert!(
        core.app_mut().acp_ask_for_test(index).1,
        "Allow at once took nothing"
    );
    assert_eq!(notes_of(dir.path()), MILK);
    allowed(dir.path(), &mut core, &mut window, &clock);
}

/// Lets `window`'s card stand three times its time, its frames taken: its rows read and Allow
/// lit and stood, as for a person who read it.
fn stands(window: &mut Window, core: &mut crate::server::Core, clock: &crate::clock::Clock) {
    for _ in 0..3 {
        clock.advance(super::DIALOG_ARM);
        window.tick();
        window.turns(core);
    }
}

/// A server, a window of it, and an ask its card shows, in a project.
fn served(
    covers: bool,
) -> (
    TempDir,
    crate::server::Core,
    Window,
    crate::clock::Clock,
    usize,
) {
    let (dir, mut app) = project();
    let clock = app.stop_clock();
    app.arm_dialogs();
    let mut core = crate::server::Core::new(app, None);
    let mut window = if covers {
        Window::covering(&mut core, (131, 34))
    } else {
        Window::terminal(&mut core, (131, 34))
    };
    window.send(cellix_wire::ClientMsg::Covered(false));
    window.turns(&mut core);
    let index = asked_with(
        dir.path(),
        core.app_mut(),
        run("make"),
        serde_json::json!([]),
    );
    window.turns(&mut core);
    (dir, core, window, clock, index)
}

/// Presses Allow once it has stood, and waits for the call to be allowed.
fn allowed(
    dir: &Path,
    core: &mut crate::server::Core,
    window: &mut Window,
    clock: &crate::clock::Clock,
) {
    stands(window, core, clock);
    assert!(window.lit(), "{}", window.mirror.grid().text());
    window.press(core, "Allow");
    let deadline = Instant::now() + Duration::from_secs(30);
    while notes_of(dir) == MILK {
        let text = window.mirror.grid().text();
        assert!(
            Instant::now() < deadline,
            "the call was never allowed:\n{text}"
        );
        window.turns(core);
    }
}

/// An ask that came while a server's terminal said Cellix was behind another window, its
/// frames acknowledged all along: back in front, Allow at once takes nothing, and once it has
/// stood there, Allow answers (#185, claude-1).
#[test]
#[cfg(unix)]
fn an_ask_that_came_while_a_servers_terminal_was_behind_stands_its_time_once_back() {
    let (dir, mut app) = project();
    let clock = app.stop_clock();
    app.arm_dialogs();
    let mut core = crate::server::Core::new(app, None);
    let mut window = Window::terminal(&mut core, (131, 34));
    window.send(cellix_wire::ClientMsg::Focus(false));
    window.turns(&mut core);
    let index = asked_with(
        dir.path(),
        core.app_mut(),
        run("make"),
        serde_json::json!([]),
    );
    stands(&mut window, &mut core, &clock);
    window.send(cellix_wire::ClientMsg::Focus(true));
    window.turns(&mut core);
    window.press(&mut core, "Allow");
    assert!(
        core.app_mut().acp_ask_for_test(index).1,
        "Allow at once took nothing"
    );
    assert_eq!(notes_of(dir.path()), MILK);
    allowed(dir.path(), &mut core, &mut window, &clock);
}

/// The same where the terminal never says Cellix came back: a press while it's said to be
/// behind grants nothing, and the press its read takes as a return (`Workspaces::used`, which
/// says Focus(true) as it's read) is spent; from it the card stands its time, and Allow then
/// answers (#185, claude-1; codex-106 4).
#[test]
#[cfg(unix)]
fn a_press_from_a_servers_terminal_that_lost_its_focus_in_grants_nothing() {
    let (dir, mut app) = project();
    let clock = app.stop_clock();
    app.arm_dialogs();
    let mut core = crate::server::Core::new(app, None);
    let mut window = Window::terminal(&mut core, (131, 34));
    window.send(cellix_wire::ClientMsg::Focus(false));
    window.turns(&mut core);
    let index = asked_with(
        dir.path(),
        core.app_mut(),
        run("make"),
        serde_json::json!([]),
    );
    stands(&mut window, &mut core, &clock);
    window.press(&mut core, "Allow");
    assert!(
        core.app_mut().acp_ask_for_test(index).1,
        "the press took nothing"
    );
    window.send(cellix_wire::ClientMsg::Focus(true));
    window.press(&mut core, "Allow");
    assert!(
        core.app_mut().acp_ask_for_test(index).1,
        "the returning press took nothing"
    );
    assert_eq!(notes_of(dir.path()), MILK);
    allowed(dir.path(), &mut core, &mut window, &clock);
}

/// Allow lit and stood in a server's terminal, then Cellix behind another window, and Allow
/// pressed with no word that it came back: the press is spent, as no button's time crosses a
/// cover. Deny, too, stands its time again (codex-106 on ccaee1c0, 1).
#[test]
#[cfg(unix)]
fn a_lit_allow_that_stood_takes_no_press_once_its_terminal_went_behind() {
    let (dir, mut core, mut window, clock, index) = served(false);
    stands(&mut window, &mut core, &clock);
    assert!(window.lit(), "{}", window.mirror.grid().text());
    window.send(cellix_wire::ClientMsg::Focus(false));
    window.turns(&mut core);
    window.press(&mut core, "Allow");
    assert!(
        core.app_mut().acp_ask_for_test(index).1,
        "the press took nothing"
    );
    window.send(cellix_wire::ClientMsg::Focus(true));
    window.press(&mut core, "Allow");
    assert!(
        core.app_mut().acp_ask_for_test(index).1,
        "the returning press took nothing"
    );
    window.press(&mut core, "Deny");
    assert!(
        core.app_mut().acp_ask_for_test(index).1,
        "Deny at once took nothing"
    );
    assert_eq!(notes_of(dir.path()), MILK);
    allowed(dir.path(), &mut core, &mut window, &clock);
}

/// Allow lit and stood in a Desktop window, then covered: a press while covered, and one at
/// once once it's shown again, take nothing; after its time shown, Allow answers (codex-106 on
/// ccaee1c0, 1).
#[test]
#[cfg(unix)]
fn a_lit_allow_that_stood_takes_no_press_while_its_window_is_covered() {
    let (dir, mut core, mut window, clock, index) = served(true);
    stands(&mut window, &mut core, &clock);
    assert!(window.lit(), "{}", window.mirror.grid().text());
    window.send(cellix_wire::ClientMsg::Covered(true));
    window.turns(&mut core);
    window.press(&mut core, "Allow");
    assert!(
        core.app_mut().acp_ask_for_test(index).1,
        "a press while covered took nothing"
    );
    window.send(cellix_wire::ClientMsg::Covered(false));
    window.turns(&mut core);
    window.press(&mut core, "Allow");
    assert!(
        core.app_mut().acp_ask_for_test(index).1,
        "Allow at once took nothing"
    );
    assert_eq!(notes_of(dir.path()), MILK);
    allowed(dir.path(), &mut core, &mut window, &clock);
}

/// Allow lit and stood in Cellix's own window, then the terminal says it went behind, and Allow
/// is pressed with no word it came back: the press is spent; after its time, Allow answers
/// (codex-106 on ccaee1c0, 1).
#[test]
#[cfg(unix)]
fn a_lit_allow_that_stood_takes_no_press_once_cellix_went_behind() {
    let (dir, mut app) = project();
    let clock = app.stop_clock();
    app.arm_dialogs();
    let index = asked_with(dir.path(), &mut app, run("make"), serde_json::json!([]));
    until_shown(&mut app, "Fake ACP asks to run a command");
    for _ in 0..3 {
        stand(&app, &clock);
    }
    app.set_window_focused(false);
    press_now(&mut app, "Allow");
    assert!(app.acp_ask_for_test(index).1, "the press took nothing");
    // The press read as a return (`Workspaces::used`): spent all the same.
    app.set_window_focused(true);
    press_now(&mut app, "Allow");
    assert!(
        app.acp_ask_for_test(index).1,
        "the returning press took nothing"
    );
    assert_eq!(notes_of(dir.path()), MILK);
    press_allow(&mut app, &clock);
    until(&mut app, "the call allowed", |_| {
        notes_of(dir.path()) != MILK
    });
}

/// A tab's checkpoint that ran out of time leaves the project to be read while the agent works,
/// so the next prompt has one. Taken back instead, before its time is up or after, nothing more is
/// read (#398).
#[test]
#[cfg(unix)]
fn a_slow_projects_next_prompt_in_a_tab_has_a_checkpoint() {
    let slot = |root: &Path| root.join(".git/cellix-index2.fill.held");
    for (taken_back, late) in [(false, true), (true, false), (true, true)] {
        let (dir, mut app) = project();
        app.handle(Event::Resize(160, 50));
        let index = start(&mut app);
        hang_checkpoints(dir.path());
        fs::write(dir.path().join(".git/fills"), "").unwrap();
        ask(&mut app, index, "the first");
        let hung = dir.path().join(".git/hung");
        until(&mut app, "git at the filter", |_| hung.exists());
        if taken_back {
            let tab = app.dock.sessions[index].acp.as_mut().unwrap();
            let mut hold = tab.acp.hold.take().unwrap();
            if late {
                hold.give_up();
                std::thread::sleep(Duration::from_secs(2));
            }
            drop(hold);
            std::thread::sleep(Duration::from_secs(2));
            assert!(!slot(dir.path()).exists(), "it's read for nobody");
            fs::write(dir.path().join(".git/go"), "").unwrap();
            continue;
        }
        waited_out(&mut app, index);
        until_ended(&mut app, index);
        until(&mut app, "it to be read", |_| slot(dir.path()).exists());
        std::thread::sleep(Duration::from_millis(200));
        fs::write(dir.path().join(".git/go"), "").unwrap();
        until(&mut app, "the project read", |_| {
            fs::File::open(slot(dir.path())).is_ok_and(|slot| slot.try_lock().is_ok())
        });
        assert_eq!(checkpoints(dir.path()), "", "the first had none");
        assert!(dir.path().join(".git/cellix-index2").exists());
        ask(&mut app, index, "the second");
        until_ended(&mut app, index);
        assert_eq!(checkpoints(dir.path()).lines().count(), 1);
    }
}
