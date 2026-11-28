//! Document Notes from the reading surface: one entry per document, opened by the palette, by
//! the tab's menu or by a key, edited in a tab, and kept outside the document so its bytes are
//! untouched and the words are there after a restart. Driven through the app and read off the
//! files and the drawn grid.

use std::fs;
use std::path::Path;

use cellix_input::{Command, Event, Key, KeyEvent, Mods, MouseEvent, MouseKind};
use cellix_render::Grid;

use super::App;

fn screen(app: &App) -> Grid {
    let mut grid = Grid::new(app.size().0, app.size().1, app.background());
    app.draw(&mut grid);
    grid
}

fn find(grid: &Grid, words: &str) -> (u16, u16) {
    for y in 0..grid.height() {
        if let Some(i) = grid.row_text(y).find(words) {
            return (grid.row_text(y)[..i].chars().count() as u16, y);
        }
    }
    panic!("{words:?} not on screen:\n{}", grid.text());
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

fn click(app: &mut App, x: u16, y: u16) {
    app.handle(mouse(MouseKind::Left, x, y));
    app.handle(mouse(MouseKind::Up, x, y));
}

fn typed(app: &mut App, text: &str) {
    for c in text.chars() {
        app.handle(Event::Key(KeyEvent::plain(Key::Char(c))));
    }
}

/// The note a document's words are kept in, as the workspace knows it.
fn note_of(root: &Path, document: &Path) -> std::path::PathBuf {
    crate::notes::file(root, document)
}

/// The path of the file in the editor in front.
fn front_path(app: &App) -> Option<std::path::PathBuf> {
    app.editors[app.active()]
        .buffer
        .path()
        .map(std::path::Path::to_path_buf)
}

/// The palette's command opens the note beside the document, editing it saves only the note,
/// and the words are there in a new App: the document itself is never touched.
#[test]
fn a_documents_notes_open_edit_and_come_back_after_a_restart() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let document = root.join("methods.md");
    fs::write(&document, "# Methods\n\nA paragraph.\n").unwrap();
    let before = fs::read(&document).unwrap();

    let mut app = App::new(root.to_path_buf(), (150, 40));
    app.open(&document).unwrap();
    app.run(Command::CommandPalette);
    typed(&mut app, "Document Notes");
    assert!(screen(&app).text().contains("Notes: Document Notes"));
    app.handle(Event::Key(KeyEvent::plain(Key::Enter)));
    let note = note_of(root, &document);
    assert_eq!(front_path(&app).as_deref(), Some(note.as_path()));

    typed(&mut app, "The sample size is the open question.");
    app.run(Command::Save);
    assert_eq!(
        fs::read_to_string(&note).unwrap(),
        "The sample size is the open question."
    );
    assert_eq!(
        fs::read(&document).unwrap(),
        before,
        "the document untouched"
    );

    // A restart: nothing held in memory but the workspace's own folder.
    drop(app);
    let mut app = App::new(root.to_path_buf(), (150, 40));
    app.open(&document).unwrap();
    app.run(Command::DocumentNotes);
    assert_eq!(front_path(&app).as_deref(), Some(note.as_path()));
    assert!(
        screen(&app)
            .text()
            .contains("The sample size is the open question."),
        "the words come back:\n{}",
        screen(&app).text()
    );
    assert_eq!(fs::read(&document).unwrap(), before, "still untouched");
}

/// The tab's own menu opens the same note: the mouse's way from the reading surface.
#[test]
fn the_tabs_menu_opens_the_documents_notes() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let document = root.join("paper.tex");
    fs::write(&document, "\\documentclass{article}\n").unwrap();
    let mut app = App::new(root.to_path_buf(), (150, 40));
    app.open(&document).unwrap();
    let (x, y) = find(&screen(&app), "paper.tex");
    app.handle(mouse(MouseKind::Right, x + 1, y));
    app.handle(mouse(MouseKind::Up, x + 1, y));
    let (x, y) = find(&screen(&app), "Document Notes");
    click(&mut app, x + 1, y);
    assert_eq!(
        front_path(&app).as_deref(),
        Some(note_of(root, &document).as_path())
    );
}

/// The note tab's own saves keep the words they replace as the last good copy, and a note
/// file lost later comes back to that copy, with the app saying so.
#[test]
fn a_note_tabs_saves_keep_its_last_good_copy() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let document = root.join("methods.md");
    fs::write(&document, "# Methods\n").unwrap();
    let mut app = App::new(root.to_path_buf(), (150, 40));
    app.open(&document).unwrap();
    app.run(Command::DocumentNotes);
    let note = note_of(root, &document);
    typed(&mut app, "First words.");
    app.run(Command::Save);
    typed(&mut app, " Second words.");
    app.run(Command::Save);
    assert_eq!(
        fs::read_to_string(&note).unwrap(),
        "First words. Second words."
    );
    let backup = note.with_extension("md.bak");
    assert_eq!(fs::read_to_string(&backup).unwrap(), "First words.");

    // The note's own file is lost; opening its entry brings the last save back.
    std::fs::remove_file(&note).unwrap();
    drop(app);
    let mut app = App::new(root.to_path_buf(), (150, 40));
    app.open(&document).unwrap();
    app.run(Command::DocumentNotes);
    assert_eq!(fs::read_to_string(&note).unwrap(), "First words.");
    assert!(
        screen(&app).text().contains("First words."),
        "the last save is back:\n{}",
        screen(&app).text()
    );
}
