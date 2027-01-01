//! What Review's list has beside the files, in a state window (#521): the same rows as on
//! frames, each doing what it does there.
use super::state_harness::*;
use super::state_review_tests::git;
use super::*;
use cellix_review::tasks::{self, Event};
use cellix_wire::review::Record;

const SIZE: (u16, u16) = (150, 44);

fn prompt(at: u64, agent: &str, text: &str, commit: Option<String>) -> Event {
    Event::Prompt {
        at,
        session: agent.into(),
        agent: agent.into(),
        text: text.into(),
        commit,
        threads: 0,
        attempt: None,
    }
}

/// Two agents' turns on two files, a test run, a picture attached, a file staged, and what
/// Codex did in a worktree of its own.
fn worked() -> (tempfile::TempDir, Core) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap().join("shop");
    std::fs::create_dir(&root).unwrap();
    for name in ["cart.rs", "tax.rs"] {
        std::fs::write(root.join(name), "one\n").unwrap();
    }
    git(&root, &["init", "-q", "-b", "main"]);
    git(&root, &["config", "user.email", "t@example.com"]);
    git(&root, &["config", "user.name", "Tester"]);
    std::fs::write(root.join(".gitignore"), ".cellix\n").unwrap();
    git(&root, &["add", "."]);
    git(&root, &["commit", "-qm", "one"]);
    let folder = root.with_file_name("shop-codex");
    let at = folder.to_str().unwrap();
    git(&root, &["worktree", "add", "-q", "-b", "agent/codex", at]);
    std::fs::write(folder.join("fees.rs"), "fees\n").unwrap();
    std::fs::write(folder.join("rates.rs"), "rates\n").unwrap();
    let mut store = cellix_review::agent_branch::load(&root);
    store.agents.push(Record {
        agent: "Codex".into(),
        program: "codex".into(),
        branch: "agent/codex".into(),
        path: folder,
        into: "main".into(),
    });
    cellix_review::agent_branch::save(&root, &store).unwrap();
    let mut app = App::new(root.clone(), SIZE);
    app.open(&root.join("cart.rs")).unwrap();
    app.handle(cellix_input::Event::Tick);
    let turn = |label: &str| cellix_review::checkpoint(&root, label).map(|turn| turn.commit);
    let first = turn("Add a cart");
    std::fs::write(root.join("cart.rs"), "one\ncart\n").unwrap();
    let second = turn("Add the tax");
    std::fs::write(root.join("tax.rs"), "one\ntax\n").unwrap();
    git(&root, &["add", "tax.rs"]);
    let start = tasks::now();
    for event in [
        prompt(start + 1, "Claude Code", "Add a cart", first),
        prompt(start + 2, "Gemini CLI", "Add the tax", second),
    ] {
        tasks::record(&root, &event).unwrap();
    }
    let shot = dir.path().join("proof.txt");
    std::fs::write(&shot, "what it printed\n").unwrap();
    tasks::attach_evidence(&root, &shot, "Gemini CLI", "The totals").unwrap();
    app.serve(cellix_agent::Request::Test(cellix_agent::TestRun {
        command: "cargo test cart".into(),
        passed: false,
        output: "1 failed".into(),
    }));
    (dir, Core::new(app, None))
}

/// The list's rows from row `top`, without what's drawn beside it.
fn list(grid: &cellix_render::Grid, top: u16) -> Vec<String> {
    (top..top + 40)
        .map(|y| {
            grid.row_text(y)
                .chars()
                .skip(34)
                .take(25)
                .collect::<String>()
        })
        .map(|row| row.trim_end().to_string())
        .collect()
}

fn open(core: &mut Core, a: &mut StateClient) {
    settle(core, &mut [a]);
    a.key(Key::Char('p'), true);
    a.typed(">Git: Review Changes");
    a.key(Key::Enter, false);
    settle_until(core, &mut [a], |c| {
        let text = c[0].grid.text();
        text.contains("COMPARE WITH") && text.contains("Codex · agent/codex")
    });
}

fn press(core: &mut Core, a: &mut StateClient, words: &str) {
    a.draw();
    press_word(a, words);
    settle(core, &mut [a]);
}

#[test]
fn a_state_windows_review_lists_what_frames_list() {
    let (_dir, mut core) = worked();
    let mut a = StateClient::attach(&mut core, SIZE);
    open(&mut core, &mut a);
    let mut frame = FrameClient::attach(&mut core, SIZE);
    frame.settle(&mut core);
    frame.key(&mut core, Key::Char('p'), true);
    frame.typed(&mut core, ">Git: Review Changes");
    frame.key(&mut core, Key::Enter, false);
    let deadline = Instant::now() + Duration::from_secs(20);
    while !frame.mirror.grid().text().contains("Codex · agent/codex") {
        assert!(Instant::now() < deadline, "{}", frame.mirror.grid().text());
        frame.settle(&mut core);
    }
    frame.settle(&mut core);
    a.draw();
    // A state window's Review stands under a tab of its own.
    let (drawn, framed) = (list(&a.grid, 1), list(frame.mirror.grid(), 0));
    for words in ["TO REVIEW", "TESTS", "EVIDENCE", "Claude Code", "Commit"] {
        let on = |rows: &[String]| rows.iter().any(|row| row.contains(words));
        assert_eq!(
            on(&drawn),
            on(&framed),
            "{words}\n{}",
            frame.mirror.grid().text()
        );
    }
    assert_eq!(drawn, framed, "\n{}", a.grid.text());
}

/// Source Control comes up beside it, the window's own buttons stay at the top right, and the
/// title, the last row and the foot say what they say on frames.
#[test]
fn a_state_windows_review_stands_as_it_does_on_frames() {
    let (_dir, mut core) = worked();
    let mut a = StateClient::attach(&mut core, SIZE);
    // The open file was written to. Read again later, it would say so over Review's words.
    let deadline = Instant::now() + Duration::from_secs(20);
    while !buffer_text(&core, "cart.rs").contains("cart") {
        assert!(Instant::now() < deadline, "never read again");
        settle(&mut core, &mut [&mut a]);
    }
    open(&mut core, &mut a);
    let mut frame = FrameClient::attach(&mut core, SIZE);
    frame.settle(&mut core);
    frame.key(&mut core, Key::Char('p'), true);
    frame.typed(&mut core, ">Git: Review Changes");
    frame.key(&mut core, Key::Enter, false);
    let wants = [
        "SOURCE CONTROL",
        "Reviewing 4 files",
        "End of this file. Next: tax.rs",
        "C T W A L ",
    ];
    let deadline = Instant::now() + Duration::from_secs(20);
    while !wants.iter().all(|w| frame.mirror.grid().text().contains(w)) {
        assert!(Instant::now() < deadline, "{}", frame.mirror.grid().text());
        frame.settle(&mut core);
    }
    settle_until(&mut core, &mut [&mut a], |c| {
        wants.iter().all(|w| c[0].grid.text().contains(w))
    });
    for grid in [&a.grid, frame.mirror.grid()] {
        assert!(!grid.text().contains("1/2"), "{}", grid.text());
    }
    // Without room for both, the sidebar is left as it is.
    let mut narrow = StateClient::attach(&mut core, (90, 44));
    settle(&mut core, &mut [&mut narrow]);
    narrow.key(Key::Char('p'), true);
    narrow.typed(">Git: Review Changes");
    narrow.key(Key::Enter, false);
    settle_until(&mut core, &mut [&mut narrow], |c| {
        c[0].grid.text().contains("Reviewing 4 files")
    });
    assert!(!narrow.grid.text().contains("SOURCE CONTROL"));
}

#[test]
fn a_state_windows_review_compares_with_a_turn_picked_from_its_list() {
    use cellix_wire::review::Basis;
    let (_dir, mut core) = worked();
    let mut a = StateClient::attach(&mut core, SIZE);
    let mut b = StateClient::attach(&mut core, SIZE);
    open(&mut core, &mut b);
    open(&mut core, &mut a);
    let basis = |c: &StateClient| {
        let id = c.state.window.review.id?;
        Some(c.state.replica.diff(id)?.head.basis.clone())
    };
    press(&mut core, &mut a, "2  Add the tax");
    settle_until(&mut core, &mut [&mut a, &mut b], |c| {
        matches!(basis(c[0]), Some(Basis::Turn { until: None, .. }))
            && !c[0].grid.row_text(20).is_empty()
    });
    assert_eq!(basis(&b), Some(Basis::Tree), "each window picks its own");
    press(&mut core, &mut a, "Last commit");
    settle_until(&mut core, &mut [&mut a, &mut b], |c| {
        basis(c[0]) == Some(Basis::Tree)
    });
    // A turn that waits shows only what it changed, and waits no more.
    press(&mut core, &mut a, "Add a cart ·");
    settle_until(&mut core, &mut [&mut a, &mut b], |c| {
        matches!(basis(c[0]), Some(Basis::Turn { until: Some(_), .. }))
    });
    let events = tasks::load(&core.root);
    assert!(events.iter().any(|e| matches!(e, Event::Reviewed { .. })));
}

#[test]
fn a_state_windows_review_opens_a_test_runs_output_and_what_was_attached() {
    let (_dir, mut core) = worked();
    let mut a = StateClient::attach(&mut core, SIZE);
    for (row, shows) in [
        ("cargo test c", "1 failed"),
        ("The tota", "what it printed"),
    ] {
        open(&mut core, &mut a);
        press(&mut core, &mut a, row);
        settle_until(&mut core, &mut [&mut a], |c| {
            c[0].state.window.review.id.is_none() && c[0].grid.text().contains(shows)
        });
    }
}

/// Ctrl+P lists files and, after >, commands over Review and Settings as over a file, and a
/// file picked there opens in front with the page closed. It said the page covered the file.
#[test]
fn a_state_window_finds_a_file_from_a_page_over_the_files() {
    let (_dir, mut core) = worked();
    let mut a = StateClient::attach(&mut core, SIZE);
    for page in ["review", "settings"] {
        if page == "review" {
            open(&mut core, &mut a);
        } else {
            a.key(Key::Char('p'), true);
            a.typed(">Open Settings");
            a.key(Key::Enter, false);
        }
        settle_until(&mut core, &mut [&mut a], |c| {
            c[0].state.window.over().is_some()
        });
        a.key(Key::Char('p'), true);
        a.typed("cart.rs");
        settle_until(&mut core, &mut [&mut a], |c| {
            c[0].grid.text().contains("cart.rs")
        });
        a.key(Key::Enter, false);
        settle_until(&mut core, &mut [&mut a], |c| {
            c[0].state.window.over().is_none()
                && c[0].label_of_active().as_deref() == Some("cart.rs")
        });
    }
}

#[test]
fn a_state_window_reads_an_agents_worktree_and_merges_it() {
    let (_dir, mut core) = worked();
    let root = core.root.clone();
    git(&root, &["reset", "-q"]);
    git(&root, &["checkout", "-q", "."]);
    let mut a = StateClient::attach(&mut core, SIZE);
    settle(&mut core, &mut [&mut a]);
    a.key(Key::Char('p'), true);
    a.typed(">Git: Review Changes");
    a.key(Key::Enter, false);
    settle_until(&mut core, &mut [&mut a], |c| {
        c[0].grid.text().contains("fees.rs")
    });
    press(&mut core, &mut a, "fees.rs");
    settle_until(&mut core, &mut [&mut a], |c| {
        let text = c[0].grid.text();
        text.contains("IN ITS WORKTREE") && text.contains("1 to read before mer")
    });
    assert!(!a.grid.text().contains("Merge into main"));
    let by_name = |a: &mut StateClient, name: &str| {
        a.key(Key::Char('p'), true);
        a.typed(&format!(">{name}"));
        a.key(Key::Enter, false);
    };
    by_name(&mut a, "Merge Agent's Work");
    let unread = "Read every file of its work first, then merge it";
    assert_eq!(a.state.window.said.as_deref(), Some(unread));
    press(&mut core, &mut a, "rates.rs");
    settle_until(&mut core, &mut [&mut a], |c| {
        c[0].grid.text().contains("Merge into main")
    });
    // Discard asks first, by name as by its button, and Esc leaves the work.
    by_name(&mut a, "Discard Agent's Worktree");
    settle_until(&mut core, &mut [&mut a], |c| {
        c[0].grid.text().contains("'s worktree?")
    });
    a.key(Key::Esc, false);
    settle_until(&mut core, &mut [&mut a], |c| {
        !c[0].grid.text().contains("'s worktree?") && c[0].grid.text().contains("Merge into main")
    });
    press(&mut core, &mut a, "Merge into main");
    settle_until(&mut core, &mut [&mut a], |c| {
        c[0].grid.text().contains("Merged Codex's work into main")
    });
    assert!(root.join("fees.rs").exists() && root.join("rates.rs").exists());
}
