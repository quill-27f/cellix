//! Switching branches in a state window (#516).
use super::state_harness::*;
use super::*;

fn left(x: f32, y: f32) -> Input {
    Input::Mouse {
        kind: MouseKind::Left,
        x,
        y,
        steps: 1,
        mods: Default::default(),
    }
}

fn press_at(a: &mut StateClient, x: f32, y: f32) {
    a.input(left(x, y));
}

/// What's over the foot, right of the sidebar.
fn beside(grid: &Grid) -> Vec<String> {
    let rows = grid.text();
    let rows = rows.lines().map(|row| row.chars().skip(40).collect());
    rows.take(usize::from(grid.height()) - 1).collect()
}

/// The branch at the foot and over the files opens the list frames have,
/// and a pick moves to it.
#[test]
fn a_state_window_switches_branches_from_the_list_frames_have() {
    let (dir, mut core) = on_branches();
    let mut state = StateClient::attach(&mut core, (150, 44));
    settle(&mut core, &mut [&mut state]);
    state.state.window.foot.framed = true;
    state.draw();
    let mut frame = FrameClient::attach(&mut core, (150, 44));
    frame.settle(&mut core);
    let foot = state.grid.row_text(43);
    let at = foot.find("main").expect("the branch at the foot");
    let column = foot[..at].chars().count() as f32;
    press_at(&mut state, column + 1.5, 43.5);
    settle(&mut core, &mut [&mut state]);
    state.draw();
    frame.send(&mut core, left(column + 1.5, 43.5));
    assert!(state.grid.text().contains("New branch…"));
    assert_eq!(beside(&state.grid), beside(frame.mirror.grid()));
    state.key(Key::Esc, false);
    settle(&mut core, &mut [&mut state]);
    state.draw();
    // The Explorer's heading holds it too. Source Control's has no room for it on cells.
    let row = (0..40).find(|y| state.grid.row_text(*y).contains("main"));
    let row = row.unwrap_or_else(|| panic!("no branch over it:\n{}", state.grid.text()));
    let heading = state.grid.row_text(row);
    let column = heading[..heading.find("main").unwrap()].chars().count() as f32;
    press_at(&mut state, column + 1.5, f32::from(row) + 0.5);
    settle(&mut core, &mut [&mut state]);
    state.draw();
    assert!(state.grid.text().contains("New branch…"));
    state.typed("feat");
    state.key(Key::Enter, false);
    settle(&mut core, &mut [&mut state]);
    state.draw();
    assert_eq!(core.app().state_shell().branch.as_deref(), Some("feature"));
    let foot = state.grid.row_text(43);
    assert!(foot.contains("On feature"), "{foot}");
    drop(dir);
}

/// A new branch is named at a prompt, and what git refuses is said in a dialog.
#[test]
fn a_state_window_makes_a_branch_and_says_why_one_was_refused() {
    let (dir, mut core) = on_branches();
    let mut a = StateClient::attach(&mut core, (150, 44));
    settle(&mut core, &mut [&mut a]);
    let make = |core: &mut Core, a: &mut StateClient, name: &str| {
        let out = (a.state.window)
            .command(
                &mut a.state.replica,
                cellix_input::Command::SwitchBranch,
                &cellix_render::CellMeasure,
            )
            .expect("the list of branches");
        a.out(out);
        settle(core, &mut [a]);
        a.typed("New");
        a.key(Key::Enter, false);
        a.typed(name);
        a.key(Key::Enter, false);
        settle(core, &mut [a]);
        a.draw();
    };
    make(&mut core, &mut a, "topic");
    assert_eq!(core.app().state_shell().branch.as_deref(), Some("topic"));
    make(&mut core, &mut a, "feature");
    let text = a.grid.text();
    assert!(text.contains("Couldn't switch to feature"), "{text}");
    assert_eq!(core.app().state_shell().branch.as_deref(), Some("topic"));
    // A branch gone since it was listed moves nothing.
    a.key(Key::Enter, false);
    settle(&mut core, &mut [&mut a]);
    let gone = cellix_wire::branches::Press::Switch("--detach".into());
    let gone = cellix_wire::state::Action::Branches(gone);
    let shell = cellix_wire::state::SHELL;
    let out = a.state.window.act_on(&a.state.replica, shell, gone);
    a.out(out);
    settle(&mut core, &mut [&mut a]);
    assert_eq!(core.app().state_shell().branch.as_deref(), Some("topic"));
    drop(dir);
}

/// A repository on `main`, with `feature` beside it.
fn on_branches() -> (tempfile::TempDir, Core) {
    use super::state_review_tests::git;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    std::fs::write(root.join("notes.txt"), "one\n").unwrap();
    git(&root, &["init", "-q", "-b", "main"]);
    git(&root, &["add", "."]);
    git(
        &root,
        &[
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@t",
            "commit",
            "-qm",
            "one",
        ],
    );
    git(&root, &["branch", "feature"]);
    let mut app = crate::app::App::new(root.clone(), (100, 30));
    app.open(&root.join("notes.txt")).unwrap();
    app.handle(cellix_input::Event::Tick);
    (dir, Core::new(app, None))
}

/// Notifications and Workspaces open over the workspaces from the palette, as Machine does.
#[test]
fn a_state_window_opens_notifications_and_workspaces_from_the_palette() {
    use cellix_wire::{AboveTab, WorkspaceAsk};
    let (_dir, mut core) = two_files();
    let mut a = StateClient::attach(&mut core, (150, 44));
    settle(&mut core, &mut [&mut a]);
    a.state.window.foot.framed = true;
    for (words, tab) in [
        ("Show Notifications", AboveTab::Notifications),
        ("Show Workspaces", AboveTab::Workspaces),
    ] {
        a.said.clear();
        a.key(Key::Char('p'), true);
        a.typed(&format!(">{words}"));
        a.key(Key::Enter, false);
        settle(&mut core, &mut [&mut a]);
        let asked = a.said.iter().find_map(|m| match m {
            ServerMsg::Workspace(WorkspaceAsk::Above(tab)) => Some(*tab),
            _ => None,
        });
        assert_eq!(asked, Some(tab), "{words}");
    }
}

/// Next and Previous Workspace are the client's to do, so they're asked of it, and only where
/// it has another to go to.
#[test]
fn a_state_window_moves_between_its_clients_workspaces() {
    use cellix_wire::WorkspaceAsk;
    let (_dir, mut core) = two_files();
    let mut a = StateClient::attach(&mut core, (150, 44));
    settle(&mut core, &mut [&mut a]);
    a.state.window.foot.framed = true;
    for (open, words, wants) in [
        (1, "Next Workspace", None),
        (2, "Next Workspace", Some(WorkspaceAsk::Next)),
        (2, "Previous Workspace", Some(WorkspaceAsk::Previous)),
    ] {
        a.send(&ClientMsg::Chrome(cellix_wire::Chrome {
            workspaces: open,
            front: true,
            ..Default::default()
        }));
        settle(&mut core, &mut [&mut a]);
        a.said.clear();
        a.key(Key::Char('p'), true);
        a.typed(&format!(">{words}"));
        a.key(Key::Enter, false);
        settle(&mut core, &mut [&mut a]);
        let asked = a.said.iter().find_map(|m| match m {
            ServerMsg::Workspace(ask) => Some(ask.clone()),
            _ => None,
        });
        assert_eq!(asked, wants, "{words} with {open}");
        let only = a.state.window.said.as_deref() == Some("This is the only workspace open");
        assert!(only || open > 1, "{:?}", a.state.window.said);
    }
}
