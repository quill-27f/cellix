//! A change an agent proposes and waits on, while something else takes Review's place: it's put
//! aside, never lost, and the status bar says so until it's back (#267).

use std::fs;
use std::sync::mpsc::Receiver;

use cellix_input::{Command, Event, Key, KeyEvent, Mods, MouseEvent, MouseKind};
use cellix_render::Grid;
use serde_json::json;
use tempfile::TempDir;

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
    let path = dir.path().join("alpha.txt");
    let (reply, answer) = std::sync::mpsc::channel();
    app.ide_call(IdeCall {
        tool: "openDiff".into(),
        args: json!({
            "old_file_path": path, "new_file_path": path, "new_file_contents": new,
            "tab_name": tab,
        }),
        reply,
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
    assert_eq!(app.withdraw_diff(Some("t")), 1);
    assert!(app.settings_page.is_some());
    assert!(!foot(&app).contains(WAITS), "{}", foot(&app));
    app.run(Command::OpenSettings);
    app.handle(Event::Tick);
    assert!(!shown(&app));

    let _one = propose(&mut app, &dir, "one", "second\n");
    let _two = propose(&mut app, &dir, "two", "third\n");
    app.run(Command::ShowTodos);
    assert_eq!(app.withdraw_diff(Some("one")), 1);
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
                        assert_eq!(app.withdraw_diff(Some("gone")), 1);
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
        app.run(Command::AcceptProposal);
        assert_eq!(new.try_recv().unwrap(), ["FILE_SAVED", "fourth\n"]);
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
                assert_eq!(app.withdraw_diff(Some("a")), 1);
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
        assert!(app.message.borrow().contains("That change was withdrawn"));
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

/// Whatever comes in whatever order, each agent gets one answer, never one the person gave
/// with its change out of view, and none waits with nothing here to show it.
#[test]
fn every_change_gets_one_answer_in_any_order() {
    // How often a change was accepted, rejected, asked for unseen, and replaced or withdrawn:
    // a walk that never got to them would prove nothing.
    let mut met = [0; 4];
    for seed in 1..=24u64 {
        let mut state = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15);
        let mut dice = |sides: usize| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state % sides as u64) as usize
        };
        let (dir, mut app) = project();
        app.tab_for("Codex", "one");
        // What each agent proposed, and how many answers it has had.
        let mut agents: Vec<(String, Receiver<Vec<String>>, usize)> = Vec::new();
        let mut steps = Vec::new();
        for step in 0..60 {
            let grid = screen(&app);
            let front = grid.text().contains(SHOWN).then(|| {
                let review = app.review.as_ref().expect("shown");
                review.proposed_text().to_string()
            });
            let did = dice(21);
            let mut asks = false;
            let mut withdraws = false;
            let what = match did {
                0..=3 => {
                    let tab = ["a", "b", "c"][dice(3)];
                    let text = format!("{seed} {step}\n");
                    let answer = propose(&mut app, &dir, tab, &text);
                    agents.push((text, answer, 0));
                    withdraws = true;
                    format!("propose on {tab}")
                }
                4 => {
                    let tab = ["a", "b", "c"][dice(3)];
                    app.withdraw_diff(Some(tab));
                    withdraws = true;
                    format!("withdraw {tab}")
                }
                5 => {
                    app.hide_sidebar();
                    "hide the sidebar".into()
                }
                6 => {
                    app.handle(Event::Tick);
                    "tick".into()
                }
                7 => {
                    esc(&mut app);
                    "Esc".into()
                }
                8 => {
                    asks = true;
                    app.handle(Event::Key(KeyEvent::plain(Key::Enter)));
                    "Enter".into()
                }
                9 | 10 if front.is_some() => {
                    let button = ["[Accept]", "Reject"][did - 9];
                    let at = (0..grid.height()).any(|y| grid.row_text(y).contains(button));
                    if at {
                        asks = true;
                        press(&mut app, find(&grid, button));
                    }
                    format!("press {button}")
                }
                // A Review of the person's own, as a discard or a merge leaves.
                11 => {
                    let review = app.new_review(dir.path().to_path_buf());
                    app.show_review(review);
                    "show another Review".into()
                }
                n => {
                    let command = [
                        Command::OpenSettings,
                        Command::ShowTodos,
                        Command::ShowCompass,
                        Command::ShowSourceControl,
                        Command::MaximizePane,
                        Command::ToggleSidebar,
                        Command::AcceptProposal,
                        Command::RejectProposal,
                        Command::OpenDiff,
                    ][n.saturating_sub(12).min(8)];
                    asks = true;
                    app.run(command);
                    format!("{command:?}")
                }
            };
            met[2] += usize::from(asks && front.is_none() && app.review.waiting().is_some());
            steps.push(what);
            let said = || format!("seed {seed}: {}", steps.join(", "));
            for (text, answer, had) in &mut agents {
                while let Ok(answer) = answer.try_recv() {
                    *had += 1;
                    assert_eq!(*had, 1, "a second answer: {}", said());
                    let by_the_person = asks && front.as_ref() == Some(text);
                    let kept = answer[0] == "FILE_SAVED";
                    met[match (by_the_person, kept) {
                        (true, true) => 0,
                        (true, false) => 1,
                        _ => 3,
                    }] += 1;
                    assert!(
                        by_the_person || (withdraws && !kept),
                        "{answer:?} for one out of view: {}",
                        said()
                    );
                }
            }
            // What has the place while a change is said to is that change, and no other Review.
            let proposal = app.review.as_ref().is_some_and(|r| r.is_proposal());
            assert_eq!(proposal, app.review.placed().is_some(), "{}", said());
            let open = agents.iter().filter(|(.., had)| *had == 0).count();
            assert_eq!(open > 0, app.review.waiting().is_some(), "{}", said());
            assert!(
                open == 0 || shown(&app) || app.change_unseen(),
                "nothing shows it: {}",
                said()
            );
        }
        // Whatever is over it, asking for it shows it, and each is answered in its turn.
        for _ in 0..agents.len() * 2 {
            if app.review.waiting().is_none() {
                break;
            }
            app.view.overlay = super::Overlay::None;
            app.run(Command::AcceptProposal);
        }
        for (text, answer, had) in &agents {
            let now = answer.try_iter().count();
            assert_eq!(had + now, 1, "{text:?}: seed {seed}: {}", steps.join(", "));
        }
    }
    assert!(met.iter().all(|times| *times >= 20), "{met:?}");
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
