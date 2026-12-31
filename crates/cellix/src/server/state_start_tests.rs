//! The page of a state window with nothing open: what it shows, and what its rows do (#507).
use super::state_harness::*;
use super::*;

fn press(core: &mut Core, a: &mut StateClient, words: &str) {
    press_word(a, words);
    settle(core, &mut [a]);
    a.draw();
}

/// Everything over the status row, right of the views' own columns (#514).
fn above(grid: &Grid) -> Vec<String> {
    let rows = grid.text();
    let row = |row: &str| {
        row.chars()
            .skip(4)
            .collect::<String>()
            .trim_end()
            .to_string()
    };
    let rows: Vec<String> = rows.lines().map(row).collect();
    rows[..usize::from(grid.height()) - 1].to_vec()
}

/// Its rows stand where the frame's do, beside Start and under it, with a folder opened lately
/// and an agent to start.
#[test]
fn the_start_page_is_the_same_on_both_routes() {
    let beside = tempfile::tempdir().unwrap();
    let queue = beside.path().join("queue");
    std::fs::create_dir(&queue).unwrap();
    for size in [(150u16, 44u16), (100, 40), (84, 30), (150, 18)] {
        let (_dir, mut core) = core_with(&[]);
        core.app_mut().pretend_start(&[&queue], &["claude"]);
        let mut state = StateClient::attach(&mut core, size);
        settle(&mut core, &mut [&mut state]);
        state.state.window.foot.framed = true;
        state.draw();
        let mut frame = FrameClient::attach(&mut core, size);
        frame.settle(&mut core);
        assert_eq!(above(&state.grid), above(frame.mirror.grid()), "{size:?}");
        // The foot's hints, as a frame has them with no other window open.
        let foot = state.grid.row_text(size.1 - 1);
        let hints = "Ctrl+P open  Ctrl+G review  Ctrl+Q quit";
        assert!(foot.contains(hints), "{size:?} {foot}");
        let shown = state.grid.text().contains("Open Folder…");
        assert_eq!(shown, size.1 >= 21, "{size:?}\n{}", state.grid.text());
    }
}

/// Open Folder… lists the folders of the workspace's machine, goes into one with Tab, makes
/// one that isn't there with what's ticked, and asks the client to open it. The finder is
/// drawn as on frames.
#[test]
fn open_folder_walks_in_and_makes_a_folder_in_a_state_window() {
    let (_dir, mut core) = core_with(&[]);
    let beside = tempfile::tempdir().unwrap();
    let over = beside.path().canonicalize().unwrap();
    std::fs::create_dir_all(over.join("queue/inner")).unwrap();
    let size = (150u16, 44u16);
    let mut a = StateClient::attach(&mut core, size);
    settle(&mut core, &mut [&mut a]);
    a.state.window.foot.framed = true;
    a.draw();
    let mut frame = FrameClient::attach(&mut core, size);
    frame.settle(&mut core);
    let row = (0..size.1).find(|y| a.grid.row_text(*y).contains("Open Folder…"));
    let x = a.grid.row_text(row.unwrap()).find("Open Folder…").unwrap() as f32;
    for kind in [MouseKind::Left, MouseKind::Up] {
        frame.send(
            &mut core,
            Input::Mouse {
                kind,
                x,
                y: f32::from(row.unwrap()) + 0.5,
                steps: 1,
                mods: Default::default(),
            },
        );
    }
    press(&mut core, &mut a, "Open Folder…");
    assert!(
        a.grid.text().contains("Folder or path to open"),
        "{}",
        a.grid.text()
    );
    let same = |core: &mut Core, a: &mut StateClient, frame: &mut FrameClient, what: &str| {
        settle(core, &mut [a]);
        a.draw();
        frame.settle(core);
        assert_eq!(above(&a.grid), above(frame.mirror.grid()), "{what}");
    };
    let typed = format!("{}/qu", over.display());
    a.typed(&typed);
    frame.typed(&mut core, &typed);
    same(&mut core, &mut a, &mut frame, "a path");
    a.key(Key::Tab, false);
    frame.key(&mut core, Key::Tab, false);
    same(&mut core, &mut a, &mut frame, "Tab goes into it");
    assert!(a.grid.text().contains("inner"), "{}", a.grid.text());
    a.typed("made");
    frame.typed(&mut core, "made");
    same(&mut core, &mut a, &mut frame, "one that isn't there");
    assert!(a.grid.text().contains("Create folder"), "{}", a.grid.text());
    // Its choices, ticked in place: Enter on Start a git repository keeps the finder open.
    for client in 0..2 {
        for key in [Key::Down, Key::Enter] {
            match client {
                0 => {
                    a.key(key, false);
                    settle(&mut core, &mut [&mut a]);
                }
                _ => frame.key(&mut core, key, false),
            }
        }
    }
    same(&mut core, &mut a, &mut frame, "a choice ticked");
    assert!(a.grid.text().contains("☑ Start a git"), "{}", a.grid.text());
    assert!(!over.join("queue/made").exists(), "nothing is made yet");
    a.key(Key::Up, false);
    a.key(Key::Enter, false);
    a.said.clear();
    settle(&mut core, &mut [&mut a]);
    let made = over.join("queue/made");
    assert!(made.join(".git").exists(), "made, with a repository");
    let asked = a.said.iter().find_map(|m| match m {
        ServerMsg::Workspace(cellix_wire::WorkspaceAsk::Open(path)) => Some(path.clone()),
        _ => None,
    });
    assert_eq!(asked, Some(made.display().to_string()));
    a.draw();
    assert!(
        !a.grid.text().contains("Create folder"),
        "the finder is gone"
    );
}

/// Enter pressed before the folders for what's typed came waits for them, and one pressed on
/// nothing says why.
#[test]
fn enter_in_the_folder_finder_opens_what_was_typed_and_not_an_earlier_row() {
    let (_dir, mut core) = core_with(&[]);
    let beside = tempfile::tempdir().unwrap();
    let over = beside.path().canonicalize().unwrap();
    std::fs::create_dir(over.join("first")).unwrap();
    std::fs::create_dir(over.join("second")).unwrap();
    let mut a = StateClient::attach(&mut core, (150, 44));
    settle(&mut core, &mut [&mut a]);
    a.state.window.foot.framed = true;
    a.draw();
    press(&mut core, &mut a, "Open Folder…");
    a.typed(&format!("{}/fir", over.display()));
    settle(&mut core, &mut [&mut a]);
    a.said.clear();
    // What's typed changes, and Enter follows before any answer.
    for _ in 0..3 {
        a.key(Key::Backspace, false);
    }
    a.typed("sec");
    a.key(Key::Enter, false);
    settle(&mut core, &mut [&mut a]);
    let asked = a.said.iter().find_map(|m| match m {
        ServerMsg::Workspace(cellix_wire::WorkspaceAsk::Open(path)) => Some(path.clone()),
        _ => None,
    });
    assert_eq!(asked, Some(over.join("second").display().to_string()));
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

/// The first time something starts beside the file, the foot says how to get back and where
/// typing goes, as on frames, and says it once.
#[test]
fn the_foot_says_the_way_back_from_the_side_pane_once() {
    let (_dir, mut core) = two_files();
    core.app_mut().pretend_start(&[], &["claude"]);
    let mut a = StateClient::attach(&mut core, (150, 44));
    settle(&mut core, &mut [&mut a]);
    let said = |a: &StateClient| {
        let foot = a.grid.row_text(43);
        foot.contains("Ctrl+` back to the file · typing goes to")
    };
    let start = |core: &mut Core, a: &mut StateClient| {
        let out = (a.state.window)
            .command(
                &mut a.state.replica,
                cellix_input::Command::NewTerminal,
                &cellix_render::CellMeasure,
            )
            .expect("a terminal");
        a.out(out);
        settle(core, &mut [a]);
        a.draw();
    };
    start(&mut core, &mut a);
    assert!(said(&a), "{}", a.grid.row_text(43));
    a.typed("x");
    settle(&mut core, &mut [&mut a]);
    start(&mut core, &mut a);
    assert!(!said(&a), "{}", a.grid.row_text(43));
}

/// The first line goes by what stands in this window's side pane.
#[test]
fn the_start_page_says_when_a_terminal_is_beside_it() {
    let (_dir, mut core) = core_with(&[]);
    core.app_mut().pretend_start(&[], &[]);
    let mut a = StateClient::attach(&mut core, (150, 44));
    settle(&mut core, &mut [&mut a]);
    let said = |a: &mut StateClient| {
        a.draw();
        a.grid
            .text()
            .contains("Click a file on the left to open it")
    };
    assert!(!said(&mut a), "{}", a.grid.text());
    let out = (a.state.window)
        .command(
            &mut a.state.replica,
            cellix_input::Command::NewTerminal,
            &cellix_render::CellMeasure,
        )
        .expect("a terminal");
    a.out(out);
    settle(&mut core, &mut [&mut a]);
    assert!(said(&mut a), "{}", a.grid.text());
}
