//! Review on the state route (#134, wire 1.47): a window at 47 is offered the diff page of the
//! file the App's Review shows; one before 47 is never sent a page.

use super::state::{Link, Shared};
use super::*;
use cellix_wire::state::{Change, Object, REVIEW_SINCE};

fn git(dir: &Path, args: &[&str]) {
    let done = std::process::Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .output()
        .unwrap();
    assert!(done.status.success(), "git {args:?}: {done:?}");
}

/// `long.txt` of `rows` lines committed, then changed every `every` lines: as many cards.
fn repo(rows: usize, every: usize) -> (tempfile::TempDir, Core, String) {
    let dir = tempfile::tempdir().unwrap();
    let root = dunce::canonicalize(dir.path()).unwrap();
    let old: String = (0..rows).map(|n| format!("row {n:03}\n")).collect();
    std::fs::write(root.join("long.txt"), &old).unwrap();
    git(&root, &["init", "-q"]);
    git(&root, &["config", "user.email", "t@example.com"]);
    git(&root, &["config", "user.name", "Tester"]);
    git(&root, &["add", "."]);
    git(&root, &["commit", "-q", "-m", "base"]);
    let mut new = old.clone();
    for n in (0..rows).step_by(every) {
        new = new.replace(&format!("row {n:03}\n"), &format!("row {n:03} changed\n"));
    }
    std::fs::write(root.join("long.txt"), &new).unwrap();
    let app = App::new(root, (100, 30));
    (dir, Core::new(app, None), new)
}

fn diff_changes(msgs: &[ServerMsg]) -> Vec<Change> {
    (msgs.iter())
        .filter_map(|m| match m {
            ServerMsg::Delta(delta) => Some(delta.changes.clone()),
            _ => None,
        })
        .flatten()
        .filter(|c| {
            matches!(
                c,
                Change::DiffHead(_)
                    | Change::DiffRows(_)
                    | Change::DiffEdits(_)
                    | Change::DiffColours { .. }
            )
        })
        .collect()
}

/// claude-1's condition on the gate: a window before 47 is never sent a page, though Review
/// shows a file; one at 47 is, from its first snapshot.
#[test]
fn a_window_before_1_47_is_never_sent_a_diff_page() {
    let (_dir, mut core, _) = repo(40, 10);
    core.app_mut().run(Command::OpenDiff);
    let deadline = Instant::now() + Duration::from_secs(60);
    while core.app().state_review().is_none() {
        assert!(Instant::now() < deadline, "Review never read the change");
        core.step(Instant::now());
        std::thread::sleep(Duration::from_millis(5));
    }
    let mut shared = Shared::default();
    for (minor, offered) in [(REVIEW_SINCE - 1, false), (REVIEW_SINCE, true)] {
        let mut link = Link::for_minor(1, 1, minor, cellix_wire::Link::default());
        let kinds = link.start().kinds;
        assert_eq!(
            kinds.iter().any(|k| k == "Diff"),
            offered,
            "{minor}: {kinds:?}"
        );
        let first = link.first(core.app(), &mut shared, 30);
        let mut sent = (first.objects.iter())
            .filter(|o| matches!(o, Object::Diff { .. }))
            .count();
        for _ in 0..4 {
            core.step(Instant::now());
            let (msgs, _) = link.due(core.app(), &mut shared);
            sent += diff_changes(&msgs).len();
            for msg in &msgs {
                if let ServerMsg::Delta(delta) = msg {
                    link.applied(delta.seq);
                }
            }
        }
        assert_eq!(sent > 0, offered, "at minor {minor}");
    }
}
