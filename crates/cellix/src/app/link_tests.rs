//! A right click on a link opens a menu at the pointer with Open Link and Copy Link, wherever
//! Cellix shows a link the person can click: a comment's words and its replies, a page's text
//! (Markdown, LaTeX, code), and a terminal's output. Copy Link puts the link's address on the
//! clipboard, the target and not the words, and hands it to the terminal loop that sends it by
//! OSC 52; Open Link opens it as a click does. A link to a file has Open File and Copy Path.
//! Driven through the app with the mouse, and read off the grid.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use cellix_input::{Command, Event, Mods, MouseEvent, MouseKind};
use cellix_render::{Grid, Paint};
use tempfile::TempDir;

use super::{App, Overlay};

/// How long a test waits for work on another thread, here a stand-in browser or a terminal.
const BACKGROUND: Duration = Duration::from_secs(120);

/// A project, and a stand-in for the system's browser that writes down what it was asked to
/// open, so nothing real opens.
fn project() -> (TempDir, App, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("alpha.txt"), "first line\nsecond line\n").unwrap();
    let mut app = App::new(dir.path().to_path_buf(), (130, 30));
    let log = dir.path().join("opened.txt");
    let script = format!("printf %s \"$1\" > '{}'", log.display());
    app.settings.browser = None;
    app.system_browser = ["sh", "-c", &script, "browser"].map(String::from).to_vec();
    (dir, app, log)
}

fn screen(app: &App) -> Grid {
    let mut grid = Grid::new(app.size().0, app.size().1, app.background());
    app.draw(&mut grid);
    grid
}

fn press(app: &mut App, kind: MouseKind, (x, y): (u16, u16), mods: Mods) {
    app.handle(Event::Mouse(MouseEvent {
        kind,
        x,
        y,
        fine_x: f32::from(x) + 0.5,
        fine_y: f32::from(y) + 0.5,
        mods,
    }));
}

fn right(app: &mut App, at: (u16, u16)) {
    press(app, MouseKind::Right, at, Mods::default());
}

fn click(app: &mut App, at: (u16, u16)) {
    press(app, MouseKind::Left, at, Mods::default());
    press(app, MouseKind::Up, at, Mods::default());
}

/// Where `text` starts on the screen, on the first row that has it.
fn find(grid: &Grid, text: &str) -> (u16, u16) {
    place(grid, text).unwrap_or_else(|| panic!("{text:?} not on screen:\n{}", grid.text()))
}

fn place(grid: &Grid, text: &str) -> Option<(u16, u16)> {
    (0..grid.height()).find_map(|y| {
        let row = grid.row_text(y);
        let i = row.find(text)?;
        Some((row[..i].chars().count() as u16, y))
    })
}

/// The rows of the menu that's open, in order, as the screen shows them.
fn menu_rows(app: &App, labels: &[&str]) -> Vec<Option<u16>> {
    assert!(
        matches!(app.view.overlay, Overlay::Menu(_)),
        "no menu:\n{}",
        screen(app).text()
    );
    let grid = screen(app);
    labels
        .iter()
        .map(|label| place(&grid, label).map(|(_, y)| y))
        .collect()
}

/// Picks a row of the menu that's open.
fn choose(app: &mut App, label: &str) {
    let (x, y) = find(&screen(app), label);
    click(app, (x + 1, y));
    assert!(
        matches!(app.view.overlay, Overlay::None),
        "the menu stayed open"
    );
}

/// Whether two paths name one file, however the temporary folder's name is written.
fn same(a: &Path, b: &Path) -> bool {
    a.is_absolute() && fs::canonicalize(a).ok() == fs::canonicalize(b).ok()
}

/// Whether the file in front is `path`.
fn in_front(app: &App, path: &Path) -> bool {
    let shown = app.editors[app.active()].buffer.path();
    shown.is_some_and(|shown| same(shown, path))
}

/// What the stand-in browser was asked to open, once it has been.
fn opened(log: &Path) -> String {
    let deadline = Instant::now() + BACKGROUND;
    while !log.exists() {
        assert!(Instant::now() < deadline, "the browser never ran");
        std::thread::sleep(Duration::from_millis(20));
    }
    std::thread::sleep(Duration::from_millis(50));
    let said = fs::read_to_string(log).unwrap();
    fs::remove_file(log).unwrap();
    said
}

/// Copy Link put `address` on Cellix's clipboard and handed it to the terminal loop, which
/// sends it by OSC 52, and said so.
fn copied(app: &mut App, address: &str) {
    assert_eq!(app.clipboard, address);
    assert_eq!(app.view.outgoing_clipboard.take().as_deref(), Some(address));
    assert_eq!(*app.message.borrow(), "Copied the link");
}

/// A link in a comment and one in its answer: a right click on either has Open Link and Copy
/// Link at the pointer, Copy Link puts that exact address on the clipboard, and Open Link
/// opens it as a click does. A right click on the words beside them opens nothing.
#[test]
fn a_comments_link_has_open_and_copy_on_a_right_click() {
    let (dir, mut app, log) = project();
    app.view.show_sidebar = false;
    app.open(&dir.path().join("alpha.txt")).unwrap();
    let text = "See https://example.com/spec/a, then the rest.";
    let fields = format!(r#""id":4,"file":"alpha.txt","line":1,"quote":"first","text":"{text}""#);
    let reply = r#"{"author":"Claude","text":"Agree: https://example.com/answer/b too."}"#;
    let thread = format!(r#"{{{fields},"replies":[{reply}]}}"#);
    app.threads = vec![serde_json::from_str(&thread).unwrap()];
    app.run(Command::ShowComments);

    let (x, y) = find(&screen(&app), "https://example.com/spec/a");
    right(&mut app, (x + 4, y));
    let rows = menu_rows(&app, &["Open Link", "Copy Link"]);
    // Dropped from under the pointer's row, so the link stays in view, in a menu's colour as
    // every menu is, over a card too.
    assert_eq!(rows, [Some(y + 1), Some(y + 2)], "{}", screen(&app).text());
    let grid = screen(&app);
    // The last raised panel painted, over the card's.
    let menu = grid.paint.iter().rev().find_map(|p| match p {
        Paint::Panel {
            fill: Some(fill),
            shadow: true,
            ..
        } => Some(*fill),
        _ => None,
    });
    assert_eq!(menu, Some(app.view.theme.popup), "a menu's colour");
    assert!(
        screen(&app)
            .row_text(y)
            .contains("https://example.com/spec/a")
    );
    choose(&mut app, "Copy Link");
    copied(&mut app, "https://example.com/spec/a");

    // The answer's link, and Open Link opens it.
    let (x, y) = find(&screen(&app), "https://example.com/answer/b");
    right(&mut app, (x + 4, y));
    choose(&mut app, "Copy Link");
    copied(&mut app, "https://example.com/answer/b");
    right(&mut app, (x + 4, y));
    choose(&mut app, "Open Link");
    assert_eq!(opened(&log), "https://example.com/answer/b");

    // Words that aren't a link have the card's menu, which copies the comment, and none of
    // the link's rows: they had no menu, and nothing on a card could be copied (the user, 20
    // November).
    let (x, y) = find(&screen(&app), "See https");
    right(&mut app, (x + 1, y));
    let rows = menu_rows(&app, &["Copy Comment", "Open Link", "Copy Link"]);
    assert_eq!(rows[0], Some(y + 1), "{}", screen(&app).text());
    assert_eq!(rows[1..], [None, None], "{}", screen(&app).text());
}

/// On a page a right click already has a menu. On a link the link's two rows stand at its
/// top, over the page's own, and Copy Link copies where the link goes, not its words. A link
/// to a file beside the page has Open File and Copy Path; words that aren't a link keep the
/// page's menu as it was.
#[test]
fn a_pages_link_puts_open_and_copy_at_the_top_of_its_menu() {
    let (dir, mut app, log) = project();
    let page =
        "See [the docs](https://example.com/docs/page) first.\n\nAnd [notes](notes.md) too.\n";
    fs::write(dir.path().join("page.md"), page).unwrap();
    fs::write(dir.path().join("notes.md"), "# Notes\n").unwrap();
    app.view.show_sidebar = false;
    app.open(&dir.path().join("page.md")).unwrap();
    assert!(
        !screen(&app).text().contains("](https"),
        "a page, not its source"
    );

    let (x, y) = find(&screen(&app), "the docs");
    right(&mut app, (x + 2, y));
    let rows = menu_rows(&app, &["Open Link", "Copy Link", "Show Source", "Paste"]);
    let [Some(open), Some(copy), Some(source), Some(paste)] = rows[..] else {
        panic!("{rows:?}: {}", screen(&app).text());
    };
    assert!(open < copy && copy < source && source < paste, "{rows:?}");
    assert_eq!(open, y + 1, "it drops from under the pointer's row");
    choose(&mut app, "Copy Link");
    copied(&mut app, "https://example.com/docs/page");
    right(&mut app, (x + 2, y));
    choose(&mut app, "Open Link");
    assert_eq!(opened(&log), "https://example.com/docs/page");

    // A link to a file beside it.
    let (x, y) = find(&screen(&app), "notes");
    right(&mut app, (x + 1, y));
    let rows = menu_rows(&app, &["Open File", "Copy Path", "Open Link"]);
    assert!(
        rows[0].is_some() && rows[1].is_some() && rows[2].is_none(),
        "{rows:?}"
    );
    choose(&mut app, "Copy Path");
    let notes = dir.path().join("notes.md");
    assert!(same(Path::new(&app.clipboard), &notes), "{}", app.clipboard);
    right(&mut app, (x + 1, y));
    choose(&mut app, "Open File");
    assert!(in_front(&app, &notes));

    // Words that aren't a link: the page's menu, as it was.
    app.open(&dir.path().join("page.md")).unwrap();
    let (x, y) = find(&screen(&app), "first.");
    right(&mut app, (x + 1, y));
    let rows = menu_rows(&app, &["Open Link", "Copy Link", "Show Source"]);
    assert_eq!(rows[..2], [None, None], "{}", screen(&app).text());
    assert!(rows[2].is_some());
}

/// A paper's `\href` and a URL in code's comment are links too: their menus start with the
/// link's two rows, and Copy Link copies the address.
#[test]
fn a_papers_link_and_one_in_code_have_open_and_copy_too() {
    let (dir, mut app, log) = project();
    let paper = "\\documentclass{article}\n\\begin{document}\nRead \\href{https://example.com/paper}{the paper} first.\n\\end{document}\n";
    fs::write(dir.path().join("paper.tex"), paper).unwrap();
    app.view.show_sidebar = false;
    app.open(&dir.path().join("paper.tex")).unwrap();
    let (x, y) = find(&screen(&app), "the paper");
    right(&mut app, (x + 5, y));
    let rows = menu_rows(&app, &["Open Link", "Copy Link", "Build PDF"]);
    let [Some(open), Some(copy), Some(build)] = rows[..] else {
        panic!("{rows:?}: {}", screen(&app).text());
    };
    assert!(open < copy && copy < build, "{rows:?}");
    choose(&mut app, "Copy Link");
    copied(&mut app, "https://example.com/paper");

    let code = "// The rules: \"https://example.com/spec#rules\".\nfn main() {}\n";
    fs::write(dir.path().join("main.rs"), code).unwrap();
    app.open(&dir.path().join("main.rs")).unwrap();
    let (x, y) = find(&screen(&app), "example.com/spec");
    right(&mut app, (x + 2, y));
    let rows = menu_rows(&app, &["Open Link", "Copy Link", "Go to Definition"]);
    let [Some(open), Some(copy), Some(definition)] = rows[..] else {
        panic!("{rows:?}: {}", screen(&app).text());
    };
    assert!(open < copy && copy < definition, "{rows:?}");
    choose(&mut app, "Copy Link");
    copied(&mut app, "https://example.com/spec#rules");
    right(&mut app, (x + 2, y));
    choose(&mut app, "Open Link");
    assert_eq!(opened(&log), "https://example.com/spec#rules");
}

/// A citation and a reference in a paper are followed with Ctrl+click: the first opens its
/// `.bib` entry, the second the label's file, and Go Back returns to the paragraph's own words.
/// A right click has Go to Reference and Copy Key.
#[test]
fn a_citation_and_a_reference_open_their_entry_and_go_back_returns() {
    let (dir, mut app, _log) = project();
    fs::create_dir_all(dir.path().join("sections")).unwrap();
    fs::write(
        dir.path().join("main.tex"),
        "\\documentclass{article}\n\\begin{document}\n\\section{Introduction}\\label{sec:intro}\nAs \\cite{knuth84} shows, the method is in Section~\\ref{sec:method}.\n\\input{sections/method}\n\\bibliographystyle{plain}\n\\bibliography{refs}\n\\end{document}\n",
    )
    .unwrap();
    fs::write(
        dir.path().join("sections/method.tex"),
        "\\section{Method}\\label{sec:method}\nIt builds on Section~\\ref{sec:intro} and \\cite{lamport94}.\n",
    )
    .unwrap();
    fs::write(
        dir.path().join("refs.bib"),
        "@book{knuth84,\n  author = {Donald E. Knuth},\n  title = {The {\\TeX}book},\n  publisher = {Addison-Wesley},\n  year = {1984}\n}\n\n@book{lamport94,\n  author = {Leslie Lamport},\n  title = {{\\LaTeX}: A Document Preparation System},\n  publisher = {Addison-Wesley},\n  year = {1994}\n}\n",
    )
    .unwrap();
    let main = dir.path().join("main.tex");
    app.view.show_sidebar = false;
    app.open(&main).unwrap();
    let grid = screen(&app);
    assert!(grid.text().contains("Knuth 1984"), "{}", grid.text());

    // A right click on the citation names the key it would follow and copies it.
    let (x, y) = find(&grid, "Knuth 1984");
    right(&mut app, (x + 3, y));
    let rows = menu_rows(&app, &["Go to Reference", "Copy Key"]);
    assert!(rows[0].is_some() && rows[1].is_some(), "{rows:?}");
    choose(&mut app, "Copy Key");
    assert_eq!(app.clipboard, "knuth84");

    // Anywhere on its words follows the citation; the .bib opens at its entry.
    let ctrl = Mods {
        ctrl: true,
        ..Mods::default()
    };
    press(&mut app, MouseKind::Left, (x + 3, y), ctrl);
    press(&mut app, MouseKind::Up, (x + 3, y), Mods::default());
    let bib = dir.path().join("refs.bib");
    assert!(in_front(&app, &bib), "{}", screen(&app).text());
    assert!(
        screen(&app).text().contains("@book{knuth84"),
        "{}",
        screen(&app).text()
    );

    // Go Back returns to the paragraph, the citation's own place under the caret.
    app.run(Command::GoBack);
    assert!(in_front(&app, &main), "{}", screen(&app).text());
    let editor = &app.editors[app.active()];
    let text = editor.buffer.text();
    let cite = text[..text.find("\\cite{knuth84}").unwrap()]
        .chars()
        .count();
    let head = editor.selections.primary().head;
    assert!(
        (cite..=cite + "\\cite{knuth84}".chars().count()).contains(&head),
        "the citation's place: {head} against {cite}"
    );
    assert!(screen(&app).text().contains("Knuth 1984"), "the paragraph");

    // The reference's number opens the label's file, and Go Back comes back the same way.
    let (x, y) = find(&screen(&app), "Section 2");
    let number = x + "Section ".chars().count() as u16;
    press(&mut app, MouseKind::Left, (number, y), ctrl);
    press(&mut app, MouseKind::Up, (number, y), Mods::default());
    let method = dir.path().join("sections/method.tex");
    assert!(in_front(&app, &method), "{}", screen(&app).text());
    let editor = &app.editors[app.active()];
    assert!(
        editor
            .buffer
            .text()
            .lines()
            .next()
            .is_some_and(|line| line.contains("\\label{sec:method}")),
        "the label's own line: {}",
        screen(&app).text()
    );
    assert_eq!(
        editor
            .buffer
            .rope()
            .char_to_line(editor.selections.primary().head),
        0,
        "the label's line"
    );
    app.run(Command::GoBack);
    assert!(in_front(&app, &main), "{}", screen(&app).text());
    assert!(screen(&app).text().contains("Knuth 1984"), "the paragraph");
}

/// Starts `script` in a terminal in the side pane, and waits until the screen shows `want`.
fn terminal(app: &mut App, script: &str, want: &str) {
    let argv = ["sh".to_string(), "-c".to_string(), script.to_string()];
    let root = app.workspace.root().to_path_buf();
    app.start_session("Stand-in", &argv, &[], &root);
    let deadline = Instant::now() + BACKGROUND;
    loop {
        app.poll();
        app.fit_dock();
        if screen(app).text().contains(want) {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "no {want}: {}",
            screen(app).text()
        );
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// A URL a terminal prints has the menu on a right click, and is copied whole, without the
/// full stop after it, even where it ran on past the pane's edge onto the rows under it.
/// Ctrl+click opens it. A `file:line` it prints has Open File and Copy Path; other words, no
/// menu.
#[test]
#[cfg(unix)]
fn a_terminals_link_has_open_and_copy_on_a_right_click() {
    let (dir, mut app, log) = project();
    app.view.show_sidebar = false;
    let long = format!("https://example.com/long/{}/end", "a".repeat(90));
    let script = format!(
        "echo 'see https://example.com/term/a.'; echo '{long}'; echo 'at alpha.txt:2 here'; \
         echo ready; sleep 60"
    );
    terminal(&mut app, &script, "ready");
    let pane = app.dock_screen().unwrap();
    assert!(long.len() > usize::from(pane.w), "it wraps: {}", pane.w);

    let (x, y) = find(&screen(&app), "https://example.com/term/a");
    right(&mut app, (x + 3, y));
    let rows = menu_rows(&app, &["Open Link", "Copy Link"]);
    assert_eq!(rows, [Some(y + 1), Some(y + 2)], "{}", screen(&app).text());
    let row = screen(&app).row_text(y);
    assert!(
        row.contains("https://example.com/term/a"),
        "the link in view: {row}"
    );
    choose(&mut app, "Copy Link");
    copied(&mut app, "https://example.com/term/a");
    right(&mut app, (x + 3, y));
    choose(&mut app, "Open Link");
    assert_eq!(opened(&log), "https://example.com/term/a");
    let ctrl = Mods {
        ctrl: true,
        ..Mods::default()
    };
    press(&mut app, MouseKind::Left, (x + 3, y), ctrl);
    press(&mut app, MouseKind::Up, (x + 3, y), ctrl);
    assert_eq!(
        opened(&log),
        "https://example.com/term/a",
        "Ctrl+click opens it"
    );

    // The long one, from its last row.
    let (x, y) = find(&screen(&app), "/end");
    right(&mut app, (x + 1, y));
    choose(&mut app, "Copy Link");
    copied(&mut app, &long);

    // Other words have none.
    let (x, y) = find(&screen(&app), "here");
    right(&mut app, (x + 1, y));
    assert!(
        matches!(app.view.overlay, Overlay::None),
        "{}",
        screen(&app).text()
    );

    // A file the output names, at its line.
    let (x, y) = find(&screen(&app), "alpha.txt:2");
    right(&mut app, (x + 1, y));
    let rows = menu_rows(&app, &["Open File", "Copy Path", "Open Link"]);
    assert!(
        rows[0].is_some() && rows[1].is_some() && rows[2].is_none(),
        "{rows:?}"
    );
    choose(&mut app, "Copy Path");
    let alpha = dir.path().join("alpha.txt");
    assert!(same(Path::new(&app.clipboard), &alpha), "{}", app.clipboard);
    right(&mut app, (x + 1, y));
    choose(&mut app, "Open File");
    assert!(in_front(&app, &alpha));
    assert_eq!(
        app.editors[app.active()].selections.primary().head,
        11,
        "line 2"
    );
}

/// Three comments, the second naming the first as "#1" and one that isn't there, and an
/// agent's answer naming the third, which is resolved, as "Comment 3".
fn mentioning() -> (TempDir, App) {
    let (dir, mut app, _) = project();
    app.view.show_sidebar = false;
    app.open(&dir.path().join("alpha.txt")).unwrap();
    let threads = r#"[
      {"id": 1, "file": "alpha.txt", "line": 1, "quote": "first", "text": "Rename this."},
      {"id": 2, "file": "alpha.txt", "line": 2, "quote": "second",
       "text": "Same as #1, and comment 9.",
       "replies": [{"author": "Claude", "text": "Done, as in Comment 3."}]},
      {"id": 3, "file": "alpha.txt", "line": 1, "quote": "line", "text": "Old one.",
       "resolved": true}
    ]"#;
    app.threads = serde_json::from_str(threads).unwrap();
    app.run(Command::ShowComments);
    (dir, app)
}

/// Each card says its number, muted, last in its header, as VS Code's says its metadata;
/// agents are told "Comment 2 on …" and name comments so. A mention in a comment or an answer
/// is a link: a click opens the Comments pane on that comment, lit and in view, as a press on
/// a line's ◆ does; one resolved is listed with the resolved ones and says so, and one that
/// isn't there says that. A right click on one has Go to Comment (the user, 20 November:
/// "since comment boxes are not showing them it's impossible to find that #33").
#[test]
fn a_mention_of_a_comment_goes_to_it() {
    let (_dir, mut app) = mentioning();
    let grid = screen(&app);
    let (x, y) = find(&grid, "#2");
    assert!(
        grid.row_text(y).contains("You · #2"),
        "{}",
        grid.row_text(y)
    );
    let gutter = app.view.theme.gutter.fg;
    assert_eq!(grid.cell(x, y).style.fg, gutter, "muted");
    // Painted in its own run, after who wrote it.
    assert!(
        grid.paint.iter().any(
            |p| matches!(p, Paint::Text { text, color, .. } if text == " · #2" && *color == gutter)
        ),
        "its number in its own muted run"
    );
    // The mention is a link, in the accent.
    let (x, y) = find(&grid, "#1,");
    assert_eq!(grid.cell(x, y).style.fg, app.view.theme.accent);

    click(&mut app, (x, y));
    assert_eq!(app.lit_thread, Some(1), "{}", screen(&app).text());
    assert!(app.dock.open && app.dock.front == crate::dock::Front::Comments);

    let (x, y) = find(&screen(&app), "comment 9");
    click(&mut app, (x + 2, y));
    assert_eq!(
        *app.message.borrow(),
        "There's no comment #9 in this project"
    );
    assert_eq!(app.lit_thread, Some(1), "it stays where it was");

    // The answer's mention of a resolved comment lists the resolved ones, on its card.
    assert!(!screen(&app).text().contains("Old one."));
    let (x, y) = find(&screen(&app), "Comment 3");
    click(&mut app, (x + 2, y));
    assert_eq!(app.lit_thread, Some(3));
    assert!(app.show_resolved);
    assert!(screen(&app).text().contains("Old one."));
    assert!(app.message.borrow().contains("#3 is resolved"));

    // A right click on a mention has Go to Comment.
    let (x, y) = find(&screen(&app), "#1,");
    right(&mut app, (x, y));
    menu_rows(&app, &["Go to Comment #1"]);
    choose(&mut app, "Go to Comment #1");
    assert_eq!(app.lit_thread, Some(1));
}

/// An agent's mention of a comment in a terminal's output: Ctrl+click goes to it, and a right
/// click has Go to Comment.
#[test]
#[cfg(unix)]
fn a_terminals_mention_of_a_comment_goes_to_it() {
    let (_dir, mut app) = mentioning();
    terminal(
        &mut app,
        "echo 'I fixed #2 as asked.'; echo ready; sleep 60",
        "ready",
    );
    let (x, y) = find(&screen(&app), "#2 as");
    let ctrl = Mods {
        ctrl: true,
        ..Mods::default()
    };
    press(&mut app, MouseKind::Left, (x + 1, y), ctrl);
    press(&mut app, MouseKind::Up, (x + 1, y), ctrl);
    assert_eq!(app.lit_thread, Some(2));
    assert_eq!(app.dock.front, crate::dock::Front::Comments);
    // Back to the terminal, and its menu.
    app.dock.front = crate::dock::Front::Session;
    let (x, y) = find(&screen(&app), "#2 as");
    right(&mut app, (x + 1, y));
    choose(&mut app, "Go to Comment #2");
    assert_eq!(app.dock.front, crate::dock::Front::Comments);
}

/// The review handed on names each comment by its number too, as its card does.
#[test]
fn the_review_says_each_comments_number() {
    let (_dir, app) = mentioning();
    let review = super::report::markdown(&app.threads).unwrap();
    assert!(review.contains("#### Line 2 · Open · #2"), "{review}");
}

/// The pointer takes the hand over a link, so a person sees where a press goes before it
/// lands: with Ctrl held on a page or in a terminal, where a plain press does something else,
/// and on a comment's card, where a plain press opens it. Off the link, or with Ctrl let go,
/// it's what it was (the user, 25 November).
#[test]
#[cfg(unix)]
fn the_pointer_takes_the_hand_over_a_link() {
    let (dir, mut app, _log) = project();
    app.view.show_sidebar = false;
    let hover = |app: &mut App, (x, y): (u16, u16), ctrl: bool| {
        press(
            app,
            MouseKind::Move,
            (x, y),
            Mods {
                ctrl,
                ..Mods::default()
            },
        );
    };
    // A page's link: the text's bar over the words, and the hand with Ctrl.
    let page = "See [the docs](https://example.com/docs/page) first.\n";
    fs::write(dir.path().join("page.md"), page).unwrap();
    app.open(&dir.path().join("page.md")).unwrap();
    let (x, y) = find(&screen(&app), "the docs");
    hover(&mut app, (x + 2, y), false);
    assert_eq!(app.pointer(), "text");
    hover(&mut app, (x + 2, y), true);
    assert_eq!(app.pointer(), "pointer", "Ctrl+press opens it");
    let (x2, y2) = find(&screen(&app), "first.");
    hover(&mut app, (x2 + 1, y2), true);
    assert_eq!(app.pointer(), "text", "off the link, Ctrl changes nothing");
    // Ctrl let go: a terminal sends nothing for Ctrl alone, so the next event says so.
    hover(&mut app, (x + 2, y), false);
    assert_eq!(app.pointer(), "text");

    // A terminal's link is the same, and its other words aren't a link.
    terminal(
        &mut app,
        "echo 'see https://example.com/term/a'; echo ready; sleep 60",
        "ready",
    );
    let (x, y) = find(&screen(&app), "https://example.com/term/a");
    hover(&mut app, (x + 3, y), false);
    assert_eq!(app.pointer(), "text");
    hover(&mut app, (x + 3, y), true);
    assert_eq!(app.pointer(), "pointer", "Ctrl+press opens it");

    // A comment's card's link opens on a plain press, so it takes the hand without Ctrl.
    app.open(&dir.path().join("alpha.txt")).unwrap();
    let text = "See https://example.com/spec/a here.";
    let fields = format!(r#""id":4,"file":"alpha.txt","line":1,"quote":"first","text":"{text}""#);
    app.threads = vec![serde_json::from_str(&format!("{{{fields}}}")).unwrap()];
    app.run(Command::ShowComments);
    let (x, y) = find(&screen(&app), "https://example.com/spec/a");
    hover(&mut app, (x + 4, y), false);
    assert_eq!(app.pointer(), "pointer", "a plain press opens it");
    let (x, y) = find(&screen(&app), "See https");
    hover(&mut app, (x + 1, y), false);
    assert_eq!(app.pointer(), "default", "a card's words are no link");
}

/// A path a chat names that ran on past the row's end opens whole: Ctrl+click on the row the
/// path ends on reaches the file, as a press on the row it starts on does.
#[test]
#[cfg(unix)]
fn a_wrapped_path_in_a_chat_opens_whole() {
    let (dir, mut app, _log) = project();
    let deep = dir.path().join("notes/deeper/areas");
    fs::create_dir_all(&deep).unwrap();
    let file = deep.join("booklet.md");
    fs::write(&file, "# Booklet\n").unwrap();
    let shown = file.display();
    terminal(
        &mut app,
        &format!("printf 'Read({shown}) done\\n'; echo ready; sleep 60"),
        "ready",
    );
    let grid = screen(&app);
    let (_, start) = find(&grid, "Read(");
    let (x, end) = find(&grid, ".md)");
    assert_ne!(start, end, "the path wraps: {shown}");
    let ctrl = Mods {
        ctrl: true,
        ..Mods::default()
    };
    press(&mut app, MouseKind::Left, (x + 1, end), ctrl);
    press(&mut app, MouseKind::Up, (x + 1, end), ctrl);
    assert!(
        in_front(&app, &file),
        "not opened from the path's last row:\n{}",
        screen(&app).text()
    );
}

/// Ctrl+click in a page opens the file a link points at, as the hand over it promises, and a
/// bare path a page names opens the file too, as one in a terminal does.
#[test]
fn a_pages_file_link_and_a_bare_path_open_their_files() {
    let (dir, mut app, _log) = project();
    let file = dir.path().join("docs/guide.md");
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(&file, "# Guide\n").unwrap();
    let page = dir.path().join("page.md");
    fs::write(
        &page,
        "See [the guide](docs/guide.md) first.\n\nThen read docs/guide.md too.\n",
    )
    .unwrap();
    app.open(&page).unwrap();
    let ctrl = Mods {
        ctrl: true,
        ..Mods::default()
    };
    // The link's words open what it points at, not a browser.
    let (x, y) = find(&screen(&app), "the guide");
    press(&mut app, MouseKind::Left, (x + 1, y), ctrl);
    press(&mut app, MouseKind::Up, (x + 1, y), ctrl);
    assert!(in_front(&app, &file), "{}", screen(&app).text());
    // A bare path in the page's words does too.
    app.open(&page).unwrap();
    let (x, y) = find(&screen(&app), "docs/guide.md");
    press(&mut app, MouseKind::Left, (x + 1, y), ctrl);
    press(&mut app, MouseKind::Up, (x + 1, y), ctrl);
    assert!(in_front(&app, &file), "{}", screen(&app).text());
}

/// Moves the pointer to `at`, with Ctrl held or not.
fn hover(app: &mut App, at: (u16, u16), ctrl: bool) {
    let mods = Mods {
        ctrl,
        ..Mods::default()
    };
    press(app, MouseKind::Move, at, mods);
}

fn ctrl_click(app: &mut App, at: (u16, u16)) {
    let ctrl = Mods {
        ctrl: true,
        ..Mods::default()
    };
    press(app, MouseKind::Left, at, ctrl);
    press(app, MouseKind::Up, at, ctrl);
}

/// Where `word` starts on the first row that has `row`.
fn word_on(app: &App, row: &str, word: &str) -> (u16, u16) {
    let grid = screen(app);
    let (_, y) = find(&grid, row);
    let text = grid.row_text(y);
    let at = text
        .find(word)
        .unwrap_or_else(|| panic!("no {word} in {text}"));
    (text[..at].chars().count() as u16, y)
}

/// Waits for the words on the screen, including pages still receiving lines.
fn shows(app: &mut App, want: &str) {
    let deadline = Instant::now() + BACKGROUND;
    while !screen(app).text().contains(want) {
        assert!(
            Instant::now() < deadline,
            "no {want}: {}",
            screen(app).text()
        );
        app.poll();
        app.fit_dock();
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// The hand over `word` on the row with `row` with Ctrl held, and Ctrl+click there opens
/// `file` in the file area.
fn opens(app: &mut App, row: &str, word: &str, file: &Path) {
    let (x, y) = word_on(app, row, word);
    hover(app, (x + 2, y), true);
    assert_eq!(app.pointer(), "pointer", "the hand over {word} in {row:?}");
    ctrl_click(app, (x + 2, y));
    assert!(
        in_front(app, file),
        "{word} in {row:?} didn't open {}: {}\n{}",
        file.display(),
        app.message.borrow(),
        screen(app).text()
    );
    app.dock.focused = true;
}

/// A document an agent wrote while it ran, named in its output as Claude Code names one: by
/// its path from the project, after its marks, at the end of a sentence, in quotes, with a
/// line after it. Over each the pointer takes the hand with Ctrl, and Ctrl+click opens the
/// file in the file area. Over words that name no file, and over a path to one that isn't
/// there, it doesn't: the hand is only where a click opens something (the user, 10 December:
/// "even though I see the hand cursor, it's not opening the file").
#[test]
#[cfg(unix)]
fn a_document_an_agent_wrote_opens_from_its_output() {
    let (dir, mut app, _log) = project();
    app.view.show_sidebar = false;
    // Made by the stand-in after it started, as an agent writes a document.
    let script = "mkdir -p docs/notes; printf '# Plan\\nsteps\\n' > docs/notes/plan.md; \
         printf '# Report\\n' > report.md; \
         echo '● Write(docs/notes/plan.md)'; \
         echo '  ⎿  Wrote 2 lines to report.md'; \
         echo 'I put the plan in docs/notes/plan.md.'; \
         echo 'See “report.md” and docs/notes/plan.md:2 then'; \
         echo 'Nothing in gone/missing.md yet'; \
         echo ready; sleep 60";
    terminal(&mut app, script, "ready");
    let plan = dir.path().join("docs/notes/plan.md");
    let report = dir.path().join("report.md");

    opens(&mut app, "● Write(", "docs/notes/plan.md", &plan);
    opens(&mut app, "⎿  Wrote", "report.md", &report);
    opens(&mut app, "I put the plan", "docs/notes/plan.md", &plan);
    opens(&mut app, "See “report.md”", "report.md", &report);
    opens(&mut app, "See “report.md”", "docs/notes/plan.md:2", &plan);
    let head = app.editors[app.active()].selections.primary().head;
    assert_eq!(head, 7, "line 2");

    // No hand where a click opens nothing.
    let (x, y) = word_on(&app, "⎿  Wrote", "Wrote");
    hover(&mut app, (x + 1, y), true);
    assert_eq!(app.pointer(), "text", "a word that names no file");
    let (x, y) = word_on(&app, "Nothing in", "gone/missing.md");
    hover(&mut app, (x + 2, y), true);
    assert_eq!(app.pointer(), "text", "a path to a file that isn't there");
}

/// An agent working in a folder of its own, as one in a worktree is, names its documents
/// from there: they open from the folder it started in, and from the one it has moved to
/// since, as well as from the project's.
#[test]
#[cfg(unix)]
fn a_document_named_from_an_agents_own_folder_opens() {
    let (dir, mut app, _log) = project();
    app.view.show_sidebar = false;
    let away = dir.path().join("trees/agent");
    fs::create_dir_all(&away).unwrap();
    let script = "printf '# Own\\n' > own.md; echo 'Wrote own.md here'; mkdir -p later; \
         cd later; printf '# Moved\\n' > moved.md; echo 'Then moved.md there'; echo ready; \
         sleep 60";
    let argv = ["sh".to_string(), "-c".to_string(), script.to_string()];
    app.start_session("Stand-in", &argv, &[], &away);
    shows(&mut app, "ready");
    opens(&mut app, "Wrote own.md", "own.md", &away.join("own.md"));
    opens(
        &mut app,
        "Then moved.md",
        "moved.md",
        &away.join("later/moved.md"),
    );
}

/// The target is off screen. A jump has to scroll the page to expose it,
/// and opening another file must also put its text in this window.
#[test]
fn a_page_link_goes_to_its_heading_and_a_file_in_both_routes() {
    for menu in [false, true] {
        let (dir, mut app, _log) = project();
        let source = format!(
            "Read [the appendix](#more-notes).\n\n{}\nSee [the chart](chart.txt:2).\n\n## More Notes\n",
            "Other lines.\n\n".repeat(55)
        );
        let page = dir.path().join("page.md");
        fs::write(&page, &source).unwrap();
        fs::write(dir.path().join("chart.txt"), "First\nThe chart is here\n").unwrap();
        app.open(&page).unwrap();
        let follow = |app: &mut App, words: &str| {
            let at = find(&screen(app), words);
            if menu {
                right(app, at);
                choose(app, "Open File");
            } else {
                ctrl_click(app, at);
            }
        };
        shows(&mut app, "appendix");
        assert!(!screen(&app).text().contains("More Notes"));
        follow(&mut app, "appendix");
        assert!(
            screen(&app).text().contains("More Notes"),
            "{}",
            screen(&app).text()
        );
        follow(&mut app, "the chart");
        assert!(
            screen(&app).text().contains("The chart is here"),
            "{}",
            screen(&app).text()
        );
    }
}

#[test]
fn a_page_uses_the_hosts_browser_for_a_web_link() {
    for menu in [false, true] {
        let (dir, mut app, log) = project();
        let page = dir.path().join("page.md");
        fs::write(&page, "Read [the docs](https://example.org/guide).\n").unwrap();
        app.open(&page).unwrap();
        let at = find(&screen(&app), "the docs");
        if menu {
            right(&mut app, at);
            choose(&mut app, "Open Link");
        } else {
            ctrl_click(&mut app, at);
        }
        assert_eq!(opened(&log), "https://example.org/guide");
    }
}
