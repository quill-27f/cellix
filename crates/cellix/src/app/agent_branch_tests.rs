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
    crate::test_program::write_program(&fake, format!("#!/bin/sh\n{work}\nexec sleep 60\n"))
        .unwrap();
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

/// The question's words, whole, as they were put: the screen wraps them.
fn asked(app: &App) -> String {
    let confirm = app.asking.as_ref().expect("a question is asked");
    format!("{}\n{}", confirm.title, confirm.detail)
}

/// Whether Codex's program still runs in its tab.
fn codex_runs(app: &App) -> bool {
    (app.dock.sessions.iter()).any(|s| s.name.contains("Codex") && !s.exited)
}

/// The ordinary loss first (#194): a run's output that git ignores, in the agent's worktree,
/// went for good with a discard, and Review never showed it. The question names it, under
/// words saying it exists nowhere else, and counts what else goes.
#[test]
fn a_discard_names_what_git_doesnt_keep() {
    let (dir, root) = repository();
    fs::write(root.join(".gitignore"), "runs/\n").unwrap();
    git(&root, &["add", "-A"]);
    git(&root, &["commit", "-qm", "Ignore runs"]);
    let mut app = App::new(root.clone(), (240, 50));
    let work = "mkdir runs; printf 'a,b\\n' > runs/out.csv; touch done";
    let folder = start_codex(&mut app, dir.path(), work, "done");
    open_review(&mut app);
    let list = app.main_area().x;
    press(&mut app, "done", list);
    press(&mut app, crate::review::DISCARD_WORK, list);
    let words = asked(&app);
    assert!(words.contains("Discard Codex's worktree?"), "{words}");
    assert!(
        words.contains(
            "Codex stops. Its folder and the branch agent/codex are deleted, with 1 uncommitted \
             change. The project stays as it is."
        ),
        "{words}"
    );
    assert!(
        words.ends_with("\n\nGit can't bring these back:\n  runs/  4 B, 1 file\n"),
        "{words}"
    );
    let text = screen(&app).text();
    assert!(
        text.lines().any(|row| row.trim() == "runs/  4 B, 1 file"),
        "a row of its own: {text}"
    );
    app.press_button("Discard");
    assert!(!folder.exists(), "named, it doesn't stop the discard");
}

/// Another agent's change that comes while the question is up is still there once it's
/// answered, whichever way: Review took its place, and its agent waited on nothing
/// (codex-review's 5 on 7e044d414).
#[test]
fn a_change_that_came_over_a_discards_question_waits_through_it() {
    for refused in [false, true] {
        let (dir, root) = repository();
        let mut app = App::new(root.clone(), (240, 50));
        let folder = start_codex(&mut app, dir.path(), "touch done", "done");
        open_review(&mut app);
        let list = app.main_area().x;
        press(&mut app, "done", list);
        press(&mut app, crate::review::DISCARD_WORK, list);
        let (reply, answer) = std::sync::mpsc::channel();
        app.ide_call(super::IdeCall {
            tool: "openDiff".into(),
            args: serde_json::json!({
                "old_file_path": root.join("new.txt"), "new_file_path": root.join("new.txt"),
                "new_file_contents": "proposed\n", "tab_name": "t",
            }),
            reply,
            from: super::review_place::a_connection(),
        });
        if refused {
            fs::write(folder.join("late"), "since\n").unwrap();
        }
        app.press_button("Discard");
        assert_eq!(folder.exists(), refused);
        assert!(answer.try_recv().is_err());
        app.handle(Event::Tick);
        // Once what the discard said has gone.
        app.say("");
        // Behind the person's own Review it waits, said so, and is shown before it's answered.
        let text = screen(&app).text();
        assert!(
            text.contains("A proposed change waits"),
            "{refused}: {text}"
        );
        app.run(Command::AcceptProposal);
        assert!(answer.try_recv().is_err(), "{refused}: answered unseen");
        assert!(screen(&app).text().contains("PROPOSED CHANGE"));
        app.run(Command::AcceptProposal);
        assert_eq!(answer.try_recv().unwrap(), ["FILE_SAVED", "proposed\n"]);
    }
}

/// A commit, an edited file or a new file that came in the agent's worktree after the
/// question would have gone unseen: each stops the discard, with nothing stopped, and says
/// what came. Asked again, it goes (#194).
#[test]
fn a_discard_takes_nothing_that_came_after_its_question() {
    let (dir, root) = repository();
    let mut app = App::new(root.clone(), (240, 50));
    let folder = start_codex(&mut app, dir.path(), "touch done", "done");
    let list = app.main_area().x;
    type Late = fn(&Path);
    let lates: [(&str, Late); 3] = [
        ("a commit", |folder| {
            git(folder, &["commit", "-q", "--allow-empty", "-m", "Late"]);
        }),
        ("uncommitted changes", |folder| {
            fs::write(folder.join("cart.rs"), "fn total() -> u8 { 3 }\n").unwrap();
        }),
        ("uncommitted changes", |folder| {
            fs::write(folder.join("notes.md"), "late\n").unwrap();
        }),
    ];
    for (what, late) in lates {
        // Open once; after a refusal it's open already, read again to look at.
        if app.review.is_none() {
            open_review(&mut app);
        }
        wait(&mut app, "Review read", |app| {
            app.review.as_ref().is_some_and(|r| !r.is_reading())
        });
        press(&mut app, "done", list);
        press(&mut app, crate::review::DISCARD_WORK, list);
        assert!(app.asking.is_some(), "{}", screen(&app).text());
        late(&folder);
        app.press_button("Discard");
        assert!(folder.exists(), "{what}: nothing goes");
        let text = screen(&app).text();
        assert!(
            text.contains(&format!(
                "Nothing discarded from Codex's worktree: {what} came"
            )),
            "{what}: {text}"
        );
        assert!(codex_runs(&app), "{what}: nothing was stopped");
        assert!(
            app.review.is_some(),
            "{what}: Review is there to look again"
        );
    }
    wait(&mut app, "Review read", |app| {
        app.review.as_ref().is_some_and(|r| !r.is_reading())
    });
    press(&mut app, "done", list);
    press(&mut app, crate::review::DISCARD_WORK, list);
    app.press_button("Discard");
    assert!(!folder.exists(), "asked again, it goes");
}

/// What the agent writes as it's stopped would go unseen too: the discard stops it, waits
/// for it to end and looks again, and on a difference deletes nothing and says so (#194).
#[test]
#[cfg(unix)]
fn a_discard_takes_nothing_its_agent_wrote_as_it_stopped() {
    let (dir, root) = repository();
    let mut app = App::new(root.clone(), (240, 50));
    let work = "touch done; trap 'echo late > late.txt; exit 0' HUP; while :; do sleep 0.1; done";
    let folder = start_codex(&mut app, dir.path(), work, "done");
    open_review(&mut app);
    let list = app.main_area().x;
    press(&mut app, "done", list);
    press(&mut app, crate::review::DISCARD_WORK, list);
    assert!(asked(&app).contains("\nCodex stops. "), "{}", asked(&app));
    app.press_button("Discard");
    assert!(folder.join("late.txt").exists(), "it wrote as it stopped");
    assert!(folder.exists(), "nothing goes");
    let text = screen(&app).text();
    assert!(
        text.contains(
            "Stopped Codex; nothing discarded from its worktree: uncommitted changes came"
        ),
        "{text}"
    );
    assert!(!codex_runs(&app), "said stopped, it is");
}

/// A run's data the agent left beside its work, a new file too large for Review, would have
/// gone into main's history unseen with a Merge, where it's hard to take out again. The Merge
/// names it with its size first, and Leave It Out leaves it in the agent's worktree (#203).
#[test]
fn a_merge_names_new_files_too_large_for_review_and_can_leave_them() {
    let (dir, root) = repository();
    let mut app = App::new(root.clone(), (240, 50));
    let work = "printf 'fn total() -> u8 { 1 }\\n' > cart.rs; \
                head -c 11000000 /dev/zero > data.bin; touch done";
    let folder = start_codex(&mut app, dir.path(), work, "done");
    open_review(&mut app);
    let list = app.main_area().x;
    press(&mut app, "cart.rs", list);
    press(&mut app, "done", list);
    let before = git(&root, &["rev-parse", "HEAD"]);
    press(&mut app, "Merge into main", list);
    let words = asked(&app);
    assert!(
        words.contains("Codex's work has files too large for Review"),
        "{words}"
    );
    assert!(
        words.ends_with("\n\nNot shown in Review:\n  data.bin  10 MB\n"),
        "{words}"
    );
    assert_eq!(
        git(&root, &["rev-parse", "HEAD"]),
        before,
        "nothing merged yet"
    );
    app.press_button("Leave It Out");
    assert_ne!(git(&root, &["rev-parse", "HEAD"]), before, "merged");
    assert_eq!(
        fs::read_to_string(root.join("cart.rs")).unwrap(),
        "fn total() -> u8 { 1 }\n"
    );
    assert!(!root.join("data.bin").exists(), "not in the project");
    let on_branch = git(&root, &["ls-tree", "-r", "--name-only", "agent/codex"]);
    assert!(
        on_branch.lines().all(|f| f != "data.bin"),
        "nor on its branch: {on_branch}"
    );
    assert!(folder.join("data.bin").exists(), "it stays in its worktree");
    let text = screen(&app).text();
    assert!(text.contains("leaving data.bin in its worktree"), "{text}");
}

/// It asks also where the agent renamed or copied a file whose name is short: the old name comes
/// after the new one in git's answer, and dropped there it took the next file with it, the large
/// one, which Merge then committed without asking (codex-review).
#[test]
fn a_merge_asks_about_a_large_file_after_a_rename_from_a_short_name() {
    let copy = "cp a anew; echo more >> a; git add a anew";
    for (old, work) in [
        ("a", "git mv a anew"),
        ("a.c", "git mv a.c anew"),
        ("a", copy),
    ] {
        let (dir, root) = repository();
        git(&root, &["config", "status.renames", "copies"]);
        fs::write(root.join(old), "a line to know it by\nand another\n").unwrap();
        git(&root, &["add", old]);
        git(&root, &["commit", "-qm", "A short name"]);
        let mut app = App::new(root.clone(), (240, 50));
        let work = format!("{work}; head -c 11000000 /dev/zero > big.bin; touch done");
        start_codex(&mut app, dir.path(), &work, "done");
        open_review(&mut app);
        let list = app.main_area().x;
        // The old name's row is above the new one's, and a merge waits for it to be read too.
        let (x, y) = find(&app, "anew", list).unwrap();
        click(&mut app, (x + 1, y - 1));
        press(&mut app, "anew", list);
        press(&mut app, "done", list);
        let before = git(&root, &["rev-parse", "HEAD"]);
        press(&mut app, "Merge into main", list);
        assert!(app.asking.is_some(), "{work}: {}", screen(&app).text());
        assert!(asked(&app).contains("big.bin  10 MB"), "{}", asked(&app));
        assert_eq!(git(&root, &["rev-parse", "HEAD"]), before);
    }
}

/// Include It takes it, as asked; where it changed after the question, nothing is merged
/// and it says so (#203).
#[test]
fn a_merge_with_them_takes_them_as_asked_or_nothing() {
    let (dir, root) = repository();
    let mut app = App::new(root.clone(), (240, 50));
    let work = "printf 'fn total() -> u8 { 1 }\\n' > cart.rs; \
                head -c 11000000 /dev/zero > data.bin; touch done";
    let folder = start_codex(&mut app, dir.path(), work, "done");
    open_review(&mut app);
    let list = app.main_area().x;
    press(&mut app, "cart.rs", list);
    press(&mut app, "done", list);
    let before = git(&root, &["rev-parse", "HEAD"]);
    press(&mut app, "Merge into main", list);
    assert!(app.asking.is_some(), "{}", screen(&app).text());
    fs::write(folder.join("data.bin"), vec![1u8; 12_000_000]).unwrap();
    app.press_button("Include It");
    assert_eq!(git(&root, &["rev-parse", "HEAD"]), before, "nothing merged");
    let text = screen(&app).text();
    assert!(
        text.contains("Merged nothing: Codex's new files too large for Review changed"),
        "{text}"
    );
    press(&mut app, "Merge into main", list);
    assert!(asked(&app).contains("data.bin  11 MB"), "{}", asked(&app));
    app.press_button("Include It");
    assert_eq!(
        fs::metadata(root.join("data.bin")).map(|m| m.len()).ok(),
        Some(12_000_000),
        "merged with it, as it was when asked"
    );
}
