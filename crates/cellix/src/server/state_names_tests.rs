//! Naming a program's tab and a saved review, a review pass, and going back and forward in a
//! state window.
use super::Core;
use super::state_harness::*;
use cellix_input::Command;
use cellix_wire::Key;

fn run(core: &mut Core, a: &mut StateClient, command: Command) {
    let state = &mut a.state;
    let out = (state.window).command(&mut state.replica, command, &cellix_render::CellMeasure);
    a.out(out.expect("a way to run it"));
    settle(core, &mut [a]);
    a.draw();
}

fn clear(a: &mut StateClient, letters: usize) {
    for _ in 0..letters {
        a.key(Key::Backspace, false);
    }
}

#[test]
fn a_programs_tab_is_named_from_a_state_window_and_given_its_own_name_back() {
    let (_dir, mut core) = core_with(&[("a.txt", "one\n")]);
    let (mut a, mut b) = (
        StateClient::attach(&mut core, (140, 30)),
        StateClient::attach(&mut core, (140, 30)),
    );
    settle(&mut core, &mut [&mut a, &mut b]);
    run(&mut core, &mut a, Command::RenamePaneTab);
    assert!(a.grid.text().contains("Start an agent or a terminal"));
    run(&mut core, &mut a, Command::NewTerminal);
    settle_until(&mut core, &mut [&mut a, &mut b], |c| {
        !c[1].state.replica.shell.programs.is_empty()
    });
    let label = |c: &StateClient| c.state.replica.shell.programs[0].label.clone();
    let own = label(&a);
    run(&mut core, &mut a, Command::RenamePaneTab);
    let text = a.grid.text();
    assert!(text.contains("Rename tab") && text.contains(&own), "{text}");
    clear(&mut a, own.chars().count());
    a.typed("Refunds");
    a.key(Key::Enter, false);
    settle(&mut core, &mut [&mut a, &mut b]);
    assert_eq!((label(&a), label(&b)), ("Refunds".into(), "Refunds".into()));
    run(&mut core, &mut a, Command::RenamePaneTab);
    clear(&mut a, "Refunds".len());
    a.key(Key::Enter, false);
    settle(&mut core, &mut [&mut a, &mut b]);
    assert_eq!(label(&a), own, "nothing typed gives back its own");
}

#[test]
fn a_state_window_saves_the_review_under_a_free_name_and_asks_before_it_replaces_one() {
    let (dir, mut core) = core_with(&[("a.txt", "one\n")]);
    let saved = dir.path().join("review.md");
    let mut a = StateClient::attach(&mut core, (140, 30));
    settle(&mut core, &mut [&mut a]);
    run(&mut core, &mut a, Command::SaveReview);
    assert!(a.grid.text().contains("No comments to save"));
    core.app_mut()
        .threads_for_test()
        .push(super::state_comments_tests::thread(
            1,
            1,
            "one",
            "Say which one.",
        ));
    run(&mut core, &mut a, Command::SaveReview);
    let text = a.grid.text();
    assert!(
        text.contains("Save review as") && text.contains("review.md"),
        "{text}"
    );
    a.key(Key::Enter, false);
    settle(&mut core, &mut [&mut a]);
    a.draw();
    let text = a.grid.text();
    assert!(text.contains("Saved the review to review.md"), "{text}");
    let first = std::fs::read_to_string(&saved).unwrap();
    assert!(first.contains("Say which one."), "{first}");
    core.app_mut().threads_for_test()[0].text = "Say which two.".into();
    run(&mut core, &mut a, Command::SaveReview);
    assert!(a.grid.text().contains("review-2.md"), "{}", a.grid.text());
    clear(&mut a, "-2.md".len());
    a.key(Key::Enter, false);
    settle(&mut core, &mut [&mut a]);
    a.draw();
    assert!(
        a.grid.text().contains("Replace review.md?"),
        "{}",
        a.grid.text()
    );
    a.key(Key::Esc, false);
    settle(&mut core, &mut [&mut a]);
    assert_eq!(std::fs::read_to_string(&saved).unwrap(), first);
    // Nowhere outside the project.
    run(&mut core, &mut a, Command::SaveReview);
    clear(&mut a, "review-2.md".len());
    a.typed("../out.md");
    a.key(Key::Enter, false);
    settle(&mut core, &mut [&mut a]);
    a.draw();
    assert!(a.grid.text().contains("Save the review inside the project"));
    assert!(!dir.path().parent().unwrap().join("out.md").exists());
}

#[test]
fn a_state_window_goes_back_and_forward_through_its_own_jumps() {
    let long: String = (0..60).map(|n| format!("line {n}\n")).collect();
    let (_dir, mut core) = core_with(&[("a.txt", &long), ("b.txt", "zebra other\n")]);
    let mut a = StateClient::attach(&mut core, (140, 30));
    settle(&mut core, &mut [&mut a]);
    a.press_tab("a.txt");
    settle(&mut core, &mut [&mut a]);
    run(&mut core, &mut a, Command::GoBack);
    assert!(a.grid.text().contains("Nowhere to go back to"));
    a.state.window.panes[0].place((40, 3), false);
    run(&mut core, &mut a, Command::QuickOpen);
    a.typed("b.txt");
    settle(&mut core, &mut [&mut a]);
    a.key(Key::Enter, false);
    settle_until(&mut core, &mut [&mut a], |c| {
        c[0].label_of_active().as_deref() == Some("b.txt")
    });
    for _ in 0..2 {
        run(&mut core, &mut a, Command::GoBack);
        assert_eq!(a.label_of_active().as_deref(), Some("a.txt"));
        assert_eq!(a.state.window.panes[0].view().caret, (40, 3));
        run(&mut core, &mut a, Command::GoForward);
        assert_eq!(a.label_of_active().as_deref(), Some("b.txt"));
    }
    run(&mut core, &mut a, Command::GoForward);
    assert!(a.grid.text().contains("Nowhere to go forward to"));
    // A line gone to, and a search result pressed, are jumps as well.
    a.press_tab("a.txt");
    settle(&mut core, &mut [&mut a]);
    a.state.window.panes[0].place((40, 3), false);
    run(&mut core, &mut a, Command::GoToLine);
    a.typed("7");
    a.key(Key::Enter, false);
    settle(&mut core, &mut [&mut a]);
    assert_eq!(a.state.window.panes[0].view().caret, (6, 0));
    run(&mut core, &mut a, Command::GoBack);
    assert_eq!(a.state.window.panes[0].view().caret, (40, 3));
    run(&mut core, &mut a, Command::FindInProject);
    a.typed("other");
    settle_until(&mut core, &mut [&mut a], |c| {
        c[0].draw();
        c[0].grid.text().contains("1 result")
    });
    press_word(&mut a, "zebra");
    settle_until(&mut core, &mut [&mut a], |c| {
        c[0].label_of_active().as_deref() == Some("b.txt")
    });
    run(&mut core, &mut a, Command::GoBack);
    assert_eq!(a.label_of_active().as_deref(), Some("a.txt"));
    assert_eq!(a.state.window.panes[0].view().caret, (40, 3));
}

#[test]
fn a_review_pass_with_nothing_changed_says_so_in_the_state_window_that_asked() {
    use super::state_review_tests::git;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    std::fs::write(root.join("a.txt"), "one\n").unwrap();
    git(&root, &["init", "-q", "-b", "main"]);
    git(&root, &["add", "."]);
    let who = ["-c", "user.name=t", "-c", "user.email=t@t"];
    git(&root, &[&who[..], &["commit", "-qm", "one"]].concat());
    let mut app = crate::app::App::new(root.clone(), (140, 30));
    app.open(&root.join("a.txt")).unwrap();
    app.handle(cellix_input::Event::Tick);
    let mut core = Core::new(app, None);
    let (mut a, mut b) = (
        StateClient::attach(&mut core, (140, 30)),
        StateClient::attach(&mut core, (140, 30)),
    );
    settle(&mut core, &mut [&mut a, &mut b]);
    run(&mut core, &mut a, Command::ReviewPass);
    assert!(
        a.grid.text().contains("Nothing to review"),
        "{}",
        a.grid.text()
    );
    settle(&mut core, &mut [&mut b]);
    b.draw();
    assert!(!b.grid.text().contains("Nothing to review"));
}
