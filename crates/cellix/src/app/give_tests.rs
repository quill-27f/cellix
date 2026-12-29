//! Give (to-do #58): one split button hands a to-do to an agent wherever work is handed out.
//! On the To-dos list's row under the pointer and in the to-do dialog's foot, its words give it
//! to the default agent, its free tab where one is open and a new one where not; its ▾ lists
//! each open tab, a new one of each agent installed, and with a harness its lead and roles.
//! Driven through the app with stand-in agents, read off the drawn grid.

use std::fs;
use std::path::Path;
use std::time::{Duration, Instant};

use cellix_input::{Command, Event, Key, KeyEvent, Mods, MouseEvent, MouseKind};
use cellix_render::Grid;
use cellix_review::todos::{self, State};

use super::{App, Overlay};

/// A stand-in agent that says it's up and echoes each line typed into it.
const ECHO: &str = "#!/bin/sh\nprintf 'fake agent up\\n'\n\
    while IFS= read -r line; do printf 'got: %s\\n' \"$line\"; done\n";

fn screen(app: &App) -> Grid {
    let mut grid = Grid::new(app.size().0, app.size().1, app.background());
    app.draw(&mut grid);
    grid
}

fn place(grid: &Grid, words: &str) -> (u16, u16) {
    let y = (0..grid.height())
        .find(|y| grid.row_text(*y).contains(words))
        .unwrap_or_else(|| panic!("{words:?} isn't drawn:\n{}", grid.text()));
    let text = grid.row_text(y);
    let at = text.find(words).unwrap();
    (text[..at].chars().count() as u16, y)
}

/// The column `words` start at on `row`, counted in letters.
fn column(grid: &Grid, row: u16, words: &str) -> u16 {
    let text = grid.row_text(row);
    let at = text
        .find(words)
        .unwrap_or_else(|| panic!("{words:?} isn't on row {row}: {text}"));
    text[..at].chars().count() as u16
}

fn mouse(app: &mut App, kind: MouseKind, (x, y): (u16, u16)) {
    app.handle(Event::Mouse(MouseEvent {
        kind,
        x,
        y,
        fine_x: f32::from(x) + 0.5,
        fine_y: f32::from(y) + 0.5,
        mods: Mods::default(),
    }));
}

fn menu_labels(app: &App) -> Vec<String> {
    app.route
        .window(|w| w.menu.as_ref().map(|m| m.labels()))
        .unwrap_or_else(|| match &app.view.overlay {
            Overlay::Menu(menu) => Some(menu.labels()),
            _ => None,
        })
        .unwrap_or_else(|| panic!("no menu:\n{}", screen(app).text()))
}

fn click(app: &mut App, at: (u16, u16)) {
    mouse(app, MouseKind::Left, at);
    mouse(app, MouseKind::Up, at);
}

/// A program that runs `script`, made where `dir` says.
#[cfg(unix)]
fn program(dir: &Path, name: &str, script: &str) -> String {
    let file = dir.join(name);
    crate::test_program::write_program(&file, script).unwrap();
    file.display().to_string()
}

/// Polls until the session at `index` shows `want`.
fn shows(app: &mut App, index: usize, want: &str) {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        app.poll();
        let text = app.dock.sessions[index].lines().concat();
        if text.contains(want) {
            return;
        }
        assert!(Instant::now() < deadline, "no {want:?} in the tab:\n{text}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Waits for `file` to be written whole, and gives what it says.
fn heard(app: &mut App, file: &Path) -> String {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        app.poll();
        if let Ok(text) = fs::read_to_string(file)
            && text.ends_with('\n')
        {
            return text;
        }
        assert!(Instant::now() < deadline, "the stand-in never ran");
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Two tasks and two available agents. No terminal process is needed for the dialog.
fn available_agents() -> (tempfile::TempDir, App, String, String) {
    let dir = tempfile::tempdir().unwrap();
    let root = dunce::canonicalize(dir.path()).unwrap();
    fs::write(root.join("alpha.txt"), "first line\n").unwrap();
    let first = todos::add_new(
        &root,
        todos::New {
            text: "Export the ledger",
            owner: "you",
            source: "you",
            parent: None,
            active: "",
            description: "One row per invoice",
            comment: None,
            priority: Default::default(),
        },
    )
    .unwrap();
    let second = todos::add(&root, "Write the release notes", "you", "you", None, "").unwrap();
    let mut app = App::new(root.clone(), (160, 40));
    app.agents.pretend_installed(&["claude", "codex"]);
    (dir, app, first, second)
}

#[cfg(unix)]
fn workspace() -> (tempfile::TempDir, App, String, String) {
    let (dir, mut app, first, second) = available_agents();
    app.team.quiet = Duration::from_millis(100);
    app.agent_program = Some(program(app.workspace.root(), "echo-agent", ECHO));
    app.open_agent("claude");
    shows(&mut app, 0, "fake agent up");
    app.run(Command::ShowTodos);
    (dir, app, first, second)
}

/// The row under the pointer shows Give, to the default agent's free tab; a press sends the
/// tab the to-do as its prompt and marks it in progress with the tab as its owner, saying so.
/// Its ▾ lists the open tab with what it's doing and a new one of each agent installed, and a
/// new agent picked there starts with the to-do as its first prompt.
#[cfg(unix)]
#[test]
fn a_to_do_is_given_to_an_open_tab_and_to_a_new_agent_from_its_row() {
    let (dir, mut app, first, second) = workspace();
    let root = app.workspace.root().to_path_buf();
    let grid = screen(&app);
    assert!(!grid.text().contains("Give to"), "only under the pointer");
    let row = place(&grid, "Export the ledger");
    mouse(&mut app, MouseKind::Move, row);
    let grid = screen(&app);
    // The sidebar keeps room for the title: Give says Give alone here.
    let text = grid.row_text(row.1);
    assert!(text.contains("[Give ▾]"), "{text}");
    let (x, y) = place(&grid, "[Give ▾]");
    click(&mut app, (x + 2, y));
    shows(&mut app, 0, "got: To-do #1: Export the ledger");
    shows(&mut app, 0, "got: One row per invoice");
    let item = todos::list(&root)
        .into_iter()
        .find(|i| i.id == first)
        .unwrap();
    assert_eq!(item.state, State::Doing);
    assert_eq!(item.owner, app.dock.session_label(0));
    assert!(
        screen(&app).text().contains("Gave #1 to"),
        "said what came of it"
    );

    // The ▾ on the other row: the open tab, now working or free, and a new one of each. The
    // pointer leaves the list first, so its tip doesn't stand over the row.
    mouse(&mut app, MouseKind::Move, (2, 38));
    let grid = screen(&app);
    let row = place(&grid, "Write the release");
    mouse(&mut app, MouseKind::Move, row);
    let grid = screen(&app);
    let (x, y) = place(&grid, "▾]");
    click(&mut app, (x, y));
    let labels = menu_labels(&app);
    for words in ["Open tabs", "New", "Claude Code", "Codex"] {
        assert!(labels.iter().any(|l| l == words), "{words:?}: {labels:?}");
    }
    let text = screen(&app).text();
    assert!(text.contains("OPEN TABS") && text.contains("NEW"), "{text}");
    // A new Codex, a stand-in that writes what it was started with.
    let file = dir.path().join("codex-heard.txt");
    let script = format!(
        "#!/bin/sh\nprintf '%s\\n' started \"$@\" > '{0}.part'\nmv '{0}.part' '{0}'\nsleep 9\n",
        file.display()
    );
    app.agent_program = Some(program(dir.path(), "codex-stand-in", &script));
    let grid = screen(&app);
    let y = (0..grid.height())
        .rfind(|y| grid.row_text(*y).contains("Codex"))
        .unwrap();
    let x = column(&grid, y, "Codex");
    click(&mut app, (x + 1, y));
    assert_eq!(app.dock.sessions.len(), 2, "a new agent");
    let said = heard(&mut app, &file);
    assert!(said.contains("To-do #2: Write the release notes"), "{said}");
    let item = todos::list(&root)
        .into_iter()
        .find(|i| i.id == second)
        .unwrap();
    assert_eq!(item.state, State::Doing);
    assert_eq!(item.owner, app.dock.session_label(1));
}

/// The to-do dialog has an Owner, who answers for it, picked from you and the agents' open
/// tabs and kept on Save; and Give in its foot, the one filled button, which saves what was
/// typed and gives it, the owner then the agent's name.
#[cfg(unix)]
#[test]
fn the_to_do_dialog_has_an_owner_and_gives_from_its_foot() {
    let (_dir, mut app, first, _) = workspace();
    let root = app.workspace.root().to_path_buf();
    let grid = screen(&app);
    let (x, y) = place(&grid, "Export the ledger");
    click(&mut app, (x + 2, y));
    let grid = screen(&app);
    let text = grid.text();
    for words in [
        "Owner",
        "who answers for it; an agent's name once given",
        "[Save]",
        "[Give to Claude Code ▾]",
    ] {
        assert!(text.contains(words), "{words:?} missing:\n{text}");
    }
    // Give is the one filled button; Save is quiet beside it.
    let (gx, gy) = place(&grid, "Give to Claude Code");
    let (sx, sy) = place(&grid, "Save]");
    assert_eq!(grid.cell(gx, gy).style.fg, app.view.theme.button_text);
    assert_ne!(grid.cell(sx, sy).style.fg, app.view.theme.button_text);
    // The Owner: you, or the open tab.
    let (_, owner_y) = place(&grid, "who answers for it");
    let owner_x = column(&grid, owner_y, "you");
    click(&mut app, (owner_x, owner_y));
    let labels = menu_labels(&app);
    let tab = app.dock.session_label(0);
    assert!(labels.contains(&tab), "{labels:?}");
    let grid = screen(&app);
    let y = (0..grid.height())
        .rfind(|y| grid.row_text(*y).contains(&tab))
        .unwrap();
    let x = column(&grid, y, &tab);
    click(&mut app, (x + 1, y));
    assert!(
        app.route
            .window(|w| w.todo_form().is_some() && w.menu.is_none())
            .unwrap_or(matches!(app.view.overlay, Overlay::TodoForm(_))),
        "the dialog comes back"
    );
    let (x, y) = place(&screen(&app), "[Save]");
    click(&mut app, (x + 1, y));
    let item = todos::list(&root)
        .into_iter()
        .find(|i| i.id == first)
        .unwrap();
    assert_eq!(item.owner, tab, "kept on Save");
    assert_eq!(item.state, State::Todo, "Save gives nothing");

    // Give, from the dialog: saved, then given to the tab.
    let grid = screen(&app);
    let (x, y) = place(&grid, "Export the ledger");
    click(&mut app, (x + 2, y));
    let (x, y) = place(&screen(&app), "[Give to Claude Code");
    click(&mut app, (x + 2, y));
    assert!(
        matches!(app.view.overlay, Overlay::None)
            && app
                .route
                .window(|w| w.todo_form().is_none())
                .unwrap_or(true),
        "the dialog closes"
    );
    shows(&mut app, 0, "got: To-do #1: Export the ledger");
    let item = todos::list(&root)
        .into_iter()
        .find(|i| i.id == first)
        .unwrap();
    assert_eq!(item.state, State::Doing);
}

#[test]
fn the_cell_give_button_keeps_its_fill_and_shows_which_half_has_the_keyboard() {
    let (_dir, mut app, _, _) = available_agents();
    app.run(Command::ShowTodos);
    let (x, y) = place(&screen(&app), "Export the ledger");
    click(&mut app, (x + 2, y));
    let grid = screen(&app);
    let label = "[Give to Claude Code ▾]";
    let (x, y) = place(&grid, label);
    let end = x + label.chars().count() as u16;
    for column in x..end {
        let style = grid.cell(column, y).style;
        assert_eq!(style.fg, app.view.theme.button_text);
        assert_eq!(style.bg, app.view.theme.button);
    }
    for _ in 0..7 {
        app.handle(Event::Key(KeyEvent::plain(Key::Tab)));
    }
    for arrow in [false, true] {
        let grid = screen(&app);
        for column in x..end {
            assert_eq!(
                grid.cell(column, y).style.underline,
                arrow == (column >= end - 2)
            );
        }
        app.handle(Event::Key(KeyEvent::plain(Key::Tab)));
    }
}

#[test]
fn giving_a_saved_draft_checks_the_words_reloaded_after_the_write() {
    let (dir, mut app, first, _) = available_agents();
    let to = crate::give::GiveTo::New("claude".into());
    let reviewed = (
        "Export the ledger".to_string(),
        "One row per invoice".to_string(),
    );
    todos::edit(dir.path(), &first, "Someone else's replacement").unwrap();
    app.todos.reload(dir.path());
    let why = app
        .give_checked_task(first.clone(), to, Some(reviewed))
        .unwrap_err();
    assert!(why.contains("changed during save"), "{why}");
    let item = todos::list(dir.path())
        .into_iter()
        .find(|item| item.id == first)
        .unwrap();
    assert_eq!(item.state, State::Todo);
    assert_eq!(item.owner, "you");
}
