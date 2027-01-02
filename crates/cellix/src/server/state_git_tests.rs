//! Stashes, a file's history, comparing it and stepping through conflicts in a state window.
use super::Core;
use super::state_harness::*;
use super::state_review_tests::git;
use cellix_input::Command;
use cellix_wire::Key;
use std::path::Path;

fn commit(root: &Path, text: &str, message: &str) {
    std::fs::write(root.join("queue.rs"), text).unwrap();
    git(root, &["add", "."]);
    let who = ["-c", "user.name=Tester", "-c", "user.email=t@t"];
    git(root, &[&who[..], &["commit", "-qm", message]].concat());
}

fn repo() -> (tempfile::TempDir, std::path::PathBuf, Core) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    git(&root, &["init", "-q", "-b", "main"]);
    git(&root, &["config", "user.name", "Tester"]);
    git(&root, &["config", "user.email", "t@t"]);
    commit(&root, "old();\n", "Start the queue");
    git(&root, &["branch", "earlier"]);
    commit(&root, "newer();\n", "Newer");
    let mut app = crate::app::App::new(root.clone(), (140, 40));
    app.open(&root.join("queue.rs")).unwrap();
    app.handle(cellix_input::Event::Tick);
    (dir, root, Core::new(app, None))
}

fn run(core: &mut Core, a: &mut StateClient, command: Command) {
    let state = &mut a.state;
    let out = (state.window).command(&mut state.replica, command, &cellix_render::CellMeasure);
    a.out(out.expect("a way to run it"));
    settle(core, &mut [a]);
    a.draw();
}

fn pick(core: &mut Core, a: &mut StateClient, typed: &str) {
    a.typed(typed);
    a.key(Key::Enter, false);
    settle(core, &mut [a]);
    a.draw();
}

fn on_disk(root: &Path) -> String {
    std::fs::read_to_string(root.join("queue.rs")).unwrap()
}

#[test]
fn a_state_window_stashes_and_applies_pops_and_drops_one_by_name() {
    let (_dir, root, mut core) = repo();
    let mut a = StateClient::attach(&mut core, (140, 40));
    settle(&mut core, &mut [&mut a]);
    run(&mut core, &mut a, Command::DropStash);
    assert!(a.grid.text().contains("There are no stashes"));
    for name in ["First try", "Second try"] {
        std::fs::write(root.join("queue.rs"), format!("// {name}\n")).unwrap();
        run(&mut core, &mut a, Command::Stash);
        assert!(a.grid.text().contains("Stash message (optional)"));
        pick(&mut core, &mut a, name);
        assert!(
            a.grid.text().contains("Changes stashed"),
            "{}",
            a.grid.text()
        );
        assert_eq!(on_disk(&root), "newer();\n");
    }
    run(&mut core, &mut a, Command::ApplyStash);
    let text = a.grid.text();
    assert!(text.contains("Apply a stash, keeping it"), "{text}");
    assert!(
        text.contains("First try") && text.contains("Second try"),
        "{text}"
    );
    pick(&mut core, &mut a, "First");
    assert_eq!(on_disk(&root), "// First try\n");
    assert_eq!(cellix_review::stashes(&root).len(), 2);
    git(&root, &["checkout", "-q", "--", "."]);
    run(&mut core, &mut a, Command::PickStashToPop);
    pick(&mut core, &mut a, "First");
    assert_eq!(on_disk(&root), "// First try\n");
    assert_eq!(cellix_review::stashes(&root).len(), 1);
    // Dropping asks, and Esc keeps it.
    run(&mut core, &mut a, Command::DropStash);
    pick(&mut core, &mut a, "Second");
    assert!(
        a.grid.text().contains("Drop the stash"),
        "{}",
        a.grid.text()
    );
    a.key(Key::Esc, false);
    settle(&mut core, &mut [&mut a]);
    assert_eq!(cellix_review::stashes(&root).len(), 1);
    git(&root, &["checkout", "-q", "--", "."]);
    run(&mut core, &mut a, Command::PopStash);
    assert_eq!(on_disk(&root), "// Second try\n");
    assert!(cellix_review::stashes(&root).is_empty());
}

#[test]
fn a_state_window_opens_a_files_history_and_compares_it_as_it_is() {
    let (_dir, root, mut core) = repo();
    let mut a = StateClient::attach(&mut core, (140, 40));
    let mut b = StateClient::attach(&mut core, (140, 40));
    settle(&mut core, &mut [&mut a, &mut b]);
    run(&mut core, &mut a, Command::FileHistory);
    let text = a.grid.text();
    assert!(text.contains("Commits that changed this file"), "{text}");
    assert!(
        text.contains("Newer") && text.contains("Tester, now"),
        "{text}"
    );
    pick(&mut core, &mut a, "Start");
    assert!(a.grid.text().contains("Review ×"), "{}", a.grid.text());
    settle(&mut core, &mut [&mut b]);
    b.draw();
    // The other has the commit in its Timeline, and no Review of it.
    let text = b.grid.text();
    assert!(!text.contains("Review ×"), "its own window's: {text}");
    run(&mut core, &mut a, Command::CloseTab);
    // What's typed and not saved counts, and so does what this window copied.
    a.key(Key::Char('a'), true);
    a.typed("typed");
    settle(&mut core, &mut [&mut a]);
    run(&mut core, &mut a, Command::CompareWith);
    let text = a.grid.text();
    assert!(text.contains("earlier") && text.contains("Newer"), "{text}");
    pick(&mut core, &mut a, "earlier");
    let text = a.grid.text();
    assert!(text.contains("earlier \u{2194} working copy"), "{text}");
    assert!(text.contains("old();") && text.contains("typed"), "{text}");
    assert!(text.contains("That's every difference."), "{text}");
    assert!(text.contains("Reviewing 1 file"), "{text}");
    run(&mut core, &mut a, Command::CloseTab);
    a.key(Key::Char('a'), true);
    a.key(Key::Char('c'), true);
    a.typed("else");
    settle(&mut core, &mut [&mut a]);
    run(&mut core, &mut a, Command::CompareWith);
    pick(&mut core, &mut a, "Clipboard");
    let text = a.grid.text();
    assert!(text.contains("Clipboard \u{2194} working copy"), "{text}");
    assert!(text.contains("typed") && text.contains("else"), "{text}");
    assert_eq!(on_disk(&root), "newer();\n");
}

#[test]
fn a_state_window_steps_through_a_files_conflicts_and_round_its_ends() {
    let (_dir, root, mut core) = repo();
    let one = "<<<<<<< HEAD\nmine\n=======\ntheirs\n>>>>>>> side\n";
    std::fs::write(
        root.join("clash.rs"),
        format!("top\n{one}between\n{one}end\n"),
    )
    .unwrap();
    core.app_mut().open(&root.join("clash.rs")).unwrap();
    let mut a = StateClient::attach(&mut core, (140, 40));
    settle(&mut core, &mut [&mut a]);
    for (command, line, says) in [
        (Command::NextConflict, 1, "Conflict 1 of 2"),
        (Command::NextConflict, 7, "Conflict 2 of 2"),
        (Command::NextConflict, 1, "Conflict 1 of 2"),
        (Command::PreviousConflict, 7, "Conflict 2 of 2"),
        (Command::PreviousConflict, 1, "Conflict 1 of 2"),
    ] {
        run(&mut core, &mut a, command);
        assert_eq!(a.state.window.panes[0].view().caret, (line, 0), "{says}");
        assert!(a.grid.text().contains(says), "{}", a.grid.text());
    }
    run(&mut core, &mut a, Command::CompareConflict);
    let text = a.grid.text();
    assert!(text.contains("HEAD \u{2194} side"), "{text}");
    run(&mut core, &mut a, Command::CloseTab);
    a.press_tab("queue.rs");
    settle(&mut core, &mut [&mut a]);
    run(&mut core, &mut a, Command::NextConflict);
    assert!(a.grid.text().contains("No conflicts in this file"));
}

#[test]
fn an_older_server_is_offered_none_of_gits_lists() {
    let (_dir, _root, mut core) = repo();
    let mut a = StateClient::attach(&mut core, (140, 40));
    settle(&mut core, &mut [&mut a]);
    a.state.replica.minor = cellix_wire::git::SINCE - 1;
    run(&mut core, &mut a, Command::CommandPalette);
    a.typed("Drop Stash");
    a.draw();
    assert!(!a.grid.text().contains("Git: Drop Stash"));
}

#[test]
fn a_conflicted_file_pressed_in_source_control_opens_at_its_first_conflict() {
    let (_dir, root, _) = repo();
    git(&root, &["checkout", "-qb", "side", "earlier"]);
    commit(&root, "top();\ntheirs();\n", "Theirs");
    git(&root, &["checkout", "-q", "main"]);
    commit(&root, "top();\nmine();\n", "Mine");
    let merge = std::process::Command::new("git")
        .args(["merge", "-q", "side"])
        .current_dir(&root)
        .output()
        .unwrap();
    assert!(!merge.status.success(), "a real conflict");
    let text = on_disk(&root);
    let start = text.lines().position(|l| l.starts_with("<<<<<<<")).unwrap() as u32;
    std::fs::write(root.join("other.txt"), "words\n").unwrap();
    let mut app = crate::app::App::new(root.clone(), (140, 40));
    app.open(&root.join("other.txt")).unwrap();
    let mut core = Core::new(app, None);
    let mut a = StateClient::attach(&mut core, (140, 40));
    settle(&mut core, &mut [&mut a]);
    run(&mut core, &mut a, Command::ShowSourceControl);
    settle_until(&mut core, &mut [&mut a], |c| {
        c[0].grid.text().contains("queue.rs")
    });
    press_word(&mut a, "queue.rs");
    settle_until(&mut core, &mut [&mut a], |c| {
        c[0].label_of_active().as_deref() == Some("queue.rs")
    });
    settle(&mut core, &mut [&mut a]);
    assert_eq!(a.state.window.panes[0].view().caret, (start, 0), "{text}");
}

/// Settling a conflict says how many the file has left, and after the last what to do next, as
/// on frames.
#[test]
fn settling_a_conflict_in_a_state_window_says_what_is_left() {
    let (_dir, root, mut core) = repo();
    let one = "<<<<<<< HEAD\nmine\n=======\ntheirs\n>>>>>>> side\n";
    std::fs::write(
        root.join("clash.rs"),
        format!("top\n{one}between\n{one}end\n"),
    )
    .unwrap();
    core.app_mut().open(&root.join("clash.rs")).unwrap();
    let mut a = StateClient::attach(&mut core, (140, 40));
    settle(&mut core, &mut [&mut a]);
    run(&mut core, &mut a, Command::NextConflict);
    run(&mut core, &mut a, Command::AcceptCurrent);
    let text = a.grid.text();
    assert!(text.contains("1 conflict left in this file"), "{text}");
    run(&mut core, &mut a, Command::NextConflict);
    run(&mut core, &mut a, Command::AcceptBoth);
    let text = a.grid.text();
    assert!(
        text.contains("No conflicts left. Save, then Mark Resolved"),
        "{text}"
    );
    for line in ["mine", "theirs", "between"] {
        assert!(text.contains(line), "{text}");
    }
    assert!(!text.contains("<<<<<<<"), "{text}");
}
