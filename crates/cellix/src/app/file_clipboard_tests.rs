//! The Explorer's Copy File and the person's own clipboard. A copy reaches it the way every
//! copy does, as OSC 52 through the terminal Cellix runs in (over SSH too), so a paste on their
//! computer gives the file they chose: its text, or its path where the file isn't text a
//! terminal's clipboard takes. What a program in the side pane copies reaches it only just
//! after the person pressed or typed there, so an agent can't put something else there
//! behind their back, nor a host replaying what an agent printed long ago. Driven through the
//! app with the mouse and keys, with stand-in agents, and read off the clipboard handed to the
//! terminal.

use std::fs;
use std::path::Path;
use std::time::{Duration, Instant};

use cellix_input::{Event, Key, KeyEvent, Mods, MouseEvent, MouseKind};
use cellix_render::Grid;
use tempfile::TempDir;

use super::App;

const WAIT: Duration = Duration::from_secs(120);

/// A project with a text file, a source file and a picture, wide enough for the Explorer to
/// stay beside the side pane.
fn project() -> (TempDir, App) {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("alpha.txt"), "first line\nsecond line\n").unwrap();
    fs::write(dir.path().join("beta.rs"), "fn main() {}\n").unwrap();
    fs::write(
        dir.path().join("photo.png"),
        [0x89, b'P', b'N', b'G', 0, 1, 2, 255],
    )
    .unwrap();
    let app = App::new(dir.path().to_path_buf(), (160, 40));
    (dir, app)
}

fn screen(app: &App) -> Grid {
    let mut grid = Grid::new(app.size().0, app.size().1, app.background());
    app.draw(&mut grid);
    grid
}

fn find(grid: &Grid, text: &str) -> (u16, u16) {
    for y in 0..grid.height() {
        if let Some(i) = grid.row_text(y).find(text) {
            return (grid.row_text(y)[..i].chars().count() as u16, y);
        }
    }
    panic!("{text:?} not on screen:\n{}", grid.text());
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

fn click(app: &mut App, at: (u16, u16)) {
    mouse(app, MouseKind::Left, at);
    mouse(app, MouseKind::Up, at);
}

/// Copy File from the menu on the file's own row in the Explorer, as the person does it.
fn copy_file(app: &mut App, path: &Path) {
    let area = app.sidebar_area().expect("the Explorer is open");
    let index = app
        .explorer
        .entries
        .iter()
        .position(|entry| entry.path == path)
        .unwrap_or_else(|| panic!("{path:?} isn't in the Explorer"));
    let row = area.y + 1 + (index - app.explorer.top) as u16;
    mouse(app, MouseKind::Right, (area.x + 6, row));
    let (x, y) = find(&screen(app), "Copy File");
    click(app, (x + 1, y));
}

/// Starts a stand-in agent in the side pane and waits for it to say `ready`.
fn agent(app: &mut App, script: &str) {
    let argv = ["sh".to_string(), "-c".to_string(), script.to_string()];
    let root = app.workspace.root().to_path_buf();
    app.start_session("Stand-in", &argv, &[], &root);
    printed(app, "ready");
}

/// Polls until the agent has printed `words`.
fn printed(app: &mut App, words: &str) {
    let deadline = Instant::now() + WAIT;
    loop {
        app.poll();
        let lines = app.dock.sessions[0].lines();
        if lines.iter().any(|line| line.contains(words)) {
            return;
        }
        assert!(Instant::now() < deadline, "no {words}: {lines:?}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// A shell line that copies `text` as a program does, with OSC 52 to its terminal.
fn osc52(text: &str) -> String {
    format!("printf '\\033]52;c;%s\\007' \"$(printf '{text}' | base64)\"")
}

/// The person copied a file, then had an agent copy its response, then copied another file:
/// what a paste on their computer gives is that file, not the response. Copy File used to
/// fill only the Explorer's own clipboard, for pasting into a folder here, so the person's
/// clipboard kept whatever went there last.
#[test]
fn copy_file_puts_the_chosen_file_on_the_persons_clipboard() {
    let (dir, mut app) = project();
    let root = dir.path().to_path_buf();
    copy_file(&mut app, &root.join("alpha.txt"));
    assert_eq!(
        app.view.outgoing_clipboard.take().as_deref(),
        Some("first line\nsecond line\n"),
        "the file's text goes to the terminal's clipboard"
    );
    let text = screen(&app).text();
    assert!(text.contains("Copied alpha.txt"), "{text}");

    // An agent in the pane copies its response when the person asks it to.
    let script = format!(
        "echo ready; read line; {}; echo sent; sleep 9",
        osc52("a codex response")
    );
    agent(&mut app, &script);
    app.handle(Event::Key(KeyEvent::plain(Key::Enter)));
    printed(&mut app, "sent");
    let deadline = Instant::now() + WAIT;
    while app.view.outgoing_clipboard.is_none() {
        assert!(Instant::now() < deadline, "the agent's copy never came");
        app.poll();
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(
        app.view.outgoing_clipboard.take().as_deref(),
        Some("a codex response")
    );

    // The next file copied is what the clipboard holds afterwards.
    copy_file(&mut app, &root.join("beta.rs"));
    for _ in 0..10 {
        app.poll();
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(
        app.view.outgoing_clipboard.take().as_deref(),
        Some("fn main() {}\n"),
        "the file chosen, not the agent's response"
    );
    assert_eq!(
        app.clipboard, "fn main() {}\n",
        "Ctrl+V in Cellix has it too"
    );

    // A picture can't go as text: the clipboard has its path, and the bar says how the file
    // itself comes over.
    copy_file(&mut app, &root.join("photo.png"));
    let path = root.join("photo.png").display().to_string();
    assert_eq!(app.view.outgoing_clipboard.take(), Some(path));
    let text = screen(&app).text();
    assert!(text.contains("Save to Local"), "{text}");

    // Each still pastes into a folder here, as before.
    assert_eq!(
        app.file_clip.as_ref().map(|clip| clip.paths.clone()),
        Some(vec![root.join("photo.png")])
    );
}

/// What a program prints is no press of the person's: a copy it makes on its own, with nothing
/// pressed or typed in its pane just before, doesn't reach their clipboard, which keeps the
/// file they copied.
#[test]
fn a_program_copying_on_its_own_leaves_the_persons_clipboard_alone() {
    let (dir, mut app) = project();
    let root = dir.path().to_path_buf();
    copy_file(&mut app, &root.join("alpha.txt"));
    assert!(app.view.outgoing_clipboard.take().is_some());
    let script = format!(
        "echo ready; sleep 1; {}; echo sent; sleep 9",
        osc52("behind your back")
    );
    agent(&mut app, &script);
    printed(&mut app, "sent");
    for _ in 0..25 {
        app.poll();
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(
        app.view.outgoing_clipboard, None,
        "nothing more went to the terminal"
    );
    assert_eq!(app.clipboard, "first line\nsecond line\n");
}
