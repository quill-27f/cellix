//! The wheel with Find open. In 0.25.1 Find's bar took every mouse event while it was up and
//! did nothing with the wheel, so what it looked through stopped scrolling. VS Code's editor
//! scrolls under its find widget, with the widget, its words and its marks kept; so does
//! everything Find looks through here: a file, a page, Review, a list in the side pane and a
//! terminal's tab. Driven through the app and read off the drawn grid.

use std::fs;
use std::path::Path;
use std::time::{Duration, Instant};

use cellix_input::{Command, Event, Key, KeyEvent, Mods, MouseEvent, MouseKind};
use cellix_render::{Grid, Rect};
use tempfile::TempDir;

use super::{App, Looked, Overlay};
use cellix_review::Thread;

/// How long a test waits on git, a search or a terminal: the shared machine can be loaded.
const PATIENCE: Duration = Duration::from_secs(120);

fn open(name: &str, text: &str) -> (TempDir, App) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(name);
    fs::write(&path, text).unwrap();
    let mut app = App::new(dir.path().to_path_buf(), (120, 30));
    app.open(&path).unwrap();
    (dir, app)
}

fn screen(app: &App) -> Grid {
    let mut grid = Grid::new(app.size().0, app.size().1, app.background());
    app.draw(&mut grid);
    grid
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

/// The wheel turned `times` notches, as a mouse's are, apart enough not to be a trackpad's.
fn turn(app: &mut App, down: bool, at: (u16, u16), times: usize) {
    let kind = if down {
        MouseKind::ScrollDown
    } else {
        MouseKind::ScrollUp
    };
    for _ in 0..times {
        mouse(app, kind, at);
    }
}

fn typed(app: &mut App, text: &str) {
    for c in text.chars() {
        app.handle(Event::Key(KeyEvent::plain(Key::Char(c))));
    }
}

fn find_key(app: &mut App) {
    app.handle(Event::Key(KeyEvent::ctrl('f')));
}

/// The lowest number drawn after `word` inside `area`: which of the numbered lines is at the
/// top of what's in view there.
fn first_shown(grid: &Grid, area: Rect, word: &str) -> Option<u32> {
    (area.y..area.bottom())
        .flat_map(|y| {
            let row: String = (grid.row_text(y).chars())
                .skip(usize::from(area.x))
                .take(usize::from(area.w))
                .collect();
            row.match_indices(word)
                .filter_map(|(at, _)| {
                    let digits: String = row[at + word.len()..]
                        .chars()
                        .take_while(char::is_ascii_digit)
                        .collect();
                    digits.parse().ok()
                })
                .collect::<Vec<u32>>()
        })
        .min()
}

/// What Find holds, with its bar still up.
fn query(app: &App) -> String {
    match &app.view.overlay {
        Overlay::Find(find) => find.query.text().to_string(),
        _ => panic!("Find was put away"),
    }
}

fn wait(app: &mut App, what: &str, done: impl Fn(&mut App) -> bool) {
    let deadline = Instant::now() + PATIENCE;
    while !done(app) {
        assert!(
            Instant::now() < deadline,
            "no {what}: {}",
            screen(app).text()
        );
        app.poll();
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// The file under Find's bar scrolls with the wheel, over the text and over the bar itself
/// as VS Code's does; the bar keeps its words and its count, the marks stay, and what's typed
/// next goes on into the bar, not the file.
#[test]
fn the_wheel_scrolls_a_file_under_find() {
    let text: String = (0..200)
        .map(|n| {
            let tail = if n == 0 || n == 150 { " needle" } else { "" };
            format!("row {n:03} of the file{tail}\n")
        })
        .collect();
    let (dir, mut app) = open("long.txt", &text);
    find_key(&mut app);
    typed(&mut app, "needle");
    let grid = screen(&app);
    assert!(grid.text().contains("1 of 2"), "{}", grid.text());
    let area = app.focused_area();
    assert_eq!(first_shown(&grid, area, "row "), Some(0));

    let middle = (area.x + area.w / 3, area.y + area.h / 2);
    turn(&mut app, true, middle, 3);
    let grid = screen(&app);
    let after = first_shown(&grid, area, "row ").unwrap();
    assert!(after > 0, "the file scrolled under Find:\n{}", grid.text());
    assert_eq!(query(&app), "needle");
    assert!(grid.text().contains("1 of 2"), "{}", grid.text());

    // Over the bar itself the file goes on scrolling.
    let bar = app.find_bar();
    turn(&mut app, true, (bar.x + 4, bar.y), 2);
    let further = first_shown(&screen(&app), area, "row ").unwrap();
    assert!(further > after, "{further} after {after}");

    // And back up to the top, the first needle still marked.
    turn(&mut app, false, middle, 20);
    let grid = screen(&app);
    assert_eq!(first_shown(&grid, area, "row "), Some(0));
    let (x, y) = (0..grid.height())
        .find_map(|y| {
            let row = grid.row_text(y);
            let at = row.find("row 000 of the file needle")?;
            Some((row[..at].chars().count() as u16, y))
        })
        .expect("the first row");
    let at = x + "row 000 of the file ".len() as u16;
    assert_eq!(grid.cell(at, y).style.bg, app.view.theme.current_match());

    // Typing goes on into the bar.
    typed(&mut app, "s");
    assert_eq!(query(&app), "needles");
    assert!(app.editors[app.active()].buffer.text() == text);
    assert_eq!(
        fs::read_to_string(dir.path().join("long.txt")).unwrap(),
        text
    );
}

/// A Markdown file's page scrolls under Find as its source does.
#[test]
fn the_wheel_scrolls_a_page_under_find() {
    let text: String = (0..150)
        .map(|n| format!("Para {n:03} of the page, a needle in it.\n\n"))
        .collect();
    let (_dir, mut app) = open("long.md", &text);
    assert!(app.editors[app.active()].has_page());
    find_key(&mut app);
    typed(&mut app, "needle");
    let area = app.focused_area();
    assert_eq!(first_shown(&screen(&app), area, "Para "), Some(0));

    turn(
        &mut app,
        true,
        (area.x + area.w / 3, area.y + area.h / 2),
        4,
    );
    let grid = screen(&app);
    let after = first_shown(&grid, area, "Para ").unwrap();
    assert!(after > 0, "the page scrolled under Find:\n{}", grid.text());
    assert_eq!(query(&app), "needle");
}

fn git(dir: &Path, args: &[&str]) {
    let status = std::process::Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .output()
        .unwrap()
        .status;
    assert!(status.success(), "git {args:?}");
}

/// Review, with Find looking through its changes, scrolls under the wheel.
#[test]
fn the_wheel_scrolls_review_under_find() {
    let dir = tempfile::tempdir().unwrap();
    let old: String = (0..200).map(|n| format!("row {n:03}\n")).collect();
    fs::write(dir.path().join("long.txt"), &old).unwrap();
    git(dir.path(), &["init", "-q"]);
    git(dir.path(), &["config", "user.email", "t@example.com"]);
    git(dir.path(), &["config", "user.name", "Tester"]);
    git(dir.path(), &["add", "."]);
    git(dir.path(), &["commit", "-q", "-m", "base"]);
    // A change every twenty rows, each a card of its own, more than the screen holds.
    let mut new = old.clone();
    for n in (0..200).step_by(20) {
        new = new.replace(&format!("row {n:03}\n"), &format!("row {n:03} needle\n"));
    }
    fs::write(dir.path().join("long.txt"), &new).unwrap();
    let mut app = App::new(dir.path().to_path_buf(), (120, 30));
    wait(&mut app, "git's answer", |app| {
        app.poll_disk();
        app.disk_look.is_none()
    });
    app.run(Command::OpenDiff);
    find_key(&mut app);
    assert!(matches!(&app.view.overlay, Overlay::Find(find) if find.looked == Looked::Review));
    typed(&mut app, "needle");
    let area = app.main_area();
    let before = first_shown(&screen(&app), area, "row ").unwrap();

    turn(
        &mut app,
        true,
        (area.x + area.w / 3, area.y + area.h / 2),
        5,
    );
    let grid = screen(&app);
    let after = first_shown(&grid, area, "row ").unwrap();
    assert!(
        after > before,
        "Review scrolled under Find:\n{}",
        grid.text()
    );
    assert_eq!(query(&app), "needle");
}

/// The side pane's list, with Find looking through it, scrolls under the wheel.
#[test]
fn the_wheel_scrolls_a_pane_list_under_find() {
    let (_dir, mut app) = open("alpha.txt", "first line\n");
    app.view.show_sidebar = false;
    let thread = |id: u32| -> Thread {
        let about = if id.is_multiple_of(4) {
            "needles"
        } else {
            "hay"
        };
        let text = format!("note {id:03} about {about}");
        let fields = format!(r#""id":{id},"file":"alpha.txt","line":1,"text":"{text}""#);
        serde_json::from_str(&format!("{{{fields},\"quote\":\"\"}}")).unwrap()
    };
    app.threads = (1..=12).map(thread).collect();
    app.run(Command::ShowComments);
    let panel = app.dock_panel().unwrap();
    mouse(&mut app, MouseKind::Left, (panel.x + 3, panel.y));
    mouse(&mut app, MouseKind::Up, (panel.x + 3, panel.y));
    find_key(&mut app);
    assert!(matches!(&app.view.overlay, Overlay::Find(find) if find.listed));
    typed(&mut app, "needles");
    let grid = screen(&app);
    assert!(grid.text().contains("1 of 3"), "{}", grid.text());
    let before = first_shown(&grid, panel, "note ").unwrap();

    // Three rows a notch, and a card is eight or so: far enough that its first card goes.
    turn(
        &mut app,
        true,
        (panel.x + panel.w / 2, panel.y + panel.h / 2),
        6,
    );
    let grid = screen(&app);
    let after = first_shown(&grid, panel, "note ").unwrap();
    assert!(
        after > before,
        "the list scrolled under Find:\n{}",
        grid.text()
    );
    assert_eq!(query(&app), "needles");
}

/// A terminal's tab, with Find looking through it, scrolls back and on under the wheel.
#[cfg(unix)]
#[test]
fn the_wheel_scrolls_a_terminal_under_find() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(dir.path().to_path_buf(), (160, 40));
    let lines = "i=0; while [ $i -lt 120 ]; do printf 'row %03d\\n' $i; i=$((i+1)); done; cat";
    let argv = ["sh".to_string(), "-c".to_string(), lines.to_string()];
    let root = app.workspace.root().to_path_buf();
    app.start_session("Stand-in", &argv, &[], &root);
    wait(&mut app, "the terminal's last row", |app| {
        app.fit_dock();
        screen(app).text().contains("row 119")
    });
    app.dock.focused = true;
    find_key(&mut app);
    assert!(matches!(&app.view.overlay, Overlay::Find(find) if find.pane));
    // Rows 110 to 119; what's typed doesn't start as the rows do, so it isn't read as one.
    typed(&mut app, "w 11");
    let area = app.dock_screen().unwrap();
    let grid = screen(&app);
    assert!(grid.text().contains("10 of 10"), "{}", grid.text());
    let before = first_shown(&grid, area, "row ").unwrap();

    turn(
        &mut app,
        false,
        (area.x + area.w / 2, area.y + area.h / 2),
        5,
    );
    let grid = screen(&app);
    let after = first_shown(&grid, area, "row ").unwrap();
    assert!(
        after < before,
        "the terminal scrolled back under Find:\n{}",
        grid.text()
    );
    assert_eq!(query(&app), "w 11");
}

/// The project's Search scrolls its results while its field has the keyboard, as it did.
#[test]
fn the_wheel_scrolls_search_results_while_typing_in_search() {
    let dir = tempfile::tempdir().unwrap();
    for n in 0..60 {
        fs::write(dir.path().join(format!("f{n:03}.txt")), "a needle\n").unwrap();
    }
    let mut app = App::new(dir.path().to_path_buf(), (120, 30));
    app.run(Command::FindInProject);
    typed(&mut app, "needle");
    wait(&mut app, "results", |app| {
        let text = screen(app).text();
        !text.contains("Searching") && text.contains(" results")
    });
    // The state window owns its sidebar and has no activity rail.
    // Read the file numbers from the rendered rows, in either layout.
    let grid = screen(&app);
    let area = Rect::new(0, 0, grid.width(), grid.height());
    let before = first_shown(&grid, area, " f").unwrap();

    turn(&mut app, true, (12, area.h / 2), 5);
    let grid = screen(&app);
    let after = first_shown(&grid, area, " f").unwrap();
    assert!(after > before, "the results scrolled:\n{}", grid.text());
    assert!(grid.row_text(1).contains("needle"), "{}", grid.text());
    typed(&mut app, "z");
    wait(&mut app, "updated query", |app| {
        let grid = screen(app);
        grid.row_text(1).contains("needlez") && grid.text().contains("No results")
    });
}
