//! The right-click menus of a file's tab and a program's in a state window (#536).
use super::Core;
use super::state_harness::*;
use cellix_components::state::window::Hit;
use cellix_wire::names::Press;
use cellix_wire::state::{Action, ObjectId};
use cellix_wire::{Input, Key, MouseKind};

fn right_click(core: &mut Core, a: &mut StateClient, hit: Hit, row: &str) {
    press(a, hit, MouseKind::Right);
    settle_until(core, &mut [a], |c| c[0].grid.text().contains(row));
}

fn press(a: &mut StateClient, hit: Hit, kind: MouseKind) {
    a.draw();
    let (w, h) = (a.grid.width(), a.grid.height());
    let at = (0..h)
        .flat_map(|y| (0..w).map(move |x| (x, y)))
        .find(|(x, y)| a.state.window.hit(*x, *y) == Some(hit))
        .unwrap_or_else(|| panic!("no {hit:?} in {}", a.grid.text()));
    a.input(Input::Mouse {
        kind,
        x: f32::from(at.0) + 0.5,
        y: f32::from(at.1) + 0.5,
        steps: 1,
        mods: Default::default(),
    });
    a.draw();
}

fn tab(a: &StateClient, path: &str) -> ObjectId {
    let tabs = &a.state.replica.shell.tabs;
    let tab = tabs.iter().find(|t| t.path == path);
    tab.unwrap_or_else(|| panic!("no tab of {path}")).id
}

fn paths(a: &StateClient) -> Vec<String> {
    let tabs = a.state.replica.shell.tabs.iter();
    tabs.map(|t| t.path.clone()).collect()
}

fn choose(core: &mut Core, a: &mut StateClient, path: &str, row: &str) {
    let id = tab(a, path);
    right_click(core, a, Hit::Tab(id), "Close Others");
    press_word(a, row);
    settle(core, &mut [a]);
    a.draw();
}

#[test]
fn a_files_tab_has_its_menu_in_a_state_window() {
    let (dir, mut core) = core_with(&[
        ("a.txt", "one\n"),
        ("b.txt", "two\n"),
        ("src/deep/c.txt", "three\n"),
    ]);
    let root = dunce::canonicalize(dir.path()).unwrap();
    for name in ["a.txt", "b.txt", "src/deep/c.txt"] {
        core.app_mut().open(&root.join(name)).unwrap();
    }
    let mut a = StateClient::attach(&mut core, (140, 40));
    settle(&mut core, &mut [&mut a]);

    choose(&mut core, &mut a, "src/deep/c.txt", "Copy Relative Path");
    assert_eq!(a.copied.last().map(String::as_str), Some("src/deep/c.txt"));
    choose(&mut core, &mut a, "src/deep/c.txt", "Copy Path");
    let whole = root.join("src/deep/c.txt").display().to_string();
    assert_eq!(a.copied.last(), Some(&whole));

    // Its folders are listed one after the other, and then its row is the one chosen.
    choose(&mut core, &mut a, "src/deep/c.txt", "Reveal in Sidebar");
    settle_until(&mut core, &mut [&mut a], |c| {
        (0..c[0].grid.height()).any(|y| {
            let row: String = c[0].grid.row_text(y).chars().take(30).collect();
            row.contains("c.txt")
        })
    });

    // What's unsaved is never closed with the others, and the count is said.
    a.press_tab("b.txt");
    settle(&mut core, &mut [&mut a]);
    a.typed("more ");
    settle(&mut core, &mut [&mut a]);
    choose(&mut core, &mut a, "src/deep/c.txt", "Close Others");
    assert_eq!(paths(&a), ["src/deep/c.txt", "b.txt"]);
    let said = a.state.window.said.clone().unwrap_or_default();
    assert!(said.contains("1 tabs with unsaved edits"), "{said}");
    choose(&mut core, &mut a, "src/deep/c.txt", "Close ");
    assert_eq!(paths(&a), ["b.txt"]);
    choose(&mut core, &mut a, "b.txt", "Close All");
    assert_eq!(paths(&a), ["b.txt"]);

    // The notes on it open in front.
    choose(&mut core, &mut a, "b.txt", "Document Notes");
    settle_until(&mut core, &mut [&mut a], |c| paths(c[0]).len() == 2);
    settle_until(&mut core, &mut [&mut a], |c| {
        c[0].state.window.active() == Some(c[0].state.replica.shell.tabs[1].id)
    });

    // A tab that has gone, and a computer this window can't reach, are refused.
    for (id, press, why) in [
        (999, Press::CloseOthers, "was closed"),
        (999, Press::Menu, "was closed"),
        (
            tab(&a, "b.txt"),
            Press::Offer(cellix_wire::files::Open::Reveal),
            "can't open files",
        ),
    ] {
        let out = (a.state.window).act_on(&a.state.replica, id, Action::Name(press));
        a.out(out);
        settle(&mut core, &mut [&mut a]);
        let said = a.state.window.said.clone().unwrap_or_default();
        assert!(said.contains(why), "{said}");
    }
}

#[test]
fn a_programs_tab_has_its_menu_in_a_state_window() {
    let (_dir, mut core) = core_with(&[("a.txt", "one\n")]);
    let app = core.app_mut();
    app.start_stand_in("First", "cat");
    app.start_stand_in("Second", "cat");
    let (mut a, mut b) = (
        StateClient::attach(&mut core, (200, 44)),
        StateClient::attach(&mut core, (200, 44)),
    );
    settle(&mut core, &mut [&mut a, &mut b]);
    // A narrow pane shows the tab in front alone.
    a.draw();
    let shown = |c: &StateClient| {
        let hits = (0..c.grid.width()).find_map(|x| match c.state.window.hit(x, 0) {
            Some(Hit::Program(id)) => Some(id),
            _ => None,
        });
        hits.expect("a program's tab")
    };
    let front = shown(&a);
    let (at, was) = (a.state.replica.shell.programs.iter().enumerate())
        .find(|(_, program)| program.id == front)
        .map(|(at, program)| (at, program.label.clone()))
        .unwrap();
    let menu = |core: &mut Core, a: &mut StateClient| {
        let front = shown(a);
        right_click(core, a, Hit::Program(front), "Close Tab");
    };
    menu(&mut core, &mut a);
    let text = a.grid.text();
    let mut from = 0;
    for row in ["Rename…", "Stop…", "Split Right", "Split Down", "Close Tab"] {
        let found = text[from..].find(row);
        from += found.unwrap_or_else(|| panic!("{row} isn't there, in order: {text}"));
    }
    assert!(!text.contains("Move to Split"), "there's one pane: {text}");
    press_word(&mut a, "Rename…");
    a.draw();
    for _ in 0..was.chars().count() {
        a.key(Key::Backspace, false);
    }
    a.typed("Logs");
    a.key(Key::Enter, false);
    settle(&mut core, &mut [&mut a, &mut b]);
    assert_eq!(b.state.replica.shell.programs[at].label, "Logs");

    // The pane is cut in this window alone, and then it can go to another split.
    menu(&mut core, &mut a);
    press_word(&mut a, "Split Right");
    settle(&mut core, &mut [&mut a, &mut b]);
    menu(&mut core, &mut a);
    assert!(a.grid.text().contains("Move to Split"), "{}", a.grid.text());
    a.key(Key::Esc, false);
    b.draw();
    menu(&mut core, &mut b);
    assert!(!b.grid.text().contains("Move to Split"));
    press_word(&mut b, "Stop…");
    settle_until(&mut core, &mut [&mut a, &mut b], |c| {
        c[1].grid.text().contains("What it hasn't saved is lost")
    });
}

#[test]
fn the_comments_tab_has_its_menu_in_a_state_window() {
    let (_dir, mut core) = core_with(&[("a.txt", "one\n")]);
    let mut a = StateClient::attach(&mut core, (140, 40));
    settle(&mut core, &mut [&mut a]);
    a.key(Key::Char('p'), true);
    a.typed(">Comments: Show Comments");
    a.key(Key::Enter, false);
    settle(&mut core, &mut [&mut a]);
    // With nothing written there's nothing to copy, and the rows can't be picked.
    right_click(&mut core, &mut a, Hit::Comments, "Copy Review as Markdown");
    press_word(&mut a, "Copy Review as Markdown");
    settle(&mut core, &mut [&mut a]);
    assert!(a.copied.is_empty(), "{:?}", a.copied);
    a.key(Key::Esc, false);

    (core.app_mut().threads_for_test()).push(super::state_comments_tests::thread(
        1,
        1,
        "one",
        "Say which one.",
    ));
    settle_until(&mut core, &mut [&mut a], |c| {
        let shown = c[0].state.replica.comments.as_ref();
        shown.is_some_and(|shown| shown.threads.len() == 1)
    });
    right_click(&mut core, &mut a, Hit::Comments, "Copy Review as Markdown");
    press_word(&mut a, "Copy Review as Markdown");
    settle(&mut core, &mut [&mut a]);
    let copied = a.copied.last().cloned().unwrap_or_default();
    assert!(copied.contains("Say which one."), "{copied}");
    right_click(&mut core, &mut a, Hit::Comments, "Save Review as Markdown…");
    press_word(&mut a, "Save Review as Markdown…");
    settle(&mut core, &mut [&mut a]);
    a.draw();
    assert!(a.grid.text().contains("review.md"), "{}", a.grid.text());
}

#[test]
fn a_middle_click_closes_a_files_tab_in_a_state_window() {
    let (dir, mut core) = core_with(&[("a.txt", "one\n"), ("b.txt", "two\n")]);
    let root = dunce::canonicalize(dir.path()).unwrap();
    for name in ["a.txt", "b.txt"] {
        core.app_mut().open(&root.join(name)).unwrap();
    }
    let mut a = StateClient::attach(&mut core, (140, 40));
    settle(&mut core, &mut [&mut a]);
    // One behind another, which stays in front.
    a.press_tab("b.txt");
    let behind = tab(&a, "a.txt");
    press(&mut a, Hit::Tab(behind), MouseKind::Middle);
    settle(&mut core, &mut [&mut a]);
    a.draw();
    assert_eq!(paths(&a), ["b.txt"]);
    assert_eq!(a.label_of_active().as_deref(), Some("b.txt"));
}
