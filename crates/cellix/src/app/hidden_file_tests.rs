//! A page over the panes (Settings, Compass, Review, Project setup, Task) hides the file
//! behind it: nothing pressed, typed, pasted or run there may change that file. Backspace in
//! Settings' empty filter took a letter from it, and Compass let plain typing through.

use std::fs;

use cellix_core::Selection;
use cellix_input::{Command, Direction, Event, Key, KeyEvent, Mods, MouseEvent, MouseKind};
use cellix_render::{Grid, Rect};
use tempfile::TempDir;

use super::App;
use crate::compass_view::{Page, View};
use crate::search::Field;

const CTRL: Mods = Mods {
    alt: false,
    ctrl: true,
    shift: false,
};

type Open = fn(&mut App);

const PAGES: [(&str, Open); 5] = [
    ("Settings", |app| app.run(Command::OpenSettings)),
    ("Compass", |app| {
        app.compass_page = Some(Page::all(Default::default()));
    }),
    ("Review", |app| {
        let root = app.workspace.root().to_path_buf();
        app.show_review(app.new_review(root));
    }),
    ("Project setup", |app| app.open_setup_page(false)),
    ("Task", |app| app.show_task_page()),
];

fn press(app: &mut App, key: Key, mods: Mods) {
    app.handle(Event::Key(KeyEvent { key, mods }));
}

/// A file with an edit to undo, its caret after a letter, and the page over it.
fn behind(open: Open) -> (TempDir, App) {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("a.rs"), "first\nsecond\n").unwrap();
    let mut app = App::new(dir.path().to_path_buf(), (130, 30));
    app.open(&dir.path().join("a.rs")).unwrap();
    press(&mut app, Key::Char('x'), Mods::default());
    assert_eq!(app.active_text().unwrap(), "xfirst\nsecond\n");
    open(&mut app);
    assert!(app.file_hidden());
    (dir, app)
}

fn unchanged(app: &App) -> bool {
    app.editors[0].buffer.text() == "xfirst\nsecond\n"
}

#[test]
fn nothing_typed_or_pasted_over_a_page_changes_the_file_behind_it() {
    let none = Mods::default();
    let acts: Vec<(&str, Event)> = [
        ("Ctrl+Z", Key::Char('z'), CTRL),
        ("Ctrl+Y", Key::Char('y'), CTRL),
        ("Ctrl+D", Key::Char('d'), CTRL),
        ("Ctrl+/", Key::Char('/'), CTRL),
        ("q", Key::Char('q'), none),
        ("Enter", Key::Enter, none),
        ("Tab", Key::Tab, none),
        ("Backspace", Key::Backspace, none),
        ("Delete", Key::Delete, none),
    ]
    .into_iter()
    .map(|(name, key, mods)| (name, Event::Key(KeyEvent { key, mods })))
    .chain([("paste", Event::Paste("pasted".into()))])
    .collect();
    let mut changed = Vec::new();
    for (page, open) in PAGES {
        for (name, act) in &acts {
            let (_dir, mut app) = behind(open);
            app.handle(act.clone());
            if !unchanged(&app) {
                changed.push(format!("{page}, {name}"));
            }
        }
    }
    assert!(changed.is_empty(), "changed behind the page: {changed:#?}");
}

/// The palette doesn't offer them there, and one run all the same does nothing.
#[test]
fn no_command_over_a_page_changes_the_file_behind_it() {
    let commands = [
        Command::Undo,
        Command::DuplicateLine,
        Command::DeleteLine,
        Command::MoveLineDown,
        Command::ToggleComment,
        Command::InsertLineAbove,
        Command::Indent,
        Command::Cut,
        Command::PasteLine,
        Command::ReplaceInFile,
        Command::ToggleTracking,
    ];
    let mut wrong = Vec::new();
    for (page, open) in PAGES {
        for command in commands {
            let (_dir, mut app) = behind(open);
            app.clipboard = "pasted\n".into();
            app.editors[0].run(Command::SelectAll, Default::default());
            if command != Command::Cut && app.can_run(command) {
                wrong.push(format!("{page} offers {command:?}"));
            }
            app.run(command);
            if !unchanged(&app) {
                wrong.push(format!("{page}, {command:?} changed it"));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// The page closed, the file takes keys and commands as it did.
#[test]
fn the_file_takes_edits_again_once_the_page_is_closed() {
    let (_dir, mut app) = behind(PAGES[0].1);
    press(&mut app, Key::Esc, Mods::default());
    assert!(!app.file_hidden() && app.can_run(Command::Undo));
    press(&mut app, Key::Char('z'), CTRL);
    assert_eq!(app.active_text().unwrap(), "first\nsecond\n");
}

/// What's pasted while a question is written to Ask Compass goes into the question.
#[test]
fn a_paste_into_ask_compass_is_the_questions() {
    let (_dir, mut app) = behind(|app| {
        let mut page = Page::all(Default::default());
        page.view = View::Brief;
        page.brief.typing = true;
        app.compass_page = Some(page);
    });
    app.handle(Event::Paste("why did\nthis change".into()));
    let page = app.compass_page.as_ref().unwrap();
    assert_eq!(page.brief.question.to_string(), "why did this change");
    assert!(unchanged(&app));
}

/// Shift+Enter, Ctrl+Enter and the Run button run a notebook's cell, but not one behind a page: it would run
/// code, and take the cell's outputs, unseen (codex-review).
#[test]
#[cfg(unix)]
fn no_notebook_cell_runs_from_behind_a_page() {
    const NOTEBOOK: &str = r##"{"cells": [{"cell_type": "code", "id": "one",
        "execution_count": 1, "metadata": {}, "outputs": [], "source": ["train()"]}],
        "metadata": {"kernelspec": {"language": "python", "name": "python3"}},
        "nbformat": 4, "nbformat_minor": 5}"##;
    let run = |open: Option<Open>, mods: Option<Mods>| {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("run.ipynb");
        fs::write(&file, NOTEBOOK).unwrap();
        let mut app = App::new(dir.path().to_path_buf(), (130, 30));
        app.kernel_command = Some(vec!["cat".into()]);
        app.open(&file).unwrap();
        // The button stands by the cell under the pointer.
        let grid = screen(&app);
        let (y, row) = (0..grid.height())
            .map(|y| (y, grid.row_text(y)))
            .find(|(_, row)| row.contains("train()"))
            .unwrap();
        let x = row[..row.find("train()").unwrap()].chars().count() as u16 + 1;
        point(&mut app, MouseKind::Move, x, y);
        let button = app.run_button().expect("the cell's Run button").0;
        if let Some(open) = open {
            open(&mut app);
        }
        match mods {
            Some(mods) => press(&mut app, Key::Enter, mods),
            None => click(&mut app, button),
        }
        !app.kernels.is_empty()
    };
    let shift = Mods {
        shift: true,
        ..Mods::default()
    };
    for mods in [Some(shift), Some(CTRL), None] {
        assert!(run(None, mods), "with no page, the cell runs");
        for (page, open) in PAGES {
            assert!(!run(Some(open), mods), "{page}: the cell ran behind it");
        }
    }
}

fn point(app: &mut App, kind: MouseKind, x: u16, y: u16) {
    app.handle(Event::Mouse(MouseEvent {
        kind,
        x,
        y,
        fine_x: f32::from(x),
        fine_y: f32::from(y) + 0.5,
        mods: Mods::default(),
    }));
}

fn click(app: &mut App, spot: Rect) {
    point(app, MouseKind::Left, spot.x + spot.w / 2, spot.y);
}

fn screen(app: &App) -> Grid {
    let mut grid = Grid::new(app.size().0, app.size().1, app.background());
    app.draw(&mut grid);
    grid
}

/// The file's own buttons aren't drawn over a page, and a press where one was isn't theirs: a
/// tracked change's Accept and Reject settled it unseen (codex-review).
#[test]
fn a_press_where_the_files_buttons_were_is_the_pages() {
    const TEXT: &str = "Some {++added++} words.\n";
    let run = |open: Option<Open>, accept: bool| {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("a.md"), TEXT).unwrap();
        let mut app = App::new(dir.path().to_path_buf(), (130, 30));
        app.open(&dir.path().join("a.md")).unwrap();
        app.editors[0]
            .selections
            .set_single(Selection::cursor(TEXT.find("dded").unwrap()));
        let (_, chips) = app.change_chips().expect("Accept and Reject stand by it");
        if let Some(open) = open {
            open(&mut app);
        }
        click(&mut app, if accept { chips.accept } else { chips.reject });
        app.editors[0].buffer.text()
    };
    for accept in [true, false] {
        assert_ne!(run(None, accept), TEXT, "with no page, it settles");
        for (page, open) in PAGES {
            assert_eq!(run(Some(open), accept), TEXT, "{page}");
        }
    }
}

/// Ctrl+S over a page saves nothing, and says so while there's something to save.
#[test]
fn a_save_over_a_page_says_the_file_isnt_saved() {
    for (page, open) in PAGES {
        let (dir, mut app) = behind(open);
        press(&mut app, Key::Char('s'), CTRL);
        let kept = fs::read_to_string(dir.path().join("a.rs")).unwrap();
        assert_eq!(kept, "first\nsecond\n", "{page}");
        let shown = screen(&app).text();
        assert!(
            shown.contains("Not saved: go back to a.rs"),
            "{page}: {shown}"
        );
    }
}

/// Suggestions, quick fixes and the page's menu act on the file: none shows over a page, one
/// that comes late included, so no press there can take one (codex-review).
#[test]
fn no_suggestion_fix_or_menu_of_the_file_shows_over_a_page() {
    for (page, open) in PAGES {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("a.rs"), "firstly\nfi\n").unwrap();
        let mut app = App::new(dir.path().to_path_buf(), (130, 30));
        app.open(&dir.path().join("a.rs")).unwrap();
        app.run(Command::Move(Direction::Bottom, false));
        for c in "fir".chars() {
            press(&mut app, Key::Char(c), Mods::default());
        }
        assert!(app.suggest_area().is_some(), "a word is offered");
        let suggest = app.view.suggest.take();
        open(&mut app);
        app.view.suggest = suggest;
        assert!(app.suggest_area().is_none(), "{page}: still offered");
        app.run(Command::ShowContextMenu);
        assert!(app.nothing_over(), "{page}: the file's menu opened");
        assert!(!app.can_run(Command::ShowContextMenu), "{page}");
    }
}

/// Ctrl+F in Settings stays with Settings' own filter: no search opens behind it, taking the
/// letters nowhere.
#[test]
fn ctrl_f_in_settings_is_its_filters() {
    let (_dir, mut app) = behind(PAGES[0].1);
    press(&mut app, Key::Char('f'), CTRL);
    assert!(app.nothing_over() && app.search.focus.is_none());
    press(&mut app, Key::Char('t'), Mods::default());
    let page = app.settings_page.as_ref().unwrap();
    assert_eq!(page.filter.to_string(), "t");
    assert!(unchanged(&app));
}

/// In Vim, a key pressed over Compass is no half of a command for the file, left waiting till
/// the page closes: `r` there replaced a letter with the next key pressed in the file.
#[test]
fn vims_keys_over_a_page_wait_for_nothing_in_the_file() {
    for (page, open) in &PAGES[1..3] {
        let (_dir, mut app) = behind(*open);
        app.vim = Some(cellix_input::Vim::default());
        press(&mut app, Key::Char('r'), Mods::default());
        app.compass_page = None;
        app.leave_review(super::Until::Page);
        assert!(!app.file_hidden());
        press(&mut app, Key::Char('h'), Mods::default());
        assert!(
            unchanged(&app),
            "{page}: {:?}",
            app.editors[0].buffer.text()
        );
    }
}

/// Ctrl+F while a question is written to Ask Compass gives the search beside it the keyboard
/// whole: what's typed and what's pasted go to one box (codex-review).
#[test]
fn ctrl_f_from_ask_compass_takes_the_keys_and_the_pastes() {
    let (_dir, mut app) = behind(|app| {
        let mut page = Page::all(Default::default());
        page.view = View::Brief;
        page.brief.typing = true;
        app.compass_page = Some(page);
    });
    press(&mut app, Key::Char('f'), CTRL);
    press(&mut app, Key::Char('a'), Mods::default());
    app.handle(Event::Paste("b".into()));
    assert_eq!(app.search.field_mut().unwrap().to_string(), "ab");
    let page = app.compass_page.as_ref().unwrap();
    assert_eq!(page.brief.question.to_string(), "");
    assert!(unchanged(&app));
}

/// The Comments pane doesn't offer to settle the changes of a file behind a page, which it
/// only counts (codex-review).
#[test]
fn the_comments_pane_settles_no_file_behind_a_page() {
    for (page, open) in PAGES {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("a.md"), "Some {++added++} words.\n").unwrap();
        let mut app = App::new(dir.path().to_path_buf(), (150, 30));
        app.open(&dir.path().join("a.md")).unwrap();
        app.run(Command::ShowComments);
        assert!(screen(&app).text().contains("Reject All"));
        open(&mut app);
        let shown = screen(&app).text();
        assert!(!shown.contains("Reject All"), "{page}: {shown}");
    }
}

/// Enter on a page is the page's, not the search's beside it, whether the page was opened
/// after the search or pressed: with Replace filled in, it replaced every match in the
/// project (codex-review).
#[test]
fn enter_on_a_page_replaces_nothing_in_the_project() {
    for (page, open) in PAGES {
        for pressed in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let file = dir.path().join("b.txt");
            fs::write(&file, "needle\n").unwrap();
            let mut app = App::new(dir.path().to_path_buf(), (150, 30));
            app.open(&file).unwrap();
            app.search.query.insert("needle");
            app.search.replace.insert("lost");
            app.run(Command::ReplaceInProject);
            open(&mut app);
            if pressed {
                app.search.focus = Some(Field::Replace);
                app.leave_question();
                let area = app.sheet_area();
                let (x, y) = (area.x + area.w / 2, area.bottom() - 1);
                point(&mut app, MouseKind::Left, x, y);
            }
            press(&mut app, Key::Enter, Mods::default());
            let kept = fs::read_to_string(&file).unwrap();
            assert_eq!(kept, "needle\n", "{page}, pressed: {pressed}");
        }
    }
    // With no page in front, the same Enter does replace.
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("b.txt");
    fs::write(&file, "needle\n").unwrap();
    let mut app = App::new(dir.path().to_path_buf(), (150, 30));
    app.search.query.insert("needle");
    app.search.replace.insert("lost");
    app.run(Command::ReplaceInProject);
    press(&mut app, Key::Enter, Mods::default());
    assert_eq!(fs::read_to_string(&file).unwrap(), "lost\n");
}

/// The search's own key and a press in its box both take the keyboard from a question being
/// written, so neither letters nor Enter go to the agent (codex-review).
#[test]
fn the_search_and_ask_compass_never_share_the_keyboard() {
    let asking: Open = |app| {
        let mut page = Page::all(Default::default());
        page.view = View::Brief;
        page.brief.typing = true;
        app.compass_page = Some(page);
    };
    for by_mouse in [false, true] {
        let (_dir, mut app) = behind(asking);
        app.run(Command::FindInProject);
        if by_mouse {
            app.search.focus = None;
            app.compass_page.as_mut().unwrap().brief.typing = true;
            let area = app.sidebar_area().unwrap();
            point(&mut app, MouseKind::Left, area.x + 4, area.y + 1);
        }
        assert!(!app.asking_compass(), "by mouse: {by_mouse}");
        press(&mut app, Key::Char('a'), Mods::default());
        app.handle(Event::Paste("b".into()));
        assert_eq!(app.search.query.to_string(), "ab", "by mouse: {by_mouse}");
        let page = app.compass_page.as_ref().unwrap();
        assert_eq!(page.brief.question.to_string(), "");
    }
}

/// A press in the search's box takes the keyboard back from a page opened since, from the
/// first key, though the box had it before the page did (codex-review).
#[test]
fn a_press_in_the_search_box_takes_it_back_from_a_page_at_once() {
    let (_dir, mut app) = behind(|app| {
        app.run(Command::FindInProject);
        app.compass_page = Some(Page::all(Default::default()));
    });
    let area = app.sidebar_area().unwrap();
    point(&mut app, MouseKind::Left, area.x + 4, area.y + 1);
    press(&mut app, Key::Char('a'), Mods::default());
    assert_eq!(app.search.query.to_string(), "a");
}
