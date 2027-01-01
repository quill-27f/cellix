//! The Explorer's right-click menu in a state window (#533).
use super::Core;
use super::state_harness::*;
use cellix_wire::explorer::Press;
use cellix_wire::state::{Action, TREE};
use cellix_wire::{Input, Key, Mods, MouseKind};

fn mouse(a: &mut StateClient, kind: MouseKind, (x, y): (usize, usize), mods: Mods) {
    a.input(Input::Mouse {
        kind,
        x: x as f32 + 0.5,
        y: y as f32 + 0.5,
        steps: 1,
        mods,
    });
}

/// Where the Explorer's row `name` is, as drawn: the sidebar is left of everything else.
fn row_of(a: &StateClient, name: &str) -> (usize, usize) {
    (0..a.grid.height())
        .find_map(|y| {
            let row: String = a.grid.row_text(y).chars().take(30).collect();
            row.find(name)
                .map(|i| (row[..i].chars().count(), usize::from(y)))
        })
        .unwrap_or_else(|| panic!("no row {name} in {}", a.grid.text()))
}

fn menu_on(a: &mut StateClient, name: &str) {
    a.draw();
    let at = row_of(a, name);
    mouse(a, MouseKind::Right, at, Mods::default());
    a.draw();
}

fn act(a: &mut StateClient, press: Press) {
    let out = (a.state.window).act_on(&a.state.replica, TREE, Action::Explorer(press));
    a.out(out);
}

/// A right click on `name`, then a press on the menu's row `what`.
fn choose(core: &mut Core, a: &mut StateClient, name: &str, what: &str) {
    menu_on(a, name);
    press_word(a, what);
    settle(core, &mut [a]);
    a.draw();
}

fn answer(core: &mut Core, a: &mut StateClient, button: &str) {
    // A question that loses work takes a press only once it has stood.
    std::thread::sleep(std::time::Duration::from_millis(350));
    press_word(a, button);
    settle(core, &mut [a]);
    a.draw();
}

fn shows(core: &mut Core, a: &mut StateClient, name: &str, there: bool) {
    settle_until(core, &mut [a], |c| {
        let text = c[0].grid.text();
        // The foot may name a folder in what it says was done.
        let rows = text.lines().count().saturating_sub(1);
        let side = (text.lines().take(rows)).map(|l| l.chars().take(30).collect::<String>());
        side.into_iter().any(|l| l.contains(name)) == there
    });
}

#[test]
fn a_state_windows_explorer_makes_renames_and_deletes_files_from_its_menu() {
    let (dir, mut core) = core_with(&[("one.txt", "one\n")]);
    std::fs::create_dir(dir.path().join("docs")).unwrap();
    std::fs::write(dir.path().join("docs/plan.md"), "# Plan\n").unwrap();
    let mut a = StateClient::attach(&mut core, (140, 36));
    let mut b = StateClient::attach(&mut core, (140, 36));
    settle(&mut core, &mut [&mut a, &mut b]);
    shows(&mut core, &mut a, "docs", true);

    // In a folder that's closed: it opens, and the file comes in front here alone.
    choose(&mut core, &mut a, "docs", "New File");
    assert!(a.grid.text().contains("New file"), "{}", a.grid.text());
    a.typed("notes.txt");
    a.key(Key::Enter, false);
    settle_until(&mut core, &mut [&mut a, &mut b], |c| {
        c[0].label_of_active().as_deref() == Some("notes.txt")
    });
    assert!(dir.path().join("docs/notes.txt").is_file());
    assert_eq!(b.label_of_active().as_deref(), Some("one.txt"));
    shows(&mut core, &mut a, "notes.txt", true);

    // One that's there already is left as it is.
    choose(&mut core, &mut a, "one.txt", "New File");
    a.typed("one.txt");
    a.key(Key::Enter, false);
    settle(&mut core, &mut [&mut a]);
    a.draw();
    assert!(a.grid.text().contains("Could not make one.txt"));
    assert_eq!(
        std::fs::read_to_string(dir.path().join("one.txt")).unwrap(),
        "one\n"
    );

    choose(&mut core, &mut a, "one.txt", "New Folder");
    a.typed("papers");
    a.key(Key::Enter, false);
    shows(&mut core, &mut a, "papers", true);
    assert!(dir.path().join("papers").is_dir());

    choose(&mut core, &mut a, "plan.md", "Rename");
    for _ in 0.."plan.md".len() {
        a.key(Key::Backspace, false);
    }
    a.typed("design.md");
    a.key(Key::Enter, false);
    shows(&mut core, &mut a, "design.md", true);
    assert!(!dir.path().join("docs/plan.md").exists());

    choose(&mut core, &mut a, "design.md", "Delete");
    assert!(
        a.grid.text().contains("Delete design.md?"),
        "{}",
        a.grid.text()
    );
    assert!(dir.path().join("docs/design.md").exists(), "it asks first");
    answer(&mut core, &mut a, "Cancel");
    assert!(dir.path().join("docs/design.md").exists());
    choose(&mut core, &mut a, "design.md", "Delete");
    answer(&mut core, &mut a, "Delete]");
    shows(&mut core, &mut a, "design.md", false);
    assert!(!dir.path().join("docs/design.md").exists());
}

#[test]
fn a_state_windows_explorer_copies_and_moves_the_files_chosen() {
    let (dir, mut core) = core_with(&[("one.txt", "one\n"), ("two.txt", "two\n")]);
    std::fs::create_dir(dir.path().join("docs")).unwrap();
    let mut a = StateClient::attach(&mut core, (140, 36));
    settle(&mut core, &mut [&mut a]);
    shows(&mut core, &mut a, "docs", true);
    // Nothing held yet: Paste is greyed, and a press on it does nothing.
    choose(&mut core, &mut a, "docs", "Paste Files");
    a.key(Key::Esc, false);

    // Ctrl adds the second, and a right click on either acts on both.
    let first = row_of(&a, "one.txt");
    mouse(&mut a, MouseKind::Left, first, Mods::default());
    mouse(&mut a, MouseKind::Up, first, Mods::default());
    a.draw();
    let second = row_of(&a, "two.txt");
    let ctrl = Mods {
        ctrl: true,
        ..Default::default()
    };
    mouse(&mut a, MouseKind::Left, second, ctrl);
    mouse(&mut a, MouseKind::Up, second, ctrl);
    menu_on(&mut a, "one.txt");
    assert!(
        a.grid.text().contains("Delete 2 Items"),
        "{}",
        a.grid.text()
    );
    press_word(&mut a, "Copy 2 Files");
    settle(&mut core, &mut [&mut a]);
    choose(&mut core, &mut a, "docs", "Paste Files");
    for (name, text) in [("one.txt", "one\n"), ("two.txt", "two\n")] {
        let pasted = dir.path().join("docs").join(name);
        assert_eq!(std::fs::read_to_string(pasted).unwrap(), text);
        assert!(dir.path().join(name).exists(), "a copy leaves it");
    }
    // Pasted again, it asks before it writes over them.
    std::fs::write(dir.path().join("docs/one.txt"), "mine\n").unwrap();
    choose(&mut core, &mut a, "docs", "Paste Files");
    assert!(a.grid.text().contains("already there"), "{}", a.grid.text());
    answer(&mut core, &mut a, "Keep Both");
    let kept = std::fs::read_to_string(dir.path().join("docs/one.txt")).unwrap();
    assert_eq!(kept, "mine\n");
    assert!(dir.path().join("docs/one 2.txt").exists());

    // Cut and pasted elsewhere, it has moved, and nothing is held any more.
    std::fs::create_dir(dir.path().join("last")).unwrap();
    shows(&mut core, &mut a, "last", true);
    std::fs::remove_dir_all(dir.path().join("docs")).unwrap();
    shows(&mut core, &mut a, "docs", false);
    choose(&mut core, &mut a, "two.txt", "Cut File");
    choose(&mut core, &mut a, "last", "Paste Files");
    assert!(dir.path().join("last/two.txt").exists());
    assert!(!dir.path().join("two.txt").exists());
    assert!(!a.state.replica.explorer.held);
}

#[test]
fn a_state_windows_explorer_copies_paths_and_keeps_every_press_inside_the_project() {
    let (dir, mut core) = core_with(&[("one.txt", "one\n")]);
    let mut a = StateClient::attach(&mut core, (140, 36));
    settle(&mut core, &mut [&mut a]);
    shows(&mut core, &mut a, "one.txt", true);
    choose(&mut core, &mut a, "one.txt", "Copy Relative Path");
    assert!(
        a.grid.text().contains("Copied the relative path"),
        "{}",
        a.grid.text()
    );
    assert!(
        !a.grid.text().contains("Download…"),
        "only where the window can"
    );

    let outside = dir.path().parent().unwrap().join("cellix-outside.txt");
    let up = "../cellix-outside.txt".to_string();
    let full = outside.display().to_string();
    for name in [up.clone(), full.clone()] {
        for press in [
            Press::New {
                dir: String::new(),
                name: name.clone(),
                folder: false,
            },
            Press::New {
                dir: name.clone(),
                name: "x".into(),
                folder: true,
            },
            Press::Rename {
                path: "one.txt".into(),
                name: name.clone(),
            },
            Press::Rename {
                path: name.clone(),
                name: "x".into(),
            },
            Press::Delete(vec![name.clone()]),
            Press::Copy {
                paths: vec![name.clone()],
                cut: true,
            },
            Press::Paste(name.clone()),
        ] {
            act(&mut a, press.clone());
            settle(&mut core, &mut [&mut a]);
            a.draw();
            let text = a.grid.text();
            assert!(
                text.contains("Keep it inside the project"),
                "{press:?}: {text}"
            );
            a.state.window.said = None;
        }
    }
    // The project's own folder is neither deleted nor renamed.
    for press in [
        Press::Delete(vec![String::new()]),
        Press::Rename {
            path: String::new(),
            name: "x".into(),
        },
    ] {
        act(&mut a, press);
        settle(&mut core, &mut [&mut a]);
        assert!(a.state.replica.questions.is_empty());
    }
    assert!(!outside.exists());
    assert_eq!(
        std::fs::read_to_string(dir.path().join("one.txt")).unwrap(),
        "one\n"
    );

    // A server from before the menu opens none.
    a.state.replica.minor = cellix_wire::explorer::SINCE - 1;
    menu_on(&mut a, "one.txt");
    assert!(!a.grid.text().contains("New Folder"));
}
