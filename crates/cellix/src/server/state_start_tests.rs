//! The page of a state window with nothing open: what it shows, and what its rows do (#507).
use super::state_harness::*;
use super::*;

fn press(core: &mut Core, a: &mut StateClient, words: &str) {
    press_word(a, words);
    settle(core, &mut [a]);
    a.draw();
}

/// It says what frames' page says, and goes as a file opens.
#[test]
fn a_state_window_with_nothing_open_shows_the_start_page_and_new_document_opens_one() {
    let (_dir, mut core) = core_with(&[]);
    let mut a = StateClient::attach(&mut core, (150, 44));
    settle(&mut core, &mut [&mut a]);
    a.draw();
    let text = a.grid.text();
    for words in [
        "Cellix",
        "Open a file, or start an agent to work beside it.",
        "START",
        "Open a File",
        "New Document",
        "Start an Agent",
        "Open a Terminal",
        "Run Project Command…",
        "Review Changes",
        "Search the Project",
        "All Commands",
        "GET STARTED",
        "Comment on what you select",
        "Set up a harness for the agents",
        "Track this project in Compass",
        "Read the Getting Started guide",
    ] {
        assert!(text.contains(words), "{words}:\n{text}");
    }
    press(&mut core, &mut a, "New Document");
    a.typed("notes.md");
    a.key(Key::Enter, false);
    settle(&mut core, &mut [&mut a]);
    a.draw();
    assert_eq!(a.label_of_active().as_deref(), Some("notes.md"));
    assert!(!a.grid.text().contains("GET STARTED"), "{}", a.grid.text());
}

/// Each row does in this window what it does on frames.
#[test]
fn the_start_pages_rows_work_in_a_state_window() {
    for (row, shown) in [
        ("All Commands", "Command"),
        ("Set up a harness for", "Project setup"),
        ("Read the Getting Started", "Getting Started"),
        ("Search the Project", "Search"),
        ("Open a File", "Open a file"),
    ] {
        let (_dir, mut core) = core_with(&[]);
        let mut a = StateClient::attach(&mut core, (150, 44));
        settle(&mut core, &mut [&mut a]);
        a.draw();
        let before = a.grid.text();
        press(&mut core, &mut a, row);
        let text = a.grid.text();
        assert_ne!(before, text, "{row} did nothing");
        assert!(
            text.to_lowercase().contains(&shown.to_lowercase()),
            "{row}:\n{text}"
        );
    }
}

/// A folder opened lately opens by the row that was shown, never by its place alone.
#[test]
fn a_recent_row_that_moved_since_it_was_shown_opens_nothing_else() {
    use cellix_wire::start_page::Press;
    use cellix_wire::state::{Action, SHELL};
    let (dir, mut core) = core_with(&[]);
    let beside = tempfile::tempdir().unwrap();
    let (one, two) = (beside.path().join("queue"), beside.path().join("other"));
    std::fs::create_dir(&one).unwrap();
    std::fs::create_dir(&two).unwrap();
    core.app_mut().pretend_start(&[&one], &["claude"]);
    let mut a = StateClient::attach(&mut core, (150, 44));
    settle(&mut core, &mut [&mut a]);
    a.draw();
    let text = a.grid.text();
    for words in ["RECENT", "queue", "More…", "Start Claude Code"] {
        assert!(text.contains(words), "{words}:\n{text}");
    }
    let page = a.state.replica.shell.start.clone().expect("the page");
    let entry = page.recent[0].clone();
    core.app_mut().pretend_start(&[&two], &["claude"]);
    let root = dir.path().canonicalize().unwrap();
    let app = core.app_mut();
    let moved = app.state_start_press(Some(&page), Press::Recent(0, entry.clone()));
    assert!(moved.is_err(), "another folder stands there now");
    // An agent by a name that wasn't shown.
    let other = app.state_start_press(Some(&page), Press::Agent(0, "Codex".into()));
    assert!(other.is_err());
    settle(&mut core, &mut [&mut a]);
    a.draw();
    let out = a.state.window.act_on(
        &a.state.replica,
        SHELL,
        Action::StartPage(Press::Recent(1, entry)),
    );
    a.out(out);
    settle(&mut core, &mut [&mut a]);
    assert_eq!(core.root, root, "this workspace stays as it is");
}

/// A window from before 1.107 isn't sent the page.
#[test]
fn an_older_state_window_is_not_sent_the_start_page() {
    let (_dir, mut core) = core_with(&[]);
    let minor = cellix_wire::start_page::SINCE - 1;
    let mut a = StateClient::attach_at(&mut core, (150, 44), minor);
    settle(&mut core, &mut [&mut a]);
    assert!(a.state.replica.shell.start.is_none());
}
