//! The layer above every workspace, driven as a person would: opened from the bar's items,
//! its tabs switched with presses and keys, put away with Escape, and each tab's list pressed
//! to land in the right workspace. Read off the drawn grid of the whole window.

use std::fs;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use cellix_agent::{AgentEvent, AgentState, Request};
use cellix_input::{Command, Event, Key, KeyEvent, Mods, MouseEvent, MouseKind};
use cellix_render::{Grid, Paint};

use super::{Starter, Workspace, Workspaces};
use crate::above::{Filter, Tab};
use crate::app::App;
use crate::inbox::{Kind, Target, Waiting};

/// Three projects side by side, as sibling folders.
fn projects() -> (tempfile::TempDir, Vec<PathBuf>) {
    let dir = tempfile::tempdir().unwrap();
    let roots: Vec<PathBuf> = ["api-server", "infra", "vitrine"]
        .iter()
        .map(|name| dir.path().join(name))
        .collect();
    for root in &roots {
        fs::create_dir(root).unwrap();
        fs::write(root.join("notes.txt"), "some notes\n").unwrap();
    }
    (dir, roots)
}

/// A window with the first two projects open, the first in front, 170 by 40.
fn window(roots: &[PathBuf]) -> Workspaces {
    let start: Starter = Box::new(|root, size| Workspace {
        space: App::new(root, size).into(),
        server: None,
    });
    let mut spaces = Workspaces::new((170, 40), "dev-box".to_string(), start);
    spaces.open(roots[0].clone());
    spaces.open(roots[1].clone());
    spaces.handle(Event::Resize(170, 40));
    spaces
}

fn screen(spaces: &Workspaces) -> Grid {
    let (width, height) = spaces.size();
    let mut grid = Grid::new(width, height, spaces.space().background());
    spaces.draw(&mut grid);
    spaces.written();
    grid
}

/// The untracked row and its button offer a preview. A remote window must
/// distinguish both from a tracked project lost before its reading arrived.
#[test]
fn the_state_window_opens_an_untracked_brief_by_its_name_and_its_button() {
    use crate::client::{OFFER_STATE, Remote, Space};
    use std::cell::RefCell;
    use std::rc::Rc;

    let dir = tempfile::tempdir().unwrap();
    let root = dunce::canonicalize(dir.path()).unwrap();
    fs::write(
        root.join("PLAN.md"),
        "# Plan\n\n## Objective\nReconcile two ledgers.\n",
    )
    .unwrap();
    let start: Starter = Box::new(|root, size| {
        let app = App::new(root, size);
        let core = Rc::new(RefCell::new(crate::server::Core::new(app, None)));
        let display = cellix_wire::Display {
            cols: size.0,
            rows: size.1,
            ..Default::default()
        };
        OFFER_STATE.with(|offer| offer.set(true));
        let remote = Remote::in_process(core, &display);
        OFFER_STATE.with(|offer| offer.set(false));
        Workspace {
            space: Space::Remote(Box::new(remote.unwrap())),
            server: None,
        }
    });
    let mut spaces = Workspaces::new((160, 44), "dev-box".into(), start);
    spaces.open(root.clone());
    let name = root.file_name().unwrap().to_str().unwrap();
    for target in ["Open brief", &format!("{name} isn't tracked.")] {
        spaces.above(Tab::Projects);
        press_on(&mut spaces, target);
        assert!(spaces.layer.is_none());
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            spaces.poll();
            let text = screen(&spaces).text();
            assert!(!text.contains("no longer tracked"), "{text}");
            if text.contains("Read-only workspace preview")
                && text.contains("Reconcile two ledgers.")
            {
                break;
            }
            assert!(Instant::now() < deadline, "{text}");
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(spaces.space().compass().tracked(&root).is_none());
        key(&mut spaces, Key::Esc);
        assert!(
            !screen(&spaces)
                .text()
                .contains("Read-only workspace preview")
        );
    }
}

/// Where `text` starts: its column and row, the first row that has it.
fn find(grid: &Grid, text: &str) -> (u16, u16) {
    (0..grid.height())
        .find_map(|y| {
            let row = grid.row_text(y);
            let at = row.find(text)?;
            Some((row[..at].chars().count() as u16, y))
        })
        .unwrap_or_else(|| panic!("no {text} in\n{}", grid.text()))
}

fn mouse(spaces: &mut Workspaces, kind: MouseKind, (x, y): (u16, u16)) {
    spaces.handle(Event::Mouse(MouseEvent {
        kind,
        x,
        y,
        fine_x: f32::from(x) + 0.5,
        fine_y: f32::from(y) + 0.5,
        mods: Mods::default(),
    }));
}

fn press(spaces: &mut Workspaces, at: (u16, u16)) {
    mouse(spaces, MouseKind::Left, at);
    mouse(spaces, MouseKind::Up, at);
}

/// Presses `text` where it's first drawn.
fn press_on(spaces: &mut Workspaces, text: &str) {
    let at = find(&screen(spaces), text);
    press(spaces, (at.0 + 1, at.1));
}

fn key(spaces: &mut Workspaces, key: Key) {
    spaces.handle(Event::Key(KeyEvent {
        key,
        mods: Mods::default(),
    }));
}

fn tab(spaces: &Workspaces) -> Option<Tab> {
    spaces.layer.as_ref().map(|layer| layer.tab)
}

/// The status bar's row, where the bar's items are.
fn status_row(spaces: &Workspaces) -> u16 {
    spaces.app().size().1 - 1
}

fn asking(detail: &str) -> Request {
    Request::Agent(AgentEvent {
        session: "s1".to_string(),
        agent: "Claude Code".to_string(),
        state: AgentState::NeedsYou,
        detail: detail.to_string(),
        folder: String::new(),
        pid: None,
        transcript: String::new(),
        name: String::new(),
        prompt: String::new(),
        by: None,
    })
}

fn finished(key: &str, title: &str) -> Waiting {
    Waiting {
        occurrence: 0,
        kind: Kind::Finished,
        key: key.to_string(),
        title: title.to_string(),
        detail: "claude".to_string(),
        since: Instant::now(),
        target: Target::Session("Claude Code".to_string()),
    }
}

/// Each tab opens from its item at the right end of the bar, and the item of the tab in front
/// puts it away again. Its tabs switch by a press and by the arrows, Escape goes back, and
/// while it's up the workspace it came from is outlined in the bar and the others dimmed.
/// Nothing of the workspace under it shows.
#[test]
fn the_layer_opens_from_the_bar_switches_tabs_and_goes_back_with_escape() {
    let (_dir, roots) = projects();
    let mut spaces = window(&roots);
    spaces.switch(0);
    let row = status_row(&spaces);
    let item = |spaces: &Workspaces, which: fn(&App) -> Option<(u16, u16)>| {
        let (at, _) = which(spaces.app()).expect("the item is in the bar");
        (at + 1, row)
    };
    // Workspaces' item stands before the bell.
    let (workspaces_end, bell) = (
        spaces.app().status_workspaces().unwrap().1,
        spaces.app().status_bell().unwrap().0,
    );
    assert!(workspaces_end < bell, "{workspaces_end} before {bell}");

    let at = item(&spaces, App::status_workspaces);
    press(&mut spaces, at);
    assert_eq!(tab(&spaces), Some(Tab::Workspaces));
    let grid = screen(&spaces);
    let top = grid.row_text(0);
    for words in [
        "Workspaces",
        "All projects",
        "Notifications",
        "Machine",
        "Back to api-server",
        "Esc",
    ] {
        assert!(top.contains(words), "{words:?} missing: {top}");
    }
    assert!(
        !grid.text().contains("notes.txt"),
        "nothing of the workspace under it"
    );
    // The bar: the workspace it came from outlined, the others dimmed.
    let bar = grid.height() - 1;
    let outlined = grid.paint.iter().any(|p| {
        matches!(p, Paint::Panel { bounds, fill: None, border: Some(_), .. }
            if bounds.y >= i32::from(bar) * cellix_render::UNIT)
    });
    assert!(outlined, "the tile it came from is outlined");
    let tiles = grid.row_text(bar);
    let x = tiles[..tiles.find("infra").expect("infra's tile")]
        .chars()
        .count() as u16;
    let y = bar;
    let base = spaces.app().theme().workspaces;
    assert_ne!(grid.cell(x, y).style.fg, base.fg, "the others are dimmed");

    // The bell moves it to Notifications; pressed again, it goes.
    let at = item(&spaces, App::status_bell);
    press(&mut spaces, at);
    assert_eq!(tab(&spaces), Some(Tab::Notifications));
    let at = item(&spaces, App::status_bell);
    press(&mut spaces, at);
    assert_eq!(tab(&spaces), None);
    assert!(
        screen(&spaces).text().contains("notes.txt"),
        "the workspace is back"
    );

    // From the palette's command, and across with a press and the arrows.
    spaces.app_mut().run(Command::ShowWorkspaces);
    spaces.poll();
    assert_eq!(tab(&spaces), Some(Tab::Workspaces));
    press_on(&mut spaces, "Notifications");
    assert_eq!(tab(&spaces), Some(Tab::Notifications));
    key(&mut spaces, Key::Left);
    assert_eq!(tab(&spaces), Some(Tab::Projects));
    key(&mut spaces, Key::Right);
    key(&mut spaces, Key::Right);
    assert_eq!(tab(&spaces), Some(Tab::Machine));
    key(&mut spaces, Key::Right);
    assert_eq!(tab(&spaces), Some(Tab::Workspaces));
    // Escape goes back to the workspace it came from, as the button does.
    key(&mut spaces, Key::Esc);
    assert_eq!(tab(&spaces), None);
    assert_eq!(spaces.active, 0);
    spaces.app_mut().run(Command::ShowInbox);
    spaces.poll();
    press_on(&mut spaces, "Back to api-server");
    assert_eq!(tab(&spaces), None);

    // A press on a tile in the bar puts it away and goes there.
    spaces.app_mut().run(Command::ShowInbox);
    spaces.poll();
    let grid = screen(&spaces);
    let bar = grid.height() - 1;
    let tiles = grid.row_text(bar);
    let x = tiles[..tiles.find("infra").expect("infra's tile")]
        .chars()
        .count() as u16;
    press(&mut spaces, (x + 1, bar));
    assert_eq!(tab(&spaces), None);
    assert_eq!(spaces.active, 1);
}

/// Notifications lists what waits in every workspace, what needs the person first and
/// finished turns after, each under its workspace's name. Under the pointer a row says what a
/// press does, and a press goes to its workspace and opens it there, putting the layer away.
/// Empty, it says what would come.
#[test]
fn notifications_list_what_waits_everywhere_and_a_press_goes_there() {
    let (_dir, roots) = projects();
    let mut spaces = window(&roots);
    spaces.switch(0);
    let at = spaces.app().status_bell().unwrap().0;
    let row = status_row(&spaces);
    press(&mut spaces, (at + 1, row));
    let text = screen(&spaces).text();
    for words in [
        "Nothing is waiting for you",
        "A plan is ready for you to review",
        "Notification Settings",
        "Start an Agent",
    ] {
        assert!(text.contains(words), "{words:?} missing:\n{text}");
    }
    key(&mut spaces, Key::Esc);

    // An agent asks in the workspace behind, from its tab there; tests fail in this one, and
    // an agent finished in it.
    spaces.list[1].space.tab_for("Claude Code", "s1");
    spaces.list[1]
        .space
        .serve(asking("Allow sqlx migrate run?"));
    std::thread::sleep(Duration::from_millis(5));
    spaces.list[0]
        .space
        .serve(Request::Test(cellix_agent::TestRun {
            command: "cargo test".to_string(),
            passed: false,
            output: "test refunds ... FAILED".to_string(),
        }));
    spaces.list[0]
        .space
        .inbox
        .note(finished("done:a", "Claude Code finished: refunds"));
    spaces.poll();
    spaces.app_mut().run(Command::ShowInbox);
    spaces.poll();
    let grid = screen(&spaces);
    let text = grid.text();
    for words in [
        "Notifications",
        "From every workspace, what needs you first",
        "Clear finished",
        "All 3",
        "Needs you 1",
        "Finished 2",
        "Every workspace ▾",
        "NEEDS YOU",
        "FINISHED",
        "you are here",
    ] {
        assert!(text.contains(words), "{words:?} missing:\n{text}");
    }
    // Needs you first, the finished turn and the failed run after, each under its workspace. A
    // failed run is news: the agent that ran it works on, and nothing waits on the person
    // (the person, 11 December 2026; it stood under NEEDS YOU until then).
    let (_, needs) = find(&grid, "NEEDS YOU");
    let (_, done) = find(&grid, "FINISHED");
    let (_, failed) = find(&grid, "cargo test failed");
    let (x, asked) = find(&grid, "Allow sqlx migrate run?");
    let (_, refunds) = find(&grid, "Claude Code finished: refunds");
    assert!(needs < asked && asked < done, "under NEEDS YOU");
    assert!(done < refunds && done < failed, "finished after");
    assert!(
        (needs..asked).any(|y| grid.row_text(y).trim_start().starts_with("infra")),
        "under its workspace:\n{text}"
    );

    // Under the pointer, a row says what a press does: an agent's own question is answered
    // in its tab.
    mouse(&mut spaces, MouseKind::Move, (x, asked));
    assert!(screen(&spaces).row_text(asked).contains("Go to Tab"));
    // A press goes to its workspace, brings its agent's tab forward, and the layer goes.
    press(&mut spaces, (x, asked));
    assert_eq!(tab(&spaces), None);
    assert_eq!(spaces.active, 1);
    assert_eq!(spaces.app().front_tab_for_test(), Some(0));
    assert!(
        spaces.list[1].space.inbox.has("ask:s1"),
        "it waits until answered"
    );

    // From there, the × on the other workspace's row lets it go.
    spaces.app_mut().run(Command::ShowInbox);
    spaces.poll();
    let grid = screen(&spaces);
    let (_, failed) = find(&grid, "cargo test failed");
    let right = grid.width() - 8;
    mouse(&mut spaces, MouseKind::Move, (right, failed));
    let grid = screen(&spaces);
    let close = grid.row_text(failed).rfind('×').expect("its ×");
    let close = grid.row_text(failed)[..close].chars().count() as u16;
    press(&mut spaces, (close, failed));
    assert!(
        (spaces.list[0].space.inbox.items.iter()).all(|i| i.kind != Kind::TestFailed),
        "let go"
    );
    assert!(!screen(&spaces).text().contains("cargo test failed"));
    assert_eq!(tab(&spaces), Some(Tab::Notifications), "letting go stays");
}

/// A finished turn's row in the layer, of the workspace in front and of one behind: while its
/// tab is open it says it shows the session, and once that has closed that it lists the agents,
/// as a press does, though another of its name runs beside it (#365).
#[test]
fn a_row_whose_tab_closed_says_it_lists_the_agents_in_every_workspace() {
    let (_dir, roots) = projects();
    let mut spaces = window(&roots);
    spaces.switch(0);
    let own: Vec<usize> = (0..2)
        .map(|at| {
            let app = &mut spaces.list[at].space;
            app.tab_for("Claude Code", "other");
            app.tab_for("Claude Code", "s1")
        })
        .collect();
    spaces.app_mut().run(Command::ShowInbox);
    spaces.poll();
    for project in &mut spaces.list[..2] {
        let Request::Agent(asked) = asking("Finished") else {
            unreachable!("an agent's news");
        };
        project.space.serve(Request::Agent(AgentEvent {
            state: AgentState::Idle,
            ..asked
        }));
    }
    let title = "Claude Code finished its turn";
    let says = |spaces: &mut Workspaces, words: &str| {
        let actions: Vec<&str> = (spaces.waiting().iter())
            .map(|row| row.item.action())
            .collect();
        assert_eq!(actions, [words, words]);
        let rows: Vec<u16> = {
            let grid = screen(spaces);
            (0..grid.height())
                .filter(|y| grid.row_text(*y).contains(title))
                .collect()
        };
        assert_eq!(rows.len(), 2, "{}", screen(spaces).text());
        for y in rows {
            let x = find(&screen(spaces), title).0;
            mouse(spaces, MouseKind::Move, (x, y));
            let line = screen(spaces).row_text(y);
            assert!(line.contains(words), "{line:?}");
        }
    };
    says(&mut spaces, "Show Session");
    for (at, index) in own.into_iter().enumerate() {
        assert!(spaces.list[at].space.dock_for_test().close(index));
    }
    says(&mut spaces, "Show Agents");
}

/// The chips show what needs the person, or what finished, or every kind; the chooser shows
/// one workspace's; Clear finished lets go of the finished turns shown, and says how many it
/// left (#107, 8: it let go of every one, in every workspace, shown or not); then, with every
/// workspace shown, of the rest.
#[test]
fn notifications_filter_by_kind_and_workspace_and_clear_finished() {
    let (_dir, roots) = projects();
    let mut spaces = window(&roots);
    spaces.list[0]
        .space
        .inbox
        .note(finished("done:a", "Codex finished: long links"));
    spaces.list[1]
        .space
        .inbox
        .note(finished("done:b", "Gemini finished: page images"));
    spaces.list[1].space.tab_for("Claude Code", "s1");
    spaces.list[1].space.serve(asking("Allow npm run migrate?"));
    spaces.poll();
    spaces.app_mut().run(Command::ShowInbox);
    spaces.poll();
    let has = |spaces: &Workspaces, words: &str| screen(spaces).text().contains(words);

    press_on(&mut spaces, "Needs you 1");
    assert_eq!(spaces.layer.as_ref().unwrap().filter, Filter::NeedsYou);
    assert!(has(&spaces, "Allow npm run migrate?"));
    assert!(!has(&spaces, "Codex finished") && !has(&spaces, "Gemini finished"));
    press_on(&mut spaces, "Finished 2");
    assert!(!has(&spaces, "Allow npm run migrate?"));
    assert!(has(&spaces, "Codex finished") && has(&spaces, "Gemini finished"));

    // One workspace's, from the chooser.
    press_on(&mut spaces, "Every workspace ▾");
    let grid = screen(&spaces);
    let (left, chip) = find(&grid, "Every workspace ▾");
    assert!(
        grid.row_text(chip + 1).contains("✓ Every workspace"),
        "the cell menu leaves room on both sides of its mark"
    );
    // In the list under the chip, not the group of rows under its name further left.
    let (x, y) = (chip + 1..grid.height())
        .find_map(|y| {
            let row = grid.row_text(y);
            let x = row
                .match_indices("infra")
                .map(|(at, _)| row[..at].chars().count() as u16)
                .find(|x| *x >= left)?;
            Some((x, y))
        })
        .expect("infra in the chooser");
    press(&mut spaces, (x + 1, y));
    assert!(spaces.layer.as_ref().unwrap().place.is_some());
    assert!(has(&spaces, "infra ▾"), "the chip says which");
    assert!(has(&spaces, "Gemini finished") && !has(&spaces, "Codex finished"));
    press_on(&mut spaces, "All 3");

    // Clear finished, of infra's, the one workspace shown: the other's turn wasn't shown, and
    // stays, said.
    press_on(&mut spaces, "Clear finished");
    assert!(
        !spaces.list[1].space.inbox.has("done:b"),
        "shown, so cleared"
    );
    assert!(
        spaces.list[0].space.inbox.has("done:a"),
        "not shown, so kept"
    );
    let said = spaces.app().message_for_test();
    assert!(said.contains("1 more stays"), "{said}");
    // With every workspace shown, the rest.
    press_on(&mut spaces, "infra ▾");
    press_on(&mut spaces, "Every workspace");
    assert!(spaces.layer.as_ref().unwrap().place.is_none());
    press_on(&mut spaces, "Clear finished");
    assert!(
        spaces
            .list
            .iter()
            .all(|w| w.space.inbox.items.iter().all(|i| i.kind != Kind::Finished))
    );
    assert!(
        spaces.list[1].space.inbox.has("ask:s1"),
        "what needs you stays"
    );
    assert!(!has(&spaces, "Codex finished"));
}

/// The × lets go only of the notification the window showed: a finished turn of the same
/// agent, in the same words, noted between the drawing and the press, is another and stays,
/// and the press says so (codex-106's review of 0.39.2, 8; claude-1 for #107).
#[test]
fn a_dismiss_lets_go_only_of_the_turn_the_window_showed() {
    let (_dir, roots) = projects();
    let mut spaces = window(&roots);
    let turn = || finished("done:a", "Codex finished: long links");
    spaces.list[0].space.inbox.note(turn());
    spaces.app_mut().run(Command::ShowInbox);
    spaces.poll();
    let grid = screen(&spaces);
    let (_, row) = find(&grid, "Codex finished");
    let right = grid.width() - 8;
    mouse(&mut spaces, MouseKind::Move, (right, row));
    let grid = screen(&spaces);
    let close = grid.row_text(row).rfind('×').expect("its ×");
    let close = grid.row_text(row)[..close].chars().count() as u16;
    // The same agent finishes again, saying the same, before the press lands.
    spaces.list[0].space.inbox.note(turn());
    press(&mut spaces, (close, row));
    assert!(
        spaces.list[0].space.inbox.has("done:a"),
        "the turn noted after the drawing stays"
    );
    // Said in the layer pressed in, not on the bar under it (codex-106 on e5e830bc, 3).
    assert_eq!(spaces.answer_note, Some(crate::above::CHANGED));
    // Once drawn, it goes.
    mouse(&mut spaces, MouseKind::Move, (right, row));
    let grid = screen(&spaces);
    let close = grid.row_text(row).rfind('×').expect("its ×");
    let close = grid.row_text(row)[..close].chars().count() as u16;
    press(&mut spaces, (close, row));
    assert!(!spaces.list[0].space.inbox.has("done:a"), "let go");
}

/// Clear finished lets go of the finished turns the window showed, in every workspace, and of
/// none that came after it drew: those stay, and it says how many it left.
#[test]
fn clear_finished_lets_go_only_of_what_the_window_showed() {
    let (_dir, roots) = projects();
    let mut spaces = window(&roots);
    spaces.list[0]
        .space
        .inbox
        .note(finished("done:a", "Codex finished: long links"));
    spaces.list[1]
        .space
        .inbox
        .note(finished("done:b", "Gemini finished: page images"));
    spaces.app_mut().run(Command::ShowInbox);
    spaces.poll();
    let at = find(&screen(&spaces), "Clear finished");
    // A turn finishes between the drawing and the press, and another in the same words as
    // one shown.
    spaces.list[1]
        .space
        .inbox
        .note(finished("done:c", "Claude finished: the parser"));
    spaces.list[0]
        .space
        .inbox
        .note(finished("done:a", "Codex finished: long links"));
    press(&mut spaces, (at.0 + 1, at.1));
    assert!(
        !spaces.list[1].space.inbox.has("done:b"),
        "shown, so cleared"
    );
    assert!(spaces.list[1].space.inbox.has("done:c"), "came since");
    assert!(spaces.list[0].space.inbox.has("done:a"), "came again since");
    let said = spaces.app().message_for_test();
    assert!(said.contains('2'), "says how many it left: {said}");
}

/// A card whose workspace waits on the person says so in the amber, as its agent's line
/// does (#154): "Waiting for you" stood in the quiet grey beside "asks to run cargo publish".
#[test]
fn a_card_that_waits_on_you_says_so_in_the_amber() {
    let (_dir, roots) = projects();
    let mut spaces = window(&roots);
    spaces.switch(0);
    spaces.list[1].space.tab_for("Claude Code", "s1");
    spaces.list[1].space.serve(asking("Allow npm run migrate?"));
    spaces.poll();
    spaces.app_mut().run(Command::ShowWorkspaces);
    spaces.poll();
    let grid = screen(&spaces);
    let (x, y) = find(&grid, "Waiting");
    let attention = spaces.app().theme().attention;
    assert_eq!(grid.cell(x, y).style.fg, attention, "{}", grid.text());
}

/// A card cuts the file's name where an agent's line says it meets another in several places,
/// never how many more there are: one file was all it seemed (#287). The words alone are read,
/// which are all a window attached to a workspace's server has.
#[test]
fn a_card_never_cuts_how_many_more_an_agent_meets() {
    let (_dir, roots) = projects();
    let mut spaces = window(&roots);
    spaces.switch(0);
    spaces.list[1].space.tab_for("Claude Code", "s1");
    let file = "orders-".repeat(20);
    let mut works = asking(&format!("Writes {file}.sqlite, as Codex does and 1 more"));
    let Request::Agent(event) = &mut works else {
        panic!("an agent's event");
    };
    event.state = AgentState::Working;
    spaces.list[1].space.serve(works);
    spaces.poll();
    spaces.app_mut().run(Command::ShowWorkspaces);
    spaces.poll();
    let text = screen(&spaces).text();
    assert!(text.contains("Writes ord"), "{text}");
    assert!(text.contains("…, as Codex does and 1 more"), "{text}");
}

/// Workspaces has a card for each one Cellix keeps here, open or not: its name, folder,
/// agents and what each is doing, whether Compass tracks it, and its buttons. Open goes
/// there and puts the layer away; a folder that isn't open here opens; Resume resumes; Stop
/// closes one as its tile's × does; + New Workspace opens the folder finder.
#[test]
fn a_workspace_card_opens_its_workspace_and_stop_closes_it() {
    let (_dir, roots) = projects();
    let mut spaces = window(&roots);
    spaces.switch(0);
    spaces.list[1].space.tab_for("Claude Code", "s1");
    spaces.list[1].space.serve(asking("Allow npm run migrate?"));
    spaces.poll();
    spaces.app_mut().run(Command::ShowWorkspaces);
    spaces.poll();
    // A folder kept on the machine that isn't open here, stopped with it.
    let away = crate::hold::Activity {
        running: Vec::new(),
        stopped: vec!["claude".to_string()],
        open: true,
    };
    spaces.layer.as_mut().unwrap().machine = vec![(roots[2].clone(), away)];
    let grid = screen(&spaces);
    let text = grid.text();
    for words in [
        "Every folder Cellix keeps on this machine, running or stopped",
        "+ New Workspace",
        "api-server",
        "you are here",
        "infra",
        // The agent by the name other agents reach it by, as in every list of agents (#199).
        "claude-1",
        "Allow npm run migrate?",
        "Waiting",
        "vitrine",
        "Stopped with the machine",
        "Not in Compass",
        "No agents running",
        "Open",
        "Stop",
        "Resume",
        "Close",
    ] {
        assert!(text.contains(words), "{words:?} missing:\n{text}");
    }
    assert!(
        grid.row_text(0).contains("Workspaces 3"),
        "{}",
        grid.row_text(0)
    );

    // Open on infra's card: there, and the layer's gone.
    let open = button_on_card(&grid, "infra", "Open");
    press(&mut spaces, open);
    assert_eq!(tab(&spaces), None);
    assert_eq!(spaces.active, 1);

    // Resume on the folder that isn't open here opens it, in front.
    spaces.app_mut().run(Command::ShowWorkspaces);
    spaces.poll();
    let away = crate::hold::Activity {
        running: Vec::new(),
        stopped: vec!["claude".to_string()],
        open: true,
    };
    spaces.layer.as_mut().unwrap().machine = vec![(roots[2].clone(), away)];
    press_on(&mut spaces, "Resume");
    assert_eq!(spaces.list.len(), 3);
    assert_eq!(spaces.app().workspace.root(), roots[2].as_path());
    assert_eq!(tab(&spaces), None);

    // Stop on a card closes its workspace as its tile's × would: with nothing to ask about,
    // at once, and the layer stays over the one it came from.
    spaces.switch(0);
    spaces.app_mut().run(Command::ShowWorkspaces);
    spaces.poll();
    let grid = screen(&spaces);
    let stop = button_on_card(&grid, "vitrine", "Stop");
    press(&mut spaces, stop);
    assert_eq!(spaces.list.len(), 2, "vitrine closed");
    assert!(
        spaces
            .list
            .iter()
            .all(|w| w.space.workspace.root() != roots[2])
    );
    assert_eq!(tab(&spaces), Some(Tab::Workspaces));
    assert_eq!(spaces.app().workspace.root(), roots[0].as_path());

    // + New Workspace opens the folder finder in the workspace, the layer away.
    press_on(&mut spaces, "+ New Workspace");
    assert_eq!(tab(&spaces), None);
    let text = screen(&spaces).text();
    assert!(text.contains("Folder or path to open"), "{text}");
}

/// Stop on a workspace card pressed before the card has stood does nothing and says so on the
/// bar, where it always did, never in Notifications' title (codex-106 on a2c1443f, 4).
#[test]
fn a_cards_stop_pressed_too_soon_is_said_on_the_bar() {
    let (_dir, roots) = projects();
    let mut spaces = window(&roots);
    spaces.switch(0);
    let _clock = spaces.app_mut().stop_clock();
    spaces.app_mut().arm_dialogs();
    spaces.app_mut().run(Command::ShowWorkspaces);
    spaces.poll();
    let grid = screen(&spaces);
    let stop = button_on_card(&grid, "infra", "Stop");
    press(&mut spaces, stop);
    assert_eq!(spaces.list.len(), 2, "nothing stopped");
    assert_eq!(spaces.app().message_for_test(), crate::above::JUST_MOVED);
    assert_eq!(spaces.answer_note, None, "not kept for Notifications");
}

/// Where `button` is on the card named `name`: the first under its name, from its column on.
fn button_on_card(grid: &Grid, name: &str, button: &str) -> (u16, u16) {
    let (x, y) = find(grid, name);
    (y..grid.height())
        .find_map(|row| {
            let text = grid.row_text(row);
            text.match_indices(button)
                .map(|(at, _)| text[..at].chars().count() as u16)
                .find(|at| *at > x)
                .map(|at| (at + 1, row))
        })
        .unwrap_or_else(|| panic!("no {button} on {name}'s card:\n{}", grid.text()))
}

/// Inside Claude Code's pane there are no workspaces around Cellix and no bar items that open
/// the layer: its commands aren't offered, and run anyway they say where it is.
#[test]
fn inside_claude_codes_pane_there_is_no_layer() {
    let (_dir, roots) = projects();
    let mut app = App::new(roots[0].clone(), (150, 40));
    app.view.in_pane = true;
    assert!(app.status_workspaces().is_none() && app.status_bell().is_none());
    for command in [
        Command::ShowWorkspaces,
        Command::ShowInbox,
        Command::CompassAllProjects,
    ] {
        assert!(!app.can_run(command), "{command:?}");
        app.run(command);
        assert!(app.workspace_request.is_none(), "{command:?}");
    }
}

#[test]
fn the_notification_filter_menu_fits_its_rows_above_the_next_message() {
    use cellix_render::{FontMeasure, UNIT};
    let (_dir, roots) = projects();
    let mut spaces = window(&roots);
    spaces
        .space_mut()
        .set_measure(std::rc::Rc::new(FontMeasure::new(17, 50).with_type_row(36)));
    spaces.list[0]
        .space
        .inbox
        .note(finished("done:a", "Codex finished"));
    spaces.list[1].space.tab_for("Claude Code", "s1");
    spaces.list[1]
        .space
        .serve(asking("Claude Code asks to run cargo publish"));
    spaces.poll();
    spaces.app_mut().run(Command::ShowInbox);
    spaces.poll();
    press_on(&mut spaces, "Needs you");
    let before = screen(&spaces);
    let (_, message) = find(&before, "cargo publish");
    press_on(&mut spaces, "Every");
    let grid = screen(&spaces);
    let menu = grid
        .paint
        .iter()
        .rev()
        .find_map(|paint| match paint {
            Paint::Panel {
                bounds,
                border: Some(_),
                fill: Some(_),
                ..
            } if bounds.h > 2 * UNIT => Some(*bounds),
            _ => None,
        })
        .expect("workspace menu");
    // Three items take three rows. Keep the menu clear of the permission
    // message even when its text reaches under the menu's right half.
    assert!(
        menu.h <= 3 * UNIT && menu.y + menu.h <= i32::from(message) * UNIT + UNIT / 10,
        "{menu:?} above row {message}"
    );
}

/// #127, the person's pick C: each notification leads with a pill of what it wants of the
/// person, its shape and its verb, every pill one width so the titles line up, with more than
/// 8 px of air before the shape and after the verb; on cells, the shape's character and the
/// verb. An agent's question is a Question, not a request for leave. A request says ASKS while
/// no row may Allow.
#[test]
fn each_notification_says_what_it_wants_in_a_pill_of_one_width() {
    use cellix_render::{FontMeasure, UNIT};
    let (_dir, roots) = projects();
    for cells in [true, false] {
        let mut spaces = window(&roots);
        if !cells {
            spaces
                .space_mut()
                .set_measure(std::rc::Rc::new(FontMeasure::new(16, 50).with_type_row(36)));
        }
        let space = &mut spaces.list[0].space;
        let note = |kind, key: &str, title: &str| Waiting {
            occurrence: 0,
            kind,
            key: key.to_string(),
            title: title.to_string(),
            detail: String::new(),
            since: Instant::now(),
            target: Target::Session("Claude Code".to_string()),
        };
        // Two agents ask from their tabs: Claude Code a question, as its AskUserQuestion is
        // worded, Codex for leave.
        space.tab_for("Claude Code", "s1");
        space.serve(asking("Claude Code asks: Which table first"));
        space.tab_for("Codex", "s2");
        let Request::Agent(mut codex) = asking("Codex asks to Run cargo publish") else {
            unreachable!()
        };
        (codex.session, codex.agent) = ("s2".to_string(), "Codex".to_string());
        space.serve(Request::Agent(codex));
        space
            .inbox
            .note(note(Kind::TestFailed, "tests", "Refunds failed"));
        space
            .inbox
            .note(note(Kind::Finished, "done:c", "Turn finished"));
        spaces.poll();
        spaces.app_mut().run(Command::ShowInbox);
        spaces.poll();
        let grid = screen(&spaces);
        // A request says ASKS while no row may Allow, as 0.40 ships, the pill no wider and its
        // verb as centred (claude-1 on ui-expert's review of #172's scenes).
        let asks = if crate::app::row_allows() {
            "◉ APPROVE"
        } else {
            "◉ ASKS"
        };
        let titles = [
            ("Codex asks to Run cargo publish", asks),
            ("Claude Code asks: Which table first", "? ANSWER"),
            ("Refunds failed", "✗ FAILED"),
            ("Turn finished", "✓ DONE"),
        ];
        let starts: Vec<u16> = titles.iter().map(|(t, _)| find(&grid, t).0).collect();
        assert!(
            starts.windows(2).all(|w| w[0] == w[1]),
            "cells {cells}: the titles start in one column: {starts:?}\n{}",
            grid.text()
        );
        if cells {
            for (title, pill) in titles {
                let (_, y) = find(&grid, title);
                assert!(grid.row_text(y).contains(pill), "{pill:?} by {title:?}");
            }
            continue;
        }
        // The pills: one width, each with its verb painted inside it, 8 px clear of its ends.
        let unit = UNIT as f32;
        let mut widths = Vec::new();
        for (title, pill) in titles {
            let verb = pill.split(' ').nth(1).unwrap();
            let (_, y) = find(&grid, title);
            let row = |at: i32| (at as f32 / unit).floor() as u16 == y;
            let chip = (grid.paint.iter())
                .find_map(|p| match p {
                    Paint::Panel {
                        bounds, radius: 50, ..
                    } if row(bounds.y) => Some(*bounds),
                    _ => None,
                })
                .unwrap_or_else(|| panic!("no pill by {title:?}"));
            let words = (grid.paint.iter())
                .find_map(|p| match p {
                    Paint::Text { x, text, font, .. } if text == verb => Some((*x, *font)),
                    _ => None,
                })
                .unwrap_or_else(|| panic!("no {verb} painted"));
            let measure = FontMeasure::new(16, 50).with_type_row(36);
            let verb_end =
                words.0 as f32 / unit + cellix_render::Measure::width(&measure, verb, words.1);
            let chip_end = (chip.x + chip.w) as f32 / unit;
            assert!(
                (chip_end - verb_end) * 16.0 >= 8.0,
                "{verb}: {} px after it",
                (chip_end - verb_end) * 16.0
            );
            // The shape and the verb stand in the middle of the pill: as much air before the
            // shape as after the verb, not the longest verb's room all on the right (the
            // ui-expert's review of 0.39: APPROVE 16 and 14 px, FAILED 15 and 40, DONE 15 and 50).
            let shape = (grid.paint.iter())
                .find_map(|p| match p {
                    Paint::Icon { bounds, .. } if row(bounds.y) => Some(*bounds),
                    _ => None,
                })
                .unwrap_or_else(|| panic!("no shape by {title:?}"));
            let shape_start = (shape.x + shape.w / 2) as f32 / unit - (shape.h as f32 / unit) / 2.0;
            let before = (shape_start - chip.x as f32 / unit) * 16.0;
            let after = (chip_end - verb_end) * 16.0;
            assert!(
                (before - after).abs() <= 1.5,
                "{verb}: {before} px before the shape, {after} after the verb"
            );
            widths.push(chip.w);
        }
        assert!(
            widths.windows(2).all(|w| w[0] == w[1]),
            "one width: {widths:?}"
        );
    }
}
