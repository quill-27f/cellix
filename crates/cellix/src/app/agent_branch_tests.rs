//! An agent in a worktree of its own, driven as a person would: the Agents tab's box, the
//! agent started from START on a branch of its own with its tab saying so, its work read in
//! Review under its name, merged back with one press once every file has been read, a
//! conflict said before anything changes, and its worktree thrown away after asking. Real git
//! and a real program in the pane, standing in for the agent.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command as Git;
use std::time::{Duration, Instant};

use cellix_input::{Command, Event, Key, KeyEvent, Mods, MouseEvent, MouseKind};
use cellix_render::Grid;

use super::{App, Overlay};

fn git(root: &Path, args: &[&str]) -> String {
    let done = Git::new("git")
        .arg("-C")
        .arg(root)
        .args(args)
        .output()
        .unwrap();
    assert!(
        done.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&done.stderr)
    );
    String::from_utf8_lossy(&done.stdout).trim().to_string()
}

/// A repository called `shop` on `main`, in a folder of its own so the worktrees made beside
/// it are in the temporary folder too.
fn repository() -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("shop");
    fs::create_dir(&root).unwrap();
    fs::write(root.join("cart.rs"), "fn total() {}\n").unwrap();
    git(&root, &["init", "-q", "-b", "main"]);
    git(&root, &["config", "user.name", "t"]);
    git(&root, &["config", "user.email", "t@example.com"]);
    git(&root, &["add", "-A"]);
    git(&root, &["commit", "-qm", "First"]);
    (dir, dunce::canonicalize(&root).unwrap())
}

/// A stand-in for Codex that runs `work` in the folder it's started in, then waits.
fn stand_in(dir: &Path, work: &str) -> String {
    let fake = dir.join("fake-codex");
    fs::write(&fake, format!("#!/bin/sh\n{work}\nexec sleep 60\n")).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&fake, fs::Permissions::from_mode(0o755)).unwrap();
    }
    fake.display().to_string()
}

fn screen(app: &App) -> Grid {
    let mut grid = Grid::new(app.size().0, app.size().1, app.background());
    app.draw(&mut grid);
    grid
}

fn click(app: &mut App, (x, y): (u16, u16)) {
    for kind in [MouseKind::Left, MouseKind::Up] {
        app.handle(Event::Mouse(MouseEvent {
            kind,
            x,
            y,
            fine_x: f32::from(x),
            fine_y: f32::from(y) + 0.5,
            mods: Mods::default(),
        }));
    }
}

/// Where `words` are on screen, from column `from` on.
fn find(app: &App, words: &str, from: u16) -> Option<(u16, u16)> {
    let grid = screen(app);
    (0..grid.height()).find_map(|y| {
        let row: String = grid.row_text(y).chars().skip(from as usize).collect();
        let at = row.find(words)?;
        Some((from + row[..at].chars().count() as u16, y))
    })
}

/// Presses `words` on screen, from column `from` on.
fn press(app: &mut App, words: &str, from: u16) {
    let at = find(app, words, from).unwrap_or_else(|| panic!("no {words}: {}", screen(app).text()));
    click(app, (at.0 + 1, at.1));
}

fn wait(app: &mut App, what: &str, done: impl Fn(&App) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(30);
    while !done(app) {
        assert!(
            Instant::now() < deadline,
            "never: {what}\n{}",
            screen(app).text()
        );
        app.poll();
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Starts Codex from the Agents tab with the box ticked, and waits for its work to be there.
fn start_codex(app: &mut App, dir: &Path, work: &str, done: &str) -> PathBuf {
    app.agents.pretend_installed(&["codex"]);
    app.stand_in_for_agents(&stand_in(dir, work));
    if app.dock_area().is_none() || !app.dock.listing() {
        app.run(Command::ListAgents);
    }
    let pane = app.dock_area().expect("the pane is open").x;
    if app.agents.own_worktree != Some(true) {
        press(app, crate::agents::OWN_WORKTREE, pane);
    }
    // START's row for Codex, the only Codex in the pane before it runs.
    press(app, "Codex", pane);
    let folder = dir.join("shop.worktrees/agent-codex");
    let file = folder.join(done);
    wait(app, "its work", |_| file.exists());
    dunce::canonicalize(folder).unwrap()
}

/// Review, opened beside Source Control, once it has read the tree.
fn open_review(app: &mut App) {
    app.run(Command::OpenDiff);
    wait(app, "Review read", |app| {
        app.review.as_ref().is_some_and(|r| !r.is_reading())
    });
}

/// The box under START is off until ticked, and then on for this project: kept in its
/// `.cellix`. Codex started from START works on `agent/codex` in a worktree beside the
/// project, its tab saying so and its hooks told this workspace, while the project's own
/// files stay as they were. Review lists its files under its name and branch; one opens its
/// whole branch, whose Merge stands once each file has been read, and merges it into `main`.
#[test]
fn an_agent_in_its_own_worktree_is_reviewed_and_merged_back_with_one_press() {
    let (dir, root) = repository();
    let mut app = App::new(root.clone(), (240, 50));
    app.agents.pretend_installed(&["codex"]);
    app.run(Command::ListAgents);
    let pane = app.dock_area().expect("the pane is open").x;
    let text = screen(&app).text();
    assert!(text.contains(crate::agents::OWN_WORKTREE), "{text}");
    assert!(text.contains('☐'), "off at first: {text}");
    press(&mut app, crate::agents::OWN_WORKTREE, pane);
    assert!(screen(&app).text().contains('☑'));
    assert!(
        cellix_review::agent_branch::load(&root).own_worktree,
        "kept"
    );
    // A window opened on the project later has it ticked.
    let mut later = App::new(root.clone(), (240, 50));
    later.agents.pretend_installed(&["codex"]);
    later.run(Command::ListAgents);
    assert_eq!(later.agents.own_worktree, Some(true));

    let work = "printf 'fn tax() {}\\n' > tax.rs; printf 'fn total() -> u32 { 0 }\\n' > cart.rs; \
                printf '%s' \"$CELLIX_WORKSPACE\" > ../workspace.txt";
    let folder = start_codex(&mut app, dir.path(), work, "tax.rs");
    assert_eq!(git(&folder, &["branch", "--show-current"]), "agent/codex");
    let told = dir.path().join("shop.worktrees/workspace.txt");
    wait(&mut app, "its env", |_| told.exists());
    assert_eq!(
        fs::read_to_string(&told).unwrap(),
        root.display().to_string(),
        "its hooks reach this workspace"
    );
    let session = app.dock.sessions.last().expect("its tab");
    assert_eq!(session.branch.as_deref(), Some("agent/codex"));
    assert!(
        screen(&app).text().contains("Codex · agent/codex"),
        "its tab says its branch: {}",
        screen(&app).text()
    );
    assert!(!root.join("tax.rs").exists(), "the project is untouched");
    assert_eq!(
        fs::read_to_string(root.join("cart.rs")).unwrap(),
        "fn total() {}\n"
    );

    open_review(&mut app);
    let text = screen(&app).text();
    assert!(text.contains("Codex · agent/codex"), "its group: {text}");
    assert!(text.contains("tax.rs"), "{text}");
    // Its first file opens its whole branch, to read.
    let list = app.main_area().x;
    press(&mut app, "cart.rs", list);
    let text = screen(&app).text();
    assert!(text.contains("Codex's work on agent/codex"), "{text}");
    assert!(text.contains("IN ITS WORKTREE"), "{text}");
    assert!(
        !text.contains("Merge into main"),
        "not before it's all read: {text}"
    );
    assert!(text.contains("1 to read before merging"), "{text}");
    press(&mut app, "tax.rs", list);
    assert!(screen(&app).text().contains("Merge into main"));
    press(&mut app, "Merge into main", list);
    assert_eq!(
        fs::read_to_string(root.join("tax.rs")).unwrap(),
        "fn tax() {}\n"
    );
    assert!(git(&root, &["log", "-1", "--format=%s"]).contains("agent/codex"));
    assert!(
        screen(&app)
            .text()
            .contains("Merged Codex's work into main")
    );
}

/// Where the project's branch changed the same file, Merge says so, naming it, and nothing is
/// merged; Merge and Resolve then marks the conflict in the project's file, its worktree
/// staying. Discard… asks, then stops the agent and takes its worktree and branch away.
#[test]
fn a_conflict_is_said_before_anything_merges_and_discard_asks_first() {
    let (dir, root) = repository();
    let mut app = App::new(root.clone(), (240, 50));
    let work = "printf 'fn total() -> u8 { 1 }\\n' > cart.rs; touch done";
    let folder = start_codex(&mut app, dir.path(), work, "done");
    fs::write(root.join("cart.rs"), "fn total() -> u16 { 2 }\n").unwrap();
    git(&root, &["commit", "-qam", "Mine"]);
    let before = git(&root, &["rev-parse", "HEAD"]);
    open_review(&mut app);
    let list = app.main_area().x;
    press(&mut app, "cart.rs", list);
    press(&mut app, "done", list);
    press(&mut app, "Merge into main", list);
    let text = screen(&app).text();
    assert!(text.contains("Codex's work conflicts with main"), "{text}");
    assert!(text.contains("Both changed cart.rs"), "{text}");
    assert_eq!(
        git(&root, &["rev-parse", "HEAD"]),
        before,
        "nothing merged yet"
    );
    assert_eq!(
        fs::read_to_string(root.join("cart.rs")).unwrap(),
        "fn total() -> u16 { 2 }\n"
    );
    app.handle(Event::Key(KeyEvent::plain(Key::Char('m'))));
    assert!(
        fs::read_to_string(root.join("cart.rs"))
            .unwrap()
            .contains("<<<<<<<"),
        "the conflict is marked to resolve"
    );
    assert!(screen(&app).text().contains("Conflicts in cart.rs"));
    assert!(folder.join("cart.rs").exists(), "its worktree stays");
    git(&root, &["merge", "--abort"]);

    // Discard… asks first, and stops the agent before its folder goes.
    open_review(&mut app);
    press(&mut app, "cart.rs", list);
    press(&mut app, crate::review::DISCARD_WORK, list);
    let text = screen(&app).text();
    assert!(text.contains("Discard Codex's worktree?"), "{text}");
    assert!(folder.exists(), "nothing yet");
    app.handle(Event::Key(KeyEvent::plain(Key::Esc)));
    assert!(matches!(app.view.overlay, Overlay::None));
    assert!(folder.exists(), "Escape keeps it");
    press(&mut app, crate::review::DISCARD_WORK, list);
    app.handle(Event::Key(KeyEvent::plain(Key::Char('d'))));
    assert!(folder.exists(), "no letter discards");
    app.press_button("Discard");
    assert!(!folder.exists(), "its folder is gone");
    assert!(git(&root, &["branch", "--list", "agent/codex"]).is_empty());
    assert!(
        app.dock
            .sessions
            .iter()
            .all(|s| s.exited || s.branch.is_none())
    );
    assert!(cellix_review::agent_branch::load(&root).agents.is_empty());
}
