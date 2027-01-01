//! The Timeline under a state window's Explorer.
use super::state_harness::*;
use super::state_review_tests::git;
use super::*;
use cellix_wire::Key;
use std::path::Path;

fn commit(root: &Path, file: &str, text: &str, message: &str) {
    std::fs::write(root.join(file), text).unwrap();
    git(root, &["add", "."]);
    git(root, &["commit", "-qm", message]);
}

#[test]
fn a_state_window_has_the_open_files_timeline_and_opens_a_commit_of_it() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    git(&root, &["init", "-q", "-b", "main"]);
    git(&root, &["config", "user.name", "Tester"]);
    git(&root, &["config", "user.email", "t@t"]);
    for n in 1..=8 {
        commit(
            &root,
            "queue.rs",
            &format!("step({n});\n"),
            &format!("Queue step {n}"),
        );
    }
    commit(&root, "other.rs", "other();\n", "Only the other");
    let mut app = App::new(root.clone(), (140, 40));
    app.open(&root.join("other.rs")).unwrap();
    app.open(&root.join("queue.rs")).unwrap();
    let mut core = Core::new(app, None);
    let mut a = StateClient::attach(&mut core, (140, 40));
    let mut b = StateClient::attach(&mut core, (140, 40));
    settle(&mut core, &mut [&mut a, &mut b]);
    a.press_tab("queue.rs");
    b.press_tab("other.rs");
    settle_until(&mut core, &mut [&mut a, &mut b], |c| {
        c[0].grid.text().contains("Show all 8") && c[1].grid.text().contains("Only the other")
    });
    // Each window has its own file's: the newest six, and how many more there are.
    let text = a.grid.text();
    assert!(text.contains("TIMELINE · queue.rs"), "{text}");
    assert!(text.contains("Queue step 8") && text.contains("Queue step 3"));
    assert!(!text.contains("Queue step 2"), "{text}");
    let text = b.grid.text();
    assert!(text.contains("TIMELINE · other.rs") && !text.contains("Queue step"));

    // A commit opens what it did to the file, in this window alone.
    press_word(&mut a, "Queue step 5");
    settle_until(&mut core, &mut [&mut a, &mut b], |c| {
        let text = c[0].grid.text();
        text.contains("step(5)") && text.contains("step(4)")
    });
    assert!(!b.grid.text().contains("step(5)"));
    a.key(Key::Esc, false);
    settle(&mut core, &mut [&mut a, &mut b]);
    a.draw();

    // The rest are in the file's whole history.
    press_word(&mut a, "Show all 8");
    settle_until(&mut core, &mut [&mut a, &mut b], |c| {
        c[0].grid.text().contains("Queue step 1")
    });
    a.key(Key::Esc, false);
    a.draw();
    // Folded, it's its heading alone, and the tree has the room.
    press_word(&mut a, "TIMELINE");
    a.draw();
    let text = a.grid.text();
    assert!(
        text.contains("TIMELINE · queue.rs") && !text.contains("Queue step"),
        "{text}"
    );
}
