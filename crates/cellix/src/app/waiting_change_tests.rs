//! A change an agent proposes and waits on, while something else takes Review's place: it's put
//! aside, never lost, and the status bar says so until it's back (#267).

use std::collections::HashMap;
use std::fs;
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Weak};

use cellix_input::{Command, Event, Key, KeyEvent, Mods, MouseEvent, MouseKind};
use cellix_render::Grid;
use serde_json::json;
use tempfile::TempDir;

use super::review_place::a_connection;
use super::{App, IdeCall};

fn project() -> (TempDir, App) {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("alpha.txt"), "first line\n").unwrap();
    let app = App::new(dir.path().to_path_buf(), (150, 36));
    (dir, app)
}

fn screen(app: &App) -> Grid {
    let mut grid = Grid::new(app.size().0, app.size().1, app.background());
    app.draw(&mut grid);
    grid
}

fn propose(app: &mut App, dir: &TempDir, tab: &str, new: &str) -> Receiver<Vec<String>> {
    propose_from(app, dir, &a_connection(), tab, new)
}

/// The same, from the agent whose connection is `from`.
fn propose_from(
    app: &mut App,
    dir: &TempDir,
    from: &Weak<()>,
    tab: &str,
    new: &str,
) -> Receiver<Vec<String>> {
    let path = dir.path().join("alpha.txt");
    let (reply, answer) = std::sync::mpsc::channel();
    app.ide_call(IdeCall {
        tool: "openDiff".into(),
        args: json!({
            "old_file_path": path, "new_file_path": path, "new_file_contents": new,
            "tab_name": tab,
        }),
        reply,
        from: from.clone(),
    });
    answer
}

/// A proposed change's own button, which Review has at any width: its list, with the words
/// over it, goes where there's no room.
const SHOWN: &str = "[Accept]";
const WAITS: &str = "A proposed change waits";

fn shown(app: &App) -> bool {
    screen(app).text().contains(SHOWN)
}

fn foot(app: &App) -> String {
    let grid = screen(app);
    grid.row_text(grid.height() - 1)
}

fn esc(app: &mut App) {
    app.handle(Event::Key(KeyEvent::plain(Key::Esc)));
}

/// Show All opens an undo's whole list over Review. A change that waits is neither taken along
/// with that Review nor lost: it's in front, is answered, and closing the list has Review back.
#[test]
fn a_waiting_change_outlasts_a_list_opened_over_review() {
    for from_review in [false, true] {
        let (dir, mut app) = project();
        let answer = propose(&mut app, &dir, "t", "first line\nsecond\n");
        assert!(shown(&app));
        if from_review {
            let review = app.new_review(dir.path().to_path_buf());
            app.show_review(review);
            assert!(!shown(&app), "Review is over it");
        }
        app.show_text("left01.rs: it's read-only\n");
        app.handle(Event::Tick);
        assert!(shown(&app), "from Review: {from_review}");
        assert!(answer.try_recv().is_err(), "answered for the person");
        app.run(Command::AcceptProposal);
        assert_eq!(answer.try_recv().unwrap()[0], "FILE_SAVED");
        assert!(!shown(&app) && app.review.is_none());
        let list = screen(&app).text();
        assert!(list.contains("left01.rs: it's read-only"), "{list}");
        app.run(Command::CloseTab);
        assert_eq!(app.review.is_some(), from_review);
    }
}

/// Whichever page takes its place, a change that waits is put aside, the bar says it waits,
/// and it's back as that page closes, to be accepted: it was gone, the agent waiting still.
#[test]
fn a_waiting_change_comes_back_when_the_page_over_it_closes() {
    for page in [
        Command::ShowTodos,
        Command::ShowOutline,
        Command::ShowSourceControl,
        Command::ShowAgentContext,
        Command::ShowCompass,
        Command::OpenSettings,
    ] {
        let (dir, mut app) = project();
        let answer = propose(&mut app, &dir, "t", "first line\nsecond\n");
        assert!(shown(&app), "{page:?}");
        app.run(page);
        assert!(!shown(&app), "{page:?} takes its place");
        assert!(foot(&app).contains(WAITS), "{page:?}: {}", foot(&app));
        app.handle(Event::Tick);
        assert!(!shown(&app), "{page:?} still shows");
        assert!(
            answer.try_recv().is_err(),
            "{page:?} answered for the person"
        );
        if page == Command::OpenSettings {
            app.run(page);
        } else {
            app.hide_sidebar();
            app.handle(Event::Tick);
        }
        assert!(shown(&app), "{page:?} closed, and it isn't back");
        assert!(!foot(&app).contains(WAITS), "{page:?}: {}", foot(&app));
        app.run(Command::AcceptProposal);
        assert_eq!(answer.try_recv().unwrap()[0], "FILE_SAVED", "{page:?}");
        assert!(!shown(&app), "{page:?}");
    }
}

/// However narrow the window, the bar says a change waits, shorter where the whole doesn't
/// fit, and a press on it shows the change: at 60 columns it said "0 needs you".
#[test]
fn the_bar_says_a_change_waits_at_any_width() {
    let mut forms = std::collections::BTreeSet::new();
    for width in 46..=150 {
        let (dir, mut app) = project();
        app.handle(Event::Resize(width, 36));
        let _answer = propose(&mut app, &dir, "t", "second\n");
        app.run(Command::ShowTodos);
        app.hide_sidebar();
        app.run(Command::OpenSettings);
        let said = foot(&app);
        assert!(!said.contains("needs you"), "{width}: {said}");
        let words = [
            "A proposed change waits · Ctrl+G shows it",
            WAITS,
            "Change waits",
        ];
        let form = (words.into_iter())
            .find(|words| said.contains(words))
            .unwrap_or_else(|| panic!("{width}: {said}"));
        forms.insert(form);
        let (at, end) = app.view.change_line_at.get().expect("where it's said");
        assert!(end <= width && at < end, "{width}: {at} to {end}");
        app.handle(Event::Mouse(MouseEvent {
            kind: MouseKind::Left,
            x: end - 1,
            y: 35,
            fine_x: f32::from(end - 1),
            fine_y: 35.5,
            mods: Mods::default(),
        }));
        assert!(shown(&app), "{width}: a press shows it");
    }
    assert_eq!(forms.len(), 3, "{forms:?}");
}

/// From one page to the next it stays aside, and Settings closing over a sidebar page opened
/// since doesn't bring it over that.
#[test]
fn a_waiting_change_stays_aside_from_page_to_page() {
    let (dir, mut app) = project();
    let _answer = propose(&mut app, &dir, "t", "second\n");
    app.run(Command::ShowTodos);
    app.run(Command::ShowOutline);
    app.run(Command::OpenSettings);
    app.run(Command::OpenSettings);
    assert!(!shown(&app) && foot(&app).contains(WAITS), "{}", foot(&app));
    app.hide_sidebar();
    app.handle(Event::Tick);
    assert!(shown(&app));
}

/// Esc puts it out of the way until it's asked for: Review's key and a press on the bar's
/// words bring it back. The key rejected it, unseen.
#[test]
fn a_waiting_change_put_out_of_the_way_is_a_key_or_a_press_away() {
    let (dir, mut app) = project();
    let answer = propose(&mut app, &dir, "t", "second\n");
    esc(&mut app);
    app.handle(Event::Tick);
    assert!(!shown(&app) && foot(&app).contains(WAITS), "{}", foot(&app));
    assert!(answer.try_recv().is_err(), "Esc puts it aside, no more");
    app.handle(Event::Key(KeyEvent {
        mods: Mods {
            ctrl: true,
            ..Mods::default()
        },
        ..KeyEvent::plain(Key::Char('g'))
    }));
    assert!(shown(&app));
    assert!(
        answer.try_recv().is_err(),
        "the key answered for the person"
    );
    esc(&mut app);
    let row = foot(&app);
    let x = row[..row.find(WAITS).expect("said")].chars().count() as u16 + 3;
    let y = app.size().1 - 1;
    app.handle(Event::Mouse(MouseEvent {
        kind: MouseKind::Left,
        x,
        y,
        fine_x: f32::from(x),
        fine_y: f32::from(y) + 0.5,
        mods: Mods::default(),
    }));
    assert!(shown(&app), "{row}");
    // Accept while it's aside shows it first: nothing is written that isn't in view.
    esc(&mut app);
    app.run(Command::AcceptProposal);
    assert!(shown(&app) && answer.try_recv().is_err());
    app.run(Command::AcceptProposal);
    assert_eq!(answer.try_recv().unwrap()[0], "FILE_SAVED");
}

/// Answered in the agent's own prompt while it's aside, it's gone with its words, and the page
/// in front stays; the next in line is shown.
#[test]
fn a_change_withdrawn_while_aside_leaves_the_page_in_front() {
    let (dir, mut app) = project();
    let _first = propose(&mut app, &dir, "t", "second\n");
    app.run(Command::OpenSettings);
    assert_eq!(app.withdraw_diff(Some("t"), &a_connection()), 1);
    assert!(app.settings_page.is_some());
    assert!(!foot(&app).contains(WAITS), "{}", foot(&app));
    app.run(Command::OpenSettings);
    app.handle(Event::Tick);
    assert!(!shown(&app));

    let _one = propose(&mut app, &dir, "one", "second\n");
    let _two = propose(&mut app, &dir, "two", "third\n");
    app.run(Command::ShowTodos);
    assert_eq!(app.withdraw_diff(Some("one"), &a_connection()), 1);
    assert!(shown(&app), "the next in line");
    assert!(!foot(&app).contains(WAITS), "{}", foot(&app));
}

/// Review as the person opened it closes for good, as ever.
#[test]
fn a_review_the_person_opened_closes_for_good() {
    let (_dir, mut app) = project();
    app.run(Command::OpenDiff);
    assert!(app.review.is_some());
    app.run(Command::ShowTodos);
    app.hide_sidebar();
    app.handle(Event::Tick);
    assert!(app.review.is_none());
    assert!(!foot(&app).contains(WAITS));
}

/// What can stand over a change in this window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Over {
    Settings,
    Compass,
    /// The side pane, maximized.
    Pane,
    /// The sidebar's drawer, in a small window.
    Drawer,
}

fn put_over(app: &mut App, over: Over) {
    match over {
        Over::Settings => app.run(Command::OpenSettings),
        Over::Compass => {
            // The project's own page, not the sidebar's list.
            let root = app.workspace.root().to_path_buf();
            app.track_folder(&root);
            app.open_project_compass(root);
            assert!(app.compass_page.is_some(), "Compass's page is open");
        }
        Over::Pane => {
            app.tab_for("Codex", "one");
            app.run(Command::MaximizePane);
        }
        Over::Drawer => {
            app.handle(Event::Resize(60, 36));
            app.run(Command::ToggleSidebar);
        }
    }
}

const OVERS: [Over; 4] = [Over::Settings, Over::Compass, Over::Pane, Over::Drawer];

/// Each way to answer from outside Review: the first only shows a change that isn't in front,
/// whichever came first and whatever stands over it, and the second answers it (codex-review's
/// 1 and 2 on 7e044d414: they were answered unseen).
#[test]
fn nothing_answers_a_change_this_window_does_not_show() {
    for over in OVERS {
        for (way, said) in [
            (Command::AcceptProposal, "FILE_SAVED"),
            (Command::RejectProposal, "DIFF_REJECTED"),
            (Command::OpenDiff, "DIFF_REJECTED"),
        ] {
            for order in ["before", "after", "next in line"] {
                let what = format!("{over:?}, {way:?}, {order}");
                let (dir, mut app) = project();
                let answer = match order {
                    "before" => {
                        let answer = propose(&mut app, &dir, "a", "second\n");
                        put_over(&mut app, over);
                        answer
                    }
                    "after" => {
                        put_over(&mut app, over);
                        propose(&mut app, &dir, "a", "second\n")
                    }
                    _ => {
                        let _gone = propose(&mut app, &dir, "gone", "third\n");
                        let answer = propose(&mut app, &dir, "a", "second\n");
                        put_over(&mut app, over);
                        assert_eq!(app.withdraw_diff(Some("gone"), &a_connection()), 1);
                        answer
                    }
                };
                if !shown(&app) {
                    app.run(way);
                    assert!(answer.try_recv().is_err(), "{what}: answered unseen");
                }
                assert!(shown(&app), "{what}: not shown by the first");
                app.run(way);
                assert_eq!(answer.try_recv().expect(&what)[0], said, "{what}");
            }
        }
    }
}

/// Project setup may hold answers not yet saved, so nothing closes it: the change is said to
/// come after it, and is in front once it's closed.
#[test]
fn a_change_behind_project_setup_waits_for_it_to_close() {
    for way in [
        Command::AcceptProposal,
        Command::RejectProposal,
        Command::OpenDiff,
    ] {
        let (dir, mut app) = project();
        app.run(Command::SetupProjectHarness);
        assert!(app.setup_page.is_some());
        let answer = propose(&mut app, &dir, "a", "second\n");
        assert!(foot(&app).contains(WAITS), "{}", foot(&app));
        for _ in 0..2 {
            app.run(way);
            assert!(answer.try_recv().is_err() && app.setup_page.is_some());
            assert!(
                app.message
                    .borrow()
                    .contains("once Project setup is closed")
            );
        }
        app.setup_page = None;
        app.handle(Event::Tick);
        assert!(shown(&app), "{way:?}");
        app.run(way);
        assert!(answer.try_recv().is_ok(), "{way:?}");
    }
}

/// Behind a page as it comes, it waits as one put aside does, with the bar's words.
#[test]
fn a_change_that_comes_behind_a_page_is_said_to_wait() {
    for over in [Over::Settings, Over::Compass, Over::Pane] {
        let (dir, mut app) = project();
        // With a file open: a maximized pane's words about it stood in place of these.
        app.open(&dir.path().join("alpha.txt")).unwrap();
        put_over(&mut app, over);
        let _answer = propose(&mut app, &dir, "a", "second\n");
        app.say("");
        assert!(!shown(&app), "{over:?}");
        assert!(foot(&app).contains(WAITS), "{over:?}: {}", foot(&app));
        app.run(Command::OpenDiff);
        assert!(shown(&app) && !foot(&app).contains(WAITS), "{over:?}");
    }
}

/// A new version of the one that waits leaves the queue as it is: the next was taken from it
/// and lost, its agent told no (codex-review's 3).
#[test]
fn a_new_version_of_a_change_leaves_the_next_in_line() {
    for aside in [false, true] {
        let (dir, mut app) = project();
        let old = propose(&mut app, &dir, "a", "second\n");
        if aside {
            esc(&mut app);
        }
        let next = propose(&mut app, &dir, "b", "third\n");
        let new = propose(&mut app, &dir, "a", "fourth\n");
        assert_eq!(old.try_recv().unwrap()[0], "DIFF_REJECTED");
        assert!(next.try_recv().is_err() && new.try_recv().is_err());
        if aside {
            app.run(Command::OpenDiff);
        }
        assert!(shown(&app));
        app.run(Command::AcceptProposal);
        assert_eq!(new.try_recv().unwrap(), ["FILE_SAVED", "fourth\n"]);
        assert!(shown(&app));
        app.run(Command::AcceptProposal);
        assert_eq!(next.try_recv().unwrap(), ["FILE_SAVED", "third\n"]);
    }
}

fn press(app: &mut App, (x, y): (u16, u16)) {
    app.handle(Event::Mouse(MouseEvent {
        kind: MouseKind::Left,
        x,
        y,
        fine_x: f32::from(x),
        fine_y: f32::from(y) + 0.5,
        mods: Mods::default(),
    }));
}

fn find(grid: &Grid, words: &str) -> (u16, u16) {
    (0..grid.height())
        .find_map(|y| {
            let row = grid.row_text(y);
            let at = row.find(words)?;
            Some((row[..at].chars().count() as u16 + 1, y))
        })
        .unwrap_or_else(|| panic!("{words} isn't there: {}", grid.text()))
}

fn typed(app: &mut App, words: &str) {
    for c in words.chars() {
        app.handle(Event::Key(KeyEvent::plain(Key::Char(c))));
    }
}

/// The reason typed for one change is never another's: withdrawn or replaced while the
/// question is up, it takes the question with it, and the words are on the clipboard
/// (codex-review's 4).
#[test]
fn a_reason_for_a_change_that_went_reaches_no_other() {
    for replaced in [false, true] {
        for enter_first in [false, true] {
            let (dir, mut app) = project();
            let first = propose(&mut app, &dir, "a", "second\n");
            let at = find(&screen(&app), "Reject");
            press(&mut app, at);
            assert!(screen(&app).text().contains("Why reject it?"));
            typed(&mut app, "wrong file");
            let other = if replaced {
                propose(&mut app, &dir, "a", "third\n")
            } else {
                let other = propose(&mut app, &dir, "b", "third\n");
                assert_eq!(app.withdraw_diff(Some("a"), &a_connection()), 1);
                other
            };
            assert_eq!(first.try_recv().unwrap()[0], "DIFF_REJECTED");
            // Enter may come before anything else has closed the question.
            if enter_first {
                app.handle(Event::Key(KeyEvent::plain(Key::Enter)));
            } else {
                app.handle(Event::Tick);
            }
            let text = screen(&app).text();
            assert!(!text.contains("Why reject it?"), "{text}");
            assert!(app.message.borrow().contains("That change was withdrawn"));
            assert_eq!(app.clipboard, "wrong file");
            assert!(other.try_recv().is_err(), "rejected as another");
            assert!(app.comments.lock().unwrap().is_empty(), "its reason went");
            assert!(shown(&app), "the other is in front");
        }
    }
}

/// A press on Accept or Reject is for the change its button was drawn for, not one that came
/// in its place before the press did.
#[test]
fn a_press_drawn_for_a_replaced_change_answers_nothing() {
    for button in ["[Accept]", "Reject"] {
        let (dir, mut app) = project();
        let _old = propose(&mut app, &dir, "a", "second\n");
        let at = find(&screen(&app), button);
        let new = propose(&mut app, &dir, "a", "third\n");
        press(&mut app, at);
        assert!(new.try_recv().is_err(), "{button}");
        assert!(
            app.message
                .borrow()
                .contains("was replaced: look at it first")
        );
        assert!(!screen(&app).text().contains("Why reject it?"), "{button}");
        // Drawn since, the same press is for the new one.
        press(&mut app, at);
        if button == "Reject" {
            app.handle(Event::Key(KeyEvent::plain(Key::Enter)));
        }
        assert!(new.try_recv().is_ok(), "{button}");
    }
}

/// The bar's words are pressed where this window drew them, whatever another window drew
/// since (codex-review on 7e044d414).
#[test]
fn another_window_leaves_this_ones_words_where_they_are() {
    let (dir, mut app) = project();
    let _answer = propose(&mut app, &dir, "a", "second\n");
    esc(&mut app);
    let row = foot(&app);
    let x = row[..row.find(WAITS).expect("said")].chars().count() as u16 + 3;
    let other = app.add_view_sized((40, 20));
    app.with_view(other, |app| {
        let _ = screen(app);
    });
    let y = app.size().1 - 1;
    press(&mut app, (x, y));
    assert!(shown(&app), "{row}");
}

/// Draws `view` as its server does for a client whose last frame was `last`: which draw that
/// was, and whether a frame came of it.
fn drawn_after(app: &mut App, view: super::view::ViewId, last: Option<&Grid>) -> (u64, Grid, bool) {
    let mut grid = Grid::new(1, 1, app.background());
    app.draw_view(view, &mut grid);
    let (number, frame) = app.with_view(view, |app| {
        let frame = app.wants_frame() || last != Some(&grid);
        let number = app.draw_number();
        app.draw_made(number, frame);
        (number, frame)
    });
    (number, grid, frame)
}

/// The same for a client that has had no frame yet, or whose frames all differ.
fn drawn(app: &mut App, view: super::view::ViewId) -> (u64, Grid) {
    let (number, grid, _) = drawn_after(app, view, None);
    (number, grid)
}

/// Draws `view`, and has its client say it's on the screen.
fn presented(app: &mut App, view: super::view::ViewId) -> Grid {
    let (number, grid) = drawn(app, view);
    app.draw_shown(view, number);
    grid
}

/// A second command before the next change has been drawn answers nothing: it saved one the
/// person had never seen (codex-review's HOLD on d57bb80d0, 1).
#[test]
fn a_second_answer_before_the_next_change_is_drawn_answers_nothing() {
    for way in [
        Command::AcceptProposal,
        Command::RejectProposal,
        Command::OpenDiff,
    ] {
        let (dir, mut app) = project();
        let first = propose(&mut app, &dir, "a", "second\n");
        assert!(shown(&app));
        let next = propose(&mut app, &dir, "b", "third\n");
        app.run(way);
        app.run(way);
        assert!(first.try_recv().is_ok(), "{way:?}");
        assert!(next.try_recv().is_err(), "{way:?} answered one unseen");
        assert!(
            app.message
                .borrow()
                .contains("was replaced: look at it first")
        );
        assert!(shown(&app));
        app.run(way);
        assert!(next.try_recv().is_ok(), "{way:?}");
    }
}

/// A key meant for a change that has been replaced answers nothing, though the new one looks
/// the same. And each refusal asks for a frame, by which the change is presented, though it
/// has the words of the one before.
#[test]
fn a_key_meant_for_a_replaced_change_says_why_it_did_nothing() {
    for way in [
        Command::AcceptProposal,
        Command::RejectProposal,
        Command::OpenDiff,
    ] {
        let (dir, mut app) = project();
        let _old = propose(&mut app, &dir, "a", "second\n");
        let _ = foot(&app);
        // From here what's drawn to read the foot isn't written.
        app.shows_itself = false;
        for _ in 0..3 {
            let new = propose(&mut app, &dir, "a", "second\n");
            app.run(way);
            assert!(new.try_recv().is_err(), "{way:?}");
            let said = foot(&app);
            assert!(said.contains("was replaced: look at it first"), "{said}");
            assert!(app.wants_frame(), "{way:?}: no frame would come of it");
            let number = app.draw_number();
            app.draw_made(number, true);
            assert!(!app.wants_frame(), "asked for once");
        }
    }
}

/// Of two windows, each answers by what its own screen shows, as its client says it does: one
/// that lags answers nothing, drawn or not, until the new change is on it.
#[test]
fn a_window_that_lags_answers_only_what_its_screen_shows() {
    let (dir, mut app) = project();
    app.client_windows = true;
    let (here, other) = (app.views.current, app.add_view_sized((150, 36)));
    let _old = propose(&mut app, &dir, "a", "second\n");
    presented(&mut app, here);
    presented(&mut app, other);
    let new = propose(&mut app, &dir, "a", "third\n");
    presented(&mut app, here);
    app.with_view(other, |app| app.run(Command::AcceptProposal));
    assert!(new.try_recv().is_err(), "its screen has the old one");
    let (number, _) = drawn(&mut app, other);
    app.with_view(other, |app| app.run(Command::RejectProposal));
    assert!(new.try_recv().is_err(), "drawn, and not on its screen yet");
    app.draw_shown(other, number);
    app.with_view(other, |app| app.run(Command::AcceptProposal));
    assert_eq!(new.try_recv().unwrap(), ["FILE_SAVED", "third\n"]);
}

/// A command from no window, or one from a window that has gone, is nobody's answer, though
/// another window shows the change.
#[test]
fn a_command_from_no_window_answers_nothing() {
    let (dir, mut app) = project();
    app.client_windows = true;
    let here = app.views.current;
    let gone = app.add_view_sized((150, 36));
    let answer = propose(&mut app, &dir, "a", "second\n");
    presented(&mut app, here);
    app.remove_view(gone);
    for way in [
        Command::AcceptProposal,
        Command::RejectProposal,
        Command::OpenDiff,
    ] {
        app.run(way);
        app.with_view(gone, |app| app.run(way));
        assert!(answer.try_recv().is_err(), "{way:?}");
    }
    app.with_view(here, |app| app.run(Command::AcceptProposal));
    assert!(answer.try_recv().is_ok());
}

/// A window that's covered or unfocused presents nothing: an answer waits until it's seen.
#[test]
fn a_covered_window_answers_nothing() {
    let (dir, mut app) = project();
    let answer = propose(&mut app, &dir, "a", "second\n");
    let at = find(&screen(&app), SHOWN);
    app.rows_unseen();
    app.run(Command::AcceptProposal);
    press(&mut app, at);
    assert!(answer.try_recv().is_err());
    let said = app.message.borrow().clone();
    assert!(said.contains("look at the change") || said.contains("Look at the change"));
    app.rows_seen_again();
    app.run(Command::AcceptProposal);
    assert!(answer.try_recv().is_ok());
}

/// The file's lines, and a change to two of them that `tag` tells from others.
fn two_hunks(dir: &TempDir, tag: &str) -> (String, String) {
    let old: String = (0..40).map(|i| format!("line {i}\n")).collect();
    fs::write(dir.path().join("alpha.txt"), &old).unwrap();
    let new = (old.replace("line 2\n", &format!("two {tag}\n")))
        .replace("line 30\n", &format!("thirty {tag}\n"));
    (old, new)
}

/// Review's buttons that say `word`, from the top: the whole change's, then each hunk's.
fn buttons(grid: &Grid, word: &str) -> Vec<(u16, u16)> {
    (0..grid.height() - 1)
        .filter_map(|y| {
            let row = grid.row_text(y);
            let at = row.find(word)?;
            Some((row[..at].chars().count() as u16 + 1, y))
        })
        .collect()
}

#[test]
fn the_agent_toolbar_below_a_proposal_leaves_both_file_buttons_in_view() {
    let (dir, mut app) = project();
    app.tab_for("Codex", "one");
    let answer = propose(&mut app, &dir, "a", "new\n");
    app.handle(Event::Resize(40, 40));
    app.say("");
    let grid = screen(&app);
    let status = grid.row_text(grid.height() - 1);
    assert!(status.contains("1 change "), "{status}");
    let main = app.main_area();
    assert!(app.dock_area().is_some_and(|pane| pane.y > main.y));
    let title = grid.row_text(main.y);
    assert!(
        title.contains("alpha.txt")
            && title.contains("File")
            && title.contains("[Reject]")
            && title.contains("[Accept]"),
        "{title}"
    );
    press(&mut app, buttons(&grid, "[Reject]")[0]);
    assert!(screen(&app).text().contains("Why reject"));
    assert!(answer.try_recv().is_err());
}

#[test]
fn the_file_buttons_answer_only_the_changes_left_in_the_proposal() {
    for width in [150, 64, 40] {
        let (dir, mut app) = project();
        app.handle(Event::Resize(width, 36));
        let (_, new) = two_hunks(&dir, "x");
        let answer = propose(&mut app, &dir, "a", &new);
        let grid = screen(&app);
        let reject = buttons(&grid, "[Reject]");
        let accept = buttons(&grid, "[Accept]");
        let title = grid.row_text(accept[0].1);
        let scope = if width == 40 { "File" } else { "Whole file" };
        assert!(title.contains(scope), "{width}: {title}");
        assert_eq!(reject.len(), 3, "{}", grid.text());
        assert_eq!(accept.len(), 3, "{}", grid.text());
        assert!(
            grid.text().contains("End of proposed changes."),
            "{}",
            grid.text()
        );
        assert!(!grid.text().contains("Commit Staged"));
        press(&mut app, find(&grid, scope));
        assert!(answer.try_recv().is_err());
        press(&mut app, reject[1]);
        let rest = screen(&app);
        assert!(answer.try_recv().is_err());
        assert_eq!(buttons(&rest, "[Accept]").len(), 2, "{}", rest.text());
        press(&mut app, buttons(&rest, "[Accept]")[0]);
        let reply = answer.try_recv().unwrap();
        assert_eq!(reply[0], "FILE_SAVED");
        assert_eq!(reply[1], new.replace("two x\n", "line 2\n"));
    }
}

/// A hunk dropped in one window changes what every answer sends, so the other's go by the
/// text it showed: it accepted one it had never shown (codex-review's HOLD, 2). The reason
/// being typed there was for the change as it was: the question closes, so the change now is
/// seen with nothing over it, and Reject asks again with the words in it.
#[test]
fn a_hunk_dropped_in_one_window_is_seen_in_the_other_before_it_answers() {
    for way in ["accept", "reason", "hunk"] {
        let (dir, mut app) = project();
        app.client_windows = true;
        let (here, other) = (app.views.current, app.add_view_sized((150, 36)));
        let (_, new) = two_hunks(&dir, "x");
        let answer = propose(&mut app, &dir, "a", &new);
        let at = presented(&mut app, here);
        let there = presented(&mut app, other);
        assert_eq!(buttons(&there, "Reject").len(), 3, "{}", there.text());
        if way == "reason" {
            app.with_view(here, |app| press(app, buttons(&at, "Reject")[0]));
            presented(&mut app, here);
            app.with_view(here, |app| typed(app, "too much"));
            presented(&mut app, here);
        }
        app.with_view(other, |app| press(app, buttons(&there, "Reject")[1]));
        let left = new.replace("two x\n", "line 2\n");
        assert_eq!(app.review.as_ref().unwrap().proposed_text(), left);
        let act = |app: &mut App, at: &Grid| {
            app.with_view(here, |app| match way {
                "accept" => app.run(Command::AcceptProposal),
                "reason" => app.handle(Event::Key(KeyEvent::plain(Key::Enter))),
                _ => press(app, *buttons(at, "Reject").last().unwrap()),
            });
        };
        act(&mut app, &at);
        assert!(answer.try_recv().is_err(), "{way}: by what it no longer is");
        assert_eq!(app.review.as_ref().unwrap().proposed_text(), left, "{way}");
        let now = presented(&mut app, here);
        assert!(
            now.text().to_lowercase().contains("isn't as you saw it"),
            "{way}: {}",
            now.text()
        );
        if way == "reason" {
            assert!(!now.text().contains("Why reject it?"), "{}", now.text());
            assert!(now.text().contains("Your words are kept"), "{}", now.text());
            assert!(app.clipboard.is_empty(), "nothing copied is replaced");
            app.with_view(here, |app| press(app, buttons(&now, "Reject")[0]));
            assert!(presented(&mut app, here).text().contains("too much"));
        }
        act(&mut app, &now);
        let answer = answer.try_recv().unwrap_or_else(|_| panic!("{way}"));
        match way {
            "accept" => assert_eq!(answer, ["FILE_SAVED", &left]),
            _ => assert_eq!(answer, ["DIFF_REJECTED", "a"], "{way}"),
        }
    }
}

/// A change that comes in the place of the one seen while a palette or a question lies over it
/// isn't seen beneath: what's answered through them, or as they close, is for the one seen
/// before, and the other is refused. The same one is still accepted from the palette
/// (codex-review on 91b07d51c, 1).
#[test]
fn a_change_that_comes_under_a_palette_or_a_question_is_not_seen_there() {
    for (on_ack, pixels) in [(false, false), (true, false), (false, true), (true, true)] {
        for way in [
            "the same",
            "palette",
            "palette, Esc",
            "question, Esc",
            "hunk",
        ] {
            let (dir, mut app) = project();
            app.client_windows = on_ack;
            if pixels {
                app.set_measure(std::rc::Rc::new(cellix_render::FontMeasure::new(17, 36)));
            }
            let view = app.views.current;
            if way.starts_with("question") {
                let other = dir.path().join("other.txt");
                fs::write(&other, "other\n").unwrap();
                app.open(&other).unwrap();
                app.keep_keys_in_file();
                app.handle(Event::Key(KeyEvent::plain(Key::Char('x'))));
            }
            let (_, first) = two_hunks(&dir, "x");
            let old = propose(&mut app, &dir, "a", &first);
            let before = presented(&mut app, view);
            app.with_view(view, |app| {
                if way.starts_with("question") {
                    app.run(Command::Quit);
                    assert!(app.asking(), "a file not saved is asked about");
                } else {
                    app.run(Command::CommandPalette);
                    typed(app, "Agent: Accept Proposed Change");
                }
            });
            presented(&mut app, view);
            let (_, second) = two_hunks(&dir, "y");
            let new = (way != "the same").then(|| propose(&mut app, &dir, "a", &second));
            presented(&mut app, view);
            app.with_view(view, |app| match way {
                "the same" | "palette" => app.handle(Event::Key(KeyEvent::plain(Key::Enter))),
                "hunk" => {
                    esc(app);
                    press(app, buttons(&before, "Reject")[1]);
                }
                _ => {
                    esc(app);
                    app.run(Command::AcceptProposal);
                }
            });
            let at = format!("on ack {on_ack}, pixels {pixels}, {way}");
            let Some(new) = new else {
                assert_eq!(old.try_recv().unwrap(), ["FILE_SAVED", &*first], "{at}");
                continue;
            };
            assert!(new.try_recv().is_err(), "{at}: answered unseen");
            assert_eq!(app.review.as_ref().unwrap().proposed_text(), second, "{at}");
            let said = app.message.borrow().clone();
            assert!(
                said.contains("was replaced: look at it first"),
                "{at}: {said}"
            );
            presented(&mut app, view);
            app.with_view(view, |app| app.run(Command::AcceptProposal));
            assert_eq!(new.try_recv().unwrap(), ["FILE_SAVED", &*second], "{at}");
        }
    }
}

/// A press goes to the button the window showed there: at a width where Accept stands in
/// Reject's place, one made before that's drawn answers nothing, on the title and on a hunk
/// (codex-review on 91b07d51c, 2).
#[test]
fn a_press_made_before_a_resize_is_drawn_takes_no_other_button() {
    for (on_ack, button) in [(false, 0), (true, 0), (false, 1), (true, 1)] {
        let (dir, mut app) = project();
        app.client_windows = on_ack;
        let view = app.views.current;
        let (_, text) = two_hunks(&dir, "x");
        let answer = propose(&mut app, &dir, "a", &text);
        let wide = presented(&mut app, view);
        let reject = buttons(&wide, "Reject")[button];
        let width = (100..150).rev().find(|width| {
            app.with_view(view, |app| app.handle(Event::Resize(*width, 36)));
            let accept = buttons(&presented(&mut app, view), "[Accept]")[button];
            (accept.0..accept.0 + 6).contains(&reject.0) && accept.1 == reject.1
        });
        let width = width.expect("a width with Accept there");
        app.with_view(view, |app| app.handle(Event::Resize(150, 36)));
        presented(&mut app, view);
        app.with_view(view, |app| {
            app.handle(Event::Resize(width, 36));
            press(app, reject);
        });
        let at = format!("on ack {on_ack}, button {button}, {width} wide");
        assert!(answer.try_recv().is_err(), "{at}: another button took it");
        assert_eq!(app.review.as_ref().unwrap().diff.hunks.len(), 2, "{at}");
        assert_eq!(app.review.as_ref().unwrap().proposed_text(), text, "{at}");
        let now = presented(&mut app, view);
        assert!(!now.text().contains("Why reject it?"), "{at}");
        app.with_view(view, |app| press(app, buttons(&now, "[Accept]")[0]));
        assert_eq!(answer.try_recv().unwrap(), ["FILE_SAVED", &*text], "{at}");
    }
}

/// The side pane's edge dragged puts Reject where Accept stood, or Accept where Reject did, and
/// that frame is painted while what the window has acknowledged is the one before: a press on
/// the button now there takes neither, on the title or a hunk, and says it moved. Once the
/// frame counts it's that button's (codex-review on b5b3bd992, 1).
#[test]
fn a_press_on_a_button_that_just_moved_takes_neither() {
    for on_ack in [false, true] {
        for (from, to) in [("[Accept]", "Reject"), ("Reject", "[Accept]")] {
            for button in [0, 1] {
                let (dir, mut app) = project();
                app.handle(Event::Resize(200, 36));
                app.client_windows = on_ack;
                app.shows_itself = false;
                let view = app.views.current;
                app.tab_for("Codex", "one");
                let (_, text) = two_hunks(&dir, "x");
                let answer = propose(&mut app, &dir, "a", &text);
                let shown = |app: &mut App, on_screen: bool| {
                    let (number, grid) = drawn(app, view);
                    match (on_screen, on_ack) {
                        (false, _) => {}
                        (true, true) => app.draw_shown(view, number),
                        (true, false) => app.presented(number),
                    }
                    grid
                };
                let mut widths = (60..100).flat_map(|first| {
                    (60..100)
                        .filter(move |other| *other != first)
                        .map(move |other| (first, other))
                });
                let place = |app: &mut App, width: u16, word: &str| {
                    app.with_view(view, |app| app.set_pane_width(width));
                    let grid = shown(app, true);
                    buttons(&grid, word).get(button).map(|at| (at.0 + 2, at.1))
                };
                // Where one's place at a width is the other's at another.
                let was: Vec<_> = (60..100).map(|w| place(&mut app, w, from)).collect();
                let now: Vec<_> = (60..100).map(|w| place(&mut app, w, to)).collect();
                let (first, other) = widths
                    .find(|(first, other)| {
                        let spot = was[usize::from(*first) - 60];
                        spot.is_some() && spot == now[usize::from(*other) - 60]
                    })
                    .expect("two widths with one's place the other's");
                let spot = place(&mut app, first, from).expect("there");
                app.with_view(view, |app| app.set_pane_width(other));
                shown(&mut app, false);
                app.with_view(view, |app| press(app, spot));
                let at = format!("on ack {on_ack}, {from} to {to}, button {button}");
                assert!(answer.try_recv().is_err(), "{at}: answered");
                let review = app.review.as_ref().unwrap();
                assert_eq!(review.proposed_text(), text, "{at}");
                assert_eq!(review.diff.hunks.len(), 2, "{at}");
                assert!(
                    matches!(app.view.overlay, super::Overlay::None),
                    "{at}: asked"
                );
                let said = app.message.borrow().clone();
                assert_eq!(said, "It moved as you pressed: press again", "{at}");
                let grid = shown(&mut app, true);
                app.with_view(view, |app| press(app, spot));
                let asks = shown(&mut app, true).text().contains("Why reject it?");
                match (to, button) {
                    ("Reject", 0) => assert!(asks, "{at}: {}", grid.text()),
                    ("[Accept]", 0) => {
                        assert_eq!(answer.try_recv().unwrap(), ["FILE_SAVED", &*text], "{at}")
                    }
                    ("Reject", _) => {
                        assert_ne!(app.review.as_ref().unwrap().proposed_text(), text, "{at}")
                    }
                    _ => assert_eq!(app.review.as_ref().unwrap().proposed_text(), text, "{at}"),
                }
            }
        }
    }
}

/// The words typed for why an agent's change is wrong wait for whichever way it's rejected
/// next, a new version of it too; and with the change withdrawn, or its agent gone, they're on
/// the clipboard, as an open question's are (codex-review on b5b3bd992, 2).
#[test]
fn the_words_kept_for_a_rejection_are_never_lost() {
    for way in [
        "command",
        "last hunk",
        "new version",
        "withdrawn",
        "agent left",
        "accepted",
    ] {
        let (dir, mut app) = project();
        app.client_windows = true;
        let (here, other) = (app.views.current, app.add_view_sized((150, 36)));
        let (_, text) = two_hunks(&dir, "x");
        let agent = Arc::new(());
        let from = Arc::downgrade(&agent);
        let answer = propose_from(&mut app, &dir, &from, "a", &text);
        let at = presented(&mut app, here);
        let there = presented(&mut app, other);
        app.with_view(here, |app| press(app, buttons(&at, "Reject")[0]));
        presented(&mut app, here);
        app.with_view(here, |app| typed(app, "too much"));
        app.with_view(other, |app| press(app, buttons(&there, "Reject")[1]));
        presented(&mut app, here);
        let enter = |app: &mut App| {
            app.with_view(here, |app| {
                app.handle(Event::Key(KeyEvent::plain(Key::Enter)))
            });
        };
        enter(&mut app);
        assert!(
            app.message.borrow().contains("Your words are kept"),
            "{way}"
        );
        let now = presented(&mut app, here);
        assert!(!now.text().contains("Why reject it?"), "{way}");
        let mut agent = Some(agent);
        let mut answer = answer;
        match way {
            "command" => app.with_view(here, |app| app.run(Command::RejectProposal)),
            "last hunk" => {
                let spot = *buttons(&now, "Reject").last().unwrap();
                app.with_view(here, |app| press(app, spot));
            }
            "new version" => {
                let (_, text) = two_hunks(&dir, "y");
                answer = propose_from(&mut app, &dir, &from, "a", &text);
                presented(&mut app, here);
                app.with_view(here, |app| app.run(Command::RejectProposal));
            }
            "withdrawn" => {
                app.withdraw_diff(Some("a"), &from);
            }
            "agent left" => agent = None,
            _ => app.with_view(here, |app| app.run(Command::AcceptProposal)),
        }
        if matches!(way, "command" | "last hunk" | "new version") {
            assert!(answer.try_recv().is_err(), "{way}: rejected without them");
            let asked = presented(&mut app, here).text();
            assert!(asked.contains("Why reject it?"), "{way}: {asked}");
            assert!(asked.contains("too much"), "{way}: {asked}");
            enter(&mut app);
            assert_eq!(answer.try_recv().unwrap()[0], "DIFF_REJECTED", "{way}");
            let told = app.comments.lock().unwrap();
            assert!(told.iter().any(|c| c.text.contains("too much")), "{way}");
        } else {
            app.with_view(here, |app| app.handle(Event::Tick));
            assert_eq!(answer.try_recv().unwrap().len(), 2, "{way}");
            let kept = if way == "accepted" { "" } else { "too much" };
            assert_eq!(app.clipboard, kept, "{way}");
        }
        drop(agent);
    }
}

/// Kept words go back as their change is withdrawn or its agent leaves, with no tick between
/// and in a window that gets none: to that window's clipboard, said. The question asked next,
/// another agent's or the same tab opened again, has none of them, and takes none away
/// (codex-review on ada17e45f, 2).
#[test]
fn kept_words_go_back_at_the_withdrawal_itself() {
    for way in ["withdrawn", "left", "reopened"] {
        for sizes in [true, false] {
            let at = format!("{way}, sizes {sizes}");
            let (dir, mut app) = project();
            app.client_windows = true;
            let (one, two) = (app.views.current, app.add_view_sized((150, 36)));
            let ticks = app.sizing_view();
            let quiet = if ticks == one { two } else { one };
            let (here, other) = if sizes {
                (ticks, quiet)
            } else {
                (quiet, ticks)
            };
            let (_, text) = two_hunks(&dir, "x");
            let mut agent = Some(Arc::new(()));
            let from = Arc::downgrade(agent.as_ref().unwrap());
            let _a = propose_from(&mut app, &dir, &from, "a", &text);
            let shown = presented(&mut app, here);
            let there = presented(&mut app, other);
            app.with_view(here, |app| press(app, buttons(&shown, "Reject")[0]));
            presented(&mut app, here);
            app.with_view(here, |app| typed(app, "too much"));
            app.with_view(other, |app| press(app, buttons(&there, "Reject")[1]));
            presented(&mut app, here);
            app.with_view(here, |app| {
                app.handle(Event::Key(KeyEvent::plain(Key::Enter)));
            });
            let said = app.message.borrow().clone();
            assert!(said.contains("Your words are kept"), "{at}: {said}");
            presented(&mut app, here);
            let (_, next) = two_hunks(&dir, "y");
            let mut answer = (way != "reopened").then(|| propose(&mut app, &dir, "b", &next));
            if way == "left" {
                agent = None;
                app.drop_left_changes();
            } else {
                app.withdraw_diff(Some("a"), &from);
            }
            let copied =
                |app: &mut App, view| app.with_view(view, |app| app.view.outgoing_clipboard.take());
            assert_eq!(copied(&mut app, here).as_deref(), Some("too much"), "{at}");
            assert_eq!(copied(&mut app, other), None, "{at}");
            let said = app.message.borrow().clone();
            assert!(
                said.contains("What you typed is on the clipboard"),
                "{at}: {said}"
            );
            if way == "reopened" {
                answer = Some(propose_from(&mut app, &dir, &from, "a", &next));
            }
            let shown = presented(&mut app, here);
            app.with_view(here, |app| press(app, buttons(&shown, "Reject")[0]));
            let asked = presented(&mut app, here).text();
            assert!(asked.contains("Why reject it?"), "{at}: {asked}");
            assert!(!asked.contains("too much"), "{at}: {asked}");
            assert!(answer.unwrap().try_recv().is_err(), "{at}");
            drop(agent);
        }
    }
}

/// The last hunk decided answers with its own press, once, by the text it was pressed on.
#[test]
fn the_last_hunk_decided_answers_at_once() {
    let (dir, mut app) = project();
    let (_, new) = two_hunks(&dir, "x");
    let answer = propose(&mut app, &dir, "a", &new);
    let at = buttons(&screen(&app), "[Accept]")[1];
    press(&mut app, at);
    assert!(answer.try_recv().is_err(), "one is left");
    let at = *buttons(&screen(&app), "Reject").last().unwrap();
    press(&mut app, at);
    let left = new.replace("thirty x\n", "line 30\n");
    assert_eq!(answer.try_recv().unwrap(), ["FILE_SAVED", &left]);
    assert!(answer.try_recv().is_err());
    assert!(app.review.is_none());
}

/// A change whose agent has left holds nobody's turn, wherever it is: a new version goes in the
/// place of its own agent's old one alone, which is rejected at once and never saved. The
/// first found took the turn of the one that had left, and the old stayed in front
/// (codex-review on 8ae5df6da).
#[test]
fn a_change_whose_agent_left_takes_no_new_versions() {
    for in_front in [true, false] {
        let (dir, mut app) = project();
        let (one, two) = (Arc::new(()), Arc::new(()));
        let (a, b) = (Arc::downgrade(&one), Arc::downgrade(&two));
        let first = (!in_front).then(|| propose_from(&mut app, &dir, &a, "first", "first\n"));
        // Behind the other's in one, ahead of it in the queue in the other.
        let (old, left) = if in_front {
            let old = propose_from(&mut app, &dir, &a, "t", "old\n");
            (old, propose_from(&mut app, &dir, &b, "t", "left\n"))
        } else {
            let left = propose_from(&mut app, &dir, &b, "t", "left\n");
            (propose_from(&mut app, &dir, &a, "t", "old\n"), left)
        };
        let _ = screen(&app);
        drop(two);
        let new = propose_from(&mut app, &dir, &a, "t", "new\n");
        assert_eq!(
            old.try_recv().unwrap(),
            ["DIFF_REJECTED", "t"],
            "{in_front}"
        );
        assert_eq!(
            left.try_recv().unwrap(),
            ["DIFF_REJECTED", "t"],
            "{in_front}"
        );
        for (answer, text) in first
            .iter()
            .map(|f| (f, "first\n"))
            .chain([(&new, "new\n")])
        {
            assert!(shown(&app), "{text}");
            app.run(Command::AcceptProposal);
            assert_eq!(answer.try_recv().unwrap(), ["FILE_SAVED", text]);
        }
        assert_eq!(app.review.waiting(), None);
        assert!(old.try_recv().is_err() && left.try_recv().is_err());
    }
}

/// An agent that leaves takes its changes with it by the next tick, in front or in the queue,
/// and an answer before that is nobody's: the next in line isn't saved for it.
#[test]
fn a_change_goes_with_its_agent() {
    for way in [Event::Tick, Event::Key(KeyEvent::plain(Key::Enter))] {
        let (dir, mut app) = project();
        let (one, two) = (Arc::new(()), Arc::new(()));
        let (a, b) = (Arc::downgrade(&one), Arc::downgrade(&two));
        let front = propose_from(&mut app, &dir, &a, "t", "front\n");
        let next = propose_from(&mut app, &dir, &b, "u", "next\n");
        let queued = propose_from(&mut app, &dir, &a, "v", "queued\n");
        let _ = screen(&app);
        drop(one);
        if way == Event::Tick {
            app.handle(way);
        } else {
            app.run(Command::AcceptProposal);
        }
        for gone in [&front, &queued] {
            assert_eq!(gone.try_recv().unwrap()[0], "DIFF_REJECTED");
        }
        assert!(next.try_recv().is_err(), "answered unseen");
        assert!(shown(&app));
        app.run(Command::AcceptProposal);
        assert_eq!(next.try_recv().unwrap(), ["FILE_SAVED", "next\n"]);
    }
}

/// Why an answer was refused is true, and every refusal makes a frame, the third too, whatever
/// the foot says: nothing else may come of it, and the change is presented by that frame.
#[test]
fn every_refusal_says_what_is_so_and_makes_a_frame() {
    for why in ["was replaced", "as you saw it", "look at the change"] {
        let (dir, mut app) = project();
        app.client_windows = true;
        let (here, other) = (app.views.current, app.add_view_sized((150, 36)));
        let (_, text) = two_hunks(&dir, "x");
        let mut change = propose(&mut app, &dir, "a", &text);
        if why != "look at the change" {
            presented(&mut app, here);
        }
        if why == "was replaced" {
            change = propose(&mut app, &dir, "a", &text);
        }
        if why == "as you saw it" {
            let spot = buttons(&presented(&mut app, other), "Reject")[1];
            app.with_view(other, |app| press(app, spot));
        }
        let (mut number, mut last, _) = drawn_after(&mut app, here, None);
        for time in 1..=4 {
            app.with_view(here, |app| app.run(Command::AcceptProposal));
            assert!(change.try_recv().is_err(), "{why}: saved unseen");
            let said = app.message.borrow().to_lowercase();
            assert!(said.contains(why), "{why}, {time}: {said}");
            // Whatever else on the window has changed meanwhile, as git read off the loop.
            assert!(
                app.with_view(here, |app| app.wants_frame()),
                "{why}: no frame came of refusal {time}"
            );
            let (draw, now, frame) = drawn_after(&mut app, here, Some(&last));
            assert!(frame && !app.with_view(here, |app| app.wants_frame()));
            (number, last) = (draw, now);
        }
        app.draw_shown(here, number);
        app.with_view(here, |app| app.run(Command::AcceptProposal));
        assert_eq!(change.try_recv().unwrap()[0], "FILE_SAVED", "{why}");
    }
}

/// Find reads the page it's on by drawing it, and a menu finds its place so, into grids of
/// their own: nothing drawn there was shown to anyone, neither the change nor its hunks
/// (codex-review on 8ae5df6da, 2).
#[test]
fn a_draw_that_only_measures_shows_nothing() {
    for (on_ack, menu) in [(false, false), (true, false), (false, true), (true, true)] {
        let (dir, mut app) = project();
        app.set_measure(std::rc::Rc::new(cellix_render::FontMeasure::new(17, 36)));
        app.client_windows = on_ack;
        let view = app.views.current;
        let (_, first) = two_hunks(&dir, "x");
        let _old = propose(&mut app, &dir, "a", &first);
        let grid = presented(&mut app, view);
        let (_, second) = two_hunks(&dir, "y");
        let new = propose(&mut app, &dir, "a", &second);
        if menu {
            let words = super::MenuAction::CopyWords(String::new(), "");
            app.show_menu((30, 5), vec![super::MenuItem::new("Copy", words)]);
            app.handle(Event::Tick);
            app.view.overlay = super::Overlay::None;
        } else {
            app.with_view(view, |app| app.run(Command::FindInFile));
            for typed in "two".chars() {
                app.handle(Event::Key(KeyEvent::plain(Key::Char(typed))));
            }
            esc(&mut app);
        }
        let at = format!("on ack {on_ack}, menu {menu}");
        app.with_view(view, |app| app.run(Command::AcceptProposal));
        assert!(new.try_recv().is_err(), "{at}: saved unseen");
        for spot in [buttons(&grid, "[Accept]"), buttons(&grid, "Reject")].concat() {
            app.with_view(view, |app| press(app, spot));
        }
        assert!(
            new.try_recv().is_err(),
            "{at}: a press drawn for the old one"
        );
        assert_eq!(app.review.as_ref().unwrap().diff.hunks.len(), 2, "{at}");
        presented(&mut app, view);
        app.with_view(view, |app| app.run(Command::AcceptProposal));
        let answer = new.try_recv();
        assert!(answer.is_ok(), "{at}: {}", app.message.borrow());
        assert_eq!(answer.unwrap(), ["FILE_SAVED", &*second], "{at}");
    }
}

/// Nor is a question asked while a menu finds its place one this window has seen: drawn to
/// measure, no draw carries it (codex-review on d84ae682a).
#[test]
fn a_question_drawn_to_measure_is_not_one_the_window_saw() {
    let (dir, mut app) = project();
    app.shows_itself = false;
    let view = app.views.current;
    app.open(&dir.path().join("alpha.txt")).unwrap();
    app.keep_keys_in_file();
    app.handle(Event::Key(KeyEvent::plain(Key::Char('x'))));
    app.handle(Event::Key(KeyEvent::ctrl('w')));
    assert!(app.asking(), "a file not saved is asked about");
    let mut grid = Grid::new(app.size().0, app.size().1, app.background());
    app.draw_measured(&mut grid);
    assert_eq!(app.question_drawn(view), None);
    app.draw(&mut grid);
    let number = app.draw_number();
    assert!(!app.question_seen_by(view), "drawn, and not written yet");
    app.presented(number);
    assert!(app.question_seen_by(view));
}

/// A press drawn for a change that was withdrawn, with none after it, says that, and not that
/// a newer one came.
#[test]
fn a_press_for_a_withdrawn_change_says_it_went() {
    let (dir, mut app) = project();
    let change = propose(&mut app, &dir, "a", "second\n");
    let accept = buttons(&screen(&app), "[Accept]")[0];
    assert_eq!(app.withdraw_diff(Some("a"), &a_connection()), 1);
    let review = app.new_review(dir.path().to_path_buf());
    app.show_review(review);
    press(&mut app, accept);
    assert_eq!(change.try_recv().unwrap(), ["DIFF_REJECTED", "a"]);
    let said = foot(&app);
    assert!(said.contains("That change was withdrawn"), "{said}");
}

/// A new version of a change still in the queue takes its turn there: the old one was offered
/// first, and could be saved (codex-review's HOLD, 3). Another agent's tab of that name is
/// another change, until its connection has closed.
#[test]
fn a_new_version_of_a_queued_change_takes_its_turn() {
    let (dir, mut app) = project();
    let (one, two) = (Arc::new(()), Arc::new(()));
    let (from, stranger) = (Arc::downgrade(&one), Arc::downgrade(&two));
    let front = propose_from(&mut app, &dir, &from, "a", "a\n");
    let old = propose_from(&mut app, &dir, &from, "b", "b old\n");
    let last = propose_from(&mut app, &dir, &from, "c", "c\n");
    let same_name = propose_from(&mut app, &dir, &stranger, "b", "b of another\n");
    let new = propose_from(&mut app, &dir, &from, "b", "b new\n");
    assert_eq!(old.try_recv().unwrap(), ["DIFF_REJECTED", "b"]);
    assert_eq!(app.withdraw_diff(Some("a"), &stranger), 0, "not its own");
    for (answer, text) in [
        (&front, "a\n"),
        (&new, "b new\n"),
        (&last, "c\n"),
        (&same_name, "b of another\n"),
    ] {
        assert!(shown(&app), "{text}");
        app.run(Command::AcceptProposal);
        assert_eq!(answer.try_recv().unwrap(), ["FILE_SAVED", text]);
    }
    assert!(old.try_recv().is_err(), "answered once");

    let left = propose_from(&mut app, &dir, &from, "a", "left\n");
    drop(one);
    let again = propose_from(&mut app, &dir, &stranger, "a", "again\n");
    assert_eq!(left.try_recv().unwrap()[0], "DIFF_REJECTED");
    assert!(shown(&app));
    app.run(Command::AcceptProposal);
    assert_eq!(again.try_recv().unwrap(), ["FILE_SAVED", "again\n"]);
}

/// Whatever comes in whatever order, in two windows that each draw and present when they do,
/// every agent gets one answer: never one for a change, or a text, that the window it was
/// given in didn't have on its screen, and none waits with nothing here to show it. Presses
/// land where that window's screen has the buttons.
#[test]
fn every_change_gets_one_answer_in_any_order() {
    /// What a window's screen has: its grid, and the change on it by its tag and text.
    #[derive(Clone, Default)]
    struct Screen {
        grid: Option<Grid>,
        change: Option<(String, String)>,
    }
    // How often a change was accepted, rejected, not answered though asked, replaced or
    // withdrawn, answered by its last hunk, and proposed anew from the queue: a walk that
    // never got to them would prove nothing.
    // And drawn, and never written.
    let mut met = [0; 9];
    for seed in 1..=80u64 {
        let mut state = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15);
        let mut dice = |sides: usize| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state % sides as u64) as usize
        };
        let (dir, mut app) = project();
        app.tab_for("Codex", "one");
        // Half as a server's windows, whose clients say when a frame is on the screen.
        app.client_windows = seed % 2 == 0;
        // The others as this process's windows, which say so once a draw is written.
        app.shows_itself = false;
        let views = [app.views.current, app.add_view_sized((150, 36))];
        let mut screens = [Screen::default(), Screen::default()];
        let mut sent: [Option<(u64, Screen)>; 2] = [None, None];
        let mut last_frame: [Option<Grid>; 2] = [None, None];
        // What each agent proposed, and how many answers it has had.
        let mut agents: Vec<(String, Receiver<Vec<String>>, usize)> = Vec::new();
        // Two connections, each closed at times with another agent's opened after it; and which
        // each change came by.
        let mut links = [Arc::new(()), Arc::new(())];
        let mut came_by: HashMap<String, Weak<()>> = HashMap::new();
        let mut steps: Vec<String> = Vec::new();
        for step in 0..120 {
            let at = dice(2);
            let view = views[at];
            let screen = screens[at].clone();
            let (mut asks, mut withdraws, mut hunk) = (false, false, false);
            // Presses on hunks, draws and presenting most, as a window has them: a change is
            // decided hunk by hunk only where nothing else comes between.
            let did = match dice(100) {
                n @ 0..=30 => n,
                31 | 32 => 31,
                33 | 34 => 32,
                35..=59 => 11 + dice(2),
                60..=77 => 14,
                _ => 21,
            };
            let what = match did {
                0..=2 => {
                    let tab = ["a", "b", "c"][dice(3)];
                    let tag = format!("{seed}-{step}");
                    let (_, text) = two_hunks(&dir, &tag);
                    let queued = app.review.queued_tabs().any(|of| of == tab);
                    met[5] += usize::from(queued);
                    let from = Arc::downgrade(&links[dice(2)]);
                    let answer = propose_from(&mut app, &dir, &from, tab, &text);
                    came_by.insert(tag.clone(), from);
                    agents.push((tag, answer, 0));
                    withdraws = true;
                    format!("propose on {tab}")
                }
                3 => {
                    let tab = ["a", "b", "c"][dice(3)];
                    app.withdraw_diff(Some(tab), &Arc::downgrade(&links[dice(2)]));
                    withdraws = true;
                    format!("withdraw {tab}")
                }
                4 | 5 => {
                    app.with_view(view, App::hide_sidebar);
                    "hide the sidebar".into()
                }
                6 => {
                    app.with_view(view, |app| app.handle(Event::Tick));
                    "tick".into()
                }
                7 => {
                    app.with_view(view, esc);
                    "Esc".into()
                }
                8 => {
                    asks = true;
                    app.with_view(view, |app| {
                        app.handle(Event::Key(KeyEvent::plain(Key::Enter)));
                    });
                    "Enter".into()
                }
                9..=12 => {
                    let (word, index) = [
                        ("[Accept]", 0),
                        ("Reject", 0),
                        ("[Accept]", 1),
                        ("Reject", 1),
                    ][did - 9];
                    let spots = (screen.grid.as_ref()).map(|grid| buttons(grid, word));
                    let spot = (spots.as_ref())
                        .filter(|_| screen.change.is_some())
                        .and_then(|spots| match index {
                            0 => spots.first(),
                            _ => spots.get(1 + dice(spots.len().max(2) - 1)),
                        });
                    if let Some(spot) = spot {
                        (asks, hunk) = (true, index == 1);
                        app.with_view(view, |app| press(app, *spot));
                    }
                    format!("press {word} {index}")
                }
                // A Review of the person's own, as a discard or a merge leaves.
                13 => {
                    let review = app.new_review(dir.path().to_path_buf());
                    app.with_view(view, |app| app.show_review(review));
                    "show another Review".into()
                }
                14..=20 => {
                    let last = last_frame[at].as_ref();
                    let (number, grid, frame) = drawn_after(&mut app, view, last);
                    let change = grid.text().contains(SHOWN).then(|| {
                        let text = app.review.as_ref().expect("shown").proposed_text();
                        let tag = (text.lines())
                            .find_map(|l| l.strip_prefix("two ").or(l.strip_prefix("thirty ")))
                            .expect("a hunk is left");
                        (tag.to_string(), text.to_string())
                    });
                    let unseen = app.with_view(view, |app| app.change_unseen());
                    assert!(
                        app.review.waiting().is_none() || change.is_some() || unseen,
                        "nothing shows it: seed {seed}: {}",
                        steps.join(", ")
                    );
                    let now = Screen {
                        grid: Some(grid.clone()),
                        change,
                    };
                    if app.client_windows && !frame {
                        met[7] += 1;
                    } else if app.client_windows {
                        last_frame[at] = Some(grid);
                        sent[at] = Some((number, now));
                    } else if dice(4) == 0 {
                        met[8] += 1;
                    } else {
                        app.with_view(view, |app| app.presented(number));
                        screens[at] = now;
                    }
                    "draw".into()
                }
                21 | 22 => {
                    if let Some((number, now)) = sent[at].take() {
                        app.draw_shown(view, number);
                        screens[at] = now;
                    }
                    "present".into()
                }
                31 => {
                    links[dice(2)] = Arc::new(());
                    "an agent leaves".into()
                }
                // It reads what's in front by drawing it, which shows nobody anything.
                32 => {
                    app.with_view(view, |app| {
                        app.run(Command::FindInFile);
                        app.handle(Event::Key(KeyEvent::plain(Key::Char('t'))));
                        esc(app);
                    });
                    "Find, and Esc".into()
                }
                n => {
                    let command = [
                        Command::OpenSettings,
                        Command::ShowTodos,
                        Command::ShowCompass,
                        Command::MaximizePane,
                        Command::ToggleSidebar,
                        Command::AcceptProposal,
                        Command::RejectProposal,
                        Command::OpenDiff,
                    ][n - 23];
                    asks = true;
                    app.with_view(view, |app| app.run(command));
                    format!("{command:?}")
                }
            };
            steps.push(format!("{at}: {what}"));
            let said = || format!("seed {seed}: {}", steps.join(", "));
            let mut answered = 0;
            for (tag, answer, had) in &mut agents {
                while let Ok(answer) = answer.try_recv() {
                    *had += 1;
                    assert_eq!(*had, 1, "a second answer: {}", said());
                    let kept = answer[0] == "FILE_SAVED";
                    let left = came_by[tag].strong_count() == 0;
                    assert!(!(kept && left), "saved for nobody: {}", said());
                    if left {
                        met[6] += 1;
                        continue;
                    }
                    let seen = (screen.change.as_ref()).filter(|(of, _)| asks && of == tag);
                    let Some((_, text)) = seen else {
                        assert!(
                            withdraws && !kept,
                            "{answer:?} for one not on its screen: {}",
                            said()
                        );
                        met[3] += 1;
                        continue;
                    };
                    answered += 1;
                    met[usize::from(!kept)] += 1;
                    if kept && answer[1] != *text {
                        // Its press on the last hunk drops that one and answers.
                        let dropped = [("two", 2), ("thirty", 30)].map(|(word, line)| {
                            text.replace(&format!("{word} {tag}\n"), &format!("line {line}\n"))
                        });
                        assert!(
                            hunk && dropped.contains(&answer[1]),
                            "sent a text its screen didn't have: {}",
                            said()
                        );
                    }
                    met[4] += usize::from(hunk);
                }
            }
            met[2] += usize::from(asks && answered == 0 && app.review.waiting().is_some());
            // What has the place while a change is said to is that change, and no other Review.
            let proposal = app.review.as_ref().is_some_and(|r| r.is_proposal());
            assert_eq!(proposal, app.review.placed().is_some(), "{}", said());
            let open = agents.iter().filter(|(.., had)| *had == 0).count();
            assert_eq!(open > 0, app.review.waiting().is_some(), "{}", said());
        }
        // Whatever is over it, asking for it shows it, and each is answered in its turn.
        for _ in 0..agents.len() * 2 {
            if app.review.waiting().is_none() {
                break;
            }
            app.with_view(views[0], |app| {
                app.view.overlay = super::Overlay::None;
                app.run(Command::AcceptProposal);
            });
            presented(&mut app, views[0]);
        }
        for (tag, answer, had) in &agents {
            let now = answer.try_iter().count();
            assert_eq!(had + now, 1, "{tag}: seed {seed}: {}", steps.join(", "));
        }
    }
    assert!(met.iter().all(|times| *times >= 15), "{met:?}");
}

/// Cellix going with changes waiting rejects each: nothing was approved.
#[test]
fn a_cellix_that_goes_answers_every_change() {
    let (dir, mut app) = project();
    let first = propose(&mut app, &dir, "a", "second\n");
    let second = propose(&mut app, &dir, "b", "third\n");
    drop(app);
    assert_eq!(first.try_recv().unwrap(), ["DIFF_REJECTED", "a"]);
    assert_eq!(second.try_recv().unwrap(), ["DIFF_REJECTED", "b"]);
}
