//! The state route (#115 step 3) through the real codec: a window that draws its own grid
//! from the workspace's data, beside frame clients, and the same actions taken on both.

use super::state_harness::*;
use super::*;
use cellix_wire::Pipe;

#[test]
fn a_state_window_pastes_paths_files_and_pictures_into_its_own_document() {
    let (dir, mut core) = two_files();
    let mut frame = FrameClient::attach(&mut core, (80, 14));
    let mut state = StateClient::attach(&mut core, (80, 14));
    settle(&mut core, &mut [&mut state]);
    frame.take();
    state.press_tab("other.txt");
    let mut picture = Vec::new();
    image::RgbImage::new(4, 3)
        .write_to(
            &mut std::io::Cursor::new(&mut picture),
            image::ImageFormat::Png,
        )
        .unwrap();
    let client = &mut state.state;
    let out = client.window.paste_data(
        &mut client.replica,
        Paste::Paths(vec!["first file".into()]),
        &cellix_render::CellMeasure,
    );
    state.out(out);
    settle(&mut core, &mut [&mut state]);
    assert_eq!(buffer_text(&core, "other.txt"), "first\\ filealpha\n");
    let client = &mut state.state;
    let out = client.window.paste_data(
        &mut client.replica,
        Paste::Picture(cellix_wire::Picture {
            mime: "image/png".into(),
            bytes: picture,
        }),
        &cellix_render::CellMeasure,
    );
    state.out(out);
    settle(&mut core, &mut [&mut state]);
    let text = buffer_text(&core, "other.txt");
    let saved = text
        .strip_prefix("first\\ file")
        .unwrap()
        .strip_suffix("alpha\n")
        .unwrap();
    assert!(saved.ends_with(".png"), "{text}");
    assert_eq!(image::open(saved).unwrap().width(), 4);

    // The paste scrolls to the end of the path. Bring column zero back
    // into view and leave the caret elsewhere before choosing the drop.
    let (x, y) = state.grid.cursor.expect("caret after the pasted path");
    assert_eq!(state.grid.cell(x - 1, y).symbol, "g");
    assert_eq!(state.grid.cell(x, y).symbol, "a");
    state.key(cellix_wire::Key::Home, false);
    state.key(cellix_wire::Key::Right, false);
    settle(&mut core, &mut [&mut state]);

    // Drop a remote file at the start of the row, away from the caret.
    let client = &mut state.state;
    let y = client.window.layout().panes[0].y;
    let left = client.window.panes[0].code_column();
    assert_eq!(state.grid.cursor, Some((left + 1, y)));
    let file = cellix_wire::FileItem {
        name: "kept.txt".into(),
        bytes: b"kept bytes".to_vec(),
    };
    let out = client.window.drop_items(
        &mut client.replica,
        (left.into(), y.into()),
        &[Dropped::File(file)],
    );
    state.out(out);
    settle(&mut core, &mut [&mut state]);
    let after = buffer_text(&core, "other.txt");
    let path = after.strip_suffix(&text).unwrap();
    assert_eq!(std::fs::read(path).unwrap(), b"kept bytes");
    assert!(dir.path().join(".cellix/pasted/.gitignore").exists());
    assert_eq!(buffer_text(&core, "notes.txt"), "one\ntwo\nthree\n");
    assert!(state.state.problems.is_empty());
}

#[test]
fn a_state_window_never_pastes_an_upload_reply_into_a_new_tab() {
    let (_dir, mut core) = two_files();
    let mut state = StateClient::attach(&mut core, (80, 14));
    settle(&mut core, &mut [&mut state]);
    let client = &mut state.state;
    let file = cellix_wire::FileItem {
        name: "delayed.txt".into(),
        bytes: vec![1, 2, 3],
    };
    let out = client.window.paste_data(
        &mut client.replica,
        Paste::Files(vec![file]),
        &cellix_render::CellMeasure,
    );
    state.out(out);
    state.press_tab("other.txt");
    settle(&mut core, &mut [&mut state]);
    assert!(
        state
            .state
            .window
            .said
            .as_deref()
            .is_some_and(|s| s.contains("selection changed"))
    );
    assert_eq!(buffer_text(&core, "notes.txt"), "one\ntwo\nthree\n");
    assert_eq!(buffer_text(&core, "other.txt"), "alpha\n");
}

#[test]
fn a_state_windows_untargeted_paste_and_drop_never_use_a_frame_views_focus() {
    let (_dir, mut core) = two_files();
    let mut frame = FrameClient::attach(&mut core, (60, 12));
    let mut state = StateClient::attach(&mut core, (60, 12));
    settle(&mut core, &mut [&mut state]);
    frame.take();
    state.send(&ClientMsg::Paste(Paste::Paths(vec!["other.txt".into()])));
    state.send(&ClientMsg::Drop {
        x: 8.0,
        y: 1.0,
        items: vec![Dropped::Text("dropped".into())],
    });
    settle(&mut core, &mut [&mut state]);
    assert_eq!(buffer_text(&core, "notes.txt"), "one\ntwo\nthree\n");
    assert_eq!(buffer_text(&core, "other.txt"), "alpha\n");
    frame.typed(&mut core, "frame");
    assert_eq!(buffer_text(&core, "notes.txt"), "frameone\ntwo\nthree\n");
}

/// A client that offers state is sent the workspace's data and draws it itself: the file's
/// lines and the tabs are in its own grid, a typed letter shows there before the server has
/// answered, and in all of it the server draws no grid and sends no frame.
#[test]
fn a_state_client_is_sent_data_and_no_grid_is_drawn_for_it() {
    let (_dir, mut core) = two_files();
    let mut client = StateClient::attach(&mut core, (60, 12));
    settle(&mut core, &mut [&mut client]);
    assert!(client.state.replica.started(), "{:?}", client.said);
    assert_eq!(client.frames, 0);
    let text = text_of(&client.grid);
    assert!(
        text.contains("notes.txt") && text.contains("other.txt"),
        "{text}"
    );
    assert!(text.contains("one") && text.contains("three"), "{text}");
    client.typed("ab");
    assert!(
        text_of(&client.grid).contains("abone"),
        "shown before any answer"
    );
    settle(&mut core, &mut [&mut client]);
    assert_eq!(buffer_text(&core, "notes.txt"), "abone\ntwo\nthree\n");
    assert_eq!(client.state.window.pending(), 0);
    assert!(text_of(&client.grid).contains("abone"));
    assert!(
        tabs_of(&client.grid).contains(&("notes.txt".to_string(), true, true)),
        "in front, and unsaved: {:?}",
        tabs_of(&client.grid)
    );
    assert_eq!(core.grid_draws(), 0, "no grid drawn for a state client");
    assert_eq!(client.frames, 0);
    assert!(
        client.state.problems.is_empty(),
        "{:?}",
        client.state.problems
    );
    // Idle: nothing more goes out.
    let before = client.state.replica.seq;
    settle(&mut core, &mut [&mut client]);
    assert_eq!(
        client.state.replica.seq, before,
        "an idle view is sent nothing"
    );
}

/// The same scripted actions taken on a frame client and on a state client, each against a
/// workspace of its own, leave the same files on disk and in the buffers, press the same
/// tabs, copy the same text and show the same tab facts; the frame route drew grids and the
/// state route none.
#[test]
fn the_same_actions_on_frames_and_on_state_leave_the_same_workspace() {
    let (frame_dir, mut frame_core) = two_files();
    let (state_dir, mut state_core) = two_files();
    let mut frame = FrameClient::attach(&mut frame_core, (100, 30));
    frame.settle(&mut frame_core);
    let mut state = StateClient::attach(&mut state_core, (100, 30));
    settle(&mut state_core, &mut [&mut state]);

    let facts = |frame: &FrameClient, state: &StateClient| {
        let mut f = tabs_of(frame.mirror.grid());
        let mut s = tabs_of(&state.grid);
        f.sort();
        s.sort();
        (f, s)
    };
    let (f, s) = facts(&frame, &state);
    assert_eq!(f, s, "the same tabs, in front and unsaved alike");

    // A press on the other file's tab, then typing and saving there.
    frame.press_tab(&mut frame_core, "other.txt");
    state.press_tab("other.txt");
    settle(&mut state_core, &mut [&mut state]);
    assert_eq!(state.label_of_active().as_deref(), Some("other.txt"));
    let (f, s) = facts(&frame, &state);
    assert_eq!(f, s, "the press picked the same tab");
    frame.typed(&mut frame_core, "be");
    state.typed("be");
    settle(&mut state_core, &mut [&mut state]);
    let (f, s) = facts(&frame, &state);
    assert_eq!(f, s, "both unsaved");
    frame.key(&mut frame_core, Key::Char('s'), true);
    state.key(Key::Char('s'), true);
    settle(&mut state_core, &mut [&mut state]);

    // Back to the notes, a new line put in at the top, and everything copied. The frame
    // route offers words while typing, which the state window doesn't yet (#115 step 4):
    // Escape closes the offer there and does nothing here.
    frame.press_tab(&mut frame_core, "notes.txt");
    state.press_tab("notes.txt");
    settle(&mut state_core, &mut [&mut state]);
    for (key, ctrl) in [(Key::Enter, false), (Key::Up, false)] {
        frame.key(&mut frame_core, key, ctrl);
        state.key(key, ctrl);
    }
    frame.typed(&mut frame_core, "top");
    frame.key(&mut frame_core, Key::Esc, false);
    state.typed("top");
    state.key(Key::Esc, false);
    frame.key(&mut frame_core, Key::Char('a'), true);
    frame.key(&mut frame_core, Key::Char('c'), true);
    state.key(Key::Char('a'), true);
    state.key(Key::Char('c'), true);
    settle(&mut state_core, &mut [&mut state]);

    let (f, s) = facts(&frame, &state);
    assert_eq!(f, s);
    assert_eq!(frame.copied, state.copied, "the same text copied");
    assert_eq!(state.copied, ["top\none\ntwo\nthree\n"]);
    for name in ["notes.txt", "other.txt"] {
        assert_eq!(
            std::fs::read_to_string(frame_dir.path().join(name)).unwrap(),
            std::fs::read_to_string(state_dir.path().join(name)).unwrap(),
            "{name} on disk"
        );
        assert_eq!(
            buffer_text(&frame_core, name),
            buffer_text(&state_core, name),
            "{name} in the workspace"
        );
    }
    assert_eq!(
        std::fs::read_to_string(state_dir.path().join("other.txt")).unwrap(),
        "bealpha\n"
    );
    assert!(frame_core.grid_draws() > 0);
    assert_eq!(state_core.grid_draws(), 0);
    assert!(
        state.state.problems.is_empty(),
        "{:?}",
        state.state.problems
    );
}

/// Two state windows on one workspace each watch their own document: an edit to one is sent
/// as text only to the window watching it, and as a tab's unsaved mark to both.
#[test]
fn each_window_is_sent_only_what_it_watches() {
    let (_dir, mut core) = two_files();
    let mut a = StateClient::attach(&mut core, (60, 12));
    let mut b = StateClient::attach(&mut core, (60, 12));
    settle(&mut core, &mut [&mut a, &mut b]);
    b.press_tab("other.txt");
    settle(&mut core, &mut [&mut a, &mut b]);
    assert!(
        b.state
            .replica
            .doc(a.state.window.active().unwrap())
            .is_none(),
        "b let go of notes"
    );
    a.typed("x");
    settle(&mut core, &mut [&mut a, &mut b]);
    let notes = a.state.window.active().unwrap();
    assert_eq!(a.state.replica.doc(notes).unwrap().line(0), Some("xone"));
    assert!(
        b.state.replica.doc(notes).is_none(),
        "b is sent no text of notes"
    );
    assert_eq!(
        tabs_of(&b.grid),
        [
            ("other.txt".to_string(), true, false),
            ("notes.txt".to_string(), false, true)
        ]
    );
    assert!(text_of(&b.grid).contains("alpha"));
    assert_eq!(core.grid_draws(), 0);
}

/// A lost batch is a gap: the window asks again, is sent a snapshot, and holds what the
/// workspace holds.
#[test]
fn a_lost_batch_is_repaired_by_a_snapshot() {
    let (_dir, mut core) = two_files();
    let mut client = StateClient::attach(&mut core, (60, 12));
    settle(&mut core, &mut [&mut client]);
    client.typed("a");
    client.drop_next = true;
    settle(&mut core, &mut [&mut client]);
    client.typed("b");
    settle(&mut core, &mut [&mut client]);
    assert!(
        matches!(client.state.problems.first(), Some(Problem::Gap { .. })),
        "{:?}",
        client.state.problems
    );
    let notes = client.state.window.active().unwrap();
    assert_eq!(
        client.state.replica.doc(notes).unwrap().line(0),
        Some("abone"),
        "repaired"
    );
    assert_eq!(buffer_text(&core, "notes.txt"), "abone\ntwo\nthree\n");
    assert_eq!(client.state.window.pending(), 0);
}

/// A client of 1.12 or one that doesn't offer state is sent frames as before, beside a state
/// client on the same workspace.
#[test]
fn an_older_or_plain_client_gets_frames_beside_a_state_client() {
    let (_dir, mut core) = two_files();
    let mut state = StateClient::attach(&mut core, (60, 12));
    let mut clients = Vec::new();
    for (minor, offer) in [(12, cellix_wire::state::VERSION), (cellix_wire::MINOR, 0)] {
        let (server, mut conn) = Pipe::pair();
        conn.send(&hello(minor, offer, (60, 12))).unwrap();
        core.connect(server).unwrap();
        clients.push(FrameClient {
            conn,
            mirror: grid::Mirror::new(),
            bitmaps: ledger::Held::new(),
            copied: Vec::new(),
        });
    }
    for _ in 0..4 {
        core.step(Instant::now());
        state.take();
        for client in &mut clients {
            assert_eq!(client.take(), 0);
        }
    }
    for client in &clients {
        assert!(text_of(client.mirror.grid()).contains("notes.txt"));
    }
    assert_eq!(core.state_clients(), 1);
    assert_eq!(state.frames, 0);
}

/// A window that goes and comes back starts again from a new epoch's snapshot, with what
/// was done meanwhile.
#[test]
fn a_window_that_comes_back_starts_from_a_new_snapshot() {
    let (_dir, mut core) = two_files();
    let mut client = StateClient::attach(&mut core, (60, 12));
    settle(&mut core, &mut [&mut client]);
    let first = client.state.replica.epoch;
    drop(client);
    core.step(Instant::now());
    assert_eq!(core.clients(), 0);
    let notes = core.app().state_shell().active.unwrap();
    core.app_mut()
        .state_edit(notes, 0, 0, "meanwhile ")
        .unwrap();
    let mut again = StateClient::attach(&mut core, (60, 12));
    settle(&mut core, &mut [&mut again]);
    assert_ne!(again.state.replica.epoch, first);
    assert!(text_of(&again.grid).contains("meanwhile one"));
}

/// A frame window and a state window type at once into one file, the state window's letters
/// composed against text that hasn't the other's yet: both land where each was typed, and
/// the state window ends holding what the workspace holds.
#[test]
fn two_writers_far_apart_both_land() {
    let (_dir, mut core) = two_files();
    let mut frame = FrameClient::attach(&mut core, (100, 30));
    let mut state = StateClient::attach(&mut core, (60, 12));
    settle(&mut core, &mut [&mut state]);
    frame.take();
    // The state window's caret to the end of "three".
    state.key(Key::Down, false);
    state.key(Key::Down, false);
    state.key(Key::End, false);
    // Both type before either hears of the other.
    frame
        .conn
        .send(&ClientMsg::Input(Input::Text("AB".into())))
        .unwrap();
    state.typed("!");
    settle(&mut core, &mut [&mut state]);
    let notes = state.state.window.active().unwrap();
    assert_eq!(buffer_text(&core, "notes.txt"), "ABone\ntwo\nthree!\n");
    let doc = state.state.replica.doc(notes).unwrap();
    assert_eq!(
        (0..3).map(|n| doc.line(n).unwrap()).collect::<Vec<_>>(),
        ["ABone", "two", "three!"]
    );
    assert_eq!(state.state.window.pending(), 0);
    assert!(
        state.state.problems.is_empty(),
        "{:?}",
        state.state.problems
    );
}

/// An edit that overlaps another's, sent against an older revision, is refused as a
/// conflict, and the window shows what the workspace kept.
#[test]
fn an_overlapping_edit_is_a_conflict() {
    let (_dir, mut core) = two_files();
    let mut state = StateClient::attach(&mut core, (60, 12));
    settle(&mut core, &mut [&mut state]);
    let notes = state.state.window.active().unwrap();
    // Someone else replaces "one" before this window's delete of its "o" arrives.
    core.app_mut().state_edit(notes, 0, 3, "ONE").unwrap();
    state.key(Key::Delete, false);
    settle(&mut core, &mut [&mut state]);
    assert_eq!(buffer_text(&core, "notes.txt"), "ONE\ntwo\nthree\n");
    assert_eq!(state.state.replica.doc(notes).unwrap().line(0), Some("ONE"));
    assert_eq!(state.state.window.pending(), 0);
}

/// Scrolling a long file asks for the lines coming into view, a screen at a time, and the
/// window keeps only about three screens of it.
#[test]
fn scrolling_asks_for_lines_and_keeps_few() {
    let long: String = (0..2000).map(|n| format!("line {n:04}\n")).collect();
    let (_dir, mut core) = core_with(&[("long.txt", &long)]);
    let mut client = StateClient::attach(&mut core, (60, 12));
    settle(&mut core, &mut [&mut client]);
    for _ in 0..200 {
        client.input(Input::Mouse {
            kind: MouseKind::ScrollDown,
            steps: 1,
            x: 10.0,
            y: 5.0,
            mods: Mods::default(),
        });
        settle(&mut core, &mut [&mut client]);
    }
    let text = text_of(&client.grid);
    assert!(text.contains("line 0600"), "{text}");
    assert!(!text.contains('…'), "every line in view is held: {text}");
    let doc = client
        .state
        .replica
        .doc(client.state.window.active().unwrap())
        .unwrap();
    assert!(
        doc.held_bytes() <= 40 * 10,
        "{} bytes held",
        doc.held_bytes()
    );
    assert_eq!(core.grid_draws(), 0);
}

/// Copying a file larger than a batch may carry: its lines come in batches each within the
/// budget, whatever the selection, the whole text reaches the clipboard, and the window
/// holds a screen's worth once it's copied. All of it went in one batch, which past 64 MiB a
/// frame can't carry and the client was dropped (Codex's batch 2 review, 9).
#[test]
fn a_large_copy_comes_in_batches_within_the_budget() {
    let text: String = (0..300_000).map(|n| format!("line {n:06}\n")).collect();
    assert!(text.len() > 4 * state::BATCH_TEXT_MOST);
    let (_dir, mut core) = core_with(&[("big.txt", &text)]);
    let mut client = StateClient::attach(&mut core, (60, 12));
    // The file is read in by then.
    settle_until(&mut core, &mut [&mut client], |c| {
        let shell = &c[0].state.replica.shell;
        shell
            .tabs
            .iter()
            .any(|t| t.path == "big.txt" && !t.incomplete)
            && (c[0].state.replica.doc(shell.tabs[0].id)).is_some_and(|d| d.head.bytes == 3_600_000)
    });
    client.key(Key::Char('a'), true);
    client.key(Key::Char('c'), true);
    settle_until(&mut core, &mut [&mut client], |c| !c[0].copied.is_empty());
    assert_eq!(client.copied.len(), 1);
    assert!(
        client.copied[0] == text,
        "{} of {} bytes copied, ending {:?}",
        client.copied[0].len(),
        text.len(),
        &client.copied[0][client.copied[0].len().saturating_sub(40)..]
    );
    assert!(
        client.largest < state::BATCH_TEXT_MOST + 64 * 1024,
        "a batch of {} bytes",
        client.largest
    );
    settle(&mut core, &mut [&mut client]);
    let held = client.state.replica.held_bytes();
    assert!(held < 64 * 1024, "{held} bytes held after the copy");
    assert!(
        client.state.problems.is_empty(),
        "{:?}",
        client.state.problems
    );
}

/// One line longer than a batch may carry isn't sent in one past what a frame holds: it's
/// refused, said in the window, and what's around it still comes. It went whole in one batch,
/// which past 64 MiB a frame can't carry and the client was dropped (Codex's batch 6 review,
/// 9).
#[test]
fn a_line_too_long_for_a_batch_is_refused_and_said() {
    let mut text: String = (0..20).map(|n| format!("line {n:02}\n")).collect();
    text.push_str(&"x".repeat(state::BATCH_TEXT_MOST + 128 * 1024));
    text.push('\n');
    text.extend((21..40).map(|n| format!("line {n:02}\n")));
    // A window from 1.30 is told which document and line; one from before, only why.
    for (minor, named) in [(cellix_wire::MINOR, true), (29, false)] {
        let (_dir, mut core) = core_with(&[("long.txt", &text)]);
        let mut client = StateClient::attach_at(&mut core, (160, 12), minor);
        settle_until(&mut core, &mut [&mut client], |c| {
            let shell = &c[0].state.replica.shell;
            shell
                .tabs
                .iter()
                .any(|t| t.path == "long.txt" && !t.incomplete)
                && (c[0].state.replica.doc(shell.tabs[0].id))
                    .is_some_and(|d| d.head.bytes == text.len() as u64)
        });
        client.key(Key::Char('a'), true);
        client.key(Key::Char('c'), true);
        settle(&mut core, &mut [&mut client]);
        assert!(
            client.largest < state::BATCH_TEXT_MOST + 64 * 1024,
            "a batch of {} bytes",
            client.largest
        );
        assert!(client.copied.is_empty(), "nothing copied without line 21");
        let foot = client.grid.text();
        assert!(foot.contains("Line 21 of long.txt is too long"), "{foot}");
        let doc = client
            .state
            .replica
            .doc(client.state.window.active().unwrap())
            .unwrap();
        assert!(doc.line(22).is_some() || doc.line(19).is_some());
        assert!(
            client.state.problems.is_empty(),
            "{:?}",
            client.state.problems
        );
        let refusals: Vec<_> = (client.replies.iter())
            .filter(|r| r.serial == 0)
            .map(|r| r.refused.clone())
            .collect();
        assert!(!refusals.is_empty());
        for refused in refusals {
            match refused {
                Some(refused) => {
                    assert!(
                        named,
                        "a window from before 1.30 is sent no more than it reads"
                    );
                    assert_eq!(Some(refused.id), client.state.window.active());
                    assert_eq!(refused.lines, cellix_wire::state::Lines::new(20, 21));
                }
                None => assert!(!named, "a window from 1.30 is told what it's about"),
            }
        }
    }
}

/// The rest of a file arriving sends it afresh, with the letter just typed in it: that letter
/// wasn't refused, so the caret stays after it.
#[test]
fn typing_as_a_file_finishes_loading_keeps_its_letters_in_order() {
    let (_dir, mut core) = core_with(&[("book.txt", "first\n")]);
    let mut client = StateClient::attach(&mut core, (113, 29));
    settle(&mut core, &mut [&mut client]);
    let mut text = String::from("first\n");
    for (i, c) in "QWERTY".chars().enumerate() {
        client.key(Key::Char(c), false);
        core.app_mut().finish_loading_for_test("more\n");
        settle(&mut core, &mut [&mut client]);
        text.insert(i, c);
        text.push_str("more\n");
        let id = client.state.window.active().unwrap();
        assert_eq!(core.app().state_buffer(id).unwrap().text(), text);
    }
    assert!(text_of(&client.grid).contains("QWERTYfirst"));
}

/// The trace's typing and wheel cases on the state route (docs/plans/client-drawing.md §1):
/// the 10.4 MB file of 160,000 lines in a 113 × 29 window, ten letters and ten notches, with
/// the bytes both ways as the wire frames them, plain and deflated as on a remote link, and
/// how long each takes to show in the window's own grid. Printed for the step's report; the
/// bounds only keep it from growing unseen.
#[test]
fn the_trace_on_the_state_route() {
    let big: String = (0..160_000)
        .map(|i: u64| {
            format!(
                "LINEROW{i:06} sample {:016} abcdefghijklmnopqrstuvwxyz\n",
                i * i
            )
        })
        .collect();
    assert_eq!(big.len(), 10_400_000);
    let (_dir, mut core) = core_with(&[("book.txt", &big)]);
    let mut client = StateClient::attach(&mut core, (113, 29));
    // The file is read in the background, its first part first.
    settle_until(&mut core, &mut [&mut client], |c| {
        text_of(&c[0].grid).contains("LINEROW000000")
    });
    let opened = (client.up, client.down);
    let median = |mut v: Vec<f64>| {
        v.sort_by(f64::total_cmp);
        v[v.len() / 2]
    };
    let p95 = |mut v: Vec<f64>| {
        v.sort_by(f64::total_cmp);
        v[(v.len() * 95).div_ceil(100) - 1]
    };
    let mut key_bytes = [Vec::new(), Vec::new()];
    let mut key_ms = Vec::new();
    for c in "QWERTYUIOP".chars() {
        let before = (client.up, client.down);
        let start = Instant::now();
        client.key(Key::Char(c), false);
        key_ms.push(start.elapsed().as_secs_f64() * 1000.0);
        let shown = text_of(&client.grid);
        assert!(
            shown.contains(&format!("{c}LINEROW000000")),
            "{shown}\n{:?} {:?}",
            client.state.problems,
            client.said
        );
        settle(&mut core, &mut [&mut client]);
        for (link, bytes) in key_bytes.iter_mut().enumerate() {
            bytes.push(
                (client.up[link] - before.0[link] + client.down[link] - before.1[link]) as f64,
            );
        }
    }
    let before = (client.up, client.down);
    let mut notch_ms = Vec::new();
    for _ in 0..10 {
        let start = Instant::now();
        client.input(Input::Mouse {
            kind: MouseKind::ScrollDown,
            steps: 1,
            x: 67.0,
            y: 13.0,
            mods: Mods::default(),
        });
        notch_ms.push(start.elapsed().as_secs_f64() * 1000.0);
        settle(&mut core, &mut [&mut client]);
    }
    let notch: Vec<f64> = (0..2)
        .map(|link| {
            (client.up[link] - before.0[link] + client.down[link] - before.1[link]) as f64 / 10.0
        })
        .collect();
    let shown = text_of(&client.grid);
    assert!(shown.contains("LINEROW000030"), "{shown}");
    let rows: Vec<&str> = shown.lines().collect();
    let text_rows = &rows[1..rows.len() - 1];
    assert!(
        text_rows.iter().all(|row| !row.contains('…')),
        "every line in view is held: {shown}"
    );
    eprintln!(
        "state trace: open {}+{} B plain, {}+{} B remote; key median {} B plain, {} B remote; \
         notch {:.0} B plain, {:.0} B remote amortized; local echo p95 {:.3} ms, notch p95 \
         {:.3} ms (this build); grid draws {}",
        opened.0[0],
        opened.1[0],
        opened.0[1],
        opened.1[1],
        median(key_bytes[0].clone()),
        median(key_bytes[1].clone()),
        notch[0],
        notch[1],
        p95(key_ms),
        p95(notch_ms),
        core.grid_draws()
    );
    assert_eq!(core.grid_draws(), 0);
    assert!(median(key_bytes[0].clone()) < 400.0);
    assert!(
        median(key_bytes[1].clone()) <= 100.0,
        "the plan's target per letter"
    );
    assert!(notch[1] <= 120.0, "the plan's target per notch");
    assert!(
        opened.1[1] < 12 * 1024,
        "opening sends a screen, not the file"
    );
}

/// A window from 1.31 is sent the highlighter's colours of the lines it watches, and draws
/// them in its theme; after an edit, the lines' colours at the new revision. One from 1.30 is
/// sent none, since it couldn't read them.
#[test]
fn a_window_is_sent_its_codes_colours_from_1_31() {
    use cellix_wire::state::Token;
    let text = "fn main() {\n    let x = 1;\n}\n";
    for minor in [cellix_wire::MINOR, 30] {
        let (_dir, mut core) = core_with(&[("main.rs", text)]);
        let mut client = StateClient::attach_at(&mut core, (60, 12), minor);
        settle(&mut core, &mut [&mut client]);
        let id = client.state.window.active().unwrap();
        let doc = client.state.replica.doc(id).unwrap();
        let tokens = |client: &StateClient, line| -> Vec<(u32, u32, Token)> {
            let doc = client.state.replica.doc(id).unwrap();
            (doc.colours(line).iter())
                .map(|r| (r.start, r.end, r.token))
                .collect()
        };
        assert_eq!(doc.line(0), Some("fn main() {"));
        if minor < 31 {
            assert!(tokens(&client, 0).is_empty() && tokens(&client, 1).is_empty());
            assert!(client.state.problems.is_empty());
            continue;
        }
        assert!(
            tokens(&client, 0).contains(&(0, 2, Token::Keyword)),
            "{:?}",
            tokens(&client, 0)
        );
        assert!(
            tokens(&client, 1).contains(&(4, 7, Token::Keyword)),
            "{:?}",
            tokens(&client, 1)
        );
        let theme = cellix_components::theme::Theme::named(None);
        let (x, y) = (0..client.grid.height())
            .find_map(|y| (client.grid.row_text(y).find("fn main")).map(|x| (x as u16, y)))
            .expect("the line drawn");
        assert_eq!(client.grid.cell(x, y).style.fg, theme.keyword);
        // A line put above: the colours are of the new revision, and still the keyword's.
        client.key(Key::Enter, false);
        settle(&mut core, &mut [&mut client]);
        let doc = client.state.replica.doc(id).unwrap();
        assert_eq!(doc.line(1), Some("fn main() {"));
        assert!(
            tokens(&client, 1).contains(&(0, 2, Token::Keyword)),
            "{:?}",
            tokens(&client, 1)
        );
        assert!(tokens(&client, 0).is_empty(), "{:?}", tokens(&client, 0));
        assert!(client.state.problems.is_empty());
    }
}

/// A file past the highlighter's whole-file limit is coloured as the frame route colours it,
/// a window of its text at a time, asked of the worker: the lines at its top, and those far
/// down once the window is scrolled there.
#[test]
fn a_large_files_colours_come_a_window_at_a_time() {
    use cellix_wire::state::Token;
    let text: String = (0..200_000).map(|n| format!("fn f{n}() {{}}\n")).collect();
    assert!(text.len() > cellix_lang::MAX_HIGHLIGHT_BYTES);
    let (_dir, mut core) = core_with(&[("big.rs", &text)]);
    let mut client = StateClient::attach(&mut core, (60, 12));
    let keyword = |c: &StateClient, line: u32| {
        let doc = c
            .state
            .window
            .active()
            .and_then(|id| c.state.replica.doc(id));
        doc.is_some_and(|d| {
            (d.colours(line).iter()).any(|r| (r.start, r.end, r.token) == (0, 2, Token::Keyword))
        })
    };
    settle_until(&mut core, &mut [&mut client], |c| keyword(&*c[0], 0));
    for _ in 0..30 {
        client.input(Input::Mouse {
            kind: MouseKind::ScrollDown,
            steps: 255,
            x: 10.0,
            y: 5.0,
            mods: Mods::default(),
        });
        settle(&mut core, &mut [&mut client]);
    }
    let top = text_of(&client.grid)
        .lines()
        .find_map(|row| {
            let at = row.find("fn f")?;
            row[at + 4..].split('(').next()?.parse::<u32>().ok()
        })
        .expect("a line drawn");
    assert!(top > 15_000, "scrolled to {top}");
    settle_until(&mut core, &mut [&mut client], |c| keyword(&*c[0], top));
    let theme = cellix_components::theme::Theme::named(None);
    let y = (0..client.grid.height())
        .find(|y| client.grid.row_text(*y).contains(&format!("fn f{top}(")))
        .unwrap();
    let x = client.grid.row_text(y).find("fn f").unwrap() as u16;
    assert_eq!(client.grid.cell(x, y).style.fg, theme.keyword);
}

/// After an edit a window is sent the colours only of the lines whose colours changed, the
/// rest having moved with their lines in its replica as the server moved its record of them:
/// a letter typed is one line, and a file no highlighter reads is sent none.
#[test]
fn an_edit_sends_only_the_colours_that_changed() {
    let text: String = (0..40).map(|n| format!("fn f{n}() {{}}\n")).collect();
    let (_dir, mut core) = core_with(&[("main.rs", &text), ("notes.txt", "one\ntwo\n")]);
    let mut client = StateClient::attach(&mut core, (60, 12));
    settle(&mut core, &mut [&mut client]);
    assert!(client.colour_lines >= 10, "{} lines", client.colour_lines);
    let before = client.colour_lines;
    client.key(Key::Char('x'), false);
    settle(&mut core, &mut [&mut client]);
    assert_eq!(client.colour_lines - before, 1, "the line typed in");
    // A new line put in moves those after it: only the two lines it touched are sent.
    let before = client.colour_lines;
    client.key(Key::Enter, false);
    settle(&mut core, &mut [&mut client]);
    assert!(
        client.colour_lines - before <= 2,
        "{}",
        client.colour_lines - before
    );
    let id = client.state.window.active().unwrap();
    let doc = client.state.replica.doc(id).unwrap();
    let keyword = |line| (doc.colours(line).iter()).any(|r| r.start == 0 && r.end == 2);
    assert!((2..10).all(keyword), "the lines after it keep theirs");
    assert!(client.state.problems.is_empty());
    client.press_tab("notes.txt");
    let before = client.colour_lines;
    settle(&mut core, &mut [&mut client]);
    assert_eq!(client.colour_lines, before, "plain text has no colours");
}

/// A window keeps a line's colours through an edit in it till it's told of others, so it's told
/// of a line that has none any more, in a file that no highlighter reads too.
#[test]
fn a_line_left_without_colours_by_an_edit_is_told_so() {
    use cellix_wire::state::Token;
    let (_dir, mut core) = core_with(&[("notes.txt", "(a)\n(b\n")]);
    let mut client = StateClient::attach(&mut core, (60, 12));
    settle(&mut core, &mut [&mut client]);
    let id = client.state.window.active().unwrap();
    let runs = |client: &StateClient, line| {
        let doc = client.state.replica.doc(id).unwrap();
        (doc.colours(line).iter())
            .map(|r| (r.start, r.token))
            .collect::<Vec<_>>()
    };
    let deep = Token::Bracket;
    assert_eq!(runs(&client, 0), [(0, deep(0)), (2, deep(0))]);
    assert_eq!(runs(&client, 1), [(0, Token::Stray)]);
    // The first one taken away leaves the other with no partner.
    client.key(Key::Delete, false);
    settle(&mut core, &mut [&mut client]);
    assert_eq!(runs(&client, 0), [(1, Token::Stray)]);
    client.key(Key::End, false);
    client.key(Key::Backspace, false);
    settle(&mut core, &mut [&mut client]);
    assert_eq!(buffer_text(&core, "notes.txt"), "a\n(b\n");
    assert_eq!(runs(&client, 0), []);
    assert!(client.state.problems.is_empty());
}

/// Brackets are coloured by how deep they are, one in a string not at all and a stray one as
/// a fault, and the pair the caret touches is marked. A letter typed inside them sends the
/// colours of its own line alone. A window from before 1.107 is sent none.
#[test]
fn a_state_window_colours_brackets_and_marks_the_carets_pair() {
    use cellix_wire::state::Token;
    let text = "fn main() {\n    let x = [(1), 2];\n    let y = \"(\";\n}\n)\n";
    for minor in [cellix_wire::state::MARGIN_SINCE, 106] {
        let (_dir, mut core) = core_with(&[("main.rs", text)]);
        let mut client = StateClient::attach_at(&mut core, (80, 14), minor);
        settle(&mut core, &mut [&mut client]);
        let id = client.state.window.active().unwrap();
        let brackets = |client: &StateClient, line| -> Vec<(u32, Token)> {
            let doc = client.state.replica.doc(id).unwrap();
            (doc.colours(line).iter())
                .filter(|r| matches!(r.token, Token::Bracket(_) | Token::Stray))
                .map(|r| (r.start, r.token))
                .collect()
        };
        if minor < cellix_wire::state::MARGIN_SINCE {
            assert!((0..5).all(|line| brackets(&client, line).is_empty()));
            continue;
        }
        let deep = Token::Bracket;
        assert_eq!(
            brackets(&client, 0),
            [(7, deep(0)), (8, deep(0)), (10, deep(0))]
        );
        assert_eq!(
            brackets(&client, 1),
            [(12, deep(1)), (13, deep(2)), (15, deep(2)), (19, deep(1))]
        );
        assert_eq!(brackets(&client, 2), [], "in a string");
        assert_eq!(brackets(&client, 4), [(0, Token::Stray)]);
        let theme = cellix_components::theme::Theme::named(None);
        let at = |client: &StateClient, words: &str, along: u16| {
            let (x, y) = code_cells(&client.grid, words);
            client.grid.cell(x + along, y).style
        };
        assert_eq!(at(&client, "[(1), 2]", 0).fg, theme.brackets()[1]);
        assert_eq!(at(&client, "[(1), 2]", 1).fg, theme.brackets()[2]);
        // The caret just before the function's brace, whose partner is three lines down.
        for _ in 0..10 {
            client.key(Key::Right, false);
        }
        settle(&mut core, &mut [&mut client]);
        let matched = theme.bracket_match();
        assert_eq!(at(&client, "fn main() {", 10).bg, matched);
        let (x, y) = code_cells(&client.grid, "fn main() {");
        let close = client.grid.cell(x, y + 3);
        assert_eq!((close.symbol.as_str(), close.style.bg), ("}", matched));
        assert_ne!(at(&client, "[(1), 2]", 0).bg, matched);
        // From the other side: the caret just after the closing one.
        for _ in 0..3 {
            client.key(Key::Down, false);
        }
        client.key(Key::End, false);
        settle(&mut core, &mut [&mut client]);
        assert_eq!(at(&client, "fn main() {", 10).bg, matched);
        let before = client.colour_lines;
        client.key(Key::Char(' '), false);
        settle(&mut core, &mut [&mut client]);
        assert_eq!(client.colour_lines - before, 1, "the line typed in");
        assert!(client.state.problems.is_empty());
    }
}

/// The lines that differ from the last commit are marked beside their numbers, stay beside
/// them through an edit, and go once they're committed.
#[test]
fn a_state_window_marks_the_lines_changed_since_the_last_commit() {
    use super::state_review_tests::git;
    use cellix_wire::state::Edited;
    let dir = tempfile::tempdir().unwrap();
    let root = dunce::canonicalize(dir.path()).unwrap();
    let lines = |changed: &str| format!("one\n{changed}\nthree\nfour\nfive\nsix\n");
    std::fs::write(root.join("notes.txt"), lines("two")).unwrap();
    git(&root, &["init", "-q"]);
    git(&root, &["config", "user.email", "t@example.com"]);
    git(&root, &["config", "user.name", "Tester"]);
    git(&root, &["add", "."]);
    git(&root, &["commit", "-q", "-m", "base"]);
    std::fs::write(root.join("notes.txt"), lines("CHANGED") + "seven\neight\n").unwrap();
    let mut app = App::new(root.clone(), (100, 30));
    app.open(&root.join("notes.txt")).unwrap();
    let mut core = Core::new(app, None);
    let mut client = StateClient::attach(&mut core, (110, 14));
    let mut old = StateClient::attach_at(&mut core, (110, 14), 106);
    let marks = |c: &StateClient| -> Vec<(u32, Edited)> {
        let id = c.state.window.active().unwrap();
        let doc = c.state.replica.doc(id).unwrap();
        (0..12).filter_map(|l| Some((l, doc.edited(l)?))).collect()
    };
    settle_until(&mut core, &mut [&mut client, &mut old], |c| {
        c[0].grid.text().contains("eight")
            && marks(&*c[0])
                == [
                    (1, Edited::Modified),
                    (6, Edited::Added),
                    (7, Edited::Added),
                ]
    });
    assert!(marks(&old).is_empty());
    assert!(!old.grid.text().contains('▎'), "{}", old.grid.text());
    let theme = cellix_components::theme::Theme::named(None);
    let bar = |c: &StateClient, words: &str| {
        let y = (0..c.grid.height())
            .find(|y| c.grid.row_text(*y).contains(words))
            .unwrap_or_else(|| panic!("{}", c.grid.text()));
        let row = c.grid.row_text(y);
        let x = row[..row.find('▎')?].chars().count() as u16;
        Some((c.grid.cell(x, y).style.fg, x))
    };
    let (modified, x) = bar(&client, "CHANGED").expect("its bar");
    assert_eq!(modified, theme.git_modified);
    assert_eq!(bar(&client, "eight").map(|b| b.0), Some(theme.git_added));
    assert_eq!(bar(&client, "three"), None);
    // Just before the code, clear of the line's number.
    let row = (0..14).find(|y| client.grid.row_text(*y).contains("CHANGED"));
    let row = client.grid.row_text(row.unwrap());
    assert!(row.contains("2  ▎CHANGED"), "{row}, {x}");
    // A line put in at the top moves them with their lines.
    client.key(Key::Enter, false);
    settle(&mut core, &mut [&mut client]);
    let after = marks(&client);
    assert!(after.contains(&(2, Edited::Modified)), "{after:?}");
    assert!(after.contains(&(8, Edited::Added)), "{after:?}");
    assert!(client.state.problems.is_empty());
    client.key(Key::Char('s'), true);
    settle_until(&mut core, &mut [&mut client], |_| {
        std::fs::read_to_string(root.join("notes.txt"))
            .unwrap()
            .starts_with('\n')
    });
    git(&root, &["commit", "-q", "-a", "-m", "all of it"]);
    settle_until(&mut core, &mut [&mut client], |c| marks(&*c[0]).is_empty());
    assert!(!client.grid.text().contains('▎'), "{}", client.grid.text());
}

/// Find in a file on the state route (1.33): Ctrl+F and the words typed in its bar go to the
/// server, which finds them through the whole file, far past the lines the window holds,
/// and the window goes to the one after its caret. An edit has them found again; Esc stops
/// the server looking. A window from before 1.33 that asks anyway is refused.
#[test]
fn find_in_a_file_is_answered_by_the_server_through_the_whole_file() {
    use cellix_wire::state::Action;
    let text: String = (0..400)
        .map(|n| match n {
            350 => "the needle here\n".to_string(),
            n => format!("line {n}\n"),
        })
        .collect();
    let (_dir, mut core) = core_with(&[("long.txt", &text)]);
    let mut client = StateClient::attach(&mut core, (80, 12));
    settle(&mut core, &mut [&mut client]);
    let id = client.state.window.active().unwrap();
    assert_eq!(client.state.replica.doc(id).unwrap().line(350), None);
    let matches = |client: &StateClient| {
        (client.state.window.finding.as_ref()).map(|f| {
            (f.matches.iter())
                .map(|m| (m.from, m.to))
                .collect::<Vec<_>>()
        })
    };

    client.key(Key::Char('f'), true);
    client.typed("needle");
    settle_until(&mut core, &mut [&mut client], |c| {
        matches(c[0]).is_some_and(|m| !m.is_empty())
    });
    assert_eq!(matches(&client), Some(vec![((350, 4), (350, 10))]));
    let pane = &client.state.window.panes[0];
    assert_eq!(pane.selection(), Some(((350, 4), (350, 10))));
    let top = pane.view().top;
    assert!(top <= 350 && 350 < top + pane.rows(), "in view: top {top}");
    let shown = text_of(&client.grid);
    assert!(
        shown.contains("the needle here") && shown.contains("1 of 1"),
        "{shown}"
    );

    // An edit puts another above: found again, by the server.
    let area = client.state.window.layout().panes[0];
    client.input(Input::Mouse {
        kind: MouseKind::Left,
        steps: 1,
        x: f32::from(area.x) + 10.5,
        y: f32::from(area.y) + 0.5,
        mods: Mods::default(),
    });
    client.typed("needle ");
    settle_until(&mut core, &mut [&mut client], |c| {
        matches(c[0]).is_some_and(|m| m.len() == 2)
    });
    assert_eq!(matches(&client).unwrap()[1], ((350, 4), (350, 10)));

    // Esc closes the bar, and the server stops: another edit finds nothing again.
    client.key(Key::Esc, false);
    assert!(client.state.window.finding.is_none());
    settle(&mut core, &mut [&mut client]);
    let before = client.state.replica.doc(id).unwrap().searched.clone();
    client.typed("x");
    settle(&mut core, &mut [&mut client]);
    let after = client.state.replica.doc(id).unwrap();
    assert!(after.head.revision > before.as_ref().unwrap().revision);
    assert_eq!(after.searched, before, "no matches after Esc");
    assert!(!text_of(&client.grid).contains("of 2"));

    // A window from before 1.33 never sends it; one that did is refused.
    let mut old = StateClient::attach_at(&mut core, (80, 12), state::SEARCH_MINOR - 1);
    settle(&mut core, &mut [&mut client, &mut old]);
    let search = Action::Search {
        query: "needle".into(),
        case: false,
        whole: false,
        regex: false,
    };
    let replica = &old.state.replica;
    let out = old.state.window.act_on(replica, id, search);
    old.out(out);
    settle_until(&mut core, &mut [&mut client, &mut old], |c| {
        c[1].state.window.said.is_some()
    });
    assert_eq!(
        old.state.window.said.as_deref(),
        Some("Not something this server does")
    );
}

#[test]
fn suggestions_are_ranked_by_the_server_from_every_open_file_and_a_papers_keys() {
    use cellix_wire::state::{Action, SuggestionKind};
    let (_dir, mut core) = core_with(&[
        ("main.rs", "fn main() {\n    let counter = 1;\n}\n"),
        ("notes.txt", "the counterweight\n"),
    ]);
    let mut client = StateClient::attach(&mut core, (80, 12));
    settle(&mut core, &mut [&mut client]);
    let id = client.state.window.active().unwrap();
    let shown = |client: &StateClient| {
        (client.state.window.suggesting.as_ref()).map(|s| {
            (s.items.iter())
                .map(|i| (i.label.clone(), i.kind))
                .collect::<Vec<_>>()
        })
    };
    let press = |client: &mut StateClient, line: u16, column: u16| {
        let area = client.state.window.layout().panes[0];
        client.input(Input::Mouse {
            kind: MouseKind::Left,
            steps: 1,
            x: f32::from(client.state.window.panes[0].code_column() + column) + 0.5,
            y: f32::from(area.y + line) + 0.5,
            mods: Mods::default(),
        });
    };

    // At the start of the last line, "cou" is completed from this file and the other.
    press(&mut client, 2, 0);
    client.typed("cou");
    settle_until(&mut core, &mut [&mut client], |c| {
        shown(c[0]).is_some_and(|s| s.len() >= 2)
    });
    let items = shown(&client).unwrap();
    assert!(
        items.contains(&("counter".into(), SuggestionKind::Word)),
        "{items:?}"
    );
    assert!(
        items.contains(&("counterweight".into(), SuggestionKind::Word)),
        "{items:?}"
    );
    let grid = text_of(&client.grid);
    assert!(
        grid.contains("counterweight") && grid.contains("word"),
        "{grid}"
    );

    // Tab puts the first in place of what was typed, on the server too.
    let first = items[0].0.clone();
    client.key(Key::Tab, false);
    assert!(client.state.window.suggesting.is_none());
    settle(&mut core, &mut [&mut client]);
    let text = core.app().state_buffer(id).unwrap().text();
    assert_eq!(text.lines().nth(2), Some(format!("{first}}}").as_str()));

    // A window from before 1.33 never asks; one that did is refused.
    let mut old = StateClient::attach_at(&mut core, (80, 12), state::SUGGEST_MINOR - 1);
    settle(&mut core, &mut [&mut client, &mut old]);
    let suggest = Action::Suggest {
        at: 0,
        forced: true,
    };
    let out = old.state.window.act_on(&old.state.replica, id, suggest);
    old.out(out);
    settle_until(&mut core, &mut [&mut client, &mut old], |c| {
        c[1].state.window.said.is_some()
    });
    assert_eq!(
        old.state.window.said.as_deref(),
        Some("Not something this server does")
    );

    // In a paper, `\ref{` suggests its labels, the marks of a key asking too.
    let (_dir, mut core) = core_with(&[(
        "paper.tex",
        "\\section{Intro}\\label{sec:intro}\n\\section{More}\\label{sec:more}\nSee \n",
    )]);
    // As on a machine without texlab: in a window this low the offer stands over the caret's rows.
    core.app_mut().offer_for_test("LaTeX", "true");
    let mut client = StateClient::attach(&mut core, (80, 12));
    settle(&mut core, &mut [&mut client]);
    // Its page is in front (#523), whose rows aren't the file's lines: to the end of "See ".
    client.key(Key::End, true);
    client.key(Key::Up, false);
    client.key(Key::End, false);
    client.typed("\\ref{sec:i");
    settle_until(&mut core, &mut [&mut client], |c| {
        shown(c[0]).is_some_and(|s| !s.is_empty())
    });
    assert_eq!(
        shown(&client).unwrap()[0],
        ("sec:intro".to_string(), SuggestionKind::Key)
    );
    client.draw();
    let kind = SuggestionKind::Key.label();
    let listed = |row: &str| row.contains("sec:intro") && row.trim_end().ends_with(kind);
    let grid = text_of(&client.grid);
    assert!(
        grid.lines().any(listed),
        "the list is at the page's caret: {grid}"
    );
    // A paper's brace is typed as itself, as on frames
    // (`references_and_citations_complete_inside_their_braces`): none closed while the
    // suggestions are open, none after the pick, and one typed after it isn't doubled.
    let id = client.state.window.active().unwrap();
    let line = |core: &Core| {
        core.app()
            .state_buffer(id)
            .unwrap()
            .text()
            .lines()
            .nth(2)
            .map(str::to_string)
    };
    assert_eq!(line(&core).as_deref(), Some("See \\ref{sec:i"));
    client.key(Key::Tab, false);
    settle(&mut core, &mut [&mut client]);
    assert_eq!(line(&core).as_deref(), Some("See \\ref{sec:intro"));
    client.typed("}");
    settle(&mut core, &mut [&mut client]);
    assert_eq!(line(&core).as_deref(), Some("See \\ref{sec:intro}"));
}

/// A stand-in language server that offers two words wherever it's asked, says which line and
/// column it was asked at in a file beside it, and answers after the seconds `delay.txt`
/// beside it says, if it's there.
const OFFERING_SERVER: &str = r#"
import json, sys, os, time
def read():
    n = 0
    while True:
        h = sys.stdin.buffer.readline()
        if not h: sys.exit()
        h = h.strip()
        if not h: break
        if h.lower().startswith(b"content-length:"): n = int(h.split(b":")[1])
    return json.loads(sys.stdin.buffer.read(n))
def send(m):
    b = json.dumps(m).encode()
    sys.stdout.buffer.write(b"Content-Length: %d\r\n\r\n" % len(b) + b)
    sys.stdout.buffer.flush()
while True:
    m = read()
    method, i = m.get("method"), m.get("id")
    if method == "initialize":
        send({"jsonrpc": "2.0", "id": i, "result": {"capabilities": {}}})
    elif method == "textDocument/definition":
        p = m["params"]["position"]
        here = os.path.dirname(__file__)
        with open(os.path.join(here, "definition.txt"), "a") as f:
            f.write("%d:%d\n" % (p["line"], p["character"]))
        uri = m["params"]["textDocument"]["uri"].rsplit("/", 1)[0] + "/target.rs"
        result = {"uri": uri, "range": {"start": {"line": 170, "character": p["character"]}}}
        send({"jsonrpc": "2.0", "id": i, "result": result if p["character"] else None})
    elif method == "textDocument/completion":
        p = m["params"]["position"]
        here = os.path.dirname(__file__)
        with open(os.path.join(here, "asked.txt"), "a") as f:
            f.write("%d:%d\n" % (p["line"], p["character"]))
        if os.path.exists(os.path.join(here, "delay.txt")):
            time.sleep(float(open(os.path.join(here, "delay.txt")).read()))
        send({"jsonrpc": "2.0", "id": i, "result": [{"label": "count_of_rows"}, {"label": "qzx_rows"}]})
    elif i is not None:
        send({"jsonrpc": "2.0", "id": i, "result": None})
"#;

/// The language server's words come to a state window's list as they do to a frame's: the
/// window asks once, the server's own words come at once, and the language server's join them
/// when it answers, asked at the window's caret, not at another view's (1.33).
#[test]
fn a_language_servers_words_join_a_state_windows_suggestions() {
    use cellix_wire::state::SuggestionKind;
    let dir = tempfile::tempdir().unwrap();
    let root = dunce::canonicalize(dir.path()).unwrap();
    std::fs::write(root.join("server.py"), OFFERING_SERVER).unwrap();
    std::fs::create_dir(root.join(".cellix")).unwrap();
    let settings = serde_json::json!({"language_servers": {
        "Rust": ["python3", "-I", root.join("server.py")]
    }});
    std::fs::write(root.join(".cellix/settings.json"), settings.to_string()).unwrap();
    std::fs::write(
        root.join("main.rs"),
        "fn main() {\n    let counter = 1;\n}\n",
    )
    .unwrap();
    let mut app = App::new(root.clone(), (100, 30));
    app.open(&root.join("main.rs")).unwrap();
    let mut core = Core::new(app, None);
    let mut client = StateClient::attach(&mut core, (80, 12));
    settle(&mut core, &mut [&mut client]);
    let shown = |client: &StateClient| {
        (client.state.window.suggesting.as_ref()).map(|s| {
            (s.items.iter())
                .map(|i| (i.label.clone(), i.kind))
                .collect::<Vec<_>>()
        })
    };
    let area = client.state.window.layout().panes[0];
    client.input(Input::Mouse {
        kind: MouseKind::Left,
        steps: 1,
        x: f32::from(client.state.window.panes[0].code_column()) + 0.5,
        y: f32::from(area.y + 2) + 0.5,
        mods: Mods::default(),
    });
    client.typed("cou");
    settle_until(&mut core, &mut [&mut client], |c| {
        shown(c[0]).is_some_and(|s| s.iter().any(|(_, k)| *k == SuggestionKind::Symbol))
    });
    let items = shown(&client).unwrap();
    assert!(
        items.contains(&("count_of_rows".into(), SuggestionKind::Symbol)),
        "{items:?}"
    );
    assert!(
        items.contains(&("counter".into(), SuggestionKind::Word)),
        "{items:?}"
    );
    let grid = text_of(&client.grid);
    assert!(
        grid.contains("count_of_rows") && grid.contains("symbol"),
        "{grid}"
    );
    // Asked where the window's caret is, after "cou" on the third line.
    let asked = std::fs::read_to_string(root.join("asked.txt")).unwrap();
    assert_eq!(asked.lines().last(), Some("2:3"), "{asked}");

    // Tab puts it in, on the server too.
    let at = items
        .iter()
        .position(|(l, _)| l == "count_of_rows")
        .unwrap();
    for _ in 0..at {
        client.key(Key::Down, false);
    }
    client.key(Key::Tab, false);
    settle(&mut core, &mut [&mut client]);
    let id = client.state.window.active().unwrap();
    let text = core.app().state_buffer(id).unwrap().text();
    assert_eq!(text.lines().nth(2), Some("count_of_rows}"));
}

/// A word only the language server knows, typed on before it answers (1.39): the server's
/// own words are none, so before 1.39 the window stopped asking as the word grew, and the
/// language server's answer, about the word as it was, was dropped. Now the first answer
/// says more may come, the next letter asks again, and its answer brings the word.
#[test]
fn a_word_only_the_language_server_knows_comes_though_typed_on_before_it_answers() {
    use cellix_wire::state::SuggestionKind;
    let dir = tempfile::tempdir().unwrap();
    let root = dunce::canonicalize(dir.path()).unwrap();
    std::fs::write(root.join("server.py"), OFFERING_SERVER).unwrap();
    std::fs::write(root.join("delay.txt"), "0.5").unwrap();
    std::fs::create_dir(root.join(".cellix")).unwrap();
    let settings = serde_json::json!({"language_servers": {
        "Rust": ["python3", "-I", root.join("server.py")]
    }});
    std::fs::write(root.join(".cellix/settings.json"), settings.to_string()).unwrap();
    std::fs::write(root.join("main.rs"), "fn main() {\n    let x = 1;\n}\n").unwrap();
    let mut app = App::new(root.clone(), (100, 30));
    app.open(&root.join("main.rs")).unwrap();
    let mut core = Core::new(app, None);
    let mut client = StateClient::attach(&mut core, (80, 12));
    settle(&mut core, &mut [&mut client]);
    let area = client.state.window.layout().panes[0];
    client.input(Input::Mouse {
        kind: MouseKind::Left,
        steps: 1,
        x: f32::from(client.state.window.panes[0].code_column()) + 0.5,
        y: f32::from(area.y + 2) + 0.5,
        mods: Mods::default(),
    });
    client.typed("qz");
    // The server's own answer, none, is in well before the language server's.
    settle(&mut core, &mut [&mut client]);
    assert!(
        (client.state.window.suggesting.as_ref()).is_some_and(|s| s.items.is_empty()),
        "none of the server's own"
    );
    client.typed("x");
    settle_until(&mut core, &mut [&mut client], |c| {
        (c[0].state.window.suggesting.as_ref()).is_some_and(|s| !s.items.is_empty())
    });
    let items = &client.state.window.suggesting.as_ref().unwrap().items;
    assert_eq!(items[0].label, "qzx_rows");
    assert_eq!(items[0].kind, SuggestionKind::Symbol);
}

/// A language server's late answer is judged by the window that asked (codex-review on
/// 09adc8a0c, 17): a Review open in a frame window doesn't drop it, and the asker's own page
/// does.
#[test]
fn a_late_language_server_answer_goes_by_the_window_that_asked() {
    use cellix_wire::state::{Action, Change, SHELL};
    for (over, comes) in [("a frame's Review", true), ("its own Settings", false)] {
        let dir = tempfile::tempdir().unwrap();
        let root = dunce::canonicalize(dir.path()).unwrap();
        std::fs::write(root.join("server.py"), OFFERING_SERVER).unwrap();
        std::fs::write(root.join("delay.txt"), "0.4").unwrap();
        std::fs::create_dir(root.join(".cellix")).unwrap();
        let settings = serde_json::json!({"language_servers": {
            "Rust": ["python3", "-I", root.join("server.py")]
        }});
        std::fs::write(root.join(".cellix/settings.json"), settings.to_string()).unwrap();
        std::fs::write(root.join("main.rs"), "fn main() {\n    let x = 1;\n}\n").unwrap();
        let mut app = App::new(root.clone(), (100, 30));
        app.open(&root.join("main.rs")).unwrap();
        let mut core = Core::new(app, None);
        let mut client = StateClient::attach(&mut core, (80, 12));
        settle(&mut core, &mut [&mut client]);
        let area = client.state.window.layout().panes[0];
        client.input(Input::Mouse {
            kind: MouseKind::Left,
            steps: 1,
            x: f32::from(client.state.window.panes[0].code_column()) + 0.5,
            y: f32::from(area.y + 2) + 0.5,
            mods: Mods::default(),
        });
        client.typed("qzx");
        settle(&mut core, &mut [&mut client]);
        if comes {
            core.app_mut().run(cellix_input::Command::OpenDiff);
        } else {
            let replica = &client.state.replica;
            let act = Action::Command("open_settings".into());
            let out = client.state.window.act_on(replica, SHELL, act);
            client.out(out);
            settle(&mut core, &mut [&mut client]);
            assert!(client.state.window.settings.is_some());
        }
        // What the server sent of it, whatever the window would do with it.
        let mut sent = false;
        let deadline = Instant::now() + Duration::from_secs(30);
        // Each letter asks, and it answers one at a time: the last answer is the window's.
        let mut answers = (0, Instant::now());
        while answers.0 == 0 || answers.1.elapsed() < Duration::from_millis(1500) {
            assert!(Instant::now() < deadline, "{over}: it never answered");
            core.step(Instant::now());
            let now = core.app().state_symbols.len();
            if now != answers.0 {
                answers = (now, Instant::now());
            }
            while let Some(msg) = client.conn.try_recv() {
                if let ServerMsg::Delta(delta) = &msg {
                    sent |= (delta.changes.iter()).any(|c| {
                        matches!(c, Change::Suggestions { .. })
                            && format!("{c:?}").contains("qzx_rows")
                    });
                }
                if cellix_components::state::Client::wants(&msg) {
                    let out = client.state.take(msg);
                    client.out(out);
                }
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(sent, comes, "{over}");
    }
}

/// A press on a state window's scrollbar, through the server: the pane jumps to the place of
/// the file the press stands for, and the lines there, never sent before, come and show.
#[test]
fn a_press_on_a_state_windows_scrollbar_brings_that_part_of_the_file() {
    let long: String = (0..3000).map(|n| format!("row {n}\n")).collect();
    let (_dir, mut core) = core_with(&[("long.txt", long.as_str())]);
    let mut client = StateClient::attach(&mut core, (80, 12));
    settle(&mut core, &mut [&mut client]);
    let area = client.state.window.layout().panes[0];
    assert!(!text_of(&client.grid).contains("row 1500"));
    client.input(Input::Mouse {
        kind: MouseKind::Left,
        steps: 1,
        x: f32::from(area.right() - 1) + 0.5,
        y: f32::from(area.y + area.h / 2) + 0.5,
        mods: Mods::default(),
    });
    let top = client.state.window.panes[0].view().top;
    assert!((1000..2000).contains(&top), "about the middle: {top}");
    let wanted = format!("row {}", top + 1);
    settle_until(&mut core, &mut [&mut client], |c| {
        text_of(&c[0].grid).contains(&wanted)
    });
}

/// Find's Replace in a state window, through the server (1.39): Ctrl+R, the words, Tab into
/// the replace box and Enter replace the match the bar is on, and the bar goes on to the next
/// once the server has found again; Alt+Enter replaces the rest. Another client's edit before
/// the match moves it as an edit is moved. A window before 1.39 is refused.
#[test]
fn replace_in_a_state_window_replaces_on_the_server_one_match_or_all() {
    use cellix_wire::state::Action;
    let (_dir, mut core) = core_with(&[("a.txt", "one fn\ntwo\nfn three fn\nfour\n")]);
    let mut client = StateClient::attach(&mut core, (80, 12));
    settle(&mut core, &mut [&mut client]);
    let id = client.state.window.active().unwrap();
    let text = |core: &Core| core.app().state_buffer(id).unwrap().text();
    let count = |c: &StateClient| (c.state.window.finding.as_ref()).map_or(0, |f| f.matches.len());

    client.key(Key::Char('r'), true);
    client.typed("fn");
    settle_until(&mut core, &mut [&mut client], |c| count(c[0]) == 3);
    client.key(Key::Tab, false);
    client.typed("go");
    client.key(Key::Enter, false);
    settle_until(&mut core, &mut [&mut client], |c| count(c[0]) == 2);
    assert_eq!(text(&core), "one go\ntwo\nfn three fn\nfour\n");
    assert_eq!(
        client.state.window.panes[0].selection(),
        Some(((2, 0), (2, 2))),
        "on to the next"
    );
    let grid = text_of(&client.grid);
    assert!(grid.contains("1 of 2"), "{grid}");

    // Another client types before the match the bar is on: it's moved past that edit.
    let mut other = StateClient::attach(&mut core, (80, 12));
    settle(&mut core, &mut [&mut client, &mut other]);
    let at = text(&core).find("fn three").unwrap() as u64;
    let replica = &client.state.replica;
    let revision = replica.doc(id).unwrap().head.revision;
    let replace = Action::Replace {
        query: "fn".into(),
        case: false,
        whole: false,
        regex: false,
        with: "go".into(),
        only: Some((at, at + 2)),
    };
    let out = client.state.window.act_on(replica, id, replace);
    let edit = Action::Edit {
        at: 0,
        remove: 0,
        insert: "> ".into(),
    };
    let out_other = other.state.window.act_on(&other.state.replica, id, edit);
    other.out(out_other);
    settle(&mut core, &mut [&mut other]);
    assert_ne!(core.app().state_buffer(id).unwrap().revision(), revision);
    client.out(out);
    settle_until(&mut core, &mut [&mut client, &mut other], |c| {
        count(c[0]) == 1
    });
    assert_eq!(text(&core), "> one go\ntwo\ngo three fn\nfour\n");

    // Alt+Enter replaces every one left.
    client.input(Input::Key {
        key: Key::Enter,
        mods: Mods {
            alt: true,
            ..Mods::default()
        },
        repeat: false,
    });
    settle_until(&mut core, &mut [&mut client, &mut other], |c| {
        count(c[0]) == 0
    });
    assert_eq!(text(&core), "> one go\ntwo\ngo three go\nfour\n");
    assert_eq!(client.state.window.said.as_deref(), Some("Replaced 1"));

    // A window from before 1.39 is refused.
    let mut old = StateClient::attach_at(&mut core, (80, 12), state::REPLACE_MINOR - 1);
    settle(&mut core, &mut [&mut client, &mut other, &mut old]);
    let replace = Action::Replace {
        query: "go".into(),
        case: false,
        whole: false,
        regex: false,
        with: "fn".into(),
        only: None,
    };
    let out = old.state.window.act_on(&old.state.replica, id, replace);
    old.out(out);
    settle_until(&mut core, &mut [&mut client, &mut other, &mut old], |c| {
        c[2].state.window.said.is_some()
    });
    assert_eq!(
        old.state.window.said.as_deref(),
        Some("Not something this server does")
    );
    assert_eq!(text(&core), "> one go\ntwo\ngo three go\nfour\n");
}

/// A file the client names by path and line (Desktop's Ctrl+click on `docs/plan.txt:2` in its
/// shell panel sends `WireCommand::OpenFile`) comes to the front of that state window with its
/// caret on the line, as on frames: the server says which document it opened, to that window
/// alone (1.33). One named without a line comes to the front at its top. A window from before
/// 1.33 isn't told, and stays where it was.
#[test]
fn a_file_the_client_opens_by_name_comes_to_the_front_at_its_line() {
    let (dir, mut core) = core_with(&[("a.txt", "one\n")]);
    let root = dunce::canonicalize(dir.path()).unwrap();
    std::fs::create_dir(root.join("docs")).unwrap();
    std::fs::write(root.join("docs/plan.txt"), "first\nplant the rows\nthird\n").unwrap();
    std::fs::write(root.join("b.txt"), "bee\n").unwrap();
    let mut client = StateClient::attach(&mut core, (100, 30));
    let mut old = StateClient::attach_at(&mut core, (100, 30), state::OPEN_FROM_MINOR - 1);
    settle(&mut core, &mut [&mut client, &mut old]);
    assert_eq!(client.label_of_active().as_deref(), Some("a.txt"));

    let named = format!("{}:2", root.join("docs/plan.txt").display());
    client.send(&ClientMsg::Command(WireCommand::OpenFile(named)));
    settle_until(&mut core, &mut [&mut client, &mut old], |c| {
        c[0].label_of_active().as_deref() == Some("plan.txt")
    });
    assert_eq!(client.state.window.panes[0].view().caret, (1, 0));
    settle(&mut core, &mut [&mut client, &mut old]);
    let shown = text_of(&client.grid);
    assert!(
        shown.contains("plant the rows") && shown.contains("Ln 2,"),
        "{shown}"
    );
    assert_eq!(
        old.label_of_active().as_deref(),
        Some("a.txt"),
        "another window isn't moved"
    );

    client.send(&ClientMsg::Command(WireCommand::OpenFile("b.txt".into())));
    settle_until(&mut core, &mut [&mut client, &mut old], |c| {
        c[0].label_of_active().as_deref() == Some("b.txt")
    });
    assert_eq!(client.state.window.panes[0].view().caret, (0, 0));

    old.send(&ClientMsg::Command(WireCommand::OpenFile("b.txt:1".into())));
    settle(&mut core, &mut [&mut client, &mut old]);
    assert_eq!(old.label_of_active().as_deref(), Some("a.txt"));
}

/// What the language servers found reaches a state window's shell as the frame route's status
/// bar counts it, the errors and the rest, and goes when they take it back (1.42, #153). A
/// window from before 1.42 is sent no count.
#[test]
fn a_state_windows_shell_counts_the_workspaces_problems() {
    use cellix_lang::lsp::Diagnostic;
    let (_dir, mut core) = two_files();
    let mut client = StateClient::attach(&mut core, (100, 30));
    let minor = cellix_wire::state::PROBLEMS_MINOR - 1;
    let mut old = StateClient::attach_at(&mut core, (100, 30), minor);
    settle_until(&mut core, &mut [&mut client, &mut old], |c| {
        c.iter().all(|c| c.state.replica.started())
    });
    let problem = |line, severity| Diagnostic {
        line,
        column: 0,
        message: format!("problem {line}"),
        severity,
    };
    let root = core.app().workspace.root().to_path_buf();
    let found = vec![problem(0, 1), problem(1, 2), problem(2, 3)];
    core.app_mut()
        .put_diagnostics(root.join("notes.txt"), found);
    core.app_mut()
        .put_diagnostics(root.join("other.txt"), vec![problem(0, 1)]);
    settle_until(&mut core, &mut [&mut client, &mut old], |c| {
        c[0].state.replica.shell.problems == (2, 2)
    });
    assert_eq!(old.state.replica.shell.problems, (0, 0));
    core.app_mut()
        .put_diagnostics(root.join("notes.txt"), Vec::new());
    settle_until(&mut core, &mut [&mut client, &mut old], |c| {
        c[0].state.replica.shell.problems == (1, 0)
    });
}

/// Each tab's file reaches a state window's shell with what the frame route's status bar says
/// of it: its language by the frame's names, its indent, its final newline, and that its
/// changes are tracked, which follows the tracking's switch (1.89, #195). A window from before
/// 1.89 is sent none.
#[test]
fn a_state_windows_shell_says_each_files_facts() {
    use cellix_wire::state::Facts;
    let (_dir, mut core) = core_with(&[
        ("main.rs", "fn main() {\n\tlet x = 1;\n}\n"),
        (
            ".editorconfig",
            "root = true\n[*.rs]\nindent_style = tab\nindent_size = 3\n",
        ),
        ("data.csv", "a,b\n1,2"),
        ("notes", "plain words\n"),
    ]);
    let mut client = StateClient::attach(&mut core, (100, 30));
    let minor = cellix_wire::state::FACTS_MINOR - 1;
    let mut old = StateClient::attach_at(&mut core, (100, 30), minor);
    settle_until(&mut core, &mut [&mut client, &mut old], |c| {
        c.iter().all(|c| c.state.replica.started())
    });
    let facts = |client: &StateClient, path: &str| {
        (client.state.replica.shell.tabs.iter())
            .find(|tab| tab.path == path)
            .unwrap_or_else(|| panic!("no tab of {path}"))
            .facts
            .clone()
    };
    let rust = facts(&client, "main.rs").expect("1.89's facts");
    assert_eq!(rust.language, "Rust");
    assert!(
        rust.tabs && rust.indent == 3 && rust.final_newline && !rust.tracking,
        "{rust:?}"
    );
    let csv = facts(&client, "data.csv").expect("1.89's facts");
    assert_eq!((csv.language.as_str(), csv.final_newline), ("CSV", false));
    assert_eq!(facts(&client, "notes").unwrap().language, "Plain Text");
    assert_eq!(facts(&old, "main.rs"), None, "none before 1.89");
    // Tracking changes is said as it's switched on, in main.rs, which is in front.
    core.app_mut().run(Command::ToggleTracking);
    settle_until(&mut core, &mut [&mut client, &mut old], |c| {
        facts(&*c[0], "main.rs").is_some_and(|f: Facts| f.tracking)
    });
}

fn status_of(client: &StateClient) -> String {
    text_of(&client.grid)
        .lines()
        .last()
        .unwrap()
        .trim()
        .to_owned()
}

#[test]
fn state_word_counts_follow_each_windows_selection_and_ignore_markdown_code() {
    let (_dir, mut core) =
        core_with(&[("notes.md", "café **deux** trois\n```\nnot counted\n```\n")]);
    let mut a = StateClient::attach(&mut core, (160, 24));
    let mut b = StateClient::attach(&mut core, (160, 24));
    settle(&mut core, &mut [&mut a, &mut b]);
    assert!(status_of(&a).contains("3 words"), "{}", status_of(&a));
    // Send successive selections before receiving any of the answers.
    for _ in 0..4 {
        a.input(Input::Key {
            key: Key::Right,
            mods: Mods {
                shift: true,
                ..Default::default()
            },
            repeat: false,
        });
    }
    settle(&mut core, &mut [&mut a, &mut b]);
    assert!(status_of(&a).contains("1 of 3 words"), "{}", status_of(&a));
    assert!(
        status_of(&b).contains("3 words") && !status_of(&b).contains(" of "),
        "{}",
        status_of(&b)
    );
    a.key(Key::Char('a'), true);
    settle(&mut core, &mut [&mut a, &mut b]);
    assert!(status_of(&a).contains("3 of 3 words"), "{}", status_of(&a));
    a.typed("solo");
    settle(&mut core, &mut [&mut a, &mut b]);
    for window in [&a, &b] {
        let row = status_of(window);
        assert!(
            row.contains("1 word   UTF-8") && !row.contains(" of "),
            "{row}"
        );
    }
    a.key(Key::Char('z'), true);
    settle(&mut core, &mut [&mut a, &mut b]);
    assert!(status_of(&b).contains("3 words"), "{}", status_of(&b));
}

#[test]
fn state_word_counts_include_selections_outside_the_window_cache() {
    // Too long to be shown as its page, for which a window holds every line.
    let source = format!("café\n{}café\n", "line\n".repeat(60_000));
    let (_dir, mut core) = core_with(&[("notes.md", &source)]);
    let mut a = StateClient::attach(&mut core, (160, 25));
    settle(&mut core, &mut [&mut a]);
    let id = a.state.window.active().unwrap();
    assert!(a.state.replica.doc(id).unwrap().line(60_001).is_none());
    a.input(caret_chord(Key::Char('l')));
    settle(&mut core, &mut [&mut a]);
    assert!(
        status_of(&a).contains("2 of 60002 words"),
        "{}",
        status_of(&a)
    );
    a.key(Key::Char('a'), true);
    settle(&mut core, &mut [&mut a]);
    assert!(
        status_of(&a).contains("60002 of 60002 words"),
        "{}",
        status_of(&a)
    );
}

#[test]
fn state_word_counts_follow_unsaved_edits_to_other_chapters() {
    let (_dir, mut core) = core_with(&[
        (
            "paper.tex",
            "\\documentclass{article}\n\\begin{document}\nOne two.\n\\input{intro}\n\\end{document}\n",
        ),
        ("intro.tex", "Three four five.\n"),
    ]);
    let mut a = StateClient::attach(&mut core, (160, 24));
    let mut b = StateClient::attach(&mut core, (160, 24));
    settle(&mut core, &mut [&mut a, &mut b]);
    assert!(
        status_of(&a).contains("5 words in the paper"),
        "{}",
        status_of(&a)
    );
    b.press_tab("intro.tex");
    settle(&mut core, &mut [&mut a, &mut b]);
    b.typed("Zero ");
    settle(&mut core, &mut [&mut a, &mut b]);
    assert!(
        status_of(&a).contains("6 words in the paper"),
        "{}",
        status_of(&a)
    );
}

/// An App on the state route draws the window into its own rows of a taller grid and leaves
/// the rest, as the workspaces' grid is with their bar under the App: it replaced the whole
/// grid with the window's, and 12 workspaces tests read the bar's row past its end (#134).
#[test]
fn an_app_on_the_state_route_draws_only_its_own_rows_of_a_taller_grid() {
    let (dir, _core) = core_with(&[("notes.txt", "hello\n")]);
    let mut app = App::new(dunce::canonicalize(dir.path()).unwrap(), (60, 10));
    app.route.set(true);
    app.open(&dir.path().join("notes.txt")).unwrap();
    let mut grid = Grid::new(60, 11, app.background());
    grid.put_str(0, 10, "the bar's row", app.background(), 60);
    app.draw(&mut grid);
    assert_eq!((grid.width(), grid.height()), (60, 11), "the caller's grid");
    assert!(
        grid.row_text(10).contains("the bar's row"),
        "{}",
        grid.text()
    );
    assert!(
        grid.text().contains("notes.txt"),
        "the window's: {}",
        grid.text()
    );
}

/// An App on the state route with `text` in `name` open, drawn once.
fn routed(name: &str, text: &str) -> (tempfile::TempDir, App, Grid) {
    let (dir, _core) = core_with(&[(name, text)]);
    let mut app = App::new(dunce::canonicalize(dir.path()).unwrap(), (60, 10));
    app.route.set(true);
    app.open(&dir.path().join(name)).unwrap();
    let mut grid = Grid::new(60, 10, app.background());
    app.draw(&mut grid);
    (dir, app, grid)
}

/// On the state route a test's `app.run` goes the way a person's command does in a state
/// window, through the window's own (End for the line's end, Shift for a selection), and what
/// the test reads of the selection is the window's: the window kept its own caret, so a
/// letter typed after `app.run(Command::Move(..))` went where the window's had been (#134).
#[test]
fn an_app_tests_command_takes_the_windows_own_path_on_the_state_route() {
    let (_dir, mut app, mut grid) = routed("code.rs", "word\nnext\n");
    app.run(Command::Move(cellix_input::Direction::Down, false));
    app.run(Command::Move(cellix_input::Direction::LineEnd, false));
    let key = |c| Event::Key(cellix_input::KeyEvent::plain(cellix_input::Key::Char(c)));
    app.handle(key('!'));
    app.draw(&mut grid);
    assert_eq!(app.active_text().unwrap(), "word\nnext!\n");
    app.run(Command::Move(cellix_input::Direction::LineStart, true));
    assert_eq!(
        app.selected_text().as_deref(),
        Some("next!"),
        "the window's"
    );
    // What the window copies is where a test reads a copy.
    app.run(Command::Copy);
    assert_eq!(app.view.outgoing_clipboard.as_deref(), Some("next!"));
}

/// A command a state window has no way to run fails the test that runs it on the state route,
/// as the gap it is, rather than being done by the App behind the window (#134).
#[test]
#[should_panic(expected = "a state window has no way to run")]
fn a_command_a_state_window_lacks_fails_an_app_test_on_the_state_route() {
    let (_dir, mut app, _grid) = routed("code.rs", "word\n");
    // Vim's own, which no window is asked for by name.
    app.run(Command::PasteLine);
}

/// The App suite's state route attaches its window as a window of this version attaches, with
/// every minor's surfaces: it attached as the oldest, so the server refused Find, suggestions,
/// replacing and the rest as "Not something this server does" (#134).
#[test]
fn the_app_suites_state_route_attaches_as_a_window_of_this_version() {
    let (dir, _core) = core_with(&[("many.txt", "one two\ntwo three\nTWO\n")]);
    let mut app = App::new(dunce::canonicalize(dir.path()).unwrap(), (80, 12));
    app.route.set(true);
    app.open(&dir.path().join("many.txt")).unwrap();
    let mut grid = Grid::new(80, 12, app.background());
    app.draw(&mut grid);
    app.handle(Event::Key(cellix_input::KeyEvent::ctrl('f')));
    for c in "two".chars() {
        app.handle(Event::Key(cellix_input::KeyEvent::plain(
            cellix_input::Key::Char(c),
        )));
    }
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    loop {
        app.draw(&mut grid);
        let text = grid.text();
        assert!(!text.contains("Not something this server does"), "{text}");
        if text.contains("1 of 3") {
            break;
        }
        assert!(std::time::Instant::now() < deadline, "{text}");
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}

// Text before the code can include multi-byte Explorer icons. Locate cells, not bytes.
pub(super) fn code_cells(grid: &cellix_render::Grid, word: &str) -> (u16, u16) {
    (0..grid.height())
        .find_map(|y| {
            grid.row(y)
                .windows(word.chars().count())
                .position(|cells| {
                    cells
                        .iter()
                        .zip(word.chars())
                        .all(|(cell, ch)| cell.symbol.chars().eq([ch]))
                })
                .map(|x| (x as u16, y))
        })
        .unwrap_or_else(|| panic!("missing {word} on screen"))
}

#[test]
fn diagnostics_move_and_clear_without_an_edit_or_total_change() {
    use cellix_lang::lsp::Diagnostic;
    let (_dir, mut core) = core_with(&[("src.rs", "let value = item;\n")]);
    let mut current = StateClient::attach(&mut core, (120, 25));
    let mut old = StateClient::attach_at(
        &mut core,
        (120, 25),
        cellix_wire::state::DIAGNOSTICS_MINOR - 1,
    );
    settle(&mut core, &mut [&mut current, &mut old]);
    let file = core.app().workspace.root().join("src.rs");
    let mark = |column, severity| Diagnostic {
        line: 0,
        column,
        severity,
        message: format!("problem {column}"),
    };
    core.app_mut()
        .put_diagnostics(file.clone(), vec![mark(5, 2), mark(12, 1)]);
    settle_until(&mut core, &mut [&mut current, &mut old], |clients| {
        clients
            .iter()
            .all(|c| c.state.replica.shell.problems == (1, 1))
    });
    let grid = &current.grid;
    let (x, y) = code_cells(grid, "let value");
    assert_eq!(grid.cell(x - 4, y).symbol, "1");
    let theme = current.state.window.theme;
    assert_eq!(grid.cell(x - 4, y).style.fg, theme.error);
    let underlined = |window: &StateClient| {
        (0..17)
            .filter(|col| window.grid.cell(x + col, y).style.underline)
            .collect::<Vec<_>>()
    };
    assert_eq!(underlined(&current), [4, 5, 6, 7, 8, 12, 13, 14, 15]);
    assert!(underlined(&old).is_empty());
    assert_eq!(old.state.replica.shell.problems, (1, 1));

    // Same total and revision, new locations. Punctuation stands alone.
    core.app_mut()
        .put_diagnostics(file.clone(), vec![mark(10, 2), mark(16, 1)]);
    settle_until(&mut core, &mut [&mut current, &mut old], |clients| {
        underlined(clients[0]).contains(&10)
    });
    assert_eq!(underlined(&current), [10, 16]);
    core.app_mut().put_diagnostics(file, Vec::new());
    settle_until(&mut core, &mut [&mut current, &mut old], |clients| {
        clients
            .iter()
            .all(|c| c.state.replica.shell.problems == (0, 0))
    });
    assert!(underlined(&current).is_empty());
    assert_eq!(current.grid.cell(x - 4, y).style.fg, theme.number_active);
    assert!(old.state.problems.is_empty());
}

#[test]
fn f8_and_shift_f8_walk_distinct_problem_lines_in_only_the_requesting_window() {
    use cellix_lang::lsp::Diagnostic;
    let (_dir, mut core) = two_files();
    let mut a = StateClient::attach(&mut core, (124, 32));
    let mut b = StateClient::attach(&mut core, (124, 32));
    settle(&mut core, &mut [&mut a, &mut b]);
    let root = core.app().workspace.root().to_path_buf();
    let problem = |line, message: &str| Diagnostic {
        line,
        column: 0,
        message: message.into(),
        severity: 1,
    };
    core.app_mut().put_diagnostics(
        root.join("notes.txt"),
        vec![
            problem(2, "Missing comma"),
            problem(1, "Unknown name"),
            problem(1, "Check the name"),
        ],
    );
    settle(&mut core, &mut [&mut a, &mut b]);
    let step = |c: &mut StateClient, shift| {
        c.input(Input::Key {
            key: Key::F(8),
            mods: Mods {
                shift,
                ..Default::default()
            },
            repeat: false,
        })
    };
    let caret = |c: &StateClient| c.state.window.panes[0].view().caret;
    for (shift, line, message) in [
        (false, 1, "Check the name"),
        (false, 2, "Missing comma"),
        (false, 1, "Check the name"),
        (true, 2, "Missing comma"),
    ] {
        step(&mut a, shift);
        settle(&mut core, &mut [&mut a, &mut b]);
        assert_eq!(caret(&a), (line, 0), "{}", a.grid.text());
        assert!(a.grid.text().contains(message), "{}", a.grid.text());
        assert_eq!(caret(&b), (0, 0));
        assert!(!b.grid.text().contains(message));
    }
    step(&mut b, false);
    step(&mut b, false);
    settle(&mut core, &mut [&mut a, &mut b]);
    assert_eq!(caret(&b), (2, 0));
    a.press_tab("other.txt");
    settle(&mut core, &mut [&mut a]);
    step(&mut a, true);
    settle(&mut core, &mut [&mut a]);
    assert!(
        a.grid.text().contains("No problems in this file"),
        "{}",
        a.grid.text()
    );
    assert_eq!(caret(&a), (0, 0));
}

#[test]
fn an_f8_reply_cannot_move_a_new_caret_and_a_far_problem_loads_its_line() {
    let source = (0..240)
        .map(|n| format!("line number {n}\n"))
        .collect::<String>();
    let (_dir, mut core) = core_with(&[("notes.txt", &source)]);
    let mut a = StateClient::attach(&mut core, (124, 22));
    settle(&mut core, &mut [&mut a]);
    let path = core.app().workspace.root().join("notes.txt");
    core.app_mut().put_diagnostics(
        path,
        vec![cellix_lang::lsp::Diagnostic {
            line: 211,
            column: 2,
            message: "Late warning".into(),
            severity: 2,
        }],
    );
    settle(&mut core, &mut [&mut a]);
    let id = a.state.window.active().unwrap();
    assert!(a.state.replica.doc(id).unwrap().line(211).is_none());
    assert!(a.state.replica.doc(id).unwrap().diagnostics(211).is_empty());
    a.key(Key::F(8), false);
    a.key(Key::Right, false);
    settle(&mut core, &mut [&mut a]);
    assert_eq!(a.state.window.panes[0].view().caret, (0, 1));
    assert!(!a.grid.text().contains("Late warning"));
    a.key(Key::F(8), false);
    settle(&mut core, &mut [&mut a]);
    assert_eq!(a.state.window.panes[0].view().caret, (211, 0));
    let text = a.grid.text();
    assert!(
        text.contains("Late warning") && text.contains("line number 211"),
        "{text}"
    );
    let (x, y) = code_cells(&a.grid, "line number 211");
    assert!(a.grid.cell(x, y).style.underline);
    assert!(!a.grid.cell(x + 4, y).style.underline);
    assert_eq!(
        a.grid.cell(x - 4, y).style.fg,
        a.state.window.theme.warning()
    );
    a.typed("HERE ");
    settle(&mut core, &mut [&mut a]);
    assert!(buffer_text(&core, "notes.txt").contains("HERE line number 211"));
}

#[test]
fn f12_uses_the_servers_columns_and_only_jumps_in_the_window_still_waiting() {
    for utf32 in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let root = dunce::canonicalize(dir.path()).unwrap();
        let script = if utf32 {
            OFFERING_SERVER.replace(
                r#""capabilities": {}"#,
                r#""capabilities": {"positionEncoding": "utf-32"}"#,
            )
        } else {
            OFFERING_SERVER.to_owned()
        };
        std::fs::write(root.join("server.py"), script).unwrap();
        std::fs::create_dir(root.join(".cellix")).unwrap();
        let settings = serde_json::json!({"language_servers":{"Rust":["python3","-I",root.join("server.py")]}});
        std::fs::write(root.join(".cellix/settings.json"), settings.to_string()).unwrap();
        std::fs::write(root.join("main.rs"), "🦀call()\n").unwrap();
        std::fs::write(
            root.join("target.rs"),
            format!("{}🦀definition\n", "// before\n".repeat(170)),
        )
        .unwrap();
        let mut app = App::new(root.clone(), (120, 30));
        app.open(&root.join("main.rs")).unwrap();
        let mut core = Core::new(app, None);
        let mut a = StateClient::attach(&mut core, (124, 28));
        let mut b = StateClient::attach(&mut core, (124, 28));
        settle(&mut core, &mut [&mut a, &mut b]);
        let source = a.state.window.active();
        for window in [&mut b, &mut a] {
            window.key(Key::Right, false);
            window.key(Key::F(12), false);
        }
        // Cancel the other window's jump before the server reads its ask.
        b.key(Key::Left, false);
        settle_until(&mut core, &mut [&mut a, &mut b], |clients| {
            clients[0].grid.text().contains("🦀definition")
        });
        let sent = std::fs::read_to_string(root.join("definition.txt")).unwrap();
        assert_eq!(sent, if utf32 { "0:1\n0:1\n" } else { "0:2\n0:2\n" });
        assert_eq!(a.state.window.panes[0].view().caret, (170, 1));
        assert_eq!(b.state.window.active(), source);
        assert_eq!(b.state.window.panes[0].view().caret, (0, 0));
        // A null result must stop the lookup and say why, in B alone.
        b.key(Key::F(12), false);
        settle_until(&mut core, &mut [&mut a, &mut b], |clients| {
            clients[1].grid.text().contains("No definition found here")
        });
        assert!(!a.grid.text().contains("No definition found here"));
        a.typed("HERE ");
        settle(&mut core, &mut [&mut a, &mut b]);
        assert!(buffer_text(&core, "target.rs").contains("🦀HERE definition"));
        // Go Back returns to where the definition was asked from (#532).
        let state = &mut a.state;
        let out = (state.window).command(
            &mut state.replica,
            cellix_input::Command::GoBack,
            &cellix_render::CellMeasure,
        );
        a.out(out.expect("a way back"));
        settle(&mut core, &mut [&mut a, &mut b]);
        assert_eq!(a.state.window.active(), source);
        assert_eq!(a.state.window.panes[0].view().caret, (0, 1));
    }
}

#[test]
fn project_search_follows_only_its_window_and_selects_the_exact_unicode_hit() {
    let (dir, mut core) = core_with(&[("open.txt", "a first line\n")]);
    std::fs::write(
        dir.path().join("notes.txt"),
        "word\n".repeat(240) + "café 🦀 needle\n",
    )
    .unwrap();
    let mut a = StateClient::attach(&mut core, (100, 25));
    let mut b = StateClient::attach(&mut core, (100, 25));
    let mut old = StateClient::attach_at(
        &mut core,
        (100, 25),
        cellix_wire::state::PROJECT_SEARCH_SINCE - 1,
    );
    settle(&mut core, &mut [&mut a, &mut b, &mut old]);
    // attach_at advertises an older client. Also exercise the other
    // direction, a current client seeing a server without this command.
    old.state.replica.minor = cellix_wire::state::PROJECT_SEARCH_SINCE - 1;
    for client in [&mut a, &mut b, &mut old] {
        client.input(Input::Key {
            key: Key::Char('f'),
            mods: Mods {
                ctrl: true,
                shift: true,
                ..Default::default()
            },
            repeat: false,
        });
    }
    assert_eq!(
        old.state.window.said.as_deref(),
        Some("Update the server to search the project")
    );
    assert!(!old.grid.text().contains("SEARCH"));
    a.typed("needle");
    b.typed("first");
    settle_until(&mut core, &mut [&mut a, &mut b], |clients| {
        clients
            .iter()
            .all(|c| c.grid.text().contains("1 result in 1 file"))
    });
    assert!(a.grid.text().contains("notes.txt"));
    assert!(!b.grid.text().contains("notes.txt"));
    press_word(&mut a, "café");
    settle_until(&mut core, &mut [&mut a, &mut b], |clients| {
        let c = &clients[0].state;
        c.window.selected_text(&c.replica).as_deref() == Some("needle")
    });
    assert_eq!(a.label_of_active().as_deref(), Some("notes.txt"));
    assert_eq!(b.label_of_active().as_deref(), Some("open.txt"));
    assert!(b.grid.text().contains("1 result in 1 file"));
}

#[test]
fn project_search_never_selects_different_words_after_a_disk_edit() {
    let (dir, mut core) = core_with(&[("open.txt", "first\n")]);
    let path = dir.path().join("notes.txt");
    std::fs::write(&path, "the needle\n").unwrap();
    let mut a = StateClient::attach(&mut core, (100, 25));
    settle(&mut core, &mut [&mut a]);
    a.input(Input::Key {
        key: Key::Char('f'),
        mods: Mods {
            ctrl: true,
            shift: true,
            ..Default::default()
        },
        repeat: false,
    });
    a.typed("needle");
    settle_until(&mut core, &mut [&mut a], |clients| {
        clients[0].grid.text().contains("the needle")
    });
    std::fs::write(&path, "the thread\n").unwrap();
    press_word(&mut a, "the needle");
    settle_until(&mut core, &mut [&mut a], |clients| {
        clients[0].grid.text().contains("Search again")
    });
    assert!(a.state.window.selected_text(&a.state.replica).is_none());
}

#[test]
fn the_project_field_owns_copy_and_cut_until_find_in_file_takes_focus() {
    let (_dir, mut core) = core_with(&[("open.txt", "a first line\n")]);
    let mut a = StateClient::attach(&mut core, (100, 25));
    settle(&mut core, &mut [&mut a]);
    a.key(Key::Char('a'), true);
    a.input(Input::Key {
        key: Key::Char('f'),
        mods: Mods {
            ctrl: true,
            shift: true,
            ..Default::default()
        },
        repeat: false,
    });
    a.typed("needle");
    a.key(Key::Char('a'), true);
    a.key(Key::Char('c'), true);
    a.key(Key::Char('x'), true);
    assert_eq!(a.copied, ["needle", "needle"]);
    a.key(Key::Char('f'), true);
    a.key(Key::Char('a'), true);
    a.typed("first");
    settle_until(&mut core, &mut [&mut a], |clients| {
        clients[0].grid.text().contains("1 of 1")
    });
    assert_eq!(
        a.state.window.selected_text(&a.state.replica).as_deref(),
        Some("first")
    );
}

#[test]
fn the_project_search_budget_counts_every_copy_of_a_long_line() {
    let dir = tempfile::tempdir().unwrap();
    let line = "x".repeat(8192);
    std::fs::write(dir.path().join("many.txt"), &line).unwrap();
    let workspace = cellix_core::Workspace::new(dir.path().to_owned());
    let (hits, limited) = workspace.search_bounded("x", Default::default(), 9000);
    assert!(limited);
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].text, line);
}

fn caret_chord(key: Key) -> Input {
    Input::Key {
        key,
        mods: Mods {
            ctrl: true,
            shift: matches!(key, Key::Char(_)),
            alt: matches!(key, Key::Up | Key::Down),
            ..Default::default()
        },
        repeat: false,
    }
}

#[test]
fn a_state_window_can_type_ahead_of_its_multiple_selection_replies() {
    let (_dir, mut core) = core_with(&[("notes.txt", "cat café cat\ncat\n")]);
    let mut a = StateClient::attach(&mut core, (100, 25));
    let mut b = StateClient::attach(&mut core, (100, 25));
    settle(&mut core, &mut [&mut a, &mut b]);
    let id = a.state.window.active().unwrap();
    // Nothing has been delivered back when the last letter is typed.
    for _ in 0..3 {
        a.key(Key::Char('d'), true);
    }
    a.typed("dog");
    settle(&mut core, &mut [&mut a, &mut b]);
    assert_eq!(
        core.app().state_buffer(id).unwrap().text(),
        "dog café dog\ndog\n"
    );
    assert!(a.grid.text().contains("3 selections"), "{}", a.grid.text());
    assert!(!b.grid.text().contains("3 selections"));
    assert!(b.state.window.selected_text(&b.state.replica).is_none());
    a.key(Key::Backspace, false);
    settle(&mut core, &mut [&mut a, &mut b]);
    assert_eq!(
        core.app().state_buffer(id).unwrap().text(),
        "do café do\ndo\n"
    );
    a.key(Key::Esc, false);
    a.typed("t");
    settle(&mut core, &mut [&mut a, &mut b]);
    assert_eq!(
        core.app().state_buffer(id).unwrap().text(),
        "do café do\ndot\n"
    );
}

#[test]
fn add_cursor_clamps_to_short_lines_and_select_all_matches_is_one_undo_step() {
    let (_dir, mut core) = core_with(&[("notes.txt", "🐾cat\r\nx\r\ncat\r\n")]);
    let mut a = StateClient::attach(&mut core, (100, 25));
    settle(&mut core, &mut [&mut a]);
    let id = a.state.window.active().unwrap();
    a.key(Key::Right, false);
    a.input(caret_chord(Key::Char('l')));
    settle(&mut core, &mut [&mut a]);
    assert!(a.grid.text().contains("2 selections"), "{}", a.grid.text());
    a.input(Input::Text("row\nnext".into()));
    settle(&mut core, &mut [&mut a]);
    assert_eq!(
        core.app().state_buffer(id).unwrap().text(),
        "🐾row\r\nnext\r\nx\r\nrow\r\nnext\r\n"
    );
    a.key(Key::Char('z'), true);
    settle(&mut core, &mut [&mut a]);
    assert_eq!(
        core.app().state_buffer(id).unwrap().text(),
        "🐾cat\r\nx\r\ncat\r\n"
    );
    a.key(Key::Home, true);
    a.key(Key::End, false);
    a.input(caret_chord(Key::Down));
    a.input(caret_chord(Key::Up));
    a.typed("!");
    settle(&mut core, &mut [&mut a]);
    assert_eq!(
        core.app().state_buffer(id).unwrap().text(),
        "🐾!cat!\r\nx!\r\ncat\r\n"
    );
}

#[test]
fn a_second_window_edit_refuses_a_stale_multiple_replacement_as_a_whole() {
    let (_dir, mut core) = core_with(&[("notes.txt", "one and one\n")]);
    let mut a = StateClient::attach(&mut core, (100, 25));
    let mut b = StateClient::attach(&mut core, (100, 25));
    settle(&mut core, &mut [&mut a, &mut b]);
    let id = a.state.window.active().unwrap();
    a.input(caret_chord(Key::Char('l')));
    settle(&mut core, &mut [&mut a, &mut b]);
    assert!(a.grid.text().contains("2 selections"));
    b.typed("X");
    settle(&mut core, &mut [&mut b]);
    // A hasn't read the change yet and is still looking at two selections.
    a.typed("oops");
    settle(&mut core, &mut [&mut a, &mut b]);
    assert_eq!(
        core.app().state_buffer(id).unwrap().text(),
        "Xone and one\n"
    );
    assert!(a.grid.text().contains("File changed"), "{}", a.grid.text());
    assert!(!a.grid.text().contains("2 selections"));
}

#[test]
fn escape_leaves_the_last_added_caret_in_charge_after_typing() {
    let (_dir, mut core) = core_with(&[("notes.txt", "a\nb\n")]);
    let mut a = StateClient::attach(&mut core, (100, 25));
    settle(&mut core, &mut [&mut a]);
    let id = a.state.window.active().unwrap();
    a.key(Key::Down, false);
    a.input(caret_chord(Key::Up));
    a.typed("X");
    settle(&mut core, &mut [&mut a]);
    a.key(Key::Esc, false);
    a.typed("Y");
    settle(&mut core, &mut [&mut a]);
    assert_eq!(core.app().state_buffer(id).unwrap().text(), "XYa\nXb\n");
}

#[test]
fn copying_and_cutting_multiple_matches_includes_unwatched_lines_in_that_window_only() {
    let source = format!("cat\n{}cat\n", "line\n".repeat(900));
    let (_dir, mut core) = core_with(&[("notes.txt", &source)]);
    let mut a = StateClient::attach(&mut core, (100, 25));
    let mut b = StateClient::attach(&mut core, (100, 25));
    settle(&mut core, &mut [&mut a, &mut b]);
    let id = a.state.window.active().unwrap();
    assert!(a.state.replica.doc(id).unwrap().line(901).is_none());
    a.input(caret_chord(Key::Char('l')));
    a.key(Key::Char('c'), true);
    settle(&mut core, &mut [&mut a, &mut b]);
    assert_eq!(a.copied, ["cat\ncat"]);
    assert_eq!(core.app().state_buffer(id).unwrap().text(), source);
    a.key(Key::Char('x'), true);
    settle(&mut core, &mut [&mut a, &mut b]);
    assert_eq!(a.copied, ["cat\ncat", "cat\ncat"]);
    assert!(b.copied.is_empty());
    assert_eq!(
        core.app().state_buffer(id).unwrap().text(),
        source.replace("cat", "")
    );
}

fn tracked_command(client: &mut StateClient, command: Command) {
    let c = &mut client.state;
    let out = c
        .window
        .command(&mut c.replica, command, &cellix_render::CellMeasure)
        .expect("tracking command");
    client.out(out);
}

#[test]
fn tracking_is_shared_but_only_the_chosen_windows_caret_decides_a_suggestion() {
    let (_dir, mut core) = core_with(&[("notes.md", "one two\n")]);
    let mut a = StateClient::attach(&mut core, (130, 25));
    let mut b = StateClient::attach(&mut core, (130, 25));
    settle(&mut core, &mut [&mut a, &mut b]);
    let id = a.state.window.active().unwrap();
    // Before the toggle reply arrives, the next characters must still be suggestions.
    tracked_command(&mut a, Command::ToggleTracking);
    a.typed("new ");
    settle(&mut core, &mut [&mut a, &mut b]);
    assert!(
        b.state
            .replica
            .shell
            .tracked
            .iter()
            .any(|&(doc, _)| doc == id)
    );
    assert_eq!(
        core.app().state_buffer(id).unwrap().text(),
        "{++new ++}one two\n"
    );
    b.key(Key::End, false);
    b.typed("!");
    settle(&mut core, &mut [&mut a, &mut b]);
    assert_eq!(
        core.app().state_buffer(id).unwrap().text(),
        "{++new ++}one two{++!++}\n"
    );
    tracked_command(&mut a, Command::NextChange);
    settle(&mut core, &mut [&mut a, &mut b]);
    assert!(a.grid.text().contains("2 of 2"), "{}", a.grid.text());
    tracked_command(&mut a, Command::RejectChange);
    settle(&mut core, &mut [&mut a, &mut b]);
    assert_eq!(
        core.app().state_buffer(id).unwrap().text(),
        "{++new ++}one two\n"
    );
    tracked_command(&mut b, Command::AcceptAllChanges);
    settle(&mut core, &mut [&mut a, &mut b]);
    assert_eq!(core.app().state_buffer(id).unwrap().text(), "new one two\n");
    tracked_command(&mut b, Command::ToggleTracking);
    settle(&mut core, &mut [&mut a, &mut b]);
    assert!(a.state.replica.shell.tracked.is_empty());
}

#[test]
fn an_edit_sent_before_the_other_window_enabled_tracking_cannot_bypass_it() {
    let (_dir, mut core) = core_with(&[("notes.md", "first\n")]);
    let mut a = StateClient::attach(&mut core, (120, 25));
    let mut b = StateClient::attach(&mut core, (120, 25));
    settle(&mut core, &mut [&mut a, &mut b]);
    let id = a.state.window.active().unwrap();
    tracked_command(&mut a, Command::ToggleTracking);
    settle(&mut core, &mut [&mut a]);
    b.typed("x");
    settle(&mut core, &mut [&mut a, &mut b]);
    assert_eq!(core.app().state_buffer(id).unwrap().text(), "first\n");
    assert!(
        b.state
            .replica
            .shell
            .tracked
            .iter()
            .any(|&(doc, _)| doc == id)
    );
    assert!(
        b.grid.text().contains("Track Changes is on"),
        "{}",
        b.grid.text()
    );
}

#[test]
fn a_state_window_tracks_a_multi_caret_replacement_as_one_undo_step() {
    let (_dir, mut core) = core_with(&[("notes.md", "one and one\r\n")]);
    let mut a = StateClient::attach(&mut core, (100, 25));
    settle(&mut core, &mut [&mut a]);
    let id = a.state.window.active().unwrap();
    tracked_command(&mut a, Command::ToggleTracking);
    settle(&mut core, &mut [&mut a]);
    a.input(caret_chord(Key::Char('l')));
    a.input(Input::Text("two".into()));
    settle(&mut core, &mut [&mut a]);
    assert_eq!(
        core.app().state_buffer(id).unwrap().text(),
        "{--one--}{++two++} and {--one--}{++two++}\r\n"
    );
    a.key(Key::Char('z'), true);
    settle(&mut core, &mut [&mut a]);
    assert_eq!(
        core.app().state_buffer(id).unwrap().text(),
        "one and one\r\n"
    );
}

#[test]
fn next_change_then_accept_decides_the_second_of_two_touching_suggestions() {
    let (_dir, mut core) = core_with(&[("notes.md", "{--before--}{++after++}\n")]);
    let mut a = StateClient::attach(&mut core, (120, 25));
    settle(&mut core, &mut [&mut a]);
    let id = a.state.window.active().unwrap();
    tracked_command(&mut a, Command::NextChange);
    settle(&mut core, &mut [&mut a]);
    assert!(a.grid.text().contains("2 of 2"), "{}", a.grid.text());
    tracked_command(&mut a, Command::AcceptChange);
    settle(&mut core, &mut [&mut a]);
    assert_eq!(
        core.app().state_buffer(id).unwrap().text(),
        "{--before--}after\n"
    );
}

#[test]
fn state_typing_undo_splits_at_spaces_pastes_and_caret_moves() {
    let (_dir, mut core) = two_files();
    let mut a = StateClient::attach(&mut core, (100, 30));
    settle(&mut core, &mut [&mut a]);
    a.press_tab("notes.txt");
    settle(&mut core, &mut [&mut a]);
    a.typed("café λ");
    settle(&mut core, &mut [&mut a]);
    a.typed("ab");
    let out = a
        .state
        .window
        .paste(&mut a.state.replica, "p", &cellix_render::CellMeasure);
    a.out(out);
    a.typed("cd");
    a.key(Key::Left, false);
    a.key(Key::Right, false);
    a.typed("ef");
    settle(&mut core, &mut [&mut a]);
    let check = |core: &Core, prefix: &str| {
        assert_eq!(
            buffer_text(core, "notes.txt"),
            format!("{prefix}one\ntwo\nthree\n")
        )
    };
    check(&core, "café λabpcdef");
    for expected in ["café λabpcd", "café λabp", "café λab", "café ", "café", ""] {
        a.key(Key::Char('z'), true);
        settle(&mut core, &mut [&mut a]);
        check(&core, expected);
    }
    for expected in [
        "café",
        "café ",
        "café λab",
        "café λabp",
        "café λabpcd",
        "café λabpcdef",
    ] {
        a.key(Key::Char('y'), true);
        settle(&mut core, &mut [&mut a]);
        check(&core, expected);
    }
}

#[test]
fn state_typing_undo_stops_between_windows_and_at_the_saved_text() {
    let (dir, mut core) = two_files();
    let mut a = StateClient::attach(&mut core, (100, 30));
    let mut b = StateClient::attach(&mut core, (100, 30));
    settle(&mut core, &mut [&mut a, &mut b]);
    a.press_tab("notes.txt");
    b.press_tab("notes.txt");
    settle(&mut core, &mut [&mut a, &mut b]);
    a.typed("first");
    a.key(Key::Char('s'), true);
    settle(&mut core, &mut [&mut a, &mut b]);
    let saved = "firstone\ntwo\nthree\n";
    assert_eq!(
        std::fs::read_to_string(dir.path().join("notes.txt")).unwrap(),
        saved
    );
    a.typed("two");
    settle(&mut core, &mut [&mut a, &mut b]);
    b.key(Key::Home, false);
    for _ in 0..8 {
        b.key(Key::Right, false);
    }
    b.typed("three");
    settle(&mut core, &mut [&mut a, &mut b]);
    assert_eq!(
        buffer_text(&core, "notes.txt"),
        "firsttwothreeone\ntwo\nthree\n"
    );
    a.typed("four");
    settle(&mut core, &mut [&mut a, &mut b]);
    for expected in [
        "firsttwothreeone\ntwo\nthree\n",
        "firsttwoone\ntwo\nthree\n",
        saved,
        "one\ntwo\nthree\n",
    ] {
        a.key(Key::Char('z'), true);
        settle(&mut core, &mut [&mut a, &mut b]);
        assert_eq!(buffer_text(&core, "notes.txt"), expected);
    }
    assert_eq!(
        std::fs::read_to_string(dir.path().join("notes.txt")).unwrap(),
        saved
    );
}

#[test]
fn state_quick_open_keeps_typeahead_and_dismissal_in_their_own_windows() {
    let (dir, mut core) = two_files();
    std::fs::write(dir.path().join("picked.txt"), "alpha\nbravo\ncharlie\n").unwrap();
    let mut a = StateClient::attach(&mut core, (106, 30));
    let mut b = StateClient::attach(&mut core, (106, 30));
    settle(&mut core, &mut [&mut a, &mut b]);
    let other = b.state.window.active();
    // Enter and Esc reach the clients before either search has an answer.
    a.key(Key::Char('p'), true);
    a.typed("picked:2:4");
    a.key(Key::Enter, false);
    b.key(Key::Char('p'), true);
    b.typed("other");
    b.key(Key::Esc, false);
    settle(&mut core, &mut [&mut a, &mut b]);
    let id = a.state.window.active().unwrap();
    assert_eq!(
        core.app().state_buffer(id).unwrap().text(),
        "alpha\nbravo\ncharlie\n"
    );
    assert_eq!(a.state.window.panes[0].view().caret, (1, 3));
    assert_eq!(b.state.window.active(), other);
    assert!(!b.state.window.palette.is_open());
    assert!(!a.state.window.palette.is_open());
    // Each sees its own query and can pick from it by mouse.
    a.key(Key::Char('p'), true);
    a.typed("notes");
    b.key(Key::Char('p'), true);
    b.typed("picked");
    settle(&mut core, &mut [&mut a, &mut b]);
    assert_eq!(a.state.window.palette.field().unwrap().text(), "notes");
    assert_eq!(b.state.window.palette.field().unwrap().text(), "picked");
    let area = b.state.window.palette.bounds(b.grid.area()).unwrap();
    let y = (area.y + 2..area.bottom())
        .find(|&y| b.grid.row_text(y).contains("picked.txt"))
        .unwrap();
    for kind in [MouseKind::Left, MouseKind::Up] {
        b.input(Input::Mouse {
            kind,
            x: f32::from(area.x + 6),
            y: f32::from(y) + 0.5,
            steps: 1,
            mods: Default::default(),
        });
    }
    settle(&mut core, &mut [&mut a, &mut b]);
    assert_eq!(b.state.window.active(), Some(id));
    assert!(!b.state.window.palette.is_open());
    assert!(a.state.window.palette.is_open());
    assert_eq!(a.state.window.panes[0].view().caret, (1, 3));
}

#[test]
fn state_quick_open_pages_results_and_rejects_an_old_or_unseen_pick() {
    use cellix_wire::state::{Action, Quick, QuickRow, SHELL};
    let (dir, mut core) = two_files();
    for n in 0..165 {
        std::fs::write(dir.path().join(format!("chapter{n:03}.txt")), n.to_string()).unwrap();
    }
    let mut a = StateClient::attach(&mut core, (105, 26));
    settle(&mut core, &mut [&mut a]);
    let initial = a.state.window.active();
    a.key(Key::Char('p'), true);
    a.typed("chapter");
    settle_until(&mut core, &mut [&mut a], |cs| {
        cs[0]
            .quick_lists
            .last()
            .is_some_and(|l| l.query == "chapter" && !l.walking)
    });
    let lists = |a: &StateClient| {
        a.quick_lists
            .iter()
            .filter(|l| l.query == "chapter")
            .cloned()
            .collect::<Vec<_>>()
    };
    let first = lists(&a).pop().unwrap();
    assert!(first.more);
    let QuickRow::File { token, .. } = first.rows[0] else {
        panic!()
    };
    for _ in 0..20 {
        a.key(Key::PageDown, false);
        settle(&mut core, &mut [&mut a]);
        if lists(&a).iter().any(|page| page.from > 0) {
            break;
        }
    }
    let pages = lists(&a);
    assert!(pages.iter().all(|l| l.rows.len() <= 128));
    let last = pages.last().unwrap();
    assert_eq!(last.from as usize + last.rows.len(), 165);
    assert!(!last.more);
    let send = |a: &mut StateClient, search, token| {
        let out = a.state.window.act_on(
            &a.state.replica,
            SHELL,
            Action::Quick(Quick::Pick { search, token }),
        );
        a.out(out);
    };
    send(&mut a, first.search, u32::MAX);
    a.typed("16");
    send(&mut a, first.search, token);
    settle(&mut core, &mut [&mut a]);
    assert_eq!(a.state.window.active(), initial);
    assert_eq!(a.state.replica.shell.tabs.len(), 2);
    assert!(a.state.window.palette.is_open());
    a.key(Key::Enter, false);
    settle(&mut core, &mut [&mut a]);
    let id = a.state.window.active().unwrap();
    assert!(
        core.app()
            .state_buffer(id)
            .unwrap()
            .text()
            .starts_with("16")
    );
}

#[test]
fn state_quick_open_never_asks_an_older_server_for_matches() {
    let (_dir, mut core) = two_files();
    let mut old = StateClient::attach_at(&mut core, (110, 24), cellix_wire::state::QUICK_SINCE - 1);
    settle(&mut core, &mut [&mut old]);
    // The test server itself advertises today's version on Start.
    old.state.replica.minor = cellix_wire::state::QUICK_SINCE - 1;
    let sent = old.up;
    old.key(Key::Char('p'), true);
    settle(&mut core, &mut [&mut old]);
    assert_eq!(sent, old.up);
    assert_eq!(
        old.state.window.said.as_deref(),
        Some("Update the server to use Quick Open")
    );
    assert!(!old.state.window.palette.is_open());
    assert!(!old.grid.text().contains("Search files,"));
    assert!(!old.grid.text().contains("Not something this server does"));
}

#[test]
fn state_quick_open_clamps_a_pasted_position_to_the_files_character_boundaries() {
    let (dir, mut core) = two_files();
    std::fs::write(dir.path().join("end.txt"), "one\né石").unwrap();
    let mut a = StateClient::attach(&mut core, (106, 30));
    settle(&mut core, &mut [&mut a]);
    a.key(Key::Char('p'), true);
    let out = a
        .state
        .paste("end.txt:999999999:1000\n", &cellix_render::CellMeasure);
    a.out(out);
    a.key(Key::Enter, false);
    settle(&mut core, &mut [&mut a]);
    assert_eq!(a.state.window.panes[0].view().caret, (1, 2));
    a.typed("!");
    settle(&mut core, &mut [&mut a]);
    assert_eq!(
        core.app()
            .state_buffer(a.state.window.active().unwrap())
            .unwrap()
            .text(),
        "one\né石!"
    );
}

#[test]
fn state_quick_open_can_focus_an_existing_agent_without_starting_another() {
    let (_dir, mut core) = two_files();
    core.app_mut().start_stand_in("Codex", "cat");
    let id = core.app().state_shell().programs[0].id;
    let mut a = StateClient::attach(&mut core, (140, 30));
    settle(&mut core, &mut [&mut a]);
    // From a server with the Agents tab, the command opens that.
    a.state.replica.minor = cellix_wire::agents_list::SINCE - 1;
    a.state.window.side.put_away();
    a.key(Key::Char('p'), true);
    a.typed(">list agents");
    a.key(Key::Enter, false);
    settle(&mut core, &mut [&mut a]);
    assert!(
        a.grid.text().contains("Find a running agent"),
        "{}",
        a.grid.text()
    );
    assert!(a.grid.text().contains("Codex"), "{}", a.grid.text());
    a.key(Key::Enter, false);
    settle(&mut core, &mut [&mut a]);
    assert_eq!(a.state.window.side.active, Some(id));
    assert!(a.state.window.side.open && a.state.window.side.focused);
    assert_eq!(core.app().state_shell().programs.len(), 1);
}

#[test]
fn state_quick_open_borrows_focus_from_search_and_gives_it_back_on_escape() {
    use cellix_render::{FontMeasure, Measure, Paint, UNIT};
    let (_dir, mut core) = two_files();
    let mut a = StateClient::attach(&mut core, (124, 32));
    settle(&mut core, &mut [&mut a]);
    let measure: std::rc::Rc<dyn Measure> =
        std::rc::Rc::new(FontMeasure::new(19, 56).with_type_row(40));
    let focused = |a: &mut StateClient| {
        a.state.draw(&mut a.grid, &measure);
        let focus = a.state.window.theme.focus;
        a.grid
            .paint
            .iter()
            .filter_map(|p| match p {
                Paint::Panel {
                    bounds,
                    border: Some(c),
                    ..
                } if *c == focus => Some((bounds.x, bounds.h)),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    a.input(Input::Key {
        key: Key::Char('f'),
        mods: Mods {
            ctrl: true,
            shift: true,
            ..Default::default()
        },
        repeat: false,
    });
    a.typed("two");
    settle(&mut core, &mut [&mut a]);
    let search = focused(&mut a);
    assert_eq!(search.len(), 1, "{search:?}");
    a.key(Key::Char('p'), true);
    settle(&mut core, &mut [&mut a]);
    let quick = focused(&mut a);
    assert_eq!(quick.len(), 1, "{quick:?}");
    assert!(quick[0].0 > search[0].0);
    assert_eq!(quick[0].1, UNIT, "a padded row keeps room inside the field");
    a.key(Key::Esc, false);
    settle(&mut core, &mut [&mut a]);
    assert_eq!(focused(&mut a), search);
    a.typed("!");
    assert!(a.grid.text().contains("two!"), "{}", a.grid.text());
}

/// Each line and word command does in a state window what the editor does, the caret where it
/// leaves it, at once and before the server has answered.
#[test]
fn a_state_window_edits_lines_and_words_as_the_editor_does() {
    use cellix_input::{Command::*, Direction::*};
    let text = "fn main() {\n    let one = two;\n\tthree four\n\n  last";
    let starts = [(0, 0), (0, 3), (1, 0), (1, 12), (2, 6), (3, 0), (4, 6)];
    let commands = [
        DeleteWordLeft,
        DeleteWordRight,
        DeleteToLineStart,
        DeleteToLineEnd,
        DeleteLine,
        DuplicateLine,
        InsertLineAbove,
        InsertLineBelow,
        MoveLineUp,
        MoveLineDown,
        Outdent,
        Cut,
    ];
    let check = |commands: &[Command]| {
        for (end, tail) in [("\n", ""), ("\n", "\n"), ("\r\n", "\r\n")] {
            let text = format!("{}{tail}", text.replace('\n', end));
            for &command in commands {
                // Each place in a file of its own, all in one workspace.
                let cases: Vec<_> = (starts.iter().flat_map(|s| [(*s, 0), (*s, 4)]))
                    .enumerate()
                    .map(|(n, case)| (format!("case-{n}.txt"), case))
                    .collect();
                let files: Vec<_> = (cases.iter())
                    .map(|(name, _)| (name.as_str(), text.as_str()))
                    .collect();
                let (dir, _core) = core_with(&files);
                let mut app = App::new(dir.path().to_path_buf(), (100, 30));
                let (_dir, mut core) = core_with(&files);
                let mut c = StateClient::attach(&mut core, (400, 30));
                settle(&mut core, &mut [&mut c]);
                for (name, ((line, column), selects)) in &cases {
                    let steps = || {
                        (0..*line)
                            .map(|_| Move(Down, false))
                            .chain((0..*column).map(|_| Move(Right, false)))
                            .chain((0..*selects).map(|_| Move(Right, true)))
                            .chain([command, Type('x')])
                            .collect::<Vec<_>>()
                    };
                    app.open(&dir.path().join(name)).unwrap();
                    steps().into_iter().for_each(|step| app.run(step));
                    c.press_tab(name);
                    settle(&mut core, &mut [&mut c]);
                    for step in steps() {
                        match step {
                            Type(x) => c.typed(&x.to_string()),
                            step => {
                                let state = &mut c.state;
                                let out = state
                                    .window
                                    .command(&mut state.replica, step, &cellix_render::CellMeasure)
                                    .unwrap_or_else(|| panic!("no way to run {step:?}"));
                                c.out(out);
                            }
                        }
                    }
                    settle(&mut core, &mut [&mut c]);
                    assert_eq!(
                        buffer_text(&core, name),
                        app.active_text().unwrap(),
                        "{command:?} at {line}, {column}, {selects} selected, in {text:?}"
                    );
                }
            }
        }
    };
    // Shared out to keep it short.
    std::thread::scope(|scope| {
        for commands in commands.chunks(3) {
            scope.spawn(|| check(commands));
        }
    });
}

/// Outdent takes the indent and leaves the caret, and what's selected, by their own letters:
/// they stood where they were by number, four letters along.
#[test]
fn outdent_keeps_the_caret_and_the_selection_by_their_letters() {
    use cellix_input::{Command::*, Direction::*};
    for (selects, want) in [(0, "  one Xtwo"), (3, "  one X")] {
        let (dir, _core) = core_with(&[("a.txt", "      one two")]);
        let mut app = App::new(dir.path().to_path_buf(), (100, 30));
        app.open(&dir.path().join("a.txt")).unwrap();
        for _ in 0..10 {
            app.run(Move(Right, false));
        }
        for _ in 0..selects {
            app.run(Move(Right, true));
        }
        app.run(Outdent);
        app.run(Type('X'));
        assert_eq!(app.active_text().unwrap(), want, "{selects} selected");
    }
}

/// A command the host runs on a file works where that window's own caret is, with what it just
/// typed counted in, and leaves the caret of the workspace's own where it was.
#[test]
fn a_state_windows_file_command_works_at_its_own_caret() {
    let text = "let a = 1;\nlet b = 2;\nlet c = 3;\nlet d = 4;\n";
    let (_dir, mut core) = core_with(&[("a.rs", text)]);
    let mut a = StateClient::attach(&mut core, (100, 30));
    let mut b = StateClient::attach(&mut core, (100, 30));
    settle(&mut core, &mut [&mut a, &mut b]);
    let comment = |c: &mut StateClient| {
        c.input(Input::Key {
            key: Key::Char('/'),
            mods: Mods {
                ctrl: true,
                ..Mods::default()
            },
            repeat: false,
        });
    };
    a.key(Key::Down, false);
    a.key(Key::Down, false);
    for _ in 0..3 {
        b.key(Key::Down, false);
    }
    // Typed and commented at once, before the server has answered either.
    a.typed("x");
    comment(&mut a);
    settle(&mut core, &mut [&mut a, &mut b]);
    let third = "let a = 1;\nlet b = 2;\n// xlet c = 3;\nlet d = 4;\n";
    assert_eq!(buffer_text(&core, "a.rs"), third);
    comment(&mut b);
    settle(&mut core, &mut [&mut a, &mut b]);
    let both = third.replace("let d", "// let d");
    assert_eq!(buffer_text(&core, "a.rs"), both);
}

/// The keys reach them, and Cut puts what it takes on the clipboard.
#[test]
fn a_state_windows_keys_cut_delete_words_and_move_lines() {
    let (_dir, mut core) = core_with(&[("a.txt", "one two\nthree\n")]);
    let mut c = StateClient::attach(&mut core, (100, 30));
    settle(&mut core, &mut [&mut c]);
    let press = |c: &mut StateClient, key, ctrl, shift, alt| {
        c.input(Input::Key {
            key,
            mods: Mods {
                ctrl,
                shift,
                alt,
                ..Mods::default()
            },
            repeat: false,
        });
    };
    c.key(Key::End, false);
    press(&mut c, Key::Backspace, false, false, true);
    settle(&mut core, &mut [&mut c]);
    assert_eq!(buffer_text(&core, "a.txt"), "one \nthree\n");
    press(&mut c, Key::Char('K'), true, true, false);
    settle(&mut core, &mut [&mut c]);
    assert_eq!(buffer_text(&core, "a.txt"), "three\n");
    press(&mut c, Key::End, false, true, false);
    press(&mut c, Key::Char('x'), true, false, false);
    settle(&mut core, &mut [&mut c]);
    assert_eq!(buffer_text(&core, "a.txt"), "\n");
    assert_eq!(c.copied.last().map(String::as_str), Some("three"));
}

/// What these come to is told to the window that asked, at its own caret, and to no other:
/// words on its status row, or a question.
#[test]
fn a_state_window_is_told_what_its_workspace_commands_came_to() {
    use super::state_review_tests::git;
    let dir = tempfile::tempdir().unwrap();
    let root = dunce::canonicalize(dir.path()).unwrap();
    let commit = |file: &str, text: &str, message: &str| {
        std::fs::write(root.join(file), text).unwrap();
        git(&root, &["add", file]);
        git(&root, &["commit", "-q", "-m", message]);
    };
    git(&root, &["init", "-q", "-b", "main"]);
    git(&root, &["config", "user.email", "t@example.com"]);
    git(&root, &["config", "user.name", "Tester"]);
    commit("a.txt", "one\n", "the first line");
    commit("a.txt", "one\ntwo\n", "the second line");
    git(&root, &["checkout", "-q", "-b", "other"]);
    commit("b.txt", "b\n", "another branch's");
    git(&root, &["checkout", "-q", "main"]);
    let merge = ["merge", "-q", "--no-ff", "--no-commit", "other"];
    git(&root, &merge);
    let mut app = App::new(root.clone(), (100, 30));
    app.open(&root.join("a.txt")).unwrap();
    let mut core = Core::new(app, None);
    let mut a = StateClient::attach(&mut core, (120, 30));
    let mut b = StateClient::attach(&mut core, (120, 30));
    settle(&mut core, &mut [&mut a, &mut b]);
    let ask = |c: &mut StateClient, name: &str| {
        c.key(Key::Char('p'), true);
        c.typed(&format!(">{name}"));
        c.key(Key::Enter, false);
    };
    a.key(Key::Down, false);
    ask(&mut a, "Git: Blame Line");
    settle(&mut core, &mut [&mut a, &mut b]);
    let said = a.state.window.said.clone().unwrap_or_default();
    assert!(said.contains("the second line"), "{said}");
    assert_eq!(b.state.window.said, None);

    ask(&mut a, "Git: Abort Merge");
    settle(&mut core, &mut [&mut a, &mut b]);
    a.draw();
    assert!(
        a.grid.text().contains("Abandon the merge of"),
        "{}",
        a.grid.text()
    );
}

/// Tab, Enter after a bracket and Outdent go by the file's own indentation, as on frames: in a
/// project of tabs or of two spaces a state window put in four spaces.
#[test]
fn a_state_window_indents_by_the_files_own_settings() {
    let config =
        "root = true\n[*.rs]\nindent_style = tab\n[*.js]\nindent_style = space\nindent_size = 2\n";
    for (name, unit) in [("a.rs", "\t"), ("a.js", "  ")] {
        let (_dir, mut core) = core_with(&[(name, "x\n"), (".editorconfig", config)]);
        let mut a = StateClient::attach(&mut core, (100, 30));
        settle(&mut core, &mut [&mut a]);
        a.key(Key::Tab, false);
        settle(&mut core, &mut [&mut a]);
        assert_eq!(
            buffer_text(&core, name),
            format!("{unit}x\n"),
            "Tab in {name}"
        );
        a.key(Key::BackTab, false);
        settle(&mut core, &mut [&mut a]);
        assert_eq!(buffer_text(&core, name), "x\n", "Shift+Tab in {name}");
        a.typed("{");
        a.key(Key::Enter, false);
        settle(&mut core, &mut [&mut a]);
        let text = buffer_text(&core, name);
        assert!(
            text.starts_with(&format!("{{\n{unit}")),
            "Enter in {name}: {text:?}"
        );
    }
}

/// Enter with several carets keeps each line's indent and opens a pair of brackets, as on
/// frames, and leaves every caret where its own line begins.
#[test]
fn enter_at_several_state_carets_keeps_each_lines_indent() {
    let text = "  if a {}\n  if b {}\n\tc\n";
    let (_dir, mut core) = core_with(&[("a.rs", text)]);
    let mut a = StateClient::attach(&mut core, (100, 30));
    settle(&mut core, &mut [&mut a]);
    for _ in 0..8 {
        a.key(Key::Right, false);
    }
    let out = (a.state.window).command(
        &mut a.state.replica,
        Command::AddCursorBelow,
        &cellix_render::CellMeasure,
    );
    a.out(out.expect("several carets"));
    settle(&mut core, &mut [&mut a]);
    a.key(Key::Enter, false);
    a.typed("x");
    settle(&mut core, &mut [&mut a]);
    assert_eq!(
        buffer_text(&core, "a.rs"),
        "  if a {\n      x\n  }\n  if b {\n      x\n  }\n\tc\n"
    );
}

/// Ctrl+Z pressed again, or right behind a letter, before the server has answered takes back
/// another step: over a slow connection each press but the first was refused.
#[test]
fn undo_pressed_again_before_the_server_answers_takes_another_step() {
    for name in ["a.rs", "a.md"] {
        let (_dir, mut core) = core_with(&[(name, "one\n")]);
        let mut a = StateClient::attach(&mut core, (100, 30));
        let mut b = StateClient::attach(&mut core, (100, 30));
        settle(&mut core, &mut [&mut a, &mut b]);
        a.typed("ab cd ef ");
        for _ in 0..20 {
            tracked_command(&mut a, Command::Undo);
        }
        settle(&mut core, &mut [&mut a, &mut b]);
        assert_eq!(buffer_text(&core, name), "one\n", "{name}");
        for _ in 0..20 {
            tracked_command(&mut a, Command::Redo);
        }
        settle(&mut core, &mut [&mut a, &mut b]);
        assert_eq!(buffer_text(&core, name), "ab cd ef one\n", "{name}");
        // Both windows show it, and the next letter goes in where the caret is shown.
        assert!(a.grid.text().contains("ab cd ef one"), "{}", a.grid.text());
        assert!(b.grid.text().contains("ab cd ef one"), "{}", b.grid.text());
        // Someone else's change in between is never taken back unseen.
        b.typed("Z");
        settle(&mut core, &mut [&mut b]);
        tracked_command(&mut a, Command::Undo);
        settle(&mut core, &mut [&mut a, &mut b]);
        assert!(buffer_text(&core, name).contains('Z'), "{name}");
    }
}

/// An agent's write to a file open in a window sends it the lines it changed, not the file
/// again, and the window's caret stays on its words (#489).
#[test]
fn an_agents_write_to_an_open_file_sends_a_window_only_its_changes() {
    let lines: Vec<String> = (0..600).map(|n| format!("row {n}\n")).collect();
    let was = lines.concat();
    let (dir, mut core) = core_with(&[("many.txt", &was)]);
    let mut a = StateClient::attach(&mut core, (120, 40));
    settle(&mut core, &mut [&mut a]);
    a.draw();
    press_word(&mut a, "row 12");
    let line = |a: &StateClient| {
        let window = &a.state.window;
        window.panes[window.focus].view().caret.0
    };
    assert_eq!(line(&a), 12);
    let held = a.down[0];
    let now = was.replacen("row 3\n", "new\nnew\nrow 3\n", 1);
    std::fs::write(dir.path().join("many.txt"), &now).unwrap();
    settle_until(&mut core, &mut [&mut a], |c| {
        let window = &c[0].state.window;
        window.panes[window.focus].view().caret.0 != 12
    });
    a.draw();
    assert!(a.grid.text().contains("new"));
    assert_eq!(buffer_text(&core, "many.txt"), now);
    assert_eq!(line(&a), 14);
    assert!(a.down[0] - held < 2048, "{} bytes", a.down[0] - held);
}

/// Claude Code is told what's selected in a state window, and nothing is sent of it while no
/// agent is connected.
#[test]
fn claude_code_hears_what_is_selected_in_a_state_window() {
    let (_dir, mut core) = core_with(&[("a.txt", "one two\nthree\n")]);
    let mut a = StateClient::attach(&mut core, (120, 30));
    settle(&mut core, &mut [&mut a]);
    a.draw();
    let sent = |a: &StateClient| a.up[0];
    a.key(Key::Down, false);
    settle_quiet(&mut core, &mut a);
    let held = sent(&a);
    a.key(Key::Up, false);
    a.draw();
    let moved = sent(&a) - held;
    settle_quiet(&mut core, &mut a);
    assert_eq!(sent(&a), held + moved, "nobody listens");
    core.app_mut().pretend_ide = true;
    core.stale_all();
    settle(&mut core, &mut [&mut a]);
    a.draw();
    tracked_command(&mut a, cellix_input::Command::SelectAll);
    let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
    let selected = loop {
        a.draw();
        settle(&mut core, &mut [&mut a]);
        let said = core.app().ide_selection().unwrap();
        if said["selection"]["isEmpty"] == false {
            break said;
        }
        assert!(std::time::Instant::now() < until, "{said}");
        std::thread::sleep(std::time::Duration::from_millis(20));
    };
    assert_eq!(selected["text"], "one two\nthree\n");
    assert_eq!(selected["selection"]["start"]["line"], 0);
    let held = sent(&a);
    a.draw();
    settle(&mut core, &mut [&mut a]);
    assert_eq!(sent(&a), held, "told once");
}

/// What a window types on its way to something else goes nowhere it isn't meant to, as on
/// frames: after closing a file with unsaved edits nothing typed reaches the file, a letter
/// with Alt types nothing, and Cmd+Left is the start of the line. A save says so in the foot.
#[test]
fn keys_typed_before_an_answer_reach_what_they_are_for() {
    let (_dir, mut core) = core_with(&[("a.txt", "one two\n")]);
    let mut a = StateClient::attach(&mut core, (120, 30));
    settle(&mut core, &mut [&mut a]);
    a.typed("x");
    a.input(Input::Key {
        key: Key::Left,
        mods: Mods {
            cmd: true,
            ..Mods::default()
        },
        repeat: false,
    });
    a.typed("y");
    a.input(Input::Key {
        key: Key::Char(']'),
        mods: Mods {
            alt: true,
            ..Mods::default()
        },
        repeat: false,
    });
    settle(&mut core, &mut [&mut a]);
    assert_eq!(buffer_text(&core, "a.txt"), "yxone two\n");
    a.key(Key::Char('w'), true);
    a.typed("n");
    settle(&mut core, &mut [&mut a]);
    assert_eq!(
        buffer_text(&core, "a.txt"),
        "yxone two\n",
        "typed at a question"
    );
    a.draw();
    assert!(a.grid.text().contains("Don't Save"), "{}", a.grid.text());
    a.key(Key::Esc, false);
    settle(&mut core, &mut [&mut a]);
    a.typed("z");
    settle(&mut core, &mut [&mut a]);
    assert!(
        buffer_text(&core, "a.txt").contains('z'),
        "the file is typed in again"
    );
    a.key(Key::Char('s'), true);
    settle(&mut core, &mut [&mut a]);
    a.draw();
    assert!(a.grid.text().contains("Saved a.txt"), "{}", a.grid.text());
}

/// What's typed right after the key that opens a terminal waits for it, with a file in front
/// too, whose commands go with its selection.
#[test]
fn a_command_typed_with_the_key_that_opens_a_terminal_reaches_it() {
    let (_dir, mut core) = core_with(&[("a.txt", "one\n")]);
    let mut a = StateClient::attach(&mut core, (120, 30));
    settle(&mut core, &mut [&mut a]);
    a.key(Key::Char('j'), true);
    a.typed("echo ma''rker-7");
    a.key(Key::Enter, false);
    settle_until(&mut core, &mut [&mut a], |c| {
        c[0].grid.text().contains("marker-7")
    });
    assert_eq!(buffer_text(&core, "a.txt"), "one\n");
}

/// A window says quietly that another has the workspace open, and stops once it goes.
#[test]
fn a_state_window_says_another_has_the_workspace_open() {
    let (_dir, mut core) = core_with(&[("a.txt", "one\n")]);
    let mut a = StateClient::attach(&mut core, (140, 30));
    settle(&mut core, &mut [&mut a]);
    a.draw();
    assert!(!a.grid.text().contains("Also open"));
    let mut b = StateClient::attach(&mut core, (140, 30));
    settle(&mut core, &mut [&mut a, &mut b]);
    for window in [&mut a, &mut b] {
        window.draw();
        let text = window.grid.text();
        assert!(text.contains("Also open"), "{text}");
    }
    drop(b);
    settle_until(&mut core, &mut [&mut a], |c| {
        !c[0].grid.text().contains("Also open")
    });
}

/// What the workspace said before a window came, such as that unsaved edits are back, is in
/// that window's foot too, and what the window's own client has it say.
#[test]
fn a_new_state_window_says_what_was_said_before_it_came() {
    let (_dir, mut core) = core_with(&[("a.txt", "one\n")]);
    core.app_mut()
        .say("Unsaved edits to 1 file are back as you left them");
    let mut a = StateClient::attach(&mut core, (140, 30));
    settle(&mut core, &mut [&mut a]);
    a.draw();
    assert!(
        a.grid.text().contains("are back as you left them"),
        "{}",
        a.grid.text()
    );
    a.send(&ClientMsg::Command(cellix_wire::WireCommand::Say(
        "Restarted the workspace server".into(),
    )));
    settle(&mut core, &mut [&mut a]);
    a.draw();
    assert!(
        a.grid.text().contains("Restarted the workspace server"),
        "{}",
        a.grid.text()
    );
}
