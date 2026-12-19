//! Choosing more than one row in the Explorer, as VS Code's tree has it: Ctrl with a press
//! puts a row in the selection or takes it out, Shift with a press selects the rows from the
//! one last pressed without it, and a plain press or Esc leaves one. Every row chosen has the
//! selection's wash, on the cell tier as its cells and on the pixel tiers as one shape a run,
//! and what the right-click menu does it does to the whole selection when the row pressed is
//! in it, and to that row alone when it isn't. Driven with real presses and read off the
//! drawn screen and the disk.

use std::fs;
use std::path::PathBuf;

use cellix_input::{Event, Key, KeyEvent, Mods, MouseEvent, MouseKind};
use cellix_render::{Grid, Paint, UNIT};
use tempfile::TempDir;

use super::App;

/// A project of a folder and four files, which the tree lists as box, alpha.txt, beta.txt,
/// delta.txt, gamma.txt.
fn project() -> (TempDir, App) {
    let dir = tempfile::tempdir().unwrap();
    fs::create_dir(dir.path().join("box")).unwrap();
    for name in ["alpha.txt", "beta.txt", "delta.txt", "gamma.txt"] {
        fs::write(dir.path().join(name), "a line\n").unwrap();
    }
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

/// The last place the screen says `text`: a dialog's button, under its title saying the same.
fn find_last(grid: &Grid, text: &str) -> (u16, u16) {
    for y in (0..grid.height()).rev() {
        if let Some(i) = grid.row_text(y).rfind(text) {
            return (grid.row_text(y)[..i].chars().count() as u16, y);
        }
    }
    panic!("{text:?} not on screen:\n{}", grid.text());
}

fn mouse(app: &mut App, kind: MouseKind, (x, y): (u16, u16), mods: Mods) {
    app.handle(Event::Mouse(MouseEvent {
        kind,
        x,
        y,
        fine_x: f32::from(x) + 0.5,
        fine_y: f32::from(y) + 0.5,
        mods,
    }));
}

const CTRL: Mods = Mods {
    ctrl: true,
    alt: false,
    shift: false,
};
const SHIFT: Mods = Mods {
    ctrl: false,
    alt: false,
    shift: true,
};

fn click(app: &mut App, at: (u16, u16), mods: Mods) {
    mouse(app, MouseKind::Left, at, mods);
    mouse(app, MouseKind::Up, at, mods);
}

/// The row the tree draws `name` on, read off the sidebar's own columns.
fn tree_row(app: &App, grid: &Grid, name: &str) -> Option<u16> {
    let area = app.sidebar_area().expect("the Explorer is open");
    (area.y + 1..area.bottom()).find(|y| {
        let text: String = grid
            .row_text(*y)
            .chars()
            .skip(usize::from(area.x))
            .take(usize::from(area.w))
            .collect();
        text.split_whitespace().any(|word| word == name)
    })
}

/// Where to press on the row named `name`.
fn row(app: &App, name: &str) -> (u16, u16) {
    let area = app.sidebar_area().expect("the Explorer is open");
    let grid = screen(app);
    let y = tree_row(app, &grid, name)
        .unwrap_or_else(|| panic!("{name} isn't in the tree:\n{}", grid.text()));
    (area.x + 6, y)
}

fn press(app: &mut App, name: &str, mods: Mods) {
    let at = row(app, name);
    click(app, at, mods);
}

fn right(app: &mut App, name: &str) {
    let at = row(app, name);
    mouse(app, MouseKind::Right, at, Mods::default());
}

fn choose_from_menu(app: &mut App, item: &str) {
    let (x, y) = find(&screen(app), item);
    click(app, (x + 1, y), Mods::default());
}

/// The rows of the tree whose cells have the selection's wash: what the cell tier shows.
fn washed(app: &App) -> Vec<String> {
    let area = app.sidebar_area().unwrap();
    let grid = screen(app);
    // The sidebar stands on the frame, which has its own colours for the panels' washes.
    let active = app.theme().on_frame().row_active;
    ["box", "alpha.txt", "beta.txt", "delta.txt", "gamma.txt"]
        .into_iter()
        .filter(|name| {
            tree_row(app, &grid, name).is_some_and(|y| grid.cell(area.x + 1, y).style.bg == active)
        })
        .map(String::from)
        .collect()
}

/// The selection's wash in the tree on the pixel tiers, as (first row, rows) for each stretch
/// of it with no gap: what reads as one shape, however many panels it's painted with.
fn shapes(app: &App) -> Vec<(i32, i32)> {
    let area = app.sidebar_area().unwrap();
    let grid = screen(app);
    // The sidebar stands on the frame, which has its own colours for the panels' washes.
    let active = app.theme().on_frame().row_active;
    let first = i32::from(area.y + 1) * UNIT;
    let right = i32::from(area.right()) * UNIT;
    let mut spans = grid
        .paint
        .iter()
        .filter_map(|paint| match paint {
            Paint::Panel {
                bounds,
                fill: Some(fill),
                ..
            } if *fill == active && bounds.y >= first && bounds.x < right => {
                Some((bounds.y, bounds.y + bounds.h))
            }
            _ => None,
        })
        .collect::<Vec<_>>();
    spans.sort();
    let mut joined: Vec<(i32, i32)> = Vec::new();
    for (top, bottom) in spans {
        match joined.last_mut() {
            Some(last) if top <= last.1 => last.1 = last.1.max(bottom),
            _ => joined.push((top, bottom)),
        }
    }
    joined
        .into_iter()
        .map(|(top, bottom)| {
            let rows = ((bottom - top) as f32 / UNIT as f32).round() as i32;
            (top / UNIT, rows)
        })
        .collect()
}

fn root(app: &App) -> PathBuf {
    app.workspace.root().to_path_buf()
}

/// Ctrl with a press puts rows in the selection, each drawn with the wash, without opening
/// them, and a second takes one out again. Rows side by side are one shape.
#[test]
fn ctrl_click_chooses_rows_together_and_each_is_washed() {
    let (_dir, mut app) = project();
    press(&mut app, "alpha.txt", Mods::default());
    assert_eq!(washed(&app), ["alpha.txt"]);
    let open = app.editors.len();

    press(&mut app, "gamma.txt", CTRL);
    press(&mut app, "beta.txt", CTRL);
    assert_eq!(washed(&app), ["alpha.txt", "beta.txt", "gamma.txt"]);
    assert_eq!(app.editors.len(), open, "Ctrl with a press opens nothing");
    // alpha and beta stand together, gamma a row past delta.
    let (_, alpha) = row(&app, "alpha.txt");
    let (_, gamma) = row(&app, "gamma.txt");
    assert_eq!(
        shapes(&app),
        [(i32::from(alpha), 2), (i32::from(gamma), 1)],
        "one shape a run of chosen rows"
    );

    press(&mut app, "alpha.txt", CTRL);
    assert_eq!(
        washed(&app),
        ["beta.txt", "gamma.txt"],
        "a second takes it out"
    );
    assert_eq!(
        app.explorer.selection(),
        [root(&app).join("beta.txt"), root(&app).join("gamma.txt")]
    );
}

/// Shift with a press selects every row from the one last pressed without it, both ends in,
/// and a second Shift press ranges from that same row.
#[test]
fn shift_click_selects_the_range_from_the_last_row_pressed() {
    let (_dir, mut app) = project();
    press(&mut app, "alpha.txt", Mods::default());
    press(&mut app, "gamma.txt", SHIFT);
    assert_eq!(
        washed(&app),
        ["alpha.txt", "beta.txt", "delta.txt", "gamma.txt"]
    );
    let (_, alpha) = row(&app, "alpha.txt");
    assert_eq!(shapes(&app), [(i32::from(alpha), 4)]);

    // Upwards from the same anchor, past it.
    press(&mut app, "box", SHIFT);
    assert_eq!(washed(&app), ["box", "alpha.txt"]);
    assert!(
        !app.workspace.expanded().contains(&root(&app).join("box")),
        "Shift with a press doesn't open a folder"
    );
}

/// Esc, after a press in the tree, lets go of the rows chosen together, leaving the focused
/// one; a plain press leaves the row it's on.
#[test]
fn esc_and_a_plain_click_let_go_of_the_rows_chosen_together() {
    let (_dir, mut app) = project();
    press(&mut app, "alpha.txt", Mods::default());
    press(&mut app, "delta.txt", SHIFT);
    assert_eq!(washed(&app), ["alpha.txt", "beta.txt", "delta.txt"]);
    app.handle(Event::Key(KeyEvent::plain(Key::Esc)));
    assert_eq!(washed(&app), ["delta.txt"], "the focused row stays");

    press(&mut app, "beta.txt", CTRL);
    press(&mut app, "gamma.txt", CTRL);
    assert_eq!(washed(&app), ["beta.txt", "delta.txt", "gamma.txt"]);
    press(&mut app, "alpha.txt", Mods::default());
    assert_eq!(washed(&app), ["alpha.txt"]);
}

/// Delete on a row in the selection asks once, saying how many, and deletes them all: a
/// folder and the files with it.
#[test]
fn delete_on_the_selection_deletes_every_row_after_one_question() {
    let (_dir, mut app) = project();
    fs::write(root(&app).join("box/inner.txt"), "in the box\n").unwrap();
    press(&mut app, "box", CTRL);
    press(&mut app, "alpha.txt", CTRL);
    press(&mut app, "gamma.txt", CTRL);
    right(&mut app, "alpha.txt");
    choose_from_menu(&mut app, "Delete 3 Items");
    let text = screen(&app).text();
    assert!(text.contains("Delete 3 items?"), "{text}");
    let Some(question) = &app.asking else {
        panic!("no question:\n{text}");
    };
    assert_eq!(
        question.detail,
        "box, alpha.txt and gamma.txt. This can't be undone."
    );
    let (x, y) = find_last(&screen(&app), "Delete");
    click(&mut app, (x + 1, y), Mods::default());

    let root = root(&app);
    assert!(!root.join("box").exists(), "the folder went");
    assert!(!root.join("alpha.txt").exists());
    assert!(!root.join("gamma.txt").exists());
    assert!(root.join("beta.txt").exists(), "what wasn't chosen stays");
    assert!(root.join("delta.txt").exists());
    let text = screen(&app).text();
    assert!(
        !text.contains("gamma.txt"),
        "the tree lists them no more:\n{text}"
    );
}

/// A right click on a row outside the selection acts on that row alone, as in VS Code, and
/// makes it the selection.
#[test]
fn a_right_click_outside_the_selection_acts_on_that_row_alone() {
    let (_dir, mut app) = project();
    press(&mut app, "alpha.txt", Mods::default());
    press(&mut app, "beta.txt", SHIFT);
    right(&mut app, "delta.txt");
    // The menu stands over the row's name, so the selection is read rather than seen.
    assert_eq!(app.explorer.selection(), [root(&app).join("delta.txt")]);
    choose_from_menu(&mut app, "Delete");
    let text = screen(&app).text();
    assert!(text.contains("Delete delta.txt?"), "{text}");
    let (x, y) = find_last(&screen(&app), "Delete");
    click(&mut app, (x + 1, y), Mods::default());
    let root = root(&app);
    assert!(!root.join("delta.txt").exists());
    assert!(root.join("alpha.txt").exists() && root.join("beta.txt").exists());
}

/// Copy Path and Copy Relative Path on the selection put a path a line on the clipboard.
#[test]
fn copy_path_on_the_selection_copies_a_path_a_line() {
    let (_dir, mut app) = project();
    press(&mut app, "alpha.txt", CTRL);
    press(&mut app, "gamma.txt", CTRL);
    right(&mut app, "gamma.txt");
    choose_from_menu(&mut app, "Copy Relative Path");
    assert_eq!(
        app.view.outgoing_clipboard.take().as_deref(),
        Some("alpha.txt\ngamma.txt")
    );
    assert!(screen(&app).text().contains("Copied 2 relative paths"));

    right(&mut app, "alpha.txt");
    choose_from_menu(&mut app, "Copy Path");
    let root = root(&app);
    let whole = format!(
        "{}\n{}",
        root.join("alpha.txt").display(),
        root.join("gamma.txt").display()
    );
    assert_eq!(app.view.outgoing_clipboard.take(), Some(whole));
}

/// A window that opens files on its own computer offers Reveal in Finder and Open with Default
/// App on a file, and Download only where the workspace is on another machine; each asks the
/// window for that file, and a window that can't is offered none of them (#106).
#[test]
fn a_window_that_opens_files_on_its_own_computer_is_offered_them() {
    use cellix_wire::files::Open;
    let (_dir, mut app) = project();
    right(&mut app, "alpha.txt");
    let text = screen(&app).text();
    assert!(
        !text.contains("Reveal in Finder") && !text.contains("Download"),
        "{text}"
    );
    press(&mut app, "box", Mods::default());

    app.view.files_to_client = true;
    right(&mut app, "alpha.txt");
    let text = screen(&app).text();
    assert!(text.contains("Reveal in Finder"), "{text}");
    assert!(text.contains("Open with Default App"), "{text}");
    assert!(
        !text.contains("Download…"),
        "local: nothing to download: {text}"
    );
    assert!(
        !text.contains("Open in Browser"),
        "a text file isn't a page: {text}"
    );
    choose_from_menu(&mut app, "Open with Default App");
    let alpha = root(&app).join("alpha.txt");
    assert_eq!(
        app.take_outgoing(0).file_offer,
        Some((Open::DefaultApp, alpha.clone()))
    );

    // A page is offered to the window's browser.
    std::fs::write(root(&app).join("page.html"), "<p>hi").unwrap();
    app.refresh_tree();
    right(&mut app, "page.html");
    assert!(screen(&app).text().contains("Open in Browser"));
    choose_from_menu(&mut app, "Open in Browser");
    assert_eq!(
        app.take_outgoing(0).file_offer,
        Some((Open::Browser, root(&app).join("page.html")))
    );

    app.view.files_remote = true;
    right(&mut app, "alpha.txt");
    assert!(screen(&app).text().contains("Download…"));
    choose_from_menu(&mut app, "Download…");
    assert_eq!(
        app.take_outgoing(0).file_offer,
        Some((Open::Download, alpha))
    );
    // A folder on another machine isn't copied down just to be shown: Download… asks for it,
    // with progress and Cancel; Reveal in Finder is dimmed on a folder there.
    right(&mut app, "box");
    let text = screen(&app).text();
    assert!(text.contains("Download…"), "{text}");
    // Reveal is there but unavailable: choosing it asks the window for nothing.
    choose_from_menu(&mut app, "Reveal in Finder");
    assert_eq!(app.take_outgoing(0).file_offer, None);
}

/// Cut File on the selection and Paste Files on a folder moves every file chosen into it.
#[test]
fn cut_and_paste_moves_every_selected_file_into_a_folder() {
    let (_dir, mut app) = project();
    press(&mut app, "alpha.txt", Mods::default());
    press(&mut app, "delta.txt", SHIFT);
    right(&mut app, "beta.txt");
    // The menu says how many it takes.
    choose_from_menu(&mut app, "Cut 3 Files");
    assert!(screen(&app).text().contains("Cut 3 files"));
    right(&mut app, "box");
    assert_eq!(
        app.explorer.selection(),
        [root(&app).join("box")],
        "a row outside the selection"
    );
    choose_from_menu(&mut app, "Paste Files");

    let root = root(&app);
    for name in ["alpha.txt", "beta.txt", "delta.txt"] {
        assert!(
            root.join("box").join(name).is_file(),
            "{name} is in the box"
        );
        assert!(!root.join(name).exists(), "{name} left where it was");
    }
    assert!(root.join("gamma.txt").exists());
    assert!(screen(&app).text().contains("Pasted 3 files"));
}
