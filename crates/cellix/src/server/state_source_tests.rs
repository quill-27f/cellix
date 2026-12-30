//! Exercise the real protocol, including input that waits behind another window.
use super::state_harness::*;
use super::state_review_tests::repo;
use super::*;
use cellix_wire::state::{Action, Outcome, SHELL};

fn show(core: &mut Core, client: &mut StateClient) {
    client.input(Input::Key {
        key: Key::Char('p'),
        mods: Mods {
            ctrl: true,
            shift: true,
            ..Default::default()
        },
        repeat: false,
    });
    client.typed("Show Source Control");
    client.key(Key::Enter, false);
    settle_until(core, &mut [client], |cs| {
        cs[0].grid.text().contains("long.txt")
    });
}

fn mark(client: &mut StateClient, from_right: u16) {
    let area = client.state.window.layout().tree.unwrap();
    let y = (area.y..area.bottom())
        .find(|&y| client.grid.row_text(y).contains("long.txt"))
        .unwrap();
    for kind in [MouseKind::Left, MouseKind::Up] {
        client.input(Input::Mouse {
            kind,
            x: f32::from(area.right() - from_right) + 0.5,
            y: f32::from(y) + 0.5,
            steps: 1,
            mods: Default::default(),
        });
    }
}

#[test]
fn state_source_badge_counts_files_with_the_panel_closed() {
    let (dir, mut core, _) = repo(4, 2);
    let mut a = StateClient::attach(&mut core, (88, 30));
    settle_until(&mut core, &mut [&mut a], |cs| {
        cs[0].state.replica.shell.changed_files == 1
    });
    assert_eq!(a.grid.cell(2, 6).symbol, "1");
    assert!(!a.grid.text().contains("SOURCE CONTROL"));
    let folder = dir.path().join("nested");
    std::fs::create_dir(&folder).unwrap();
    for i in 0..100 {
        std::fs::write(folder.join(format!("{i}.txt")), "new").unwrap();
    }
    settle_until(&mut core, &mut [&mut a], |cs| {
        cs[0].state.replica.shell.changed_files == 99
    });
    assert_eq!(a.grid.cell(2, 6).symbol, "+");
}

#[test]
fn state_source_delayed_press_rechecks_contents_refreshes_and_preserves_both_drafts() {
    let (dir, mut core, _) = repo(4, 2);
    let mut a = StateClient::attach(&mut core, (88, 30));
    let mut b = StateClient::attach(&mut core, (144, 35));
    settle(&mut core, &mut [&mut a, &mut b]);
    show(&mut core, &mut a);
    show(&mut core, &mut b);
    for (client, message) in [(&mut a, "A private draft"), (&mut b, "Another window")] {
        press_word(client, "Message");
        client.typed(message);
    }
    // Hold the act in the pipe, as on a slow link. A second writer changes
    // the same path without changing a single status letter.
    mark(&mut a, crate::source::STAGE_FROM_RIGHT);
    std::fs::write(dir.path().join("long.txt"), "later\n").unwrap();
    std::fs::write(dir.path().join("added.txt"), "new\n").unwrap();
    settle_until(&mut core, &mut [&mut a, &mut b], |cs| {
        cs.iter().all(|c| c.grid.text().contains("added.txt"))
    });
    assert_eq!(a.replies.last().unwrap().outcome, Outcome::Rejected);
    assert_eq!(cellix_review::staged_count(dir.path()), 0);
    assert_eq!(a.state.window.source_message().0, "A private draft");
    assert_eq!(b.state.window.source_message().0, "Another window");
    assert!(!b.grid.text().contains("private"));
    mark(&mut a, crate::source::STAGE_FROM_RIGHT);
    settle(&mut core, &mut [&mut a, &mut b]);
    assert_eq!(cellix_review::staged_count(dir.path()), 1);
    assert!(b.grid.text().contains("STAGED CHANGES"));
    assert_eq!((a.frames, b.frames), (0, 0));
}

#[test]
fn state_source_only_the_asking_window_can_answer_discard() {
    let (dir, mut core, text) = repo(4, 2);
    let mut a = StateClient::attach(&mut core, (100, 30));
    let mut b = StateClient::attach(&mut core, (100, 30));
    settle(&mut core, &mut [&mut a, &mut b]);
    show(&mut core, &mut a);
    show(&mut core, &mut b);
    mark(&mut a, crate::source::DISCARD_FROM_RIGHT);
    settle(&mut core, &mut [&mut a, &mut b]);
    assert!(a.grid.text().contains("Discard changes"));
    assert!(!b.grid.text().contains("Discard changes"));
    let id = a.state.replica.questions.last().unwrap().id;
    let out = b.state.window.act_on(
        &b.state.replica,
        id,
        Action::AnswerSeen { index: 1, ms: 1000 },
    );
    b.out(out);
    settle(&mut core, &mut [&mut a, &mut b]);
    assert_eq!(b.replies.last().unwrap().outcome, Outcome::Rejected);
    assert_eq!(
        std::fs::read_to_string(dir.path().join("long.txt")).unwrap(),
        text
    );
    press_word(&mut a, "[Discard]");
    settle(&mut core, &mut [&mut a, &mut b]);
    assert!(!a.grid.text().contains("Discard changes"));
    assert_eq!(
        std::fs::read_to_string(dir.path().join("long.txt")).unwrap(),
        "row 000\nrow 001\nrow 002\nrow 003\n"
    );
}

#[test]
fn state_source_rejects_oversized_watches_and_keeps_older_connections_on_their_route() {
    let (_dir, mut core, _) = repo(4, 2);
    let mut a = StateClient::attach(&mut core, (100, 30));
    let mut previous = StateClient::attach_at(&mut core, (100, 30), cellix_wire::source::SINCE - 1);
    let (server, mut conn) = cellix_wire::Pipe::pair();
    conn.send(&hello(12, cellix_wire::state::VERSION, (100, 30)))
        .unwrap();
    core.connect(server).unwrap();
    let mut frame = FrameClient {
        conn,
        mirror: grid::Mirror::new(),
        bitmaps: ledger::Held::new(),
        copied: vec![],
    };
    settle(&mut core, &mut [&mut a, &mut previous]);
    for (client, rows) in [
        (&mut a, u32::MAX),
        (&mut previous, cellix_wire::source::MOST_ROWS as u32),
    ] {
        let out =
            client
                .state
                .window
                .act_on(&client.state.replica, SHELL, Action::WatchSource { rows });
        client.out(out);
    }
    settle(&mut core, &mut [&mut a, &mut previous]);
    assert_eq!(a.replies.last().unwrap().outcome, Outcome::Rejected);
    assert_eq!(previous.replies.last().unwrap().outcome, Outcome::Rejected);
    show(&mut core, &mut a);
    assert_eq!(frame.take(), 0);
    assert!(frame.mirror.grid().width() > 0);
    assert_eq!(core.state_clients(), 2);
    assert_eq!(a.frames, 0);
}

#[test]
fn state_source_slow_link_never_applies_a_second_press_to_the_replacement_row() {
    for size in [(40, 30), (88, 30)] {
        let (dir, mut core, _) = repo(4, 2);
        let (server, mut conn, hold) = super::tests::slow_pipe(false);
        conn.send(&hello(
            cellix_wire::MINOR,
            cellix_wire::state::VERSION,
            size,
        ))
        .unwrap();
        core.connect(Box::new(server)).unwrap();
        let mut a = StateClient::over(conn, size);
        settle(&mut core, &mut [&mut a]);
        show(&mut core, &mut a);
        hold.hold();
        mark(&mut a, crate::source::STAGE_FROM_RIGHT);
        for _ in 0..8 {
            assert!(!core.step(Instant::now()).ended);
        }
        assert!(hold.waits() > 0);
        assert_eq!(cellix_review::staged_count(dir.path()), 1);
        assert!(!a.grid.text().contains("STAGED CHANGES"));
        mark(&mut a, crate::source::STAGE_FROM_RIGHT);
        hold.release();
        settle(&mut core, &mut [&mut a]);
        assert_eq!(cellix_review::staged_count(dir.path()), 1);
        assert!(a.grid.text().contains("STAGED CHANGES"));
        assert!(a.replies.iter().any(|r| r.outcome == Outcome::Rejected));
        assert_eq!(a.frames, 0);
    }
}
