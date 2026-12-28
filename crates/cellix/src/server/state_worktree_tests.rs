//! Drive the real branch form and a disposable checkout, with a second
//! window that must not receive the new workspace or any of the draft.
use super::state_harness::*;
use super::state_review_tests::git;
use super::*;
use cellix_wire::{Input, Mods, WorkspaceAsk};

pub(super) fn project() -> (tempfile::TempDir, Core) {
    let dir = tempfile::tempdir().unwrap();
    let root = dunce::canonicalize(dir.path()).unwrap().join("queue");
    std::fs::create_dir(&root).unwrap();
    git(&root, &["init", "-q"]);
    git(&root, &["config", "user.email", "t@example.com"]);
    git(&root, &["config", "user.name", "Tester"]);
    std::fs::write(root.join("queue.txt"), "saved\n").unwrap();
    git(&root, &["add", "."]);
    git(&root, &["commit", "-qm", "base"]);
    let mut app = App::new(root, (120, 40));
    app.review_test_agents(&[]);
    (dir, Core::new(app, None))
}

fn ask(client: &mut StateClient) {
    client.input(Input::Key {
        key: Key::Char('p'),
        mods: Mods {
            ctrl: true,
            shift: true,
            ..Default::default()
        },
        repeat: false,
    });
    client.typed("Git: New Worktree");
    client.key(Key::Enter, false);
}

fn requests(client: &StateClient) -> Vec<&WorkspaceAsk> {
    client
        .said
        .iter()
        .filter_map(|m| {
            if let ServerMsg::Workspace(ask) = m {
                Some(ask)
            } else {
                None
            }
        })
        .collect()
}

#[test]
fn the_state_worktree_opens_once_in_the_window_that_chose_its_agent() {
    let (dir, mut core) = project();
    let mut a = StateClient::attach(&mut core, (150, 40));
    let mut b = StateClient::attach(&mut core, (150, 40));
    settle(&mut core, &mut [&mut a, &mut b]);
    ask(&mut a);
    // Input ahead of the reply must never reach the open file or start the worktree.
    let out = a.state.window.paste(
        &mut a.state.replica,
        "fix/pop\r\ndon't run",
        &cellix_render::CellMeasure,
    );
    a.out(out);
    a.key(Key::Enter, false);
    settle(&mut core, &mut [&mut a, &mut b]);
    let shown = text_of(&a.grid);
    assert!(
        shown.contains("fix-pop") && shown.contains("Gemini CLI") && !shown.contains("don't run"),
        "{shown}"
    );
    assert!(!text_of(&b.grid).contains("fix/pop"));
    let folder = dunce::canonicalize(dir.path())
        .unwrap()
        .join("queue.worktrees/fix-pop");
    assert!(!folder.exists());
    press_word(&mut a, "Gemini CLI");
    press_word(&mut a, "Create");
    a.key(Key::Enter, false);
    ask(&mut b);
    settle(&mut core, &mut [&mut a, &mut b]);
    assert!(folder.join("queue.txt").is_file(), "{}", a.grid.text());
    assert_eq!(
        cellix_review::current_branch(&folder).as_deref(),
        Some("fix/pop")
    );
    assert_eq!(
        requests(&a),
        vec![&WorkspaceAsk::OpenAndStart(
            folder.display().to_string(),
            "gemini".into()
        )]
    );
    assert!(requests(&b).is_empty());
    assert!(text_of(&b.grid).contains("Branch name"));
    assert!(!text_of(&a.grid).contains("New Worktree"));
}

#[test]
fn a_state_worktree_rechecks_the_agent_and_keeps_the_branch_for_another_choice() {
    let (dir, mut core) = project();
    let mut a = StateClient::attach(&mut core, (120, 40));
    settle(&mut core, &mut [&mut a]);
    ask(&mut a);
    settle(&mut core, &mut [&mut a]);
    a.key(Key::Enter, false);
    settle(&mut core, &mut [&mut a]);
    assert!(
        text_of(&a.grid).contains("Name the branch"),
        "{}",
        a.grid.text()
    );
    a.typed("my-fix");
    core.app_mut().review_test_agents(&["codex"]);
    a.key(Key::Enter, false);
    settle(&mut core, &mut [&mut a]);
    let shown = text_of(&a.grid);
    assert!(
        shown.contains("no longer available") && shown.contains("my-fix"),
        "{shown}"
    );
    let folder = dunce::canonicalize(dir.path())
        .unwrap()
        .join("queue.worktrees/my-fix");
    assert!(!folder.exists());
    assert!(requests(&a).is_empty());
    press_word(&mut a, "Nothing");
    a.key(Key::Enter, false);
    settle(&mut core, &mut [&mut a]);
    assert!(folder.join("queue.txt").is_file(), "{}", a.grid.text());
    assert_eq!(
        requests(&a),
        vec![&WorkspaceAsk::Open(folder.display().to_string())]
    );
}

#[test]
fn a_moved_checkout_refuses_a_state_worktree_and_old_peers_cannot_offer_one() {
    let (dir, mut core) = project();
    let mut a = StateClient::attach(&mut core, (120, 40));
    let before = cellix_wire::state::WORKTREE_SINCE - 1;
    let mut b = StateClient::attach_at(&mut core, (120, 40), before);
    settle(&mut core, &mut [&mut a, &mut b]);
    b.state.replica.minor = before;
    ask(&mut a);
    ask(&mut b);
    settle(&mut core, &mut [&mut a, &mut b]);
    assert!(!text_of(&b.grid).contains("Branch name"));
    a.typed("new-branch");
    git(
        &dir.path().join("queue"),
        &["commit", "--allow-empty", "-qm", "moved"],
    );
    a.key(Key::Enter, false);
    settle(&mut core, &mut [&mut a, &mut b]);
    assert!(
        text_of(&a.grid).contains("checkout changed"),
        "{}",
        a.grid.text()
    );
    assert!(!dir.path().join("queue.worktrees/new-branch").exists());
    assert!(requests(&a).is_empty());
    a.key(Key::Esc, false);
    settle(&mut core, &mut [&mut a, &mut b]);
    assert!(!text_of(&a.grid).contains("new-branch"));
}

#[test]
fn reconnecting_keeps_the_branch_name_without_repeating_worktree_creation() {
    let (dir, mut core) = project();
    let mut first = StateClient::attach(&mut core, (120, 40));
    settle(&mut core, &mut [&mut first]);
    ask(&mut first);
    settle(&mut core, &mut [&mut first]);
    first.typed("keep-this");
    first.key(Key::Enter, false);
    let kept = first.state.kept();
    let mut back = StateClient::attach(&mut core, (120, 40));
    back.state = cellix_components::state::Client::resuming((120, 40), kept);
    settle(&mut core, &mut [&mut first, &mut back]);
    assert!(
        text_of(&back.grid).contains("Connection lost"),
        "{}",
        back.grid.text()
    );
    back.key(Key::Enter, false);
    back.key(Key::Char('a'), true);
    back.key(Key::Char('c'), true);
    settle(&mut core, &mut [&mut first, &mut back]);
    assert_eq!(back.copied.last().map(String::as_str), Some("keep-this"));
    assert_eq!(requests(&first).len(), 1);
    assert!(requests(&back).is_empty());
    assert!(
        dir.path()
            .join("queue.worktrees/keep-this/queue.txt")
            .is_file()
    );
    assert!(text_of(&back.grid).contains("Connection lost"));
}

#[test]
fn a_narrow_worktree_lets_the_mouse_choose_any_agent_or_nothing() {
    let (dir, mut core) = project();
    let mut a = StateClient::attach(&mut core, (40, 28));
    settle(&mut core, &mut [&mut a]);
    ask(&mut a);
    settle(&mut core, &mut [&mut a]);
    for (arrow, expected) in [
        ("›", "Gemini CLI"),
        ("›", "Nothing"),
        ("›", "Codex"),
        ("‹", "Nothing"),
    ] {
        press_word(&mut a, arrow);
        settle(&mut core, &mut [&mut a]);
        let text = text_of(&a.grid);
        assert!(
            text.lines()
                .any(|line| line.contains('›') && line.contains(expected)),
            "{expected}: {text}"
        );
    }
    a.typed("narrow");
    a.key(Key::Enter, false);
    settle(&mut core, &mut [&mut a]);
    let folder = dunce::canonicalize(dir.path())
        .unwrap()
        .join("queue.worktrees/narrow");
    assert_eq!(
        requests(&a),
        vec![&WorkspaceAsk::Open(folder.display().to_string())]
    );
}
