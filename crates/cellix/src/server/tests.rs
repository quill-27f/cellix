//! The server's work with clients in the same process, through the real codec (`Pipe`).

use super::*;
use cellix_wire::{ClientConn, Display, Pipe};
#[cfg(unix)]
use std::sync::atomic::AtomicBool;
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

fn hello(major: u16, runtime: Option<&str>, size: (u16, u16)) -> ClientMsg {
    ClientMsg::Hello(Hello {
        major,
        minor: cellix_wire::MINOR,
        version: "test".into(),
        client: ClientKind::Test,
        runtime: runtime.map(str::to_string),
        display: Display {
            cols: size.0,
            rows: size.1,
            ..Display::default()
        },
        caps: Caps {
            regions: true,
            acks_shown: true,
            list_answers: false,
            ..Caps::default()
        },
    })
}

fn core() -> (tempfile::TempDir, Core) {
    let dir = tempfile::tempdir().unwrap();
    let root = dunce::canonicalize(dir.path()).unwrap();
    std::fs::write(root.join("notes.txt"), "one\n").unwrap();
    let mut app = App::new(root, (80, 24));
    // As a server's workspace reads what was kept before it writes (`serve::workspace`).
    app.restore_state();
    (dir, Core::new(app, None))
}

/// A core whose dialogs wait `DIALOG_ARM` before an answer that loses work, as the binary's
/// do, on a clock only the test moves (`stand`).
fn armed_core() -> (tempfile::TempDir, Core) {
    let (dir, mut core) = core();
    core.app.stop_clock();
    core.app.arm_dialogs();
    (dir, core)
}

/// The dialog the windows show has stood `DIALOG_ARM` and more, as for a person who reads it.
fn stand(core: &mut Core) {
    core.app
        .clock_for_test()
        .advance(crate::app::DIALOG_ARM * 2);
}

/// What a window says before an input read with the dialog `held` shows on its screen for
/// `ms` (`ClientMsg::Seen`).
fn seen(held: &Held, ms: u32) -> ClientMsg {
    ClientMsg::Seen {
        dialog: held.dialog.expect("a frame drew the dialog"),
        ms,
    }
}

/// A client of `core` at `size`, attached.
fn attach(core: &mut Core, size: (u16, u16)) -> ClientConn {
    let (server, mut client) = Pipe::pair();
    client.send(&hello(cellix_wire::MAJOR, None, size)).unwrap();
    core.connect(server).unwrap();
    client
}

/// What a client holds, from what came to it.
#[derive(Default)]
struct Held {
    mirror: grid::Mirror,
    base: u64,
    bitmaps: ledger::Held,
    frames: usize,
    said: Vec<ServerMsg>,
    /// The dialog placement the last frame drew (`Frame::dialog`).
    dialog: Option<u64>,
}

impl Held {
    /// Takes everything that came, applying frames, and acknowledging them if `ack`.
    fn take(&mut self, conn: &mut ClientConn, ack: bool) {
        while let Some(msg) = conn.try_recv() {
            match msg {
                ServerMsg::Frame(frame) => {
                    self.dialog = frame.dialog;
                    self.base = frame.base;
                    let seq = self.mirror.apply(frame, &self.bitmaps).unwrap();
                    self.frames += 1;
                    if ack {
                        conn.send(&ClientMsg::Ack { seq }).unwrap();
                    }
                }
                ServerMsg::Bitmap(head) => self.bitmaps.take(head).unwrap(),
                ServerMsg::ForgetBitmaps(ids) => self.bitmaps.forget(&ids),
                other => self.said.push(other),
            }
        }
    }
}

fn text_of(grid: &Grid) -> String {
    (0..grid.height())
        .map(|y| {
            (0..grid.width())
                .map(|x| grid.cell(x, y).symbol.as_str().to_string())
                .collect::<String>()
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// A client is welcomed with the server's identity and the workspace's display settings,
/// and its grid is the one the server drew for its view, field for field.
#[test]
fn a_client_is_welcomed_and_holds_the_grid_drawn_for_it() {
    let (_dir, mut core) = core();
    let mut client = attach(&mut core, (90, 30));
    core.step(Instant::now());
    let mut held = Held::default();
    held.take(&mut client, true);
    let Some(ServerMsg::Welcome(welcome)) = held.said.first() else {
        panic!("welcomed first: {:?}", held.said);
    };
    assert_eq!(welcome.runtime, core.runtime());
    assert_eq!(welcome.major, cellix_wire::MAJOR);
    assert!(
        matches!(held.said.get(1), Some(ServerMsg::Display(d)) if d.interface_size.is_some()),
        "the display settings right after: {:?}",
        held.said
    );
    assert!(held.said.iter().any(|m| matches!(m, ServerMsg::Summary(_))));
    let view = welcome.view;
    let mut drawn = Grid::new(1, 1, cellix_render::Style::default());
    core.app_mut().draw_view(view, &mut drawn);
    assert_eq!(held.mirror.grid(), &drawn);
    assert_eq!((drawn.width(), drawn.height()), (90, 30));
}

#[test]
fn only_a_client_asking_for_regions_gets_them() {
    let (_dir, mut core) = core();
    let mut rich = attach(&mut core, (100, 35));
    let (server, mut terminal) = Pipe::pair();
    let mut plain = hello(cellix_wire::MAJOR, None, (100, 35));
    let ClientMsg::Hello(h) = &mut plain else {
        unreachable!()
    };
    h.caps.regions = false;
    terminal.send(&plain).unwrap();
    core.connect(server).unwrap();
    core.step(Instant::now());
    let mut a = Held::default();
    let mut b = Held::default();
    a.take(&mut rich, true);
    b.take(&mut terminal, true);
    assert!(a.frames > 0 && b.frames > 0);
    assert!(!a.mirror.grid().regions().is_empty());
    assert!(b.mirror.grid().regions().is_empty());
    assert_eq!(text_of(a.mirror.grid()), text_of(b.mirror.grid()));
}

/// A key a client sends reaches the workspace, and its echo comes back as a frame at once.
#[test]
fn a_key_from_a_client_comes_back_in_its_next_frame() {
    let (dir, mut core) = core();
    let root = dunce::canonicalize(dir.path()).unwrap();
    let path = root.join("notes.txt");
    core.app_mut().open(&path).unwrap();
    core.app_mut().keep_keys_in_file();
    let mut client = attach(&mut core, (80, 24));
    let now = Instant::now();
    core.step(now);
    let mut held = Held::default();
    held.take(&mut client, true);
    for c in "zq".chars() {
        let key = cellix_wire::Input::Key {
            key: cellix_wire::Key::Char(c),
            mods: cellix_wire::Mods::default(),
            repeat: false,
        };
        client.send(&ClientMsg::Input(key)).unwrap();
    }
    // Within the pace's gap: a key's echo doesn't wait for it.
    core.step(now + Duration::from_millis(1));
    held.take(&mut client, true);
    assert!(
        text_of(held.mirror.grid()).contains("zqone"),
        "{}",
        text_of(held.mirror.grid())
    );
    assert!(core.app().desktop_work().2, "unsaved");
}

#[test]
fn the_wheel_moves_the_page_even_just_after_a_frame() {
    let (dir, mut core) = core();
    let path = dunce::canonicalize(dir.path()).unwrap().join("notes.txt");
    let rows = (1..=90)
        .map(|n| format!("Evidence line {n:02}\n"))
        .collect::<String>();
    std::fs::write(&path, rows).unwrap();
    core.app_mut().open(&path).unwrap();
    let mut client = attach(&mut core, (100, 30));
    let now = Instant::now();
    core.step(now);
    let mut held = Held::default();
    held.take(&mut client, true);
    let first = text_of(held.mirror.grid());
    assert!(first.contains("Evidence line 01"), "{first}");
    client
        .send(&ClientMsg::Input(cellix_wire::Input::Mouse {
            steps: 1,
            kind: cellix_wire::MouseKind::ScrollDown,
            x: 50.0,
            y: 12.0,
            mods: Default::default(),
        }))
        .unwrap();
    core.step(now + Duration::from_millis(1));
    held.take(&mut client, true);
    let scrolled = text_of(held.mirror.grid());
    assert!(!scrolled.contains("Evidence line 01"), "{scrolled}");
    assert!(scrolled.contains("Evidence line 05"), "{scrolled}");
}

/// No more than three frames go unacknowledged: while three are out the client is only
/// marked as wanting one, and when an ack comes the state as it is then is drawn.
#[test]
fn no_more_than_three_frames_go_unacknowledged() {
    let (_dir, mut core) = core();
    let mut client = attach(&mut core, (80, 24));
    let mut held = Held::default();
    let mut now = Instant::now();
    for n in 0..8 {
        core.app_mut().say(format!("word {n}"));
        core.step(now);
        now += TICK;
        held.take(&mut client, false);
    }
    assert_eq!(held.frames, 3, "three out, none acknowledged");
    client
        .send(&ClientMsg::Ack {
            seq: held.mirror.seq(),
        })
        .unwrap();
    core.step(now);
    held.take(&mut client, false);
    assert_eq!(held.frames, 4, "one more, of the state as it is now");
    assert!(text_of(held.mirror.grid()).contains("word 7"));
}

/// A workspace where nothing happens sends nothing: no frame, no summary.
#[test]
fn an_idle_workspace_sends_nothing() {
    let (_dir, mut core) = core();
    let mut client = attach(&mut core, (80, 24));
    let mut now = Instant::now();
    let mut held = Held::default();
    for _ in 0..4 {
        core.step(now);
        held.take(&mut client, true);
        now += TICK * 3;
    }
    let (frames, said) = (held.frames, held.said.len());
    for _ in 0..6 {
        now += TICK + FRAME_GAP;
        core.step(now);
        held.take(&mut client, true);
    }
    assert_eq!(held.frames, frames, "no frame");
    assert_eq!(
        held.said.len(),
        said,
        "nothing said: {:?}",
        &held.said[said..]
    );
}

/// A client of another major, or asking for another server's identity, is refused and
/// told why; it may still ask the server to step down, which keeps the unsaved edits.
#[test]
fn a_refused_client_may_still_ask_the_server_to_step_down() {
    let (dir, mut core) = core();
    let root = dunce::canonicalize(dir.path()).unwrap();
    let path = root.join("notes.txt");
    core.app_mut().open(&path).unwrap();
    core.app_mut().keep_keys_in_file();
    core.app_mut()
        .handle(Event::Key(cellix_input::KeyEvent::plain(
            cellix_input::Key::Char('x'),
        )));
    let mut other = attach(&mut core, (80, 24));
    core.step(Instant::now());
    let mut seen = Held::default();
    seen.take(&mut other, true);

    let (server, mut wrong) = Pipe::pair();
    wrong
        .send(&hello(cellix_wire::MAJOR, Some(&"f".repeat(32)), (80, 24)))
        .unwrap();
    core.connect(server).unwrap();
    let Some(ServerMsg::Refused(refused)) = wrong.try_recv() else {
        panic!("refused");
    };
    assert_eq!(refused.reason, RefuseReason::WrongRuntime);

    let (server, mut newer) = Pipe::pair();
    newer
        .send(&hello(cellix_wire::MAJOR + 1, None, (80, 24)))
        .unwrap();
    core.connect(server).unwrap();
    let Some(ServerMsg::Refused(refused)) = newer.try_recv() else {
        panic!("refused");
    };
    assert_eq!(refused.reason, RefuseReason::TooNew);
    assert_eq!(refused.major, cellix_wire::MAJOR);
    newer
        .send(&ClientMsg::Shutdown {
            keep_sessions: true,
            end_unheld: false,
            expect: None,
        })
        .unwrap();
    let step = core.step(Instant::now());
    assert!(step.ended);
    seen.take(&mut other, true);
    assert!(
        seen.said.iter().any(|m| matches!(
            m,
            ServerMsg::Bye {
                reason: ByeReason::Upgrading
            }
        )),
        "the other client is told: {:?}",
        seen.said
    );
    // What the next server reads: the edit, unsaved.
    let state = crate::hold::folder_of(&root).join("state.json");
    let kept = std::fs::read_to_string(state).unwrap();
    assert!(kept.contains("xone"), "{kept}");
}

#[test]
#[cfg_attr(not(unix), ignore = "the stand-in agent runs in a shell")]
fn a_reopened_agent_and_a_named_file_in_another_window_each_keep_their_keys() {
    #[cfg(unix)]
    {
        let (dir, mut core) = core();
        let path = dunce::canonicalize(dir.path()).unwrap().join("notes.txt");
        core.app_mut().open(&path).unwrap();
        core.app_mut().start_stand_in("Claude Code", "exec cat");
        // The last window was editing the file with the agent still in front.
        core.app_mut().dock_for_test().focused = false;
        let mut prompt = attach(&mut core, (120, 35));
        let front = ClientMsg::Chrome(cellix_wire::Chrome {
            front: true,
            ..Default::default()
        });
        let typed = |text: &str| ClientMsg::Input(cellix_wire::Input::Text(text.into()));
        prompt.send(&front).unwrap();
        prompt.send(&typed("go on")).unwrap();
        let now = Instant::now();
        core.step(now);
        assert_eq!(core.app().active_text().as_deref(), Some("one\n"));
        assert!(core.app().session_with_keys().is_some());

        let mut file = attach(&mut core, (100, 30));
        file.send(&ClientMsg::Command(WireCommand::OpenFile(
            "notes.txt".into(),
        )))
        .unwrap();
        file.send(&front).unwrap();
        file.send(&typed("edit")).unwrap();
        core.step(now + FRAME_GAP);
        assert_eq!(core.app().active_text().as_deref(), Some("editone\n"));
        prompt.send(&typed(" please")).unwrap();
        core.step(now + FRAME_GAP * 2);
        assert_eq!(core.app().active_text().as_deref(), Some("editone\n"));
        let mut held = Held::default();
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            core.step(Instant::now());
            held.take(&mut prompt, true);
            let text = text_of(held.mirror.grid());
            if text.contains("go on please") {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "agent did not hear both inputs: {text}"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}

/// A client that goes lets go of its view; the server and the workspace stay.
#[test]
fn a_client_that_goes_leaves_the_workspace_as_it_was() {
    let (_dir, mut core) = core();
    let client = attach(&mut core, (80, 24));
    core.step(Instant::now());
    assert_eq!(core.clients(), 1);
    drop(client);
    let step = core.step(Instant::now());
    assert_eq!(core.clients(), 0);
    assert!(!step.ended);
}

#[test]
fn an_idle_remote_workspace_survives_transport_loss_but_releases_on_detach() {
    let (_dir, mut core) = core();
    let remote = |core: &mut Core, runtime| {
        let (server, mut client) = Pipe::pair();
        let ClientMsg::Hello(mut greeting) = hello(cellix_wire::MAJOR, runtime, (80, 24)) else {
            unreachable!()
        };
        greeting.client = ClientKind::Desktop;
        greeting.display.link = cellix_wire::Link::Remote;
        client.send(&ClientMsg::Hello(greeting)).unwrap();
        core.connect(server).unwrap();
        client
    };
    let id = core.runtime().to_owned();
    let local = attach(&mut core, (80, 24));
    let now = Instant::now();
    core.step(now);
    drop(local);
    core.step(now);
    assert!(!core.running());
    let first = remote(&mut core, None);
    core.step(now);
    drop(first);
    core.step(now);
    assert!(core.running());
    let later = now + REST_AFTER;
    core.step(later);
    assert!(core.resting && core.running());
    let mut back = remote(&mut core, Some(&id));
    core.step(later);
    assert_eq!(core.clients(), 1);
    back.send(&ClientMsg::Command(WireCommand::Detach)).unwrap();
    core.step(later);
    assert_eq!(core.clients(), 0);
    assert!(!core.running());
}

fn ctrl(c: char, shift: bool) -> ClientMsg {
    ClientMsg::Input(cellix_wire::Input::Key {
        key: cellix_wire::Key::Char(c),
        mods: cellix_wire::Mods {
            ctrl: true,
            shift,
            ..Default::default()
        },
        repeat: false,
    })
}

/// When the window learns the status bar's width after a reconnect, the
/// workspace bar can take and give back a row before the next frame.
#[test]
fn a_restart_notice_survives_the_workspace_bar_refitting() {
    let (_dir, mut core) = core();
    let mut client = attach(&mut core, (120, 33));
    let now = Instant::now();
    core.step(now);
    let mut held = Held::default();
    held.take(&mut client, true);
    let notice = "Restarted the workspace server";
    client
        .send(&ClientMsg::Command(WireCommand::Say(notice.into())))
        .unwrap();
    for rows in [34, 33] {
        client
            .send(&ClientMsg::Resize(Display {
                cols: 120,
                rows,
                ..Display::default()
            }))
            .unwrap();
    }
    core.step(now + FRAME_GAP);
    held.take(&mut client, true);
    assert!(text_of(held.mirror.grid()).contains(notice));
    client
        .send(&ClientMsg::Input(cellix_wire::Input::Text("x".into())))
        .unwrap();
    core.step(now + FRAME_GAP * 2);
    held.take(&mut client, true);
    assert!(!text_of(held.mirror.grid()).contains(notice));
}

/// A client can wake between any two messages. It must know whether
/// Resume still needs a row before it can show the quit buttons.
#[test]
fn a_quit_question_follows_the_summary_that_sizes_its_window() {
    let (_dir, mut core) = core();
    let mut client = attach(&mut core, (172, 47));
    let now = Instant::now();
    client
        .send(&ClientMsg::Command(WireCommand::OpenFile(
            "notes.txt".into(),
        )))
        .unwrap();
    client
        .send(&ClientMsg::Input(cellix_wire::Input::Text("abc".into())))
        .unwrap();
    core.step(now);
    let mut held = Held::default();
    held.take(&mut client, true);
    // Stop asks about the unsaved file; a quit alone would let the workspace go (#107).
    client.send(&ClientMsg::Command(WireCommand::Stop)).unwrap();
    core.step(now + FRAME_GAP);
    let mut pending = false;
    while let Some(msg) = client.try_recv() {
        match msg {
            ServerMsg::Summary(summary) => pending = summary.quit.result == QuitResult::Pending,
            ServerMsg::Frame(frame) => {
                held.mirror.apply(frame, &held.bitmaps).unwrap();
                assert!(text_of(held.mirror.grid()).contains("Save changes"));
                assert!(
                    pending,
                    "the dialog arrived before the new workspace summary"
                );
                return;
            }
            _ => {}
        }
    }
    panic!("no quit dialog");
}

#[test]
fn a_new_window_after_a_lost_quit_keeps_the_edits_without_the_question() {
    // Only Stop asks about unsaved files now: a quit lets the workspace go with them (#107).
    let quit = ClientMsg::Command(WireCommand::Stop);
    let (_dir, mut core) = core();
    let mut first = attach(&mut core, (100, 30));
    let now = Instant::now();
    first
        .send(&ClientMsg::Command(WireCommand::OpenFile(
            "notes.txt".into(),
        )))
        .unwrap();
    first
        .send(&ClientMsg::Input(cellix_wire::Input::Text("abc".into())))
        .unwrap();
    first.send(&quit).unwrap();
    core.step(now);
    let mut held = Held::default();
    held.take(&mut first, true);
    assert!(text_of(held.mirror.grid()).contains("Save changes"));
    drop(first);
    core.step(now + FRAME_GAP);
    assert_eq!(core.clients(), 0);

    let mut next = attach(&mut core, (100, 30));
    let mut held = Held::default();
    core.step(now + FRAME_GAP * 2);
    held.take(&mut next, true);
    let text = text_of(held.mirror.grid());
    assert!(!text.contains("Save changes"), "{text}");
    assert!(text.contains("abcone"), "{text}");
    next.send(&quit).unwrap();
    core.step(now + FRAME_GAP * 3);
    held.take(&mut next, true);
    assert!(text_of(held.mirror.grid()).contains("Save changes"));
}

/// The last window's quit lets the workspace go (#107): nothing is asked with nothing
/// running, the server goes on, and its edits come back in the next server with their undo.
#[test]
fn the_last_window_lets_the_workspace_go_with_its_edits_and_their_undo() {
    for quit in [
        ctrl('q', false),
        ClientMsg::Command(WireCommand::RequestQuit),
        ClientMsg::Command(WireCommand::KeepRunning),
    ] {
        let (dir, mut core) = core();
        let mut client = attach(&mut core, (100, 30));
        let now = Instant::now();
        client
            .send(&ClientMsg::Command(WireCommand::OpenFile(
                "notes.txt".into(),
            )))
            .unwrap();
        for typed in ["a", "b"] {
            client
                .send(&ClientMsg::Input(cellix_wire::Input::Text(typed.into())))
                .unwrap();
            // Apart, so each is an undo of its own.
            client.send(&ctrl('s', false)).unwrap();
        }
        client
            .send(&ClientMsg::Input(cellix_wire::Input::Text("c".into())))
            .unwrap();
        core.step(now);
        let mut held = Held::default();
        held.take(&mut client, true);
        client.send(&quit).unwrap();
        assert!(
            !core.step(now + FRAME_GAP).ended,
            "{quit:?} ended the server"
        );
        held.take(&mut client, true);
        assert!(!core.app().asking(), "{quit:?} asked a question");
        assert!(
            held.said
                .iter()
                .any(|m| matches!(m, ServerMsg::Summary(s) if s.quit.result == QuitResult::Kept)),
            "{quit:?} should release the window"
        );
        drop(client);
        core.step(now + FRAME_GAP * 2);
        assert_eq!(core.clients(), 0);
        // The folder's route lets an idle server go as nothing needs it.
        core.leave(true, ByeReason::Shutdown).unwrap();

        let root = dunce::canonicalize(dir.path()).unwrap();
        assert_eq!(
            std::fs::read_to_string(root.join("notes.txt")).unwrap(),
            "abone\n"
        );
        let mut app = App::new(root, (100, 30));
        assert_eq!(app.restore_state(), 1);
        let mut core = Core::new(app, None);
        let mut next = attach(&mut core, (100, 30));
        let mut held = Held::default();
        core.step(now + FRAME_GAP * 3);
        held.take(&mut next, true);
        assert!(text_of(held.mirror.grid()).contains("abcone"), "{quit:?}");
        next.send(&ctrl('z', false)).unwrap();
        core.step(now + FRAME_GAP * 4);
        held.take(&mut next, true);
        let text = text_of(held.mirror.grid());
        assert!(
            text.contains("abone") && !text.contains("abcone"),
            "{quit:?}: undo goes on past the restart:\n{text}"
        );
        next.send(&ctrl('z', false)).unwrap();
        core.step(now + FRAME_GAP * 5);
        held.take(&mut next, true);
        let text = text_of(held.mirror.grid());
        assert!(text.contains("aone") && !text.contains("abone"), "{text}");
    }
}

/// The unsaved text the folder's `state.json` holds, or none without one. Only that: the record
/// also has the folder's path, whose random letters can be any a test looks for (#375).
fn kept_text(root: &Path) -> String {
    let Ok(record) = std::fs::read(crate::hold::folder_of(root).join("state.json")) else {
        return String::new();
    };
    let record: serde_json::Value = serde_json::from_slice(&record).unwrap();
    let unsaved =
        (record["files"].as_array().unwrap().iter()).filter_map(|f| f["unsaved"].as_str());
    unsaved.collect::<Vec<_>>().join("\n")
}

/// A write of the unsaved edits that fails is tried again: until it's on disk the server
/// stays for them and says so, and Quit asks about them rather than let them go. Once the
/// write can be made, Quit lets go of them, and they come back (Codex on #107, 1).
#[test]
fn edits_that_couldnt_be_written_keep_the_server_and_the_question() {
    let (dir, mut core) = core();
    let root = dunce::canonicalize(dir.path()).unwrap();
    let mut client = attach(&mut core, (100, 30));
    let mut held = Held::default();
    let now = Instant::now();
    client
        .send(&ClientMsg::Command(WireCommand::OpenFile(
            "notes.txt".into(),
        )))
        .unwrap();
    client
        .send(&ClientMsg::Input(cellix_wire::Input::Text("a".into())))
        .unwrap();
    core.step(now + TICK);
    held.take(&mut client, true);
    assert!(kept_text(&root).contains("aone"), "{}", kept_text(&root));

    // Where state.json goes, a folder that can't be replaced.
    let state = crate::hold::folder_of(&root).join("state.json");
    std::fs::remove_file(&state).unwrap();
    std::fs::create_dir(&state).unwrap();
    std::fs::write(state.join("in the way"), "").unwrap();
    client
        .send(&ClientMsg::Input(cellix_wire::Input::Text("b".into())))
        .unwrap();
    core.step(now + TICK * 3);
    held.take(&mut client, true);
    assert!(core.running(), "the server stays for edits only it holds");
    let text = text_of(held.mirror.grid());
    assert!(text.contains("couldn't be kept"), "{text}");
    client.send(&ctrl('q', false)).unwrap();
    core.step(now + TICK * 4);
    held.take(&mut client, true);
    let released = |held: &Held| {
        held.said
            .iter()
            .any(|m| matches!(m, ServerMsg::Summary(s) if s.quit.result == QuitResult::Kept))
    };
    assert!(
        !released(&held),
        "a quit never lets go of edits that aren't on disk"
    );
    let text = text_of(held.mirror.grid());
    assert!(text.contains("Save changes"), "{text}");
    // Asked to step down, as a restart asks, it says it stays and why, rather than go with
    // the only copy (Codex on #107, 1): only the edits stand in its way.
    let mut stopper = attach(&mut core, (80, 24));
    stopper
        .send(&ClientMsg::Shutdown {
            keep_sessions: true,
            end_unheld: false,
            expect: None,
        })
        .unwrap();
    assert!(!core.step(now + TICK * 4 + FRAME_GAP).ended);
    let mut stopping = Held::default();
    stopping.take(&mut stopper, true);
    assert!(
        stopping
            .said
            .iter()
            .any(|m| matches!(m, ServerMsg::NotStopped { changed: false, .. })),
        "{:?}",
        stopping.said
    );
    drop(stopper);
    client
        .send(&ClientMsg::Input(cellix_wire::Input::Key {
            key: cellix_wire::Key::Esc,
            mods: cellix_wire::Mods::default(),
            repeat: false,
        }))
        .unwrap();
    core.step(now + TICK * 5);
    held.take(&mut client, true);

    std::fs::remove_dir_all(&state).unwrap();
    client.send(&ctrl('q', false)).unwrap();
    core.step(now + TICK * 6);
    held.take(&mut client, true);
    assert!(released(&held), "kept on disk, the window lets go");
    assert!(!core.running(), "nothing left for the server to hold");
    drop(client);
    core.step(now + TICK * 7);
    core.leave(true, ByeReason::Shutdown).unwrap();
    let mut app = App::new(root, (100, 30));
    assert_eq!(app.restore_state(), 1);
    assert!(app.active_text().unwrap().contains("abone"));
}

/// A signal whose write fails ends nothing: the server stays, says why, and what runs in it
/// itself runs on, to be tried again; a second signal ends it after the try, ending what runs
/// in it and naming it for the next open (claude-1's ruling for 0.40; claude-desk's review of
/// 88b97a58, 3).
#[test]
#[cfg(unix)]
fn a_signal_whose_write_fails_stays_until_a_second() {
    let (dir, mut core) = core();
    let root = dunce::canonicalize(dir.path()).unwrap();
    // A name in this test's own fresh folder, which only its job's command line holds: what
    // finds it and ends it can be no other program's (codex-106 on 98f324ef), as a number
    // shared with another run could be.
    let marked = root.join("the-signalled-job").display().to_string();
    // Whatever becomes of the test, the job ends with it (claude-desk's review of 9a70fb60).
    struct Ends(String);
    impl Drop for Ends {
        fn drop(&mut self) {
            let _ = std::process::Command::new("pkill")
                .args(["-f", &self.0])
                .status();
        }
    }
    let _ends = Ends(marked.clone());
    // A shell named by it that sleeps a second at a time, so it ends within one of its end.
    let job = [
        "sh".to_string(),
        "-c".into(),
        "while sleep 1; do :; done".into(),
        marked.clone(),
    ];
    core.app_mut().start_session("job", &job, &[], &root);
    assert_eq!(core.app().unhosted(), vec!["job".to_string()]);
    let runs = || {
        let found = std::process::Command::new("pgrep")
            .args(["-f", &marked])
            .output()
            .unwrap();
        !String::from_utf8_lossy(&found.stdout).trim().is_empty()
    };
    let deadline = Instant::now() + Duration::from_secs(10);
    while !runs() {
        assert!(Instant::now() < deadline, "the job never started");
        std::thread::sleep(Duration::from_millis(20));
    }
    let ran_on = crate::hold::folder_of(&root).join("ran-on");

    crate::durable::FAIL_WRITES.with(|fail| fail.set(1000));
    let first = core.leave_signalled(false);
    let second = {
        let why = first.as_ref().err().cloned().unwrap_or_default();
        assert!(why.contains("couldn't be kept on disk"), "{first:?}");
        assert!(!core.ended(), "ended though what it holds wasn't written");
        assert!(runs(), "the job ended on a signal that was refused");
        assert!(!ran_on.exists(), "named as ended though it runs");
        core.leave_signalled(true)
    };
    crate::durable::FAIL_WRITES.with(|fail| fail.set(0));
    assert!(second.is_ok(), "{second:?}");
    assert!(core.ended(), "a second signal didn't end it");
    let deadline = Instant::now() + Duration::from_secs(5);
    while runs() {
        assert!(Instant::now() < deadline, "the job outlived its server");
        std::thread::sleep(Duration::from_millis(20));
    }
    let said = std::fs::read_to_string(&ran_on).unwrap_or_default();
    assert!(said.contains("when Cellix's server stopped"), "{said}");
}

/// Two windows quitting at once: the second is the last, so it keeps the edits on disk
/// before it lets go, rather than both letting go of edits only memory holds (Codex on #107,
/// 3).
#[test]
fn two_windows_quitting_at_once_keep_the_edits_on_disk() {
    let (dir, mut core) = core();
    let root = dunce::canonicalize(dir.path()).unwrap();
    let mut a = attach(&mut core, (80, 24));
    let mut b = attach(&mut core, (80, 24));
    let now = Instant::now();
    a.send(&ClientMsg::Command(WireCommand::OpenFile(
        "notes.txt".into(),
    )))
    .unwrap();
    core.step(now);
    // Typed and both quit between ticks: no tick writes it.
    a.send(&ClientMsg::Input(cellix_wire::Input::Text("abc".into())))
        .unwrap();
    a.send(&ctrl('q', false)).unwrap();
    b.send(&ctrl('q', false)).unwrap();
    core.step(now + FRAME_GAP);
    let (mut left, mut right) = (Held::default(), Held::default());
    left.take(&mut a, true);
    right.take(&mut b, true);
    let released = |held: &Held| {
        held.said
            .iter()
            .any(|m| matches!(m, ServerMsg::Summary(s) if s.quit.result == QuitResult::Kept))
    };
    assert!(released(&left) && released(&right));
    assert!(
        kept_text(&root).contains("abcone"),
        "the last to go kept the edits: {}",
        kept_text(&root)
    );
}

/// Two windows quitting at once while a job runs: the first lets go, and the second, the
/// last, asks about the job as a window alone would, rather than both let go unasked (Codex
/// on #107, 3).
#[cfg(unix)]
#[test]
fn two_windows_quitting_at_once_with_a_job_leave_the_last_to_ask() {
    for quit in [
        ctrl('q', false),
        ClientMsg::Command(WireCommand::RequestQuit),
    ] {
        let (dir, mut core) = core();
        let root = dunce::canonicalize(dir.path()).unwrap();
        let argv = ["sh", "-c", "sleep 30"].map(String::from);
        core.app_mut().start_session("Stand-in", &argv, &[], &root);
        let mut a = attach(&mut core, (80, 24));
        let mut b = attach(&mut core, (80, 24));
        let now = Instant::now();
        core.step(now);
        a.send(&quit).unwrap();
        b.send(&quit).unwrap();
        core.step(now + FRAME_GAP);
        let (mut left, mut right) = (Held::default(), Held::default());
        left.take(&mut a, true);
        right.take(&mut b, true);
        let released = |held: &Held| {
            held.said
                .iter()
                .any(|m| matches!(m, ServerMsg::Summary(s) if s.quit.result == QuitResult::Kept))
        };
        assert!(released(&left), "{quit:?}: the first lets go");
        assert!(
            !released(&right),
            "{quit:?}: the last doesn't let go unasked"
        );
        assert!(core.app().asking(), "{quit:?}: it's asked about the job");
    }
}

/// Whether a window was told it's let go, with its edits kept.
fn released(held: &Held) -> bool {
    held.said
        .iter()
        .any(|m| matches!(m, ServerMsg::Summary(s) if s.quit.result == QuitResult::Kept))
}

/// A quit, or a stop, writes the edits again whatever a tick wrote before: what was written
/// may be gone since, and the only copy would go with the server (Codex's recheck of #107, 1).
#[test]
fn letting_go_writes_the_edits_again_whatever_was_written_before() {
    for stop in [false, true] {
        let (dir, mut core) = core();
        let root = dunce::canonicalize(dir.path()).unwrap();
        let mut client = attach(&mut core, (100, 30));
        let mut held = Held::default();
        let now = Instant::now();
        client
            .send(&ClientMsg::Command(WireCommand::OpenFile(
                "notes.txt".into(),
            )))
            .unwrap();
        client
            .send(&ClientMsg::Input(cellix_wire::Input::Text("a".into())))
            .unwrap();
        core.step(now + TICK);
        held.take(&mut client, true);
        assert!(kept_text(&root).contains("aone"), "the tick wrote it");
        std::fs::remove_file(crate::hold::folder_of(&root).join("state.json")).unwrap();
        if stop {
            // Stepping down, which names nothing it ends: a stop must name what it ends.
            client
                .send(&ClientMsg::Shutdown {
                    keep_sessions: true,
                    end_unheld: false,
                    expect: None,
                })
                .unwrap();
            assert!(core.step(now + TICK + FRAME_GAP).ended, "it steps down");
        } else {
            client.send(&ctrl('q', false)).unwrap();
            core.step(now + TICK + FRAME_GAP);
            held.take(&mut client, true);
            assert!(released(&held));
        }
        assert!(
            kept_text(&root).contains("aone"),
            "stop {stop}: written again before letting go"
        );
    }
}

/// A file still loading when its edits would be let go can't be written whole: the window
/// keeps its question, and the server stays (Codex's recheck of #107, 2).
#[test]
fn a_file_still_loading_keeps_the_question() {
    let (dir, mut core) = core();
    let root = dunce::canonicalize(dir.path()).unwrap();
    let mut client = attach(&mut core, (100, 30));
    let mut held = Held::default();
    let now = Instant::now();
    client
        .send(&ClientMsg::Command(WireCommand::OpenFile(
            "notes.txt".into(),
        )))
        .unwrap();
    client
        .send(&ClientMsg::Input(cellix_wire::Input::Text("a".into())))
        .unwrap();
    core.step(now);
    held.take(&mut client, true);
    core.app_mut().pretend_still_loading();
    client.send(&ctrl('q', false)).unwrap();
    core.step(now + FRAME_GAP);
    held.take(&mut client, true);
    assert!(!released(&held), "never let go of what isn't whole on disk");
    let mut stopper = attach(&mut core, (80, 24));
    stopper
        .send(&ClientMsg::Shutdown {
            keep_sessions: true,
            end_unheld: false,
            expect: None,
        })
        .unwrap();
    assert!(!core.step(now + FRAME_GAP * 2).ended, "the server stays");
    let _ = root;
}

/// A window that quit while another stays is let go until it's gone: a quit from the other
/// after a relay is the last, writing the edits or asking about a job, and what the first
/// sends after its quit changes nothing (Codex's recheck of #107, 6).
#[cfg(unix)]
#[test]
fn a_window_let_go_stays_let_go_until_its_gone() {
    for job in [false, true] {
        let (dir, mut core) = core();
        let root = dunce::canonicalize(dir.path()).unwrap();
        if job {
            let argv = ["sh", "-c", "sleep 30"].map(String::from);
            core.app_mut().start_session("Stand-in", &argv, &[], &root);
        }
        let mut a = attach(&mut core, (80, 24));
        let mut b = attach(&mut core, (80, 24));
        let now = Instant::now();
        a.send(&ClientMsg::Command(WireCommand::OpenFile(
            "notes.txt".into(),
        )))
        .unwrap();
        core.step(now);
        a.send(&ctrl('q', false)).unwrap();
        // Sent after its quit, in the same step: taken from nothing.
        a.send(&ClientMsg::Paste(cellix_wire::Paste::Text("zz".into())))
            .unwrap();
        core.step(now + FRAME_GAP);
        let (mut left, mut right) = (Held::default(), Held::default());
        left.take(&mut a, true);
        right.take(&mut b, true);
        assert!(released(&left), "job {job}: the first lets go");
        // A relay later, with the first still connected, the other edits and quits.
        b.send(&ClientMsg::Input(cellix_wire::Input::Text("b".into())))
            .unwrap();
        b.send(&ctrl('q', false)).unwrap();
        core.step(now + FRAME_GAP * 2);
        right.take(&mut b, true);
        if job {
            assert!(!released(&right), "the last doesn't let go unasked");
            assert!(core.app().asking(), "it's asked about the job");
        } else {
            assert!(released(&right), "the last lets go");
            let kept = kept_text(&root);
            assert!(kept.contains("bone"), "the last wrote its edits: {kept}");
            assert!(
                !kept.contains("zz"),
                "nothing after the first's quit: {kept}"
            );
        }
    }
}

/// Asked to step down keeping its sessions, a server with work of its own, which would end
/// with it, stays and says what (Codex's recheck of #107, 15): as 0.39's restart says it, what
/// would end, for the person to agree to (1.29).
#[cfg(unix)]
#[test]
fn a_step_down_never_ends_work_that_runs_in_the_server_itself() {
    let (dir, mut core) = core();
    let root = dunce::canonicalize(dir.path()).unwrap();
    let argv = ["sh", "-c", "sleep 30"].map(String::from);
    core.app_mut().start_session("Stand-in", &argv, &[], &root);
    let mut asker = attach(&mut core, (80, 24));
    let now = Instant::now();
    asker
        .send(&ClientMsg::Shutdown {
            keep_sessions: true,
            end_unheld: false,
            expect: None,
        })
        .unwrap();
    assert!(!core.step(now).ended, "it stays");
    let mut held = Held::default();
    held.take(&mut asker, true);
    assert!(
        held.said.iter().any(|m| matches!(
            m,
            ServerMsg::Staying { ending } if ending.iter().any(|e| e.contains("Stand-in"))
        )),
        "{:?}",
        held.said
    );
    // Agreed to, it ends them, as the person said.
    asker
        .send(&ClientMsg::Shutdown {
            keep_sessions: true,
            end_unheld: true,
            expect: None,
        })
        .unwrap();
    assert!(core.step(now).ended, "it went, as agreed");
}

/// A 0.39 Cellix (1.29 to 1.33) can't read why a stop was refused and takes its connection
/// closed for the server gone: its `server stop` said Stopped (claude-life's review of #107's
/// merge, 1). Its connection is held open until it gives up, or `LINGER` passes, whatever it
/// asked (keeping its sessions or not) and whatever kept the server (a stop that named nothing,
/// or its workspace not written), as one that said nothing or another major's is, also when
/// the server stays for work of its own (codex-106 on b628243e, 2). One that reads `Staying` is
/// told so and stays attached; one that reads why it was refused is let go; and a 0.38 one
/// (before 1.29) is let go at once whatever it asked, as holding it changes nothing it
/// concludes and only keeps the person waiting (claude-1). This keeps a 0.39 asker from
/// reading a refusal as Stopped; 0.39's own restart, told nothing in time, can still end the
/// server by force when the person says so.
#[cfg(unix)]
#[test]
fn a_refused_stop_never_reads_as_gone_to_an_older_cellix() {
    let major = cellix_wire::MAJOR;
    let peers = [
        (major, STAYING_MINOR - 1),
        // 0.39's own, the Stop client that shipped (codex-106).
        (major, STAYING_MINOR),
        (major, cellix_wire::STOP_CHECKED_SINCE - 1),
        (major + 1, cellix_wire::STOP_CHECKED_SINCE - 1),
        (major, cellix_wire::MINOR),
    ];
    for way in ["named nothing", "work of its own", "not written"] {
        for (major_said, minor) in peers {
            let case = format!("{way}, {major_said}.{minor}");
            let (dir, mut core) = core();
            let root = dunce::canonicalize(dir.path()).unwrap();
            let keep = way != "named nothing";
            if way == "work of its own" {
                let argv = ["sh", "-c", "sleep 30"].map(String::from);
                core.app_mut().start_session("Stand-in", &argv, &[], &root);
            }
            if way == "not written" {
                // Something in the copy's place that can't be written over.
                core.app_mut().keep_state().unwrap();
                let file = crate::hold::folder_of(&root).join("state.json");
                std::fs::remove_file(&file).unwrap();
                std::fs::create_dir(&file).unwrap();
            }
            let (server, mut asker) = Pipe::pair();
            let mut said = hello(major_said, None, (80, 24));
            if let ClientMsg::Hello(h) = &mut said {
                h.minor = minor;
            }
            asker.send(&said).unwrap();
            core.connect(server).unwrap();
            let now = Instant::now();
            asker
                .send(&ClientMsg::Shutdown {
                    keep_sessions: keep,
                    end_unheld: false,
                    expect: None,
                })
                .unwrap();
            assert!(!core.step(now).ended, "{case}: it stays");
            let mut held = Held::default();
            held.take(&mut asker, true);
            let ours = major_said == major;
            let staying = (held.said.iter()).any(|m| matches!(m, ServerMsg::Staying { .. }));
            let refused = (held.said.iter()).any(|m| matches!(m, ServerMsg::NotStopped { .. }));
            if way == "work of its own" {
                assert_eq!(
                    staying,
                    !ours || minor >= STAYING_MINOR,
                    "{case}: {:?}",
                    held.said
                );
            } else if ours {
                assert!(refused, "{case}: {:?}", held.said);
            }
            // Past the time a refused greeting is kept.
            assert!(!core.step(now + REFUSED_TIME * 2).ended);
            held.take(&mut asker, true);
            let attached = ours && way == "work of its own" && minor >= STAYING_MINOR;
            let let_go = ours
                && !attached
                && (minor < STAYING_MINOR
                    || way == "work of its own"
                    || minor >= cellix_wire::STOP_CHECKED_SINCE);
            if attached {
                assert!(!asker.closed(), "{case}: told, it stays attached");
            } else if let_go {
                assert!(asker.closed(), "{case}: let go at once");
            } else {
                assert!(!asker.closed(), "{case}: closed, as if it went");
                assert!(!core.step(now + LINGER + REFUSED_TIME).ended);
                held.take(&mut asker, true);
                assert!(asker.closed(), "{case}: held for good");
            }
            if way == "not written" {
                std::fs::remove_dir(crate::hold::folder_of(&root).join("state.json")).unwrap();
            }
            core.app_mut().stop_sessions();
        }
    }
}

/// A connection held for an older Cellix is let go as soon as its asker leaves, over a real
/// socket too, where only a read sees the end: never held its whole `LINGER` for no one
/// (codex-106 on b628243e, 3).
#[cfg(unix)]
#[test]
fn a_held_connection_goes_when_its_asker_leaves() {
    use cellix_wire::{Conn, Stream, StreamOptions};
    use std::os::unix::net::UnixStream;
    let (_dir, mut core) = core();
    let (a, b) = UnixStream::pair().unwrap();
    core.connect(Box::new(Stream::new(
        a.try_clone().unwrap(),
        a,
        StreamOptions::default(),
    )))
    .unwrap();
    // Its process's own end of the socket: as it exits, every handle on it closes, the
    // reading thread's too.
    let end = b.try_clone().unwrap();
    let mut asker =
        Stream::<ClientMsg, ServerMsg>::new(b.try_clone().unwrap(), b, StreamOptions::default());
    let mut said = hello(cellix_wire::MAJOR, None, (80, 24));
    if let ClientMsg::Hello(h) = &mut said {
        h.minor = cellix_wire::STOP_CHECKED_SINCE - 1;
    }
    asker.send(&said).unwrap();
    let mut now = Instant::now();
    let until = Instant::now() + Duration::from_secs(5);
    while core.clients.is_empty() && Instant::now() < until {
        core.step(now);
        std::thread::sleep(Duration::from_millis(10));
    }
    asker
        .send(&ClientMsg::Shutdown {
            keep_sessions: false,
            end_unheld: false,
            expect: None,
        })
        .unwrap();
    while core.lingering.is_empty() && Instant::now() < until {
        now += TICK;
        assert!(!core.step(now).ended);
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(core.lingering.len(), 1, "held for the older Cellix");
    let held_at = now;
    end.shutdown(std::net::Shutdown::Both).unwrap();
    drop(asker);
    while !core.lingering.is_empty() && Instant::now() < until {
        now += TICK;
        core.step(now);
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(core.lingering.is_empty(), "let go once its asker left");
    assert!(now.duration_since(held_at) < LINGER, "before LINGER passed");
}

/// A Desktop window, attached as Desktop attaches: its quit is Desktop's dialog.
fn attach_desktop(core: &mut Core) -> ClientConn {
    let (server, mut client) = Pipe::pair();
    let mut said = hello(cellix_wire::MAJOR, None, (120, 30));
    let ClientMsg::Hello(h) = &mut said else {
        unreachable!()
    };
    h.client = ClientKind::Desktop;
    h.display.tier = cellix_wire::Tier::Desktop;
    client.send(&said).unwrap();
    core.connect(server).unwrap();
    client
}

/// What the last summary said Stop would end, and the token naming it.
fn stop_shown(held: &Held) -> Option<(String, Vec<String>)> {
    held.said.iter().rev().find_map(|m| match m {
        ServerMsg::Summary(s) => Some((s.quit.stop.clone()?, s.quit.ends.clone())),
        _ => None,
    })
}

/// How many sessions in the side pane still run.
fn still_running(core: &Core) -> usize {
    core.app().stop_set().len()
}

/// A Stop chosen in Desktop's dialog ends what the dialog showed and nothing else: a job
/// started since, or a window gone since, makes it refused; a Stop that
/// names nothing asks rather than stop; one that names what runs now stops it, and nothing
/// sent after it in the same breath is taken (Codex's third look at #107, 6 and 9).
#[cfg(unix)]
#[test]
fn a_stop_from_desktop_ends_only_what_it_showed() {
    let (dir, mut core) = core();
    let root = dunce::canonicalize(dir.path()).unwrap();
    let argv = ["sh", "-c", "sleep 30"].map(String::from);
    core.app_mut().start_session("first", &argv, &[], &root);
    let mut desk = attach_desktop(&mut core);
    let mut held = Held::default();
    let mut now = Instant::now();
    let mut step = |core: &mut Core, desk: &mut ClientConn, held: &mut Held| {
        now += TICK;
        let ended = core.step(now).ended;
        held.take(desk, true);
        ended
    };
    step(&mut core, &mut desk, &mut held);
    let (token, ends) = stop_shown(&held).expect("Desktop is told what Stop ends");
    assert_eq!(ends, ["first"]);

    core.app_mut().start_session("second", &argv, &[], &root);
    desk.send(&ClientMsg::Command(WireCommand::StopShown(token)))
        .unwrap();
    assert!(
        !step(&mut core, &mut desk, &mut held),
        "a job started since"
    );
    assert_eq!(still_running(&core), 2, "a job started since isn't stopped");
    core.app_mut().drop_question_for_test();

    desk.send(&ClientMsg::Command(WireCommand::Stop)).unwrap();
    assert!(!step(&mut core, &mut desk, &mut held), "named nothing");
    assert_eq!(
        still_running(&core),
        2,
        "a Stop that names nothing stops nothing"
    );
    core.app_mut().drop_question_for_test();
    core.app_mut().cancel_desktop_quit();

    // A window there when it was shown, gone since: this one is now the last, and Stop would
    // end the workspace for it, which wasn't what was shown. (While another stays, a Stop
    // here only lets this window go.)
    let others = |held: &Held| {
        held.said.iter().rev().find_map(|m| match m {
            ServerMsg::Summary(s) => Some(s.others.len()),
            _ => None,
        })
    };
    let other = attach(&mut core, (80, 24));
    for _ in 0..50 {
        if others(&held) == Some(1) {
            break;
        }
        step(&mut core, &mut desk, &mut held);
    }
    assert_eq!(
        others(&held),
        Some(1),
        "Desktop is told of the other window"
    );
    let (token, _) = stop_shown(&held).unwrap();
    drop(other);
    for _ in 0..50 {
        if others(&held) == Some(0) {
            break;
        }
        step(&mut core, &mut desk, &mut held);
    }
    assert_eq!(
        others(&held),
        Some(0),
        "Desktop is told the other window went"
    );
    desk.send(&ClientMsg::Command(WireCommand::StopShown(token)))
        .unwrap();
    assert!(
        !step(&mut core, &mut desk, &mut held),
        "a window went since"
    );
    assert_eq!(still_running(&core), 2, "what's shown had another window");

    // What it shows now, stopped; what came after the Stop isn't taken.
    desk.send(&ClientMsg::Command(WireCommand::OpenFile(
        "notes.txt".into(),
    )))
    .unwrap();
    step(&mut core, &mut desk, &mut held);
    step(&mut core, &mut desk, &mut held);
    let (token, ends) = stop_shown(&held).unwrap();
    assert_eq!(ends, ["first", "second"]);
    desk.send(&ClientMsg::Command(WireCommand::StopShown(token)))
        .unwrap();
    desk.send(&ClientMsg::Input(cellix_wire::Input::Text("zz".into())))
        .unwrap();
    let mut ended = false;
    for _ in 0..4 {
        ended |= step(&mut core, &mut desk, &mut held);
    }
    assert!(ended, "what it showed is stopped");
    let record = crate::hold::folder_of(&root).join("state.json");
    assert!(record.is_file(), "it kept its tabs");
    assert!(!kept_text(&root).contains("zz"), "{}", kept_text(&root));
}

/// A stop that doesn't name what it ends ends nothing: the server says so and stays, with
/// what runs in it (Codex's third look at #107, 8).
#[cfg(unix)]
#[test]
fn a_stop_that_names_nothing_ends_nothing() {
    let (dir, mut core) = core();
    let root = dunce::canonicalize(dir.path()).unwrap();
    let argv = ["sh", "-c", "sleep 30"].map(String::from);
    core.app_mut().start_session("Stand-in", &argv, &[], &root);
    let mut asker = attach(&mut core, (80, 24));
    asker
        .send(&ClientMsg::Shutdown {
            keep_sessions: false,
            end_unheld: false,
            expect: None,
        })
        .unwrap();
    assert!(!core.step(Instant::now()).ended, "it stays");
    let mut held = Held::default();
    held.take(&mut asker, true);
    assert!(
        held.said
            .iter()
            .any(|m| matches!(m, ServerMsg::NotStopped { .. })),
        "{:?}",
        held.said
    );
    assert_eq!(still_running(&core), 1);
    core.app_mut().stop_sessions();
}

/// A stop the person agreed to whatever runs, where the server couldn't count what it would
/// end (one in a window's own process, or one no window has opened yet), ends it, as their word
/// covers it, and tells the asker what it ended before its goodbye. Only by the key `server
/// stop` left on this machine: a window naming a stop of whatever runs by guess, or by none,
/// is refused; and one naming a token it can't check stays (claude-1 on batch 13's Linux check).
#[cfg(unix)]
#[test]
fn a_stop_agreed_to_whatever_runs_ends_a_server_that_cant_count() {
    let (dir, mut core) = core();
    let root = dunce::canonicalize(dir.path()).unwrap();
    let argv = ["sh", "-c", "sleep 30"].map(String::from);
    core.app_mut().start_session("Stand-in", &argv, &[], &root);
    let stop = |asker: &mut ClientConn, expect: String| {
        asker
            .send(&ClientMsg::Shutdown {
                keep_sessions: false,
                end_unheld: false,
                expect: Some(expect),
            })
            .unwrap();
    };
    let refused = |core: &mut Core, asker: &mut ClientConn| {
        assert!(!core.step(Instant::now()).ended, "it stays");
        let mut held = Held::default();
        held.take(asker, true);
        assert!(
            held.said
                .iter()
                .any(|m| matches!(m, ServerMsg::NotStopped { .. })),
            "{:?}",
            held.said
        );
        assert_eq!(still_running(core), 1);
    };
    let mut asker = attach(&mut core, (80, 24));
    stop(&mut asker, "0123456789abcdef".into());
    refused(&mut core, &mut asker);
    // A window's guess, or none: never this machine's key.
    let (key, _) = crate::server::mint_whatever(&root, &core.runtime).unwrap();
    for guess in ["", "0123456789abcdef"] {
        let mut window = attach(&mut core, (80, 24));
        stop(
            &mut window,
            format!("{}{guess}", cellix_wire::STOP_WHATEVER),
        );
        refused(&mut core, &mut window);
    }
    let mut asker = attach(&mut core, (80, 24));
    stop(&mut asker, format!("{}{key}", cellix_wire::STOP_WHATEVER));
    let mut ended = false;
    for _ in 0..40 {
        ended |= core.step(Instant::now()).ended;
        if ended {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(ended, "the person's word covers whatever runs");
    let mut held = Held::default();
    held.take(&mut asker, true);
    let told = held.said.iter().position(
        |m| matches!(m, ServerMsg::Ended { ended } if ended == &["Stand-in".to_string()]),
    );
    let bye = held
        .said
        .iter()
        .position(|m| matches!(m, ServerMsg::Bye { .. }));
    assert!(told.is_some() && told < bye, "{:?}", held.said);
    assert!(running_after_a_while(&mut core).is_empty());
    // Taken, the key names no other stop.
    assert!(super::whatever_keys(&root).iter().all(|key| !key.exists()));
}

/// A key for a stop of whatever runs names one stop: found in either place it's left, it's gone
/// from both once taken or withdrawn, and one stop never takes away the key of another that has
/// replaced it.
#[test]
#[cfg(unix)]
fn a_stops_key_is_gone_from_each_place_once_taken_or_withdrawn() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let left = || super::whatever_keys(&root).map(|key| key.exists());
    let mint = || super::mint_whatever(&root, "this").unwrap().0;
    let take = |key: &str| super::take_whatever(&root, key, "this");
    let key = mint();
    assert_eq!(left(), [true, true]);
    assert!(take("").is_err() && take("a guess").is_err());
    assert_eq!(take(&key), Ok(()));
    assert_eq!(left(), [false, false]);
    assert!(take(&key).is_err(), "it named two stops");
    // A server whose cache is another finds only the one beside the socket, and one stopped by
    // Cellix up to 0.41.1 only the other.
    for place in 0..2 {
        let key = mint();
        std::fs::remove_file(&super::whatever_keys(&root)[place]).unwrap();
        assert_eq!(take(&key), Ok(()), "place {place}");
        assert_eq!(left(), [false, false]);
    }
    let (first, second) = (mint(), mint());
    super::withdraw_whatever(&root, &first);
    assert_eq!(left(), [true, true], "another stop's key went");
    super::withdraw_whatever(&root, &second);
    assert_eq!(left(), [false, false]);
    // One that can't be put in place, here for a folder there, leaves nothing half made.
    let [beside, _] = super::whatever_keys(&root);
    std::fs::create_dir(&beside).unwrap();
    assert!(super::mint_whatever(&root, "this").is_err());
    std::fs::remove_dir(&beside).unwrap();
    let name = beside.file_name().unwrap().to_string_lossy().into_owned();
    let scratch: Vec<_> = std::fs::read_dir(beside.parent().unwrap())
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|file| file.starts_with(&name))
        .collect();
    assert!(scratch.is_empty(), "{scratch:?}");
}

/// A key names a stop only of the server it was made for, within a minute, and only from a plain
/// file that's this user's alone: one others can read, a link to one, a pipe, one for the server
/// that ran before, or one from longer ago is refused, and the last two are spent by the try.
/// A plain key, as Cellix up to 0.41.1 leaves in the cache folder, goes by its file's age.
#[test]
#[cfg(unix)]
fn a_stops_key_that_isnt_private_new_and_this_servers_is_refused() {
    use std::os::unix::fs::{OpenOptionsExt as _, PermissionsExt as _};
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let [beside, cached] = super::whatever_keys(&root);
    let mint = |runtime: &str| super::mint_whatever(&root, runtime).unwrap().0;
    let take = |key: &str| super::take_whatever(&root, key, "this");
    let clear = || {
        let _ = std::fs::remove_file(&beside);
        let _ = std::fs::remove_file(&cached);
    };

    let key = mint("this");
    for path in [&beside, &cached] {
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o644)).unwrap();
    }
    assert!(take(&key).is_err(), "one others can read was taken");
    clear();

    let key = mint("this");
    let real = dir.path().join("key");
    std::fs::rename(&beside, &real).unwrap();
    std::fs::remove_file(&cached).unwrap();
    std::os::unix::fs::symlink(&real, &beside).unwrap();
    assert!(take(&key).is_err(), "a link was followed");
    clear();

    let pipe = std::ffi::CString::new(beside.to_str().unwrap()).unwrap();
    // SAFETY: the path ends in a zero for as long as the call lasts.
    assert_eq!(unsafe { libc::mkfifo(pipe.as_ptr(), 0o600) }, 0);
    assert!(take(&key).is_err(), "a pipe was read");
    clear();

    // In a folder others can enter.
    let key = mint("this");
    std::fs::remove_file(&beside).unwrap();
    let folder = cached.parent().unwrap();
    std::fs::set_permissions(folder, std::fs::Permissions::from_mode(0o755)).unwrap();
    assert!(take(&key).is_err(), "a folder others can enter was read");
    std::fs::set_permissions(folder, std::fs::Permissions::from_mode(0o700)).unwrap();
    clear();

    let other = mint("another");
    let said = take(&other).unwrap_err();
    assert!(said.contains("ran here before"), "{said}");
    assert!(
        !beside.exists() && !cached.exists(),
        "it can be tried again"
    );
    // A server that couldn't say which it is, is stopped by the key's age alone.
    assert_eq!(take(&mint("")), Ok(()));

    let write = |path: &Path, key: &str| {
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(path)
            .unwrap();
        std::io::Write::write_all(&mut file, key.as_bytes()).unwrap();
        file
    };
    let old = format!("token.this.{}", super::since_1970() - 61);
    write(&beside, &old);
    let said = take(&old).unwrap_err();
    assert!(said.contains("more than 60 s ago"), "{said}");
    assert!(!beside.exists(), "it can be tried again");

    write(&cached, "0123456789abcdef");
    assert_eq!(take("0123456789abcdef"), Ok(()));
    let file = write(&cached, "0123456789abcdef");
    file.set_modified(std::time::SystemTime::now() - Duration::from_secs(61))
        .unwrap();
    assert!(take("0123456789abcdef").is_err(), "an old one was taken");
}

/// The sessions that still run once a stop has had time to end them, by name.
fn running_after_a_while(core: &mut Core) -> Vec<String> {
    for _ in 0..20 {
        core.app_mut().poll();
        std::thread::sleep(Duration::from_millis(50));
    }
    core.app().stop_set()
}

/// A Stop agreed to in Desktop stops what it was agreed for once, after the workspace is on
/// disk and a last look at what runs: an agent the route joined before the stop was settled
/// isn't stopped by it, and nor is anything else then (Codex's fourth look at #107, 3).
#[cfg(unix)]
#[test]
fn a_stop_never_stops_what_came_after_it_was_agreed() {
    let (dir, mut core) = core();
    let root = dunce::canonicalize(dir.path()).unwrap();
    let argv = ["sh", "-c", "sleep 30"].map(String::from);
    core.app_mut().start_session("first", &argv, &[], &root);
    let mut desk = attach_desktop(&mut core);
    let mut held = Held::default();
    let mut now = Instant::now();
    now += TICK;
    core.step(now);
    held.take(&mut desk, true);
    let (token, ends) = stop_shown(&held).expect("Desktop is told what Stop ends");
    assert_eq!(ends, ["first"]);
    // The Stop is heard, and a join the route passed on is taken before it's settled, as
    // `serve` takes one in the same step.
    let view = core.clients[0].view;
    assert!(
        core.app_mut()
            .with_view(view, |app| app.request_desktop_quit(false, Some(&token)))
    );
    core.app_mut().start_session("joined", &argv, &[], &root);
    now += TICK;
    assert!(!core.step(now).ended, "what runs isn't what was agreed");
    held.take(&mut desk, true);
    assert!(
        cancelled_saying(&held, "changed since"),
        "Desktop is told why, for its dialog to come back"
    );
    assert_eq!(
        running_after_a_while(&mut core),
        ["first", "joined"],
        "nothing is stopped for a Stop that no longer holds"
    );
    assert!(!core.app().quit, "the quit is let go");
    now += TICK;
    assert!(!core.step(now).ended);
    assert_eq!(running_after_a_while(&mut core).len(), 2);
    core.app_mut().stop_sessions();
}

/// The window a Desktop quit was asked from belongs to that quit alone: let go by the server's
/// `settle_quit`, or ended as its window lets go, it's taken, so no later quit is looked at
/// from it (claude-desk on batch 14's fix 3; their second look found the test before stood in
/// for `settle_quit` by hand, and this one found a window letting go kept it).
#[cfg(unix)]
#[test]
fn a_settled_desktop_quit_leaves_no_claim_on_the_next() {
    let (dir, mut core) = core();
    let root = dunce::canonicalize(dir.path()).unwrap();
    let argv = ["sh", "-c", "sleep 30"].map(String::from);
    core.app_mut().start_session("first", &argv, &[], &root);
    let mut desk = attach_desktop(&mut core);
    let mut held = Held::default();
    let mut now = Instant::now();
    now += TICK;
    core.step(now);
    held.take(&mut desk, true);
    let (token, _) = stop_shown(&held).expect("Desktop is told what Stop ends");
    let view = core.clients[0].view;
    // A Stop that no longer holds when it's settled: let go.
    assert!(
        core.app_mut()
            .with_view(view, |app| app.request_desktop_quit(false, Some(&token)))
    );
    core.app_mut().start_session("joined", &argv, &[], &root);
    now += TICK;
    assert!(!core.step(now).ended);
    held.take(&mut desk, true);
    assert!(cancelled_saying(&held, "changed since"), "let go");
    assert_eq!(
        core.app_mut().take_stop_by(),
        None,
        "let go, no claim is left"
    );
    // Keep Running with nothing running: the window lets go of the workspace, and the quit
    // ends there, its claim with it. What runs here can't outlive the server, so it's ended
    // first, as Keep Running is refused for it.
    core.app_mut().stop_sessions();
    assert_eq!(running_after_a_while(&mut core), Vec::<String>::new());
    assert!(
        core.app_mut()
            .with_view(view, |app| app.request_desktop_quit(true, None))
    );
    now += TICK;
    core.step(now);
    held.take(&mut desk, true);
    assert!(
        held.said
            .iter()
            .any(|m| matches!(m, ServerMsg::Summary(s) if s.quit.result == QuitResult::Kept)),
        "kept running"
    );
    assert_eq!(
        core.app_mut().take_stop_by(),
        None,
        "kept running, no claim is left"
    );
}

/// A Stop whose workspace can't be written stops nothing: the edits stay where they are, the
/// windows are told it didn't happen, and it isn't tried again by itself, which would stop
/// what runs with no one asked again (Codex's fourth look at #107, 3).
#[cfg(unix)]
#[test]
fn a_stop_that_cant_keep_the_workspace_stops_nothing_and_is_let_go() {
    let (dir, mut core) = core();
    let root = dunce::canonicalize(dir.path()).unwrap();
    let argv = ["sh", "-c", "sleep 30"].map(String::from);
    core.app_mut().start_session("first", &argv, &[], &root);
    let mut desk = attach_desktop(&mut core);
    let mut held = Held::default();
    let mut now = Instant::now();
    now += TICK;
    core.step(now);
    held.take(&mut desk, true);
    let (token, _) = stop_shown(&held).unwrap();
    // Something in the copy's place that can't be written over.
    core.app_mut().keep_state().unwrap();
    let file = crate::hold::folder_of(&root).join("state.json");
    std::fs::remove_file(&file).unwrap();
    std::fs::create_dir(&file).unwrap();
    desk.send(&ClientMsg::Command(WireCommand::StopShown(token)))
        .unwrap();
    now += TICK;
    assert!(!core.step(now).ended, "nothing written, nothing ended");
    held.take(&mut desk, true);
    assert!(
        cancelled_saying(&held, "couldn't be put on disk"),
        "Desktop is told the Stop didn't happen, and why"
    );
    assert_eq!(
        running_after_a_while(&mut core),
        ["first"],
        "nothing stopped"
    );
    assert!(!core.app().quit, "the quit is let go");
    // Not tried again by itself, even once it could be written.
    std::fs::remove_dir(&file).unwrap();
    for _ in 0..3 {
        now += TICK;
        assert!(!core.step(now).ended);
    }
    assert_eq!(running_after_a_while(&mut core), ["first"]);
    core.app_mut().stop_sessions();
}

#[test]
fn quitting_one_of_two_clients_leaves_the_other_editing_the_same_file() {
    for quit in [
        ctrl('q', false),
        ClientMsg::Command(WireCommand::RequestQuit),
        ClientMsg::Input(cellix_wire::Input::Text("File: Quit\n".into())),
    ] {
        let (_dir, mut core) = core();
        let mut a = attach(&mut core, (80, 24));
        let mut b = attach(&mut core, (112, 38));
        let mut left = Held::default();
        let mut right = Held::default();
        let now = Instant::now();
        a.send(&ClientMsg::Command(WireCommand::OpenFile(
            "notes.txt".into(),
        )))
        .unwrap();
        a.send(&ClientMsg::Input(cellix_wire::Input::Text("abc".into())))
            .unwrap();
        core.step(now);
        left.take(&mut a, true);
        right.take(&mut b, true);
        for (held, size) in [(&left, (80, 24)), (&right, (112, 38))] {
            let grid = held.mirror.grid();
            assert_eq!((grid.width(), grid.height()), size);
            assert!(text_of(grid).contains("abcone"), "{}", text_of(grid));
        }
        if matches!(quit, ClientMsg::Input(cellix_wire::Input::Text(_))) {
            a.send(&ctrl('p', true)).unwrap();
            core.step(now + FRAME_GAP);
            left.take(&mut a, true);
            right.take(&mut b, true);
            let open = |h: &Held| {
                h.said
                    .iter()
                    .any(|m| matches!(m, ServerMsg::View(f) if f.overlay_open))
            };
            assert!(open(&left));
            assert!(!open(&right));
        }
        a.send(&quit).unwrap();
        assert!(!core.step(now + FRAME_GAP * 2).ended);
        left.take(&mut a, true);
        right.take(&mut b, true);
        let kept = |h: &Held| {
            h.said
                .iter()
                .any(|m| matches!(m, ServerMsg::Summary(s) if s.quit.result == QuitResult::Kept))
        };
        assert!(kept(&left), "{quit:?} should release the first window");
        assert!(!kept(&right));
        assert!(!core.app().asking());
        drop(a);
        core.step(now + FRAME_GAP * 3);
        assert_eq!(core.clients(), 1);
        b.send(&ClientMsg::Input(cellix_wire::Input::Text("z".into())))
            .unwrap();
        core.step(now + FRAME_GAP * 4);
        right.take(&mut b, true);
        assert!(text_of(right.mirror.grid()).contains("abczone"));
        // The last window lets the workspace go too, its edits kept, asking nothing (#107).
        b.send(&ctrl('q', false)).unwrap();
        assert!(!core.step(now + FRAME_GAP * 5).ended);
        right.take(&mut b, true);
        assert!(kept(&right), "{quit:?} should release the last window");
        assert!(!core.app().asking());
    }
}

#[test]
fn a_redraw_restarts_only_the_client_that_requested_it() {
    let (_dir, mut core) = core();
    let mut a = attach(&mut core, (80, 24));
    let mut b = attach(&mut core, (128, 40));
    let mut left = Held::default();
    let mut right = Held::default();
    let now = Instant::now();
    core.step(now);
    left.take(&mut a, false);
    right.take(&mut b, true);
    let first = left.mirror.grid().clone();
    a.send(&ClientMsg::Redraw).unwrap();
    core.step(now + FRAME_GAP);
    left.take(&mut a, true);
    right.take(&mut b, true);
    assert_eq!(left.frames, 2);
    assert_eq!(left.base, 0);
    assert_eq!(left.mirror.grid(), &first);
    assert_eq!(right.frames, 1);
    a.send(&ClientMsg::Resize(Display {
        cols: 99,
        rows: 28,
        ..Display::default()
    }))
    .unwrap();
    core.step(now + FRAME_GAP * 2);
    left.take(&mut a, true);
    right.take(&mut b, true);
    assert_eq!(left.mirror.grid().width(), 99);
    assert_eq!(right.mirror.grid().width(), 128);
    a.send(&ClientMsg::Command(WireCommand::Detach)).unwrap();
    assert!(!core.step(now + FRAME_GAP * 3).ended);
    assert_eq!(core.clients(), 1);
}

#[test]
fn the_age_of_an_inbox_item_alone_sends_no_summary() {
    use crate::inbox::{Kind, Target, Waiting};
    let (_dir, mut core) = core();
    let mut client = attach(&mut core, (80, 24));
    let now = Instant::now();
    core.app_mut().inbox.note(Waiting {
        occurrence: 0,
        kind: Kind::TestFailed,
        key: "test-result".to_owned(),
        title: "Test failed".to_owned(),
        detail: String::new(),
        since: now,
        target: Target::Tests,
    });
    let mut held = Held::default();
    core.step(now);
    held.take(&mut client, true);
    assert!(
        held.said
            .iter()
            .any(|m| matches!(m, ServerMsg::Summary(s) if s.inbox.len() == 1))
    );
    held.said.clear();
    core.step(now + TICK);
    held.take(&mut client, true);
    assert!(
        !held.said.iter().any(|m| matches!(m, ServerMsg::Summary(_))),
        "only time passed"
    );
    // As a window of 1.34 lets go of it: by the occurrence it showed (#107, 8).
    let occurrence = core.app().inbox.items[0].occurrence;
    client
        .send(&ClientMsg::Command(WireCommand::DismissShown {
            key: "test-result".to_owned(),
            occurrence,
        }))
        .unwrap();
    core.step(now + TICK * 2);
    held.take(&mut client, true);
    assert!(
        held.said
            .iter()
            .any(|m| matches!(m, ServerMsg::Summary(s) if s.inbox.is_empty()))
    );
}

/// A window older than its server dismisses and clears by key alone, which can't say which of
/// two notifications under one key it showed: nothing is done, and its own status line says
/// why, in words any window draws (codex-106's review of 0.39.2, 8; claude-1 for #107).
#[test]
fn an_older_windows_dismiss_or_clear_does_nothing_and_says_why() {
    use crate::inbox::{Kind, Target, Waiting};
    let (_dir, mut core) = core();
    let (server, mut older) = Pipe::pair();
    let mut said = hello(cellix_wire::MAJOR, None, (100, 24));
    let ClientMsg::Hello(h) = &mut said else {
        unreachable!()
    };
    h.minor = super::STAYING_MINOR;
    older.send(&said).unwrap();
    core.connect(server).unwrap();
    let mut here = attach(&mut core, (100, 24));
    let now = Instant::now();
    for (key, kind, target) in [
        ("test-result", Kind::TestFailed, Target::Tests),
        ("done:a", Kind::Finished, Target::Session("Codex".into())),
    ] {
        core.app_mut().inbox.note(Waiting {
            occurrence: 0,
            kind,
            key: key.to_owned(),
            title: format!("{key} said"),
            detail: String::new(),
            since: now,
            target,
        });
    }
    let (mut held, mut held_here) = (Held::default(), Held::default());
    core.step(now);
    held.take(&mut older, true);
    for command in [
        WireCommand::Dismiss("test-result".to_owned()),
        WireCommand::ClearFinished,
    ] {
        older.send(&ClientMsg::Command(command)).unwrap();
    }
    core.step(now + FRAME_GAP);
    core.step(now + FRAME_GAP * 2);
    held.take(&mut older, true);
    held_here.take(&mut here, true);
    assert!(core.app_mut().inbox.has("test-result"), "not dismissed");
    assert!(core.app_mut().inbox.has("done:a"), "not cleared");
    let screen = text_of(held.mirror.grid());
    assert!(screen.contains(crate::above::OLDER_WINDOW), "{screen}");
    // A workspace's message shows in each of its windows: the words name none, so they read
    // true here too.
    let elsewhere = text_of(held_here.mirror.grid());
    assert!(
        elsewhere.contains(crate::above::OLDER_WINDOW),
        "{elsewhere}"
    );
}

/// A window of 1.34 lets go only of the occurrence it showed: one noted again under the same
/// key since, in the same words, stays, and the window is told the row changed. Clear finished
/// lets go of the turns named, and of none come since (#107, 8).
#[test]
fn a_windows_dismiss_and_clear_let_go_only_of_what_it_showed() {
    use crate::inbox::{Kind, Target, Waiting};
    let (_dir, mut core) = core();
    let mut window = attach(&mut core, (100, 24));
    let now = Instant::now();
    let finished = |key: &str| Waiting {
        occurrence: 0,
        kind: Kind::Finished,
        key: key.to_owned(),
        title: "Codex finished: long links".into(),
        detail: String::new(),
        since: now,
        target: Target::Session("Codex".into()),
    };
    let shown = |core: &Core, key: &str| {
        (core.app().inbox.items.iter())
            .find(|w| w.key == key)
            .map(|w| w.occurrence)
            .unwrap()
    };
    core.app_mut().inbox.note(finished("done:a"));
    core.app_mut().inbox.note(finished("done:b"));
    let (a, b) = (shown(&core, "done:a"), shown(&core, "done:b"));
    // Both finish again, in the same words, before the window's press arrives.
    core.app_mut().inbox.note(finished("done:a"));
    let mut held = Held::default();
    core.step(now);
    held.take(&mut window, true);
    window
        .send(&ClientMsg::Command(WireCommand::DismissShown {
            key: "done:a".into(),
            occurrence: a,
        }))
        .unwrap();
    core.step(now + FRAME_GAP);
    core.step(now + FRAME_GAP * 2);
    held.take(&mut window, true);
    assert!(
        core.app().inbox.has("done:a"),
        "noted again since: it stays"
    );
    let screen = text_of(held.mirror.grid());
    assert!(screen.contains(crate::above::CHANGED), "{screen}");
    // Clear finished, of what it showed: done:b as shown, done:a as it was before.
    let c = shown(&core, "done:a");
    assert_ne!(a, c);
    window
        .send(&ClientMsg::Command(WireCommand::ClearShown(vec![
            ("done:a".into(), a),
            ("done:b".into(), b),
        ])))
        .unwrap();
    core.step(now + FRAME_GAP * 3);
    assert!(!core.app().inbox.has("done:b"), "shown, so cleared");
    assert!(core.app().inbox.has("done:a"), "come since, so kept");
    // Named as it is now, it goes.
    window
        .send(&ClientMsg::Command(WireCommand::DismissShown {
            key: "done:a".into(),
            occurrence: c,
        }))
        .unwrap();
    core.step(now + FRAME_GAP * 4);
    assert!(!core.app().inbox.has("done:a"), "let go");
}

#[test]
fn the_last_client_receives_the_quit_result_before_goodbye() {
    let (_dir, mut core) = core();
    let mut client = attach(&mut core, (80, 24));
    let now = Instant::now();
    core.step(now);
    let mut held = Held::default();
    held.take(&mut client, true);
    held.said.clear();
    client.send(&ClientMsg::Command(WireCommand::Stop)).unwrap();
    assert!(core.step(now + FRAME_GAP).ended);
    held.take(&mut client, false);
    assert!(
        matches!(held.said.as_slice(), [ServerMsg::Summary(s), ServerMsg::Bye {reason: ByeReason::Stopped}] if s.quit.result == QuitResult::Stopped)
    );
}

#[cfg(unix)]
#[test]
fn an_unattended_workspace_rests_language_servers_until_a_client_returns() {
    let (dir, mut core) = core();
    let path = dir.path().join("Main.java");
    std::fs::write(&path, "class Main {}\n").unwrap();
    core.app_mut().settings.language_servers.insert(
        "Java".into(),
        vec![
            "/bin/sh".into(),
            "-c".into(),
            "echo $$ >> starts; exec cat >/dev/null".into(),
        ],
    );
    let started = |count: usize| {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            let starts = std::fs::read_to_string(dir.path().join("starts")).unwrap_or_default();
            if starts.lines().count() == count {
                return starts.lines().last().unwrap().parse::<i32>().unwrap();
            }
            assert!(Instant::now() < deadline, "language server start {count}");
            std::thread::sleep(Duration::from_millis(10));
        }
    };
    let mut client = attach(&mut core, (80, 24));
    client
        .send(&ClientMsg::Command(WireCommand::OpenFile(
            "Main.java".into(),
        )))
        .unwrap();
    core.step(Instant::now());
    let first = started(1);
    drop(client);
    let now = Instant::now();
    core.step(now);
    core.step(now + REST_AFTER - TICK);
    // SAFETY: signal zero only checks the child process the test started.
    assert_eq!(unsafe { libc::kill(first, 0) }, 0);
    core.step(now + REST_AFTER);
    // SAFETY: the same existence check after the client was dropped and reaped.
    assert_ne!(unsafe { libc::kill(first, 0) }, 0);
    let _next = attach(&mut core, (96, 28));
    assert_ne!(started(2), first);
}

/// A press in Desktop's comment card, over SSH, asks only its own client.
#[test]
fn a_clipboard_picture_belongs_to_one_view_and_one_request() {
    use cellix_wire as wire;
    let (dir, mut core) = core();
    let (server, mut window) = Pipe::pair();
    let ClientMsg::Hello(mut greeting) = hello(wire::MAJOR, None, (150, 40)) else {
        unreachable!()
    };
    greeting.client = ClientKind::Desktop;
    greeting.caps.clipboard_read = true;
    greeting.display.link = wire::Link::Remote;
    greeting.display.cell = Some((10, 20));
    greeting.display.tier = wire::Tier::Desktop;
    window.send(&ClientMsg::Hello(greeting)).unwrap();
    core.connect(server).unwrap();
    let mut other = attach(&mut core, (100, 30));
    let mut held = Held::default();
    let mut now = Instant::now();
    let mut advance = |core: &mut Core, client: &mut ClientConn, held: &mut Held| {
        now += FRAME_GAP;
        core.step(now);
        held.take(client, true);
    };
    window
        .send(&ClientMsg::Command(WireCommand::OpenFile(
            "notes.txt".into(),
        )))
        .unwrap();
    window
        .send(&ClientMsg::Command(WireCommand::Run(
            "Comments: Add Comment".into(),
        )))
        .unwrap();
    advance(&mut core, &mut window, &mut held);
    let at = |grid: &Grid, words: &str| {
        (0..grid.height())
            .find_map(|y| {
                let line = grid.row_text(y);
                line.find(words)
                    .map(|pos| (line[..pos].chars().count() as u16, y))
            })
            .unwrap_or_else(|| panic!("{words} missing from {}", grid.text()))
    };
    let click = |x: u16, y: u16| {
        ClientMsg::Input(wire::Input::Mouse {
            steps: 1,
            kind: wire::MouseKind::Left,
            x: f32::from(x),
            y: f32::from(y) + 0.5,
            mods: wire::Mods::default(),
        })
    };
    let (_, hint) = at(held.mirror.grid(), "Enter sends.");
    let row = hint - 1;
    let grid = held.mirror.grid();
    let x = (0..grid.width())
        .find(|&x| grid.cell(x, row).symbol == "▣")
        .unwrap();
    window.send(&click(x, row)).unwrap();
    advance(&mut core, &mut window, &mut held);
    let (x, y) = at(held.mirror.grid(), "Paste from");
    window.send(&click(x + 2, y)).unwrap();
    advance(&mut core, &mut window, &mut held);
    let id = held
        .said
        .iter()
        .find_map(|msg| match msg {
            ServerMsg::ReadClipboard { id } => Some(*id),
            _ => None,
        })
        .expect("a clipboard read for the pressed item");
    assert!(
        !std::iter::from_fn(|| other.try_recv())
            .any(|msg| matches!(msg, ServerMsg::ReadClipboard { .. }))
    );
    let path = dir.path().join("picture.png");
    image::RgbaImage::from_pixel(5, 5, image::Rgba([90, 120, 150, 255]))
        .save(&path)
        .unwrap();
    let png = std::fs::read(path).unwrap();
    let reply = |id| ClientMsg::ClipboardAnswer {
        id,
        picture: Some(wire::Picture {
            mime: "image/png".into(),
            bytes: png.clone(),
        }),
    };
    let kept = dir.path().join(".cellix/pasted");
    other.send(&reply(id)).unwrap();
    window.send(&reply(id + 1)).unwrap();
    advance(&mut core, &mut window, &mut held);
    assert!(!kept.exists());
    window.send(&reply(id)).unwrap();
    window.send(&reply(id)).unwrap();
    advance(&mut core, &mut window, &mut held);
    let files: Vec<_> = std::fs::read_dir(kept)
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|ext| ext == "png"))
        .collect();
    assert_eq!(files.len(), 1);
    assert_eq!(std::fs::read(&files[0]).unwrap(), png);
}

#[test]
fn desktop_compass_opens_all_projects_in_just_its_own_view() {
    let (_dir, mut core) = core();
    let (server, mut window) = Pipe::pair();
    let ClientMsg::Hello(mut greeting) = hello(cellix_wire::MAJOR, None, (150, 40)) else {
        unreachable!()
    };
    greeting.client = ClientKind::Desktop;
    greeting.display.tier = cellix_wire::Tier::Desktop;
    window.send(&ClientMsg::Hello(greeting)).unwrap();
    core.connect(server).unwrap();
    let mut other = attach(&mut core, (100, 30));
    let mut desktop = Held::default();
    let mut terminal = Held::default();
    let mut now = Instant::now();
    for open in [true, false, true, false] {
        desktop.said.clear();
        window
            .send(&ClientMsg::Command(WireCommand::ShowCompass(open)))
            .unwrap();
        now += Duration::from_secs(1);
        core.step(now);
        desktop.take(&mut window, true);
        terminal.take(&mut other, true);
        let text = desktop.mirror.grid().text();
        assert_eq!(text.contains("All projects"), open, "{text}");
        assert!(
            desktop
                .said
                .iter()
                .any(|m| matches!(m,ServerMsg::Summary(s) if s.compass==open))
        );
        assert!(!terminal.mirror.grid().text().contains("All projects"));
        assert!(terminal.mirror.grid().text().contains("notes.txt"));
    }
}

#[test]
fn only_the_desktop_requesting_a_browser_gets_its_page() {
    let (_dir, mut core) = core();
    let mut terminal = attach(&mut core, (100, 30));
    let (server, mut desktop) = Pipe::pair();
    let ClientMsg::Hello(mut greeting) = hello(cellix_wire::MAJOR, None, (120, 32)) else {
        unreachable!()
    };
    greeting.client = ClientKind::Desktop;
    greeting.caps.browser = true;
    desktop.send(&ClientMsg::Hello(greeting)).unwrap();
    core.connect(server).unwrap();
    desktop
        .send(&ClientMsg::Command(WireCommand::Run(
            "View: Show Browser".into(),
        )))
        .unwrap();
    let now = Instant::now();
    core.step(now);
    let mut window = Held::default();
    let mut other = Held::default();
    window.take(&mut desktop, true);
    other.take(&mut terminal, true);
    assert!(window.said.contains(&ServerMsg::Browser {
        url: "about:blank".into(),
        driver: None
    }));
    assert!(
        !other
            .said
            .iter()
            .any(|message| matches!(message, ServerMsg::Browser { .. }))
    );
    desktop
        .send(&ClientMsg::Command(WireCommand::BrowserTaken(true)))
        .unwrap();
    core.step(now + FRAME_GAP);
    let id = core.clients.iter().find(|c| c.caps.browser).unwrap().view;
    core.app
        .with_view(id, |app| assert!(app.view.browser_taken));
    let id = core.clients.iter().find(|c| !c.caps.browser).unwrap().view;
    core.app
        .with_view(id, |app| assert!(!app.view.browser_taken));
}

/// The code and keys from wire_sizes, with a private folder and the same
/// 1920 × 1080 layout. Count the length header as well as the payload.
#[test]
fn remote_typing_stays_under_one_kilobyte_per_letter() {
    use cellix_input::{Event, Key, KeyEvent};
    use cellix_render::FontMeasure;
    use cellix_wire::{Incoming, Link};

    let dir = tempfile::tempdir().unwrap();
    let root = dunce::canonicalize(dir.path()).unwrap();
    let path = root.join("main.rs");
    std::fs::write(&path, include_str!("../main.rs")).unwrap();
    let mut app = App::new(root, (113, 29));
    app.set_measure(std::rc::Rc::new(FontMeasure::new(17, 37)));
    let mut sender = grid::Sender::new();
    let mut sent = ledger::Sent::new(Link::Remote);
    let mut mirror = grid::Mirror::new();
    let mut encoder = cellix_wire::Encoder::default();
    encoder.enable_grid_history();
    let mut decoder = cellix_wire::Decoder::default();
    let mut draw = |app: &App| {
        let mut next = Grid::new(113, 29, app.background());
        app.draw(&mut next);
        next.blink_to(true);
        next.turn_to(0);
        let (frame, pictures) = sender.frame(&next, None, &mut sent).unwrap();
        assert!(pictures.is_empty());
        let mut bytes = Vec::new();
        encoder
            .write(&mut bytes, &ServerMsg::Frame(frame), true)
            .unwrap();
        let Incoming::Msg(payload) = decoder.read(&mut &bytes[..]).unwrap() else {
            panic!()
        };
        let ServerMsg::Frame(received) = cellix_wire::decode(&payload).unwrap() else {
            panic!()
        };
        mirror.apply(received, &ledger::Held::new()).unwrap();
        assert_eq!(mirror.grid(), &next);
        bytes.len()
    };
    draw(&app);
    app.open(&path).unwrap();
    app.handle(Event::Tick);
    draw(&app);
    let press = |app: &mut App, key| app.handle(Event::Key(KeyEvent::plain(key)));
    for _ in 0..5 {
        press(&mut app, Key::Down);
    }
    draw(&app);
    press(&mut app, Key::Right);
    draw(&app);
    let sizes = ['l', 'e', 't'].map(|c| {
        press(&mut app, Key::Char(c));
        draw(&app)
    });
    assert!(sizes.iter().all(|n| *n < 1000), "{sizes:?} bytes");
}

#[test]
fn browser_actions_and_replies_belong_only_to_the_requesting_window() {
    use cellix_wire::browser::{Action, Verb};
    let (_dir, mut core) = core();
    let mut other = attach(&mut core, (100, 30));
    let (server, mut desktop) = Pipe::pair();
    let ClientMsg::Hello(mut greeting) = hello(cellix_wire::MAJOR, None, (120, 32)) else {
        unreachable!()
    };
    greeting.client = ClientKind::Desktop;
    greeting.caps.browser = true;
    desktop.send(&ClientMsg::Hello(greeting)).unwrap();
    core.connect(server).unwrap();
    let now = Instant::now();
    core.step(now);
    let mut window = Held::default();
    let mut terminal = Held::default();
    window.take(&mut desktop, true);
    terminal.take(&mut other, true);
    let id = core.clients.iter().find(|c| c.caps.browser).unwrap().view;
    let ask = |core: &mut Core, action: Action| {
        let (reply, got) = std::sync::mpsc::channel();
        core.app.with_view(id, |app| {
            app.serve(cellix_agent::Request::Browser {
                json: serde_json::to_string(&action).unwrap(),
                deadline: Instant::now() + Duration::from_secs(60),
                reply,
            })
        });
        got
    };
    let action = Action {
        tab: Some(3),
        verb: Verb::Fill {
            selector: "#fruit".into(),
            text: "Bramley".into(),
        },
    };
    let got = ask(&mut core, action.clone());
    assert!(
        ask(&mut core, action.clone())
            .recv()
            .unwrap()
            .contains("waiting")
    );
    core.step(now + FRAME_GAP);
    window.take(&mut desktop, true);
    terminal.take(&mut other, true);
    let task = window
        .said
        .iter()
        .find_map(|msg| match msg {
            ServerMsg::BrowserAction(task) => Some(task),
            _ => None,
        })
        .unwrap();
    assert_eq!(task.action, action);
    assert!(
        !terminal
            .said
            .iter()
            .any(|m| matches!(m, ServerMsg::BrowserAction(_)))
    );
    let reply = |id, text: &str| {
        ClientMsg::Command(WireCommand::BrowserAnswer {
            id,
            result: Ok(text.into()),
        })
    };
    other.send(&reply(task.id, "wrong window")).unwrap();
    desktop.send(&reply(task.id + 1, "wrong id")).unwrap();
    core.step(now + FRAME_GAP * 2);
    assert!(got.try_recv().is_err());
    desktop.send(&reply(task.id, "filled\nOK")).unwrap();
    core.step(now + FRAME_GAP * 3);
    assert_eq!(
        serde_json::from_str::<Result<String, String>>(&got.recv().unwrap()).unwrap(),
        Ok("filled\nOK".into())
    );
    desktop
        .send(&ClientMsg::Command(WireCommand::BrowserTaken(true)))
        .unwrap();
    core.step(now + FRAME_GAP * 4);
    assert!(
        ask(&mut core, action)
            .recv()
            .unwrap()
            .contains("taken over")
    );
}

#[test]
fn only_the_last_window_to_act_hears_a_notification_and_a_disconnect_falls_back() {
    use crate::inbox::{Kind, Target, Waiting};
    let (_dir, mut core) = core();
    let mut first = attach(&mut core, (100, 35));
    let mut second = attach(&mut core, (100, 35));
    let mut idle = attach(&mut core, (100, 35));
    let press = |client: &mut ClientConn| {
        client
            .send(&ClientMsg::Input(cellix_wire::Input::Text("x".into())))
            .unwrap();
    };
    let messages = |client: &mut ClientConn| {
        let mut received = Vec::new();
        let mut announcements = Vec::new();
        while let Some(message) = client.try_recv() {
            match message {
                ServerMsg::Notify { body, .. } => received.push(body),
                ServerMsg::Summary(summary) => {
                    announcements.extend(summary.announce.expect("explicit banner routing"))
                }
                _ => {}
            }
        }
        assert_eq!(announcements, received, "Desktop and terminal agree");
        received
    };
    for window in [&mut first, &mut second, &mut idle] {
        window.send(&ClientMsg::Focus(false)).unwrap();
    }
    press(&mut first);
    core.step(Instant::now());
    press(&mut second);
    core.step(Instant::now());
    idle.send(&ClientMsg::Input(cellix_wire::Input::Mouse {
        x: 5.,
        y: 4.,
        steps: 1,
        mods: Default::default(),
        kind: cellix_wire::MouseKind::Move,
    }))
    .unwrap();
    let mut now = Instant::now();
    let mut news = |core: &mut Core, key: &str| {
        core.app_mut().inbox.note(Waiting {
            occurrence: 0,
            kind: Kind::Finished,
            key: key.into(),
            title: key.into(),
            detail: String::new(),
            since: Instant::now(),
            target: Target::Session(key.into()),
        });
        now += SUMMARY_GAP;
        core.step(now);
    };
    news(&mut core, "second");
    assert_eq!(messages(&mut second), ["second"]);
    assert!(messages(&mut first).is_empty());
    assert!(messages(&mut idle).is_empty());
    // A named shortcut counts. The server account's own opt-out has no
    // bearing on notifications on the device receiving them.
    core.app_mut().settings.notify = Some(false);
    first
        .send(&ClientMsg::Command(WireCommand::Shortcut(
            "Edit: Copy".into(),
        )))
        .unwrap();
    news(&mut core, "first");
    assert_eq!(messages(&mut first), ["first"]);
    assert!(messages(&mut second).is_empty());
    assert!(messages(&mut idle).is_empty());
    drop(first);
    news(&mut core, "fallback");
    assert_eq!(messages(&mut second), ["fallback"]);
    assert!(messages(&mut idle).is_empty());
    second.send(&ClientMsg::Focus(true)).unwrap();
    news(&mut core, "already here");
    assert!(messages(&mut second).is_empty());
    assert!(messages(&mut idle).is_empty());
}

/// A permission can follow its prompt in well under half a second. At the
/// exact frame that shows the question, check the last tile received so
/// far. Reading only the final summary would hide an out-of-order update.
#[test]
fn the_kiro_permission_and_its_workspace_tile_change_together() {
    use cellix_agent::{AgentEvent, AgentState, Request};
    use cellix_wire::TileState;
    let (_dir, mut core) = core();
    let mut client = attach(&mut core, (112, 35));
    let now = Instant::now();
    core.app_mut().tab_for("Kiro", "k");
    let mut mirror = grid::Mirror::default();
    let held = ledger::Held::default();
    let mut tile = TileState::Nothing;
    client
        .send(&ClientMsg::Command(WireCommand::Run(
            "Agent: List Agents".into(),
        )))
        .unwrap();
    let mut step = |core: &mut Core, now, state, detail: &str, expected| {
        core.app_mut().serve(Request::Agent(AgentEvent {
            session: "k".into(),
            agent: "Kiro".into(),
            state,
            detail: detail.into(),
            folder: String::new(),
            pid: None,
            transcript: String::new(),
            name: String::new(),
            prompt: String::new(),
            by: None,
        }));
        core.stale_all();
        core.step(now);
        let mut frame = false;
        while let Some(message) = client.try_recv() {
            match message {
                ServerMsg::Summary(summary) => tile = summary.tile,
                ServerMsg::Frame(change) => {
                    frame = true;
                    let seq = mirror.apply(change, &held).unwrap();
                    client.send(&ClientMsg::Ack { seq }).unwrap();
                    let text = mirror.grid().text();
                    let asking = expected == TileState::NeedsYou;
                    assert_eq!(text.contains("NEEDS YOU"), asking, "{text}");
                    if asking {
                        assert!(text.contains("Kiro asks to run"), "{text}");
                    }
                    assert_eq!(tile, expected, "{text}");
                }
                _ => {}
            }
        }
        assert!(frame);
    };
    step(
        &mut core,
        now,
        AgentState::Working,
        "Working",
        TileState::Working,
    );
    step(
        &mut core,
        now + FRAME_GAP,
        AgentState::NeedsYou,
        "Kiro asks to run cargo publish",
        TileState::NeedsYou,
    );
    step(
        &mut core,
        now + FRAME_GAP * 2,
        AgentState::Working,
        "Working",
        TileState::Working,
    );
}

#[test]
fn remote_browser_state_returns_only_to_its_desktop_and_survives_relaunch() {
    use cellix_wire::profile::{Reply, Request};
    let (dir, mut core) = core();
    let home = dir.path().join("remote-home");
    let mut other = attach(&mut core, (100, 30));
    let connect = |core: &mut Core| {
        let (server, mut desktop) = Pipe::pair();
        let ClientMsg::Hello(mut greeting) = hello(cellix_wire::MAJOR, None, (120, 32)) else {
            unreachable!()
        };
        greeting.client = ClientKind::Desktop;
        greeting.caps.browser = true;
        greeting.display.link = cellix_wire::Link::Remote;
        desktop.send(&ClientMsg::Hello(greeting)).unwrap();
        core.connect(server).unwrap();
        desktop
    };
    let ask = |core: &mut Core, client: &mut ClientConn, msg: Request| {
        client.send(&ClientMsg::Profile(msg)).unwrap();
        let start = Instant::now();
        loop {
            let previous = crate::settings::TEST_HOME.replace(Some(home.clone()));
            core.step(Instant::now());
            crate::settings::TEST_HOME.set(previous);
            while let Some(reply) = client.try_recv() {
                if let ServerMsg::Profile(answer) = reply {
                    return answer;
                }
            }
            assert!(start.elapsed() < Duration::from_secs(3));
            std::thread::sleep(Duration::from_millis(1));
        }
    };
    let first = Request::Load { desktop: [42; 32] };
    let mut window = connect(&mut core);
    let Reply::Loaded { revision, state } = ask(&mut core, &mut window, first.clone()) else {
        panic!("no profile")
    };
    assert!(state.is_empty());
    let mut stale = connect(&mut core);
    assert!(matches!(
        ask(&mut core, &mut stale, first.clone()),
        Reply::Loaded { .. }
    ));
    let secret = b"private.example/session-cookie".to_vec();
    let save = Request::Save {
        previous: revision,
        state: secret.clone(),
    };
    assert!(!format!("{save:?}").contains("private"));
    assert!(matches!(
        ask(&mut core, &mut window, save.clone()),
        Reply::Saved { .. }
    ));
    assert_eq!(ask(&mut core, &mut stale, save), Reply::Conflict);
    drop(window);
    while let Some(reply) = other.try_recv() {
        assert!(!matches!(reply, ServerMsg::Profile(_)));
    }
    assert_eq!(ask(&mut core, &mut other, first.clone()), Reply::Failed);
    let mut next = connect(&mut core);
    let loaded = ask(&mut core, &mut next, first);
    assert!(!format!("{loaded:?}").contains("private"));
    let Reply::Loaded { revision, state } = loaded else {
        panic!("no state")
    };
    assert!(state == secret);
    let folder = std::fs::read_dir(home.join(".local/share/cellix/browser"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    assert!(std::fs::read(folder.join("state")).unwrap() == secret);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            folder.metadata().unwrap().permissions().mode() & 0o777,
            0o700
        );
        assert_eq!(
            folder
                .join("state")
                .metadata()
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o600
        );
    }
    let mut second_mac = connect(&mut core);
    assert!(
        matches!(ask(&mut core, &mut second_mac, Request::Load { desktop: [5;32] }),
        Reply::Loaded { state, .. } if state.is_empty())
    );
    assert_eq!(ask(&mut core, &mut next, Request::Clear), Reply::Cleared);
    assert!(!folder.join("state").exists());
    assert_eq!(
        ask(
            &mut core,
            &mut stale,
            Request::Save {
                previous: revision,
                state
            }
        ),
        Reply::Conflict
    );
}

/// A shell names a file with its line, and its column after that; the line is what's taken.
/// A file whose name has the colon in it is still that file.
#[test]
fn a_named_file_carries_its_line() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::write(root.join("odd:7"), "").unwrap();
    assert_eq!(
        super::named_file(root, "src/a.rs:12:5"),
        (root.join("src/a.rs"), Some(12))
    );
    assert_eq!(
        super::named_file(root, "src/a.rs:3"),
        (root.join("src/a.rs"), Some(3))
    );
    assert_eq!(
        super::named_file(root, "notes.txt"),
        (root.join("notes.txt"), None)
    );
    assert_eq!(super::named_file(root, "odd:7"), (root.join("odd:7"), None));
}

/// Steps the core once a frame is due, as a slow machine's steps come: each may send the
/// window a frame built on the last one it was sent.
fn step_late(core: &mut Core) {
    std::thread::sleep(FRAME_GAP);
    core.step(Instant::now());
}

/// A Desktop window that holds every frame it's sent for its whole life, as the real one does:
/// the server builds each frame on the last one it sent, so a window that dropped one, or
/// started again from nothing, couldn't apply the next (0.39.0's Linux run).
struct FileWindow {
    conn: ClientConn,
    held: Held,
}

impl FileWindow {
    /// Takes what came, frames applied and acknowledged, and gives the files answers in it.
    fn files(&mut self) -> Vec<cellix_wire::files::Reply> {
        self.held.said.clear();
        self.held.take(&mut self.conn, true);
        self.held
            .said
            .drain(..)
            .filter_map(|m| match m {
                ServerMsg::Files(reply) => Some(reply),
                _ => None,
            })
            .collect()
    }
}

fn file_window(core: &mut Core, minor: u16) -> FileWindow {
    file_window_on(core, minor, cellix_wire::Link::Remote)
}

fn file_window_on(core: &mut Core, minor: u16, link: cellix_wire::Link) -> FileWindow {
    let (server, mut client) = Pipe::pair();
    let ClientMsg::Hello(mut greeting) = hello(cellix_wire::MAJOR, None, (120, 32)) else {
        unreachable!()
    };
    greeting.minor = minor;
    greeting.client = ClientKind::Desktop;
    greeting.display.link = link;
    client.send(&ClientMsg::Hello(greeting)).unwrap();
    core.connect(server).unwrap();
    step_late(core);
    let mut window = FileWindow {
        conn: client,
        held: Held::default(),
    };
    window.files();
    window
}

fn exchange(
    core: &mut Core,
    window: &mut FileWindow,
    request: cellix_wire::files::Request,
) -> Option<cellix_wire::files::Reply> {
    window.conn.send(&ClientMsg::Files(request)).unwrap();
    step_late(core);
    window.files().pop()
}

#[test]
fn a_drop_stays_private_until_commit_and_cancellation_removes_the_partial_file() {
    use cellix_wire::files::{MAX_UPLOAD, Reply::*, Request::*};
    let (dir, mut core) = core();
    let name = "été 1.txt".to_string();
    let begin = Upload {
        id: 5,
        name: name.clone(),
        size: 3,
    };
    let path = dir.path().join(&name);
    let mut old = file_window(&mut core, 13);
    assert_eq!(exchange(&mut core, &mut old, begin.clone()), None);
    let mut client = file_window(&mut core, 24);
    let mut send = |r| exchange(&mut core, &mut client, r);
    for request in [
        Upload {
            id: 5,
            name: "../escape".into(),
            size: 1,
        },
        Upload {
            id: 5,
            name: name.clone(),
            size: MAX_UPLOAD + 1,
        },
    ] {
        assert!(matches!(send(request), Some(UploadFailed { .. })));
    }
    let count = || dir.path().read_dir().unwrap().count();
    let before = count();
    assert_eq!(
        send(begin.clone()),
        Some(Written {
            id: 5,
            bytes: 0,
            to: "the workspace".into()
        })
    );
    assert_eq!(
        send(Write(vec![0, 255])),
        Some(Written {
            id: 5,
            bytes: 2,
            to: String::new()
        })
    );
    assert!(!path.exists());
    // The bytes wait with no name, or a hidden one, in the folder they land in: nothing shows
    // under the real name while it goes up, and Cancel takes the hidden one away.
    let waiting: Vec<String> = dir
        .path()
        .read_dir()
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|n| n.starts_with(".cellix-upload-"))
        .collect();
    assert_eq!(count(), before + waiting.len());
    assert_eq!(send(CancelUpload), None);
    assert_eq!(count(), before);
    assert_eq!(
        send(begin.clone()),
        Some(Written {
            id: 5,
            bytes: 0,
            to: "the workspace".into()
        })
    );
    assert!(matches!(send(Commit), Some(UploadFailed { .. })));
    assert_eq!(
        send(begin.clone()),
        Some(Written {
            id: 5,
            bytes: 0,
            to: "the workspace".into()
        })
    );
    assert_eq!(
        send(Write(vec![0, 255, 1])),
        Some(Written {
            id: 5,
            bytes: 3,
            to: String::new()
        })
    );
    assert!(!path.exists());
    assert_eq!(send(Commit), Some(Uploaded { id: 5, name }));
    assert!(matches!(send(begin), Some(UploadFailed { .. })));
    assert_eq!(std::fs::read(path).unwrap(), [0, 255, 1]);
}

/// What the workspace's person asked to open on their own computer, as the server sends it: a
/// file on another machine is offered and read a chunk at a time by the window; on the window's
/// own machine it's the path to open; a path outside the workspace is refused; a window before
/// 1.24 is sent nothing (#106).
#[test]
fn a_file_is_offered_to_the_window_and_read_a_chunk_at_a_time() {
    use cellix_wire::files::{Open, Reply, Request};
    let (dir, mut core) = core();
    let notes = dir.path().join("notes.txt");
    let notes = dunce::canonicalize(notes).unwrap();
    std::fs::create_dir(dir.path().join("folder")).unwrap();
    std::fs::write(dir.path().join("folder/a.txt"), "aa").unwrap();
    let offer = |core: &mut Core, window: &mut FileWindow, path: std::path::PathBuf| {
        let view = core.clients[0].view;
        core.app.with_view(view, |app| {
            app.view.file_offer = Some((Open::Download, path))
        });
        step_late(core);
        window.files().into_iter().next()
    };
    let mut client = file_window(&mut core, 24);
    // The screen changes after the window's first frame, as when a slow machine's file tree or
    // git status lands late: the next frame is built on the first.
    let view = core.clients[0].view;
    core.app.with_view(view, |app| app.open(&notes).unwrap());
    let Some(Reply::Offer { id, action, name }) = offer(&mut core, &mut client, notes.clone())
    else {
        panic!("no offer")
    };
    assert_eq!((action, name.as_str()), (Open::Download, "notes.txt"));
    assert_eq!(
        exchange(&mut core, &mut client, Request::Next { id }),
        Some(Reply::Entry {
            id,
            path: String::new(),
            size: Some(4)
        })
    );
    assert_eq!(
        exchange(&mut core, &mut client, Request::Next { id }),
        Some(Reply::Data {
            id,
            bytes: b"one\n".to_vec()
        })
    );
    assert_eq!(
        exchange(&mut core, &mut client, Request::Next { id }),
        Some(Reply::Done { id, left_out: 0 })
    );
    // A folder comes as its entries, each with its path under the folder.
    let Some(Reply::Offer { id, .. }) = offer(
        &mut core,
        &mut client,
        notes.parent().unwrap().join("folder"),
    ) else {
        panic!("no folder offer")
    };
    let mut seen = Vec::new();
    loop {
        match exchange(&mut core, &mut client, Request::Next { id }) {
            Some(Reply::Done { .. }) => break,
            Some(Reply::Entry { path, size, .. }) => seen.push((path, size)),
            Some(Reply::Data { bytes, .. }) => seen.push(("data".into(), Some(bytes.len() as u64))),
            other => panic!("{other:?}"),
        }
    }
    assert_eq!(
        seen,
        [
            (String::new(), None),
            ("a.txt".to_string(), Some(2)),
            ("data".to_string(), Some(2))
        ]
    );
    // Outside the workspace: refused, nothing read.
    let outside = std::path::PathBuf::from("/etc/hosts");
    assert!(matches!(
        offer(&mut core, &mut client, outside),
        Some(Reply::Failed { .. })
    ));
    // On the window's own machine it opens the path itself.
    let (dir2, mut core2) = self::core();
    let mut local = file_window_on(&mut core2, 24, cellix_wire::Link::Local);
    let path = dunce::canonicalize(dir2.path()).unwrap().join("notes.txt");
    let view = core2.clients[0].view;
    core2.app.with_view(view, |app| app.open(&path).unwrap());
    core2.app.with_view(view, |app| {
        app.view.file_offer = Some((Open::Reveal, path.clone()))
    });
    step_late(&mut core2);
    assert!(local.files().iter().any(|r| matches!(r,
        Reply::Open { action: Open::Reveal, target } if *target == path.display().to_string())));
    // Before 1.24: nothing.
    let (dir3, mut core3) = self::core();
    let mut old = file_window(&mut core3, 13);
    let path = dunce::canonicalize(dir3.path()).unwrap().join("notes.txt");
    let view = core3.clients[0].view;
    core3.app.with_view(view, |app| app.open(&path).unwrap());
    core3.app.with_view(view, |app| {
        app.view.file_offer = Some((Open::Download, path))
    });
    step_late(&mut core3);
    assert!(old.files().is_empty());
}

/// An agent's question is its own kind from wire 1.21 (#127); a client before that is sent it
/// as a request for leave, which it already raises as needing the person.
#[test]
fn a_question_reaches_an_older_client_as_a_request_for_leave() {
    let (_dir, mut core) = core();
    let (server, mut old) = Pipe::pair();
    let mut said = hello(cellix_wire::MAJOR, None, (100, 30));
    let ClientMsg::Hello(h) = &mut said else {
        unreachable!()
    };
    h.minor = 20;
    old.send(&said).unwrap();
    core.connect(server).unwrap();
    let mut new = attach(&mut core, (100, 30));
    core.app_mut().inbox.note(crate::inbox::Waiting {
        occurrence: 0,
        kind: crate::inbox::Kind::Question,
        key: "question:1".to_string(),
        title: "Claude Code asks: which table first?".to_string(),
        detail: "Claude Code".to_string(),
        since: Instant::now(),
        target: crate::inbox::Target::Session("Claude Code".to_string()),
    });
    core.step(Instant::now());
    let kinds = |conn: &mut cellix_wire::ClientConn| {
        let mut held = Held::default();
        held.take(conn, true);
        held.said
            .iter()
            .rev()
            .find_map(|m| match m {
                ServerMsg::Summary(s) => Some(s.inbox.iter().map(|i| i.kind).collect::<Vec<_>>()),
                _ => None,
            })
            .unwrap_or_default()
    };
    assert_eq!(kinds(&mut new), vec![cellix_wire::InboxKind::Question]);
    assert_eq!(kinds(&mut old), vec![cellix_wire::InboxKind::Permission]);
}

/// Go to Tab, as Desktop's Notifications send it over the wire for a row of this workspace,
/// opens what waits in the window that sent it: its side pane comes up there on the agent's
/// tab, and the other window on the workspace stays as it was. Where the agent's tab has
/// closed since, the side pane lists the agents and says so (batch 14).
#[test]
#[cfg_attr(not(unix), ignore = "the stand-in agent runs in a shell")]
fn go_to_tab_from_one_window_opens_the_agent_in_that_window_only() {
    #[cfg(unix)]
    {
        let (_dir, mut core) = core();
        core.app_mut().start_stand_in("Claude Code", "exec cat");
        let _terminal = attach(&mut core, (120, 35));
        let mut desktop = attach_desktop(&mut core);
        let mut now = Instant::now();
        core.step(now);
        let views = [core.clients[0].view, core.clients[1].view];
        for view in views {
            core.app.with_view(view, |app| {
                let dock = app.dock_for_test();
                dock.open = false;
                dock.focused = false;
            });
        }
        let asks = |core: &mut Core, key: &str| {
            core.app_mut().inbox.note(crate::inbox::Waiting {
                kind: crate::inbox::Kind::Permission,
                key: key.to_string(),
                title: "Claude Code asks to run a command".to_string(),
                detail: "Claude Code".to_string(),
                since: Instant::now(),
                target: crate::inbox::Target::Session("Claude Code".to_string()),
                occurrence: 0,
            });
            // The tab it came from, as the agent's own news tells it.
            let tab = core.app_mut().dock_for_test().sessions[0].tab_key();
            core.app_mut().inbox.remember_tab(key, Some(tab));
        };
        asks(&mut core, "permission:claude");
        desktop
            .send(&ClientMsg::Command(WireCommand::Attend(
                "permission:claude".into(),
            )))
            .unwrap();
        now += FRAME_GAP;
        core.step(now);
        let dock = |core: &mut Core, view| {
            core.app.with_view(view, |app| {
                let dock = app.dock_for_test();
                (dock.open, dock.focused)
            })
        };
        assert_eq!(dock(&mut core, views[1]), (true, true), "Desktop's window");
        assert_eq!(
            dock(&mut core, views[0]),
            (false, false),
            "the other window"
        );
        // Its tab closed since: the list of agents, said so.
        for session in &mut core.app_mut().dock_for_test().sessions {
            session.exited = true;
        }
        asks(&mut core, "permission:gone");
        desktop
            .send(&ClientMsg::Command(WireCommand::Attend(
                "permission:gone".into(),
            )))
            .unwrap();
        now += FRAME_GAP;
        core.step(now);
        assert_eq!(core.app().message_for_test(), crate::inbox::TAB_GONE);
    }
}

/// A press counts against the dialog as the window shows it, the last drawn with a frame
/// it has acknowledged: resized from 20 columns to 26, the server draws the dialog anew, but
/// while that frame is on its way a press where Cancel's C was drawn lands on nothing,
/// though Don't Save stands there now. Once the window takes the frame, Cancel as drawn
/// cancels (Codex's recheck of b57541d0, 2).
#[test]
fn a_press_counts_against_the_dialog_the_window_has_shown() {
    let (dir, mut core) = core();
    let mut client = attach(&mut core, (20, 27));
    let mut held = Held::default();
    let mut now = Instant::now();
    client
        .send(&ClientMsg::Command(WireCommand::OpenFile(
            "notes.txt".into(),
        )))
        .unwrap();
    client
        .send(&ClientMsg::Input(cellix_wire::Input::Text("abc".into())))
        .unwrap();
    settle(&mut core, &mut client, &mut held, &mut now);
    client.send(&ctrl('w', false)).unwrap();
    settle(&mut core, &mut client, &mut held, &mut now);
    let find = |held: &Held, words: &str| {
        let text = text_of(held.mirror.grid());
        let (y, row) = (text.lines().enumerate())
            .find(|(_, row)| row.contains(words))
            .unwrap_or_else(|| panic!("{words:?} not shown:\n{text}"));
        (
            row[..row.find(words).unwrap()].chars().count() as f32,
            y as f32,
        )
    };
    let press = |(x, y): (f32, f32)| {
        ClientMsg::Input(cellix_wire::Input::Mouse {
            steps: 1,
            kind: cellix_wire::MouseKind::Left,
            x: x + 1.5,
            y: y + 0.5,
            mods: cellix_wire::Mods::default(),
        })
    };
    let c = find(&held, "[C");
    client
        .send(&ClientMsg::Resize(Display {
            cols: 26,
            rows: 30,
            ..Display::default()
        }))
        .unwrap();
    // Drawn at 26, and that frame not yet taken.
    for _ in 0..4 {
        now += FRAME_GAP * 2;
        core.step(now);
    }
    client.send(&press(c)).unwrap();
    now += FRAME_GAP * 2;
    core.step(now);
    let root = dunce::canonicalize(dir.path()).unwrap();
    assert!(core.app().asking(), "the press answered unseen");
    settle(&mut core, &mut client, &mut held, &mut now);
    assert!(text_of(held.mirror.grid()).contains("Save changes"));
    client.send(&press(find(&held, "[Cancel]"))).unwrap();
    settle(&mut core, &mut client, &mut held, &mut now);
    assert!(!core.app().asking(), "Cancel as shown cancels");
    assert!(
        text_of(held.mirror.grid()).contains("abcone"),
        "the edit kept"
    );
    assert_eq!(
        std::fs::read_to_string(root.join("notes.txt")).unwrap(),
        "one\n"
    );
}

/// An acknowledgement held back from one question's frame never lets a key answer the next:
/// the window took Save changes? A's frame without acknowledging it, Esc put A away, Ctrl+W
/// asked B, and B's frame came too, unacknowledged. A's acknowledgement arrives, then n: B
/// was never shown, so n answers nothing and the edit stays (Codex's final recheck, 1).
#[test]
fn an_old_acknowledgement_never_shows_a_new_question() {
    let (dir, mut core) = core();
    let mut client = attach(&mut core, (80, 24));
    let mut held = Held::default();
    let mut now = Instant::now();
    client
        .send(&ClientMsg::Command(WireCommand::OpenFile(
            "notes.txt".into(),
        )))
        .unwrap();
    client
        .send(&ClientMsg::Input(cellix_wire::Input::Text("abc".into())))
        .unwrap();
    settle(&mut core, &mut client, &mut held, &mut now);
    // Steps without acknowledging, and says the last frame taken.
    let take = |core: &mut Core, client: &mut ClientConn, held: &mut Held, now: &mut Instant| {
        for _ in 0..4 {
            *now += FRAME_GAP * 2;
            core.step(*now);
            held.take(client, false);
        }
        held.mirror.seq()
    };
    client.send(&ctrl('w', false)).unwrap();
    let a = take(&mut core, &mut client, &mut held, &mut now);
    assert!(text_of(held.mirror.grid()).contains("Save changes"));
    let esc = ClientMsg::Input(cellix_wire::Input::Key {
        key: cellix_wire::Key::Esc,
        mods: cellix_wire::Mods::default(),
        repeat: false,
    });
    client.send(&esc).unwrap();
    take(&mut core, &mut client, &mut held, &mut now);
    assert!(!core.app().asking(), "Esc put A away");
    client.send(&ctrl('w', false)).unwrap();
    take(&mut core, &mut client, &mut held, &mut now);
    assert!(core.app().asking(), "B asked");
    client.send(&ClientMsg::Ack { seq: a }).unwrap();
    client
        .send(&ClientMsg::Input(cellix_wire::Input::Text("n".into())))
        .unwrap();
    for _ in 0..2 {
        now += FRAME_GAP * 2;
        core.step(now);
    }
    let root = dunce::canonicalize(dir.path()).unwrap();
    assert!(core.app().asking(), "n answered B on A's acknowledgement");
    assert_eq!(
        std::fs::read_to_string(root.join("notes.txt")).unwrap(),
        "one\n"
    );
    // Shown, its frame acknowledged, B takes n as Don't Save.
    client
        .send(&ClientMsg::Ack {
            seq: held.mirror.seq(),
        })
        .unwrap();
    settle(&mut core, &mut client, &mut held, &mut now);
    client
        .send(&ClientMsg::Input(cellix_wire::Input::Text("n".into())))
        .unwrap();
    settle(&mut core, &mut client, &mut held, &mut now);
    assert!(!core.app().asking(), "n answers B once it's shown");
}

/// A question asked again in the same pixels as the one shown is a new question all the
/// same: Esc and Ctrl+W in one read leave the window's grid as it was, so no frame would carry
/// the new one, and an n before the window has a frame of it answers nothing (Codex's final
/// recheck, 2).
#[test]
fn a_new_question_in_the_same_pixels_waits_for_a_frame_of_its_own() {
    let (dir, mut core) = core();
    let mut client = attach(&mut core, (80, 24));
    let mut held = Held::default();
    let mut now = Instant::now();
    client
        .send(&ClientMsg::Command(WireCommand::OpenFile(
            "notes.txt".into(),
        )))
        .unwrap();
    client
        .send(&ClientMsg::Input(cellix_wire::Input::Text("abc".into())))
        .unwrap();
    settle(&mut core, &mut client, &mut held, &mut now);
    // The Timeline reads git off the main thread: what it says is in the pixels compared
    // below, so it's let finish first, as a loaded machine took long enough for the second
    // look to find it changed.
    let reading = std::time::Instant::now();
    while text_of(held.mirror.grid()).contains("Reading…") {
        assert!(
            reading.elapsed() < Duration::from_secs(20),
            "the Timeline never read"
        );
        std::thread::sleep(Duration::from_millis(20));
        settle(&mut core, &mut client, &mut held, &mut now);
    }
    client.send(&ctrl('w', false)).unwrap();
    settle(&mut core, &mut client, &mut held, &mut now);
    let shown = text_of(held.mirror.grid());
    assert!(shown.contains("Save changes"));
    let esc = ClientMsg::Input(cellix_wire::Input::Key {
        key: cellix_wire::Key::Esc,
        mods: cellix_wire::Mods::default(),
        repeat: false,
    });
    client.send(&esc).unwrap();
    client.send(&ctrl('w', false)).unwrap();
    now += FRAME_GAP * 2;
    core.step(now);
    assert!(core.app().asking(), "asked again");
    client
        .send(&ClientMsg::Input(cellix_wire::Input::Text("n".into())))
        .unwrap();
    now += FRAME_GAP * 2;
    core.step(now);
    let root = dunce::canonicalize(dir.path()).unwrap();
    assert!(
        core.app().asking(),
        "n answered a question no frame carried"
    );
    settle(&mut core, &mut client, &mut held, &mut now);
    assert_eq!(text_of(held.mirror.grid()), shown, "the same pixels");
    client
        .send(&ClientMsg::Input(cellix_wire::Input::Text("n".into())))
        .unwrap();
    settle(&mut core, &mut client, &mut held, &mut now);
    assert!(
        !core.app().asking(),
        "n answers it once a frame of it is shown"
    );
    assert_eq!(
        std::fs::read_to_string(root.join("notes.txt")).unwrap(),
        "one\n"
    );
}

/// A resize that keeps the rows and columns, a new font or interface size, still moves
/// what's drawn in them: a frame of Save changes? taken and not shown, then that resize, then
/// its acknowledgement, which only returns the frame's credit, and n answers nothing (Codex's
/// final recheck, 5).
#[test]
fn a_resize_in_the_same_cells_leaves_no_layout_to_answer() {
    let (dir, mut core) = core();
    let mut client = attach(&mut core, (80, 24));
    let mut held = Held::default();
    let mut now = Instant::now();
    client
        .send(&ClientMsg::Command(WireCommand::OpenFile(
            "notes.txt".into(),
        )))
        .unwrap();
    client
        .send(&ClientMsg::Input(cellix_wire::Input::Text("abc".into())))
        .unwrap();
    settle(&mut core, &mut client, &mut held, &mut now);
    client.send(&ctrl('w', false)).unwrap();
    for _ in 0..4 {
        now += FRAME_GAP * 2;
        core.step(now);
        held.take(&mut client, false);
    }
    assert!(text_of(held.mirror.grid()).contains("Save changes"));
    let taken = held.mirror.seq();
    client
        .send(&ClientMsg::Resize(Display {
            cols: 80,
            rows: 24,
            interface_size: 125,
            ..Display::default()
        }))
        .unwrap();
    client.send(&ClientMsg::Ack { seq: taken }).unwrap();
    client
        .send(&ClientMsg::Input(cellix_wire::Input::Text("n".into())))
        .unwrap();
    for _ in 0..2 {
        now += FRAME_GAP * 2;
        core.step(now);
    }
    let root = dunce::canonicalize(dir.path()).unwrap();
    assert!(
        core.app().asking(),
        "n answered a layout from before the resize"
    );
    assert_eq!(
        std::fs::read_to_string(root.join("notes.txt")).unwrap(),
        "one\n"
    );
}

/// A dialog covered by the window's layer, its frame taken but not acknowledged, then a frame
/// with only the foot: an acknowledgement of that one shows none of the dialog, so n waits
/// for a frame with it, however long after (Codex's recheck of ad643bff, 3).
#[test]
fn a_frame_without_the_dialog_shows_none_of_it() {
    let (dir, mut core) = armed_core();
    let mut client = attach(&mut core, (80, 24));
    let mut held = Held::default();
    let mut now = Instant::now();
    client
        .send(&ClientMsg::Command(WireCommand::OpenFile(
            "notes.txt".into(),
        )))
        .unwrap();
    client
        .send(&ClientMsg::Input(cellix_wire::Input::Text("abc".into())))
        .unwrap();
    settle(&mut core, &mut client, &mut held, &mut now);
    let take = |core: &mut Core, client: &mut ClientConn, held: &mut Held, now: &mut Instant| {
        for _ in 0..4 {
            *now += FRAME_GAP * 2;
            core.step(*now);
            held.take(client, false);
        }
        held.mirror.seq()
    };
    client.send(&ctrl('w', false)).unwrap();
    take(&mut core, &mut client, &mut held, &mut now);
    assert!(text_of(held.mirror.grid()).contains("Save changes"));
    let standing = seen(&held, 600);
    // Notifications covers the workspace: the server draws its foot alone.
    let chrome = |above| {
        ClientMsg::Chrome(cellix_wire::Chrome {
            above,
            front: true,
            ..Default::default()
        })
    };
    client
        .send(&chrome(Some(cellix_wire::AboveTab::Notifications)))
        .unwrap();
    let foot = take(&mut core, &mut client, &mut held, &mut now);
    assert!(
        !text_of(held.mirror.grid()).contains("Save changes"),
        "only the foot: {}",
        text_of(held.mirror.grid())
    );
    client.send(&ClientMsg::Ack { seq: foot }).unwrap();
    client.send(&chrome(None)).unwrap();
    for _ in 0..2 {
        now += FRAME_GAP * 2;
        core.step(now);
    }
    stand(&mut core);
    client.send(&standing).unwrap();
    client
        .send(&ClientMsg::Input(cellix_wire::Input::Text("n".into())))
        .unwrap();
    for _ in 0..2 {
        now += FRAME_GAP * 2;
        core.step(now);
    }
    let root = dunce::canonicalize(dir.path()).unwrap();
    assert!(
        core.app().asking(),
        "n answered a dialog the window never showed"
    );
    assert_eq!(
        std::fs::read_to_string(root.join("notes.txt")).unwrap(),
        "one\n"
    );
}

/// A resize to the very display the window had leaves the dialog where it was, and a frame
/// comes anyway to show it again, so the window's keys answer it once it's acknowledged; not
/// Escape alone until some pixel changes (Codex's recheck of ad643bff, 5).
#[test]
fn a_resize_to_the_same_display_shows_the_dialog_again() {
    let (dir, mut core) = armed_core();
    let mut client = attach(&mut core, (80, 24));
    let mut held = Held::default();
    let mut now = Instant::now();
    client
        .send(&ClientMsg::Command(WireCommand::OpenFile(
            "notes.txt".into(),
        )))
        .unwrap();
    client
        .send(&ClientMsg::Input(cellix_wire::Input::Text("abc".into())))
        .unwrap();
    settle(&mut core, &mut client, &mut held, &mut now);
    client.send(&ctrl('w', false)).unwrap();
    settle(&mut core, &mut client, &mut held, &mut now);
    assert!(text_of(held.mirror.grid()).contains("Save changes"));
    let before = held.mirror.seq();
    client
        .send(&ClientMsg::Resize(Display {
            cols: 80,
            rows: 24,
            ..Display::default()
        }))
        .unwrap();
    settle(&mut core, &mut client, &mut held, &mut now);
    assert!(held.mirror.seq() > before, "no frame showed it again");
    stand(&mut core);
    client.send(&seen(&held, 600)).unwrap();
    client
        .send(&ClientMsg::Input(cellix_wire::Input::Text("n".into())))
        .unwrap();
    settle(&mut core, &mut client, &mut held, &mut now);
    let root = dunce::canonicalize(dir.path()).unwrap();
    assert!(!core.app().asking(), "n answered");
    assert_eq!(
        std::fs::read_to_string(root.join("notes.txt")).unwrap(),
        "one\n"
    );
}

/// The window's clock decides, not the server's: n the window read 50 ms after it showed
/// Save changes?, held up on its way till the dialog had stood 600 ms by the server's clock,
/// answers nothing; n read once it had stood 400 ms answers; and n said of a placement the
/// window doesn't show answers nothing (Codex's recheck of 0163907a).
#[test]
fn an_answer_goes_by_how_long_the_window_had_shown_the_dialog_as_it_read_it() {
    let (dir, mut core) = armed_core();
    let mut client = attach(&mut core, (80, 24));
    let mut held = Held::default();
    let mut now = Instant::now();
    client
        .send(&ClientMsg::Command(WireCommand::OpenFile(
            "notes.txt".into(),
        )))
        .unwrap();
    client
        .send(&ClientMsg::Input(cellix_wire::Input::Text("abc".into())))
        .unwrap();
    settle(&mut core, &mut client, &mut held, &mut now);
    client.send(&ctrl('w', false)).unwrap();
    settle(&mut core, &mut client, &mut held, &mut now);
    assert!(text_of(held.mirror.grid()).contains("Save changes"));
    stand(&mut core);
    let n = || ClientMsg::Input(cellix_wire::Input::Text("n".into()));
    client.send(&seen(&held, 50)).unwrap();
    client.send(&n()).unwrap();
    settle(&mut core, &mut client, &mut held, &mut now);
    assert!(core.app().asking(), "n read 50 ms in answered");
    let other = held.dialog.unwrap() + 1000;
    client
        .send(&ClientMsg::Seen {
            dialog: other,
            ms: 600,
        })
        .unwrap();
    client.send(&n()).unwrap();
    settle(&mut core, &mut client, &mut held, &mut now);
    assert!(core.app().asking(), "n of another placement answered");
    client.send(&n()).unwrap();
    settle(&mut core, &mut client, &mut held, &mut now);
    assert!(core.app().asking(), "n with nothing said of it answered");
    client.send(&seen(&held, 400)).unwrap();
    client.send(&n()).unwrap();
    settle(&mut core, &mut client, &mut held, &mut now);
    let root = dunce::canonicalize(dir.path()).unwrap();
    assert!(!core.app().asking(), "n read 400 ms in answers");
    assert_eq!(
        std::fs::read_to_string(root.join("notes.txt")).unwrap(),
        "one\n"
    );
}

/// A window from before 1.27 acknowledges a frame as it takes it, not as it shows it, so
/// its keys answer no dialog but with Escape: the dialog says to use its buttons, n and Enter
/// leave it up, and a press on Don't Save answers as before (Codex's final recheck, 8).
#[test]
fn an_older_window_answers_a_dialog_by_its_buttons() {
    let (dir, mut core) = core();
    let (server, mut client) = Pipe::pair();
    let mut said = hello(cellix_wire::MAJOR, None, (80, 24));
    if let ClientMsg::Hello(hello) = &mut said {
        hello.minor = 26;
        hello.caps.acks_shown = false;
    }
    client.send(&said).unwrap();
    core.connect(server).unwrap();
    let mut held = Held::default();
    let mut now = Instant::now();
    client
        .send(&ClientMsg::Command(WireCommand::OpenFile(
            "notes.txt".into(),
        )))
        .unwrap();
    client
        .send(&ClientMsg::Input(cellix_wire::Input::Text("abc".into())))
        .unwrap();
    settle(&mut core, &mut client, &mut held, &mut now);
    client.send(&ctrl('w', false)).unwrap();
    settle(&mut core, &mut client, &mut held, &mut now);
    let text = text_of(held.mirror.grid());
    assert!(text.contains("Save changes"), "{text}");
    assert!(
        text.contains("Use the buttons: this Cellix is older than"),
        "{text}"
    );
    let enter = ClientMsg::Input(cellix_wire::Input::Key {
        key: cellix_wire::Key::Enter,
        mods: cellix_wire::Mods::default(),
        repeat: false,
    });
    for key in [
        ClientMsg::Input(cellix_wire::Input::Text("n".into())),
        enter,
    ] {
        client.send(&key).unwrap();
        settle(&mut core, &mut client, &mut held, &mut now);
        assert!(core.app().asking(), "a key answered for an older window");
    }
    let text = text_of(held.mirror.grid());
    let (y, row) = (text.lines().enumerate())
        .find(|(_, row)| row.contains("[Don't Save]"))
        .expect("Don't Save drawn");
    let x = row[..row.find("[Don't Save]").unwrap()].chars().count() as f32;
    for kind in [cellix_wire::MouseKind::Left, cellix_wire::MouseKind::Up] {
        client
            .send(&ClientMsg::Input(cellix_wire::Input::Mouse {
                steps: 1,
                kind,
                x: x + 2.5,
                y: y as f32 + 0.5,
                mods: cellix_wire::Mods::default(),
            }))
            .unwrap();
    }
    settle(&mut core, &mut client, &mut held, &mut now);
    assert!(!core.app().asking(), "its press on Don't Save answers");
    let root = dunce::canonicalize(dir.path()).unwrap();
    assert_eq!(
        std::fs::read_to_string(root.join("notes.txt")).unwrap(),
        "one\n"
    );
}

/// Steps `core` a few frames apart, `held` taking and acknowledging what comes.
fn settle(core: &mut Core, client: &mut ClientConn, held: &mut Held, now: &mut Instant) {
    for _ in 0..4 {
        *now += FRAME_GAP * 2;
        core.step(*now);
        held.take(client, true);
    }
}

/// A client of `kind` on `machine`, attached.
fn attach_from(core: &mut Core, kind: ClientKind, machine: &str) -> ClientConn {
    attach_window(core, kind, machine, None)
}

/// A client of `kind` on `machine`, attached as the window `window`.
fn attach_window(
    core: &mut Core,
    kind: ClientKind,
    machine: &str,
    window: Option<u64>,
) -> ClientConn {
    let (server, mut client) = Pipe::pair();
    let mut said = hello(cellix_wire::MAJOR, None, (120, 30));
    let ClientMsg::Hello(h) = &mut said else {
        unreachable!()
    };
    h.client = kind;
    h.display.machine = Some(machine.to_string());
    h.display.window = window;
    client.send(&said).unwrap();
    core.connect(server).unwrap();
    client
}

/// The other windows the last summary held said.
fn others_said(held: &Held) -> Option<Vec<cellix_wire::Elsewhere>> {
    held.said.iter().rev().find_map(|m| match m {
        ServerMsg::Summary(s) => Some(s.others.clone()),
        _ => None,
    })
}

/// A machine said as a path, an account or several lines never reaches the other windows,
/// in their summaries or on their screens: only a label does (Codex on #108, 2).
#[test]
fn a_machine_said_as_a_path_or_an_account_never_reaches_other_windows() {
    let (_dir, mut core) = core();
    let mut here = attach_from(&mut core, ClientKind::Terminal, "dev-box");
    let raw = [
        "/Users/alex/private/project",
        "alex@studio",
        "studio\nAlso open in Desktop on elsewhere",
        r"C:\Users\alex",
    ];
    let _there: Vec<_> = (raw.iter())
        .map(|machine| attach_from(&mut core, ClientKind::Desktop, machine))
        .collect();
    let mut held = Held::default();
    core.step(Instant::now() + SUMMARY_GAP);
    held.take(&mut here, true);
    let seen = others_said(&held).unwrap();
    assert_eq!(seen.len(), raw.len());
    for other in &seen {
        let machine = other.machine.as_deref().unwrap_or_default();
        assert!(
            !machine.contains(['/', '\\', '@', '\n']),
            "{machine:?} reached another window"
        );
    }
    let text = text_of(held.mirror.grid());
    assert!(text.contains("Also open"), "{text}");
    for leak in ["/Users", "alex", "on elsewhere", "C:"] {
        assert!(!text.contains(leak), "{leak:?} shown:\n{text}");
    }
}

/// A window attaching again replaces its earlier connection, whether that one has closed
/// yet or not: no window is counted twice, none sees itself among the others, and two
/// windows on one machine are still two (Codex on #108, 3).
#[test]
fn a_window_that_attaches_again_is_counted_once() {
    let (_dir, mut core) = core();
    let now = Instant::now();
    let mut here = attach_window(&mut core, ClientKind::Terminal, "dev-box", Some(1));
    let old = attach_window(&mut core, ClientKind::Desktop, "studio", Some(2));
    core.step(now);
    let mut held = Held::default();
    let mut seen_by_here = |core: &mut Core, at| {
        core.step(at);
        held.take(&mut here, true);
        (others_said(&held).unwrap(), text_of(held.mirror.grid()))
    };
    // Its old link still open and silent, the same window attaches again.
    let mut again = attach_window(&mut core, ClientKind::Desktop, "studio", Some(2));
    let (seen, text) = seen_by_here(&mut core, now + SUMMARY_GAP);
    assert_eq!(seen.len(), 1, "{seen:?}");
    assert!(text.contains("Also open in Desktop on studio"), "{text}");
    let mut beside = Held::default();
    beside.take(&mut again, true);
    let theirs = others_said(&beside).unwrap();
    assert_eq!(theirs.len(), 1, "never its own earlier link: {theirs:?}");
    assert_eq!(theirs[0].kind, ClientKind::Terminal);
    drop(old);
    let (seen, _) = seen_by_here(&mut core, now + SUMMARY_GAP * 2);
    assert_eq!(seen.len(), 1, "{seen:?}");

    // The other order: the link ends, then the window attaches again.
    drop(again);
    let (seen, _) = seen_by_here(&mut core, now + SUMMARY_GAP * 3);
    assert!(seen.is_empty(), "{seen:?}");
    let _back = attach_window(&mut core, ClientKind::Desktop, "studio", Some(2));
    let (seen, _) = seen_by_here(&mut core, now + SUMMARY_GAP * 4);
    assert_eq!(seen.len(), 1, "{seen:?}");

    // Another window on the same machine is a window of its own.
    let _sibling = attach_window(&mut core, ClientKind::Desktop, "studio", Some(3));
    let (seen, text) = seen_by_here(&mut core, now + SUMMARY_GAP * 5);
    assert_eq!(seen.len(), 2, "{seen:?}");
    assert!(
        text.contains("2 Desktops on studio") || text.contains("Also open"),
        "{text}"
    );
}

/// Each window says which others have the workspace open (#108): in its summary, for
/// Desktop's chrome, and quietly in its status bar, as they come and go.
#[test]
fn windows_see_each_other_come_and_go() {
    let (_dir, mut core) = core();
    let mut here = attach_from(&mut core, ClientKind::Terminal, "dev-box");
    let mut held = Held::default();
    let now = Instant::now();
    core.step(now);
    held.take(&mut here, true);
    assert!(!text_of(held.mirror.grid()).contains("Also open"));
    let others = |held: &Held| {
        held.said.iter().rev().find_map(|m| match m {
            ServerMsg::Summary(s) => Some(s.others.clone()),
            _ => None,
        })
    };
    assert_eq!(others(&held), Some(vec![]));

    let mut there = attach_from(&mut core, ClientKind::Desktop, "studio");
    let mut beside = Held::default();
    core.step(now + SUMMARY_GAP);
    held.take(&mut here, true);
    beside.take(&mut there, true);
    let seen = others(&held).unwrap();
    assert_eq!(seen.len(), 1);
    assert_eq!(seen[0].kind, ClientKind::Desktop);
    assert_eq!(seen[0].machine.as_deref(), Some("studio"));
    assert!(
        text_of(held.mirror.grid()).contains("Also open in Desktop on studio"),
        "{}",
        text_of(held.mirror.grid())
    );
    let seen = others(&beside).unwrap();
    assert_eq!(seen.len(), 1, "a window is never among its own others");
    assert_eq!(seen[0].kind, ClientKind::Terminal);
    assert!(text_of(beside.mirror.grid()).contains("Also open in Terminal on dev-box"));

    drop(there);
    core.step(now + SUMMARY_GAP * 2);
    held.take(&mut here, true);
    assert_eq!(others(&held), Some(vec![]));
    assert!(!text_of(held.mirror.grid()).contains("Also open"));
}

/// A stand-in for the Cellix a restart starts, saying it's `version`: a new file each time, as
/// an installer leaves.
fn install(program: &std::path::Path, version: &str) {
    let fresh = program.with_extension("new");
    crate::test_program::write_program(&fresh, format!("#!/bin/sh\necho 'cellix {version}'\n"))
        .unwrap();
    std::fs::rename(&fresh, program).unwrap();
}

/// Once a newer Cellix is installed, every window on the server offers to restart it (#116).
#[test]
fn a_newer_cellix_installed_is_offered_in_every_window() {
    let (_dir, mut core) = core();
    let elsewhere = tempfile::tempdir().unwrap();
    let program = elsewhere.path().join("cellix");
    install(&program, env!("CARGO_PKG_VERSION"));
    core.app.watch_installed(program.clone());
    let mut wide = attach(&mut core, (140, 30));
    let mut narrow = attach(&mut core, (120, 30));
    let (mut held_wide, mut held_narrow) = (Held::default(), Held::default());
    let mut now = Instant::now();
    let mut step = |core: &mut Core| {
        now += TICK;
        core.step(now);
    };
    // Noted as the one this server came from.
    for _ in 0..3 {
        step(&mut core);
    }
    install(&program, "99.0.0");
    let offer = "Cellix 99.0.0 installed · Restart Server";
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        step(&mut core);
        held_wide.take(&mut wide, true);
        held_narrow.take(&mut narrow, true);
        let (a, b) = (
            text_of(held_wide.mirror.grid()),
            text_of(held_narrow.mirror.grid()),
        );
        if a.contains(offer) && b.contains(offer) {
            break;
        }
        assert!(Instant::now() < deadline, "never offered:\n{a}\n{b}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// A window's connection that comes beside the step down that ended its server, both taken in
/// one look, is let go: the server ended as it was asked to, which is no failure. It was
/// taken for one, and `cellix serve` said "the workspace's server has ended" and exited 1,
/// which failed `a_terminal_waits_for_restart_workspace_before_replacing_an_older_server`
/// under load.
#[test]
#[cfg(unix)]
fn a_connection_that_comes_as_its_server_ends_is_let_go_and_fails_nothing() {
    let (_dir, mut core) = core();
    // As `cellix server` steps one down: a hello, and the word.
    let (server, mut client) = Pipe::pair();
    client
        .send(&hello(cellix_wire::MAJOR, None, (80, 24)))
        .unwrap();
    client
        .send(&ClientMsg::Shutdown {
            keep_sessions: true,
            end_unheld: false,
            expect: None,
        })
        .unwrap();
    core.connect(server).unwrap();
    let (server, mut client) = Pipe::pair();
    client
        .send(&hello(cellix_wire::MAJOR, None, (80, 24)))
        .unwrap();
    // Asked as its first word, the server ended, or will as it steps.
    let _ = core.step(Instant::now());
    assert!(core.ended(), "the step down was heard");
    let taken = super::headless::take(&mut core, server);
    assert!(
        taken.is_ok(),
        "a connection to a server that had ended failed it: {taken:?}"
    );
}

/// No list answers in 0.39.2 (`above::LISTS_ANSWER`): the summary offers no Answer on any row,
/// and an Answer from a window, an older one's with the key its summary gave or a bare key,
/// answers nothing (claude-5, with the person's yes).
#[test]
#[cfg(unix)]
fn the_server_refuses_an_answer_from_any_list() {
    let (dir, mut core) = core();
    let notes = || std::fs::read_to_string(dir.path().join("notes.txt")).unwrap();
    let fake = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/fake_acp.py");
    core.app_mut()
        .start_acp("Fake ACP", &format!("python3 -I {fake}"));
    let index = core.app_mut().tabs_for_test() - 1;
    let mut client = attach(&mut core, (80, 24));
    let mut held = Held::default();
    let step = |core: &mut Core, held: &mut Held, client: &mut ClientConn| {
        core.step(Instant::now());
        held.take(client, true);
        std::thread::sleep(Duration::from_millis(20));
    };
    let deadline = Instant::now() + Duration::from_secs(30);
    let mut prompted = false;
    while !core.app_mut().acp_ask_for_test(index).1 {
        assert!(Instant::now() < deadline, "the ask never came");
        if !prompted {
            prompted = core
                .app_mut()
                .acp_prompt_for_test(index, "please edit the notes");
        }
        step(&mut core, &mut held, &mut client);
    }
    for _ in 0..5 {
        step(&mut core, &mut held, &mut client);
    }
    let item = (held.said.iter().rev())
        .find_map(|m| match m {
            ServerMsg::Summary(s) => s.inbox.iter().find(|i| i.key.starts_with("ask:")).cloned(),
            _ => None,
        })
        .expect("a summary with the ask");
    assert!(!item.answerable, "no Answer offered");
    let (key, _) = core.app_mut().acp_ask_for_test(index);
    for sent in [item.key.clone(), key] {
        for allow in [true, false] {
            let answer = WireCommand::Answer {
                key: sent.clone(),
                allow,
            };
            client.send(&ClientMsg::Command(answer)).unwrap();
        }
    }
    for _ in 0..10 {
        step(&mut core, &mut held, &mut client);
    }
    assert!(core.app_mut().acp_ask_for_test(index).1, "still asks");
    assert_eq!(notes(), "one\n", "nothing answered");
}

/// A server checks a stop against what it would end by reading its route in its own process,
/// never by asking its own socket, which a busy server can't answer in time: here no socket
/// answers at all, and the stop it listed still holds. One that can't tell what it would end,
/// with no route to read, stays and says so: never "changed", never ended on a guess (claude-5
/// on #107's merge).
#[test]
fn a_server_checks_a_stop_in_its_own_process_and_stays_when_it_cant_tell() {
    let (_dir, mut core) = core();
    let listed = cellix_agent::route::stop_token(
        &core.runtime,
        Some(std::process::id()),
        Some(0),
        Some(&[]),
        Some(&[]),
    );
    let refused = core.may_end(Some(&listed), false, None);
    let Err((changed, why)) = refused else {
        panic!("a server with nothing to read ended: {refused:?}");
    };
    assert!(!changed, "it can't tell, which isn't a change: {why}");
    assert!(why.contains("couldn't tell"), "{why}");

    core.windows = Some(cellix_agent::route::Windows::unrouted());
    core.showing = Some(Default::default());
    core.jobs = Some(Default::default());
    assert_eq!(
        core.may_end(Some(&listed), false, None),
        Ok(()),
        "what it listed holds, read here with no socket to ask"
    );
    let other = cellix_agent::route::stop_token(&core.runtime, Some(1), Some(0), None, None);
    let changed = core.may_end(Some(&other), false, None);
    assert!(matches!(changed, Err((true, _))), "{changed:?}");
}

/// What a stop of `core` would be listed as now, the window that asks for it left out.
#[cfg(unix)]
fn listed_now(core: &Core) -> String {
    cellix_agent::route::stop_token(
        &core.runtime,
        Some(std::process::id()),
        Some(0),
        Some(&core.app().stop_set()),
        Some(&core.app().stop_members()),
    )
}

/// A core that can count, with an agent called lead that was started, may run, and has no tab:
/// nothing answers at its socket.
#[cfg(unix)]
fn core_with_a_silent_lead() -> (tempfile::TempDir, Core, String) {
    let (dir, mut core) = core();
    core.windows = Some(cellix_agent::route::Windows::unrouted());
    core.showing = Some(Default::default());
    core.jobs = Some(Default::default());
    let before = listed_now(&core);
    let launch = core.app().ledger.begin("lead").unwrap();
    launch
        .spawns(&dir.path().join("9-9.sock"), "itstoken")
        .unwrap();
    launch.failed(&crate::hold::launched_for_test("may run"));
    (dir, core, before)
}

/// Asks `core` to stop over `asker`, by what it was listed as.
#[cfg(unix)]
fn ask_to_stop(asker: &mut ClientConn, expect: String) {
    asker
        .send(&ClientMsg::Shutdown {
            keep_sessions: false,
            end_unheld: false,
            expect: Some(expect),
        })
        .unwrap();
}

/// Why nothing was stopped, where `asker` was told so.
#[cfg(unix)]
fn not_stopped(asker: &mut ClientConn) -> Option<(bool, String)> {
    let mut held = Held::default();
    // Told so, its connection is closed: there's nobody to acknowledge a frame to.
    held.take(asker, false);
    held.said.into_iter().find_map(|said| match said {
        ServerMsg::NotStopped { changed, why } => Some((changed, why)),
        _ => None,
    })
}

/// A stop listed before an agent was started is refused, and launches may begin again. Listed
/// with it, the stop waits for it, two seconds at most, with nothing started meanwhile; then it
/// goes through, and says for the next open that the agent may run on (#347's gate).
#[cfg(unix)]
#[test]
fn a_stop_names_what_was_just_started_waits_for_it_and_says_it_may_run_on() {
    let (dir, mut core, before) = core_with_a_silent_lead();
    let now = Instant::now();
    let mut early = attach(&mut core, (80, 24));
    ask_to_stop(&mut early, before);
    assert!(!core.step(now).ended, "it ended what nobody listed");
    let (changed, why) = not_stopped(&mut early).expect("it's told");
    assert!(changed, "{why}");
    assert!(
        core.app().ledger.may_begin().is_ok(),
        "nothing starts since"
    );

    let mut asker = attach(&mut core, (80, 24));
    let listed = listed_now(&core);
    ask_to_stop(&mut asker, listed);
    assert!(!core.step(now).ended, "it didn't wait");
    assert_eq!(not_stopped(&mut asker), None);
    assert!(
        core.app().ledger.begin("late").is_err(),
        "one began meanwhile"
    );
    assert!(core.step(now + Duration::from_secs(60)).ended);
    let folder = crate::hold::folder_of(&dunce::canonicalize(dir.path()).unwrap());
    let said = std::fs::read_to_string(folder.join("ran-on")).unwrap();
    assert!(said.contains("lead may still be running"), "{said}");
    assert!(!said.contains("itstoken"), "its token is its own: {said}");
    let _ = std::fs::remove_dir_all(folder);
}

/// An agent with no tab yet can be kept, and Desktop is told so: at a logout it asks to keep,
/// which goes through at once, with the agent neither stopped nor waited for.
#[cfg(unix)]
#[test]
fn keeping_never_waits_for_what_has_no_tab() {
    let (_dir, mut core, _) = core_with_a_silent_lead();
    assert_eq!(core.app().desktop_work(), (true, true, false));
    let mut desk = attach_desktop(&mut core);
    let now = Instant::now() + TICK;
    core.step(now);
    desk.send(&ClientMsg::Command(WireCommand::KeepRunning))
        .unwrap();
    assert!(!core.step(now).ended);
    assert_eq!(core.clients[0].quit, QuitResult::Kept);
    assert!(core.app().ledger.may_begin().is_ok());
    assert!(core.app().ledger.unsettled(), "the server stays for it");
}

/// What the route is told a stop would end is one look: an agent begun as it's told is named and
/// counted, or neither (codex-review on #347's gate, 1).
#[cfg(unix)]
#[test]
fn a_listing_names_each_agent_its_token_stands_for() {
    let (_dir, core, _) = core_with_a_silent_lead();
    let ledger = core.app().ledger.clone();
    crate::ledger::AFTER_LOOK.with(|then| {
        *then.borrow_mut() = Some(Box::new(move || {
            std::mem::forget(ledger.begin("late").unwrap());
        }));
    });
    let told = |core: &Core| {
        core.tell_jobs(None);
        let jobs = core.jobs.as_ref().unwrap().lock().unwrap();
        let jobs = jobs.as_ref().unwrap();
        (jobs.running.clone(), jobs.members.len())
    };
    assert_eq!(told(&core), (vec!["lead".to_string()], 1));
    assert_eq!(
        told(&core),
        (vec!["lead".to_string(), "late".to_string()], 2)
    );
}

/// An agent begun once a window's quit is under way isn't in what that quit is settled by: it's
/// let go, stopping nothing, and launches may begin again.
#[cfg(unix)]
#[test]
fn a_quit_under_way_lets_go_for_an_agent_begun_since() {
    let (_dir, mut core) = core();
    let _window = attach(&mut core, (80, 24));
    let view = core.clients[0].view;
    (core.app_mut()).with_view(view, |app| app.quit_choosing(false, None));
    assert!(core.app().quit, "SET-UP: it asked");
    std::mem::forget(core.app().ledger.begin("late").unwrap());
    let now = Instant::now();
    for now in [now, now + Duration::from_secs(60)] {
        assert!(!core.step(now).ended, "it ended what nobody was told of");
    }
    assert!(!core.app().quit);
    assert!(core.app().ledger.may_begin().is_ok(), "it was left shut");
}

/// A host at `socket` that says it's `token`'s, and whether it was told to stop, on whichever
/// connection. It goes after a minute.
#[cfg(unix)]
fn host_at(socket: &std::path::Path, token: &str) -> Arc<std::sync::atomic::AtomicBool> {
    host_until(socket, token, Default::default())
}

/// `host_at`, until `killed`: it goes then as a killed one does, without a word.
#[cfg(unix)]
fn host_until(
    socket: &std::path::Path,
    token: &str,
    killed: Arc<AtomicBool>,
) -> Arc<std::sync::atomic::AtomicBool> {
    use std::io::{Read, Write};
    let listener = std::os::unix::net::UnixListener::bind(socket).unwrap();
    listener.set_nonblocking(true).unwrap();
    let told = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let (heard, token) = (told.clone(), token.to_string());
    std::thread::spawn(move || {
        let began = Instant::now();
        let mut streams = Vec::new();
        while began.elapsed() < Duration::from_secs(60) && !killed.load(Ordering::SeqCst) {
            if let Ok((mut stream, _)) = listener.accept() {
                streams.extend(stream.try_clone());
                let (heard, token) = (heard.clone(), token.clone());
                std::thread::spawn(move || {
                    stream.set_nonblocking(false).unwrap();
                    let mut said = vec![b'n'];
                    said.extend((token.len() as u32).to_be_bytes());
                    said.extend(token.as_bytes());
                    let _ = stream.write_all(&said);
                    let mut head = [0; 5];
                    while stream.read_exact(&mut head).is_ok() {
                        let long = u32::from_be_bytes([head[1], head[2], head[3], head[4]]);
                        let mut rest = vec![0; long as usize];
                        if stream.read_exact(&mut rest).is_err() {
                            return;
                        }
                        if head[0] == b'k' {
                            heard.store(true, Ordering::SeqCst);
                        }
                    }
                });
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        for stream in streams {
            let _ = stream.shutdown(std::net::Shutdown::Both);
        }
    });
    told
}

/// A Stop agreed to while an agent's host was held doesn't cover it once that was lost with no
/// end heard: whoever agreed was never told it may run on. One that was still silent, and is
/// reached meanwhile, is covered. So by the terminal's question, and by a command's token
/// (codex-review on #347's gate).
#[cfg(unix)]
#[test]
fn a_stop_agreed_to_before_a_host_was_lost_never_covers_it() {
    for (by_the_question, lost) in [(true, true), (true, false), (false, true), (false, false)] {
        let case = format!("by the question: {by_the_question}, lost: {lost}");
        let (dir, mut core, _) = core_with_a_silent_lead();
        core.app_mut().showing_answer = Some((0, 0));
        let mut asker = attach(&mut core, (80, 24));
        let view = core.clients[0].view;
        let now = Instant::now();
        let socket = dir.path().join("9-9.sock");
        let killed = Arc::new(AtomicBool::new(false));
        let reached = |core: &Core| core.app().ledger.left().is_empty();
        if lost {
            host_until(&socket, "itstoken", killed.clone());
            steps_until(&mut core, now, reached);
        }
        let listed = listed_now(&core);
        if by_the_question {
            core.app_mut()
                .with_view(view, |app| app.quit_choosing(false, None));
            let said = core.app().question_for_test().expect("SET-UP: not asked");
            assert_eq!(said.contains("isn't answering"), !lost, "{case}: {said}");
        }
        if lost {
            killed.store(true, Ordering::SeqCst);
            steps_until(&mut core, now, |core| !core.app().ledger.left().is_empty());
        } else {
            host_until(&socket, "itstoken", killed.clone());
            steps_until(&mut core, now, reached);
        }
        if by_the_question {
            core.app_mut()
                .with_view(view, |app| app.answer_stop_for_test(true));
        } else {
            ask_to_stop(&mut asker, listed);
        }
        let ended = core.step(now).ended || core.step(now + Duration::from_secs(3)).ended;
        assert_eq!(ended, !lost, "{case}");
        if lost && by_the_question {
            let said = core
                .app()
                .question_for_test()
                .expect("it isn't asked again");
            assert!(said.contains("isn't answering"), "{case}: {said}");
        } else if lost {
            let (changed, _) = not_stopped(&mut asker).expect("it isn't told");
            assert!(changed, "{case}");
        }
        killed.store(true, Ordering::SeqCst);
    }
}

/// One that was silent and answers just as a stop is decided is told to stop, whichever way the
/// stop came: decided over its head, it ran on, with its connection never read (codex-review on
/// #347's gate, 3).
#[cfg(unix)]
#[test]
fn an_agent_that_answers_as_a_stop_is_decided_is_told_to_stop() {
    for by_a_window in [false, true] {
        let (dir, mut core, _) = core_with_a_silent_lead();
        core.app_mut().showing_answer = Some((0, 0));
        let mut asker = attach(&mut core, (80, 24));
        let now = Instant::now();
        if by_a_window {
            let view = core.clients[0].view;
            core.app_mut().with_view(view, |app| {
                let shown = app.stop_shown().1;
                assert!(app.quit_choosing(false, Some(&shown)));
            });
        } else {
            let listed = listed_now(&core);
            ask_to_stop(&mut asker, listed);
        }
        assert!(!core.step(now).ended, "SET-UP: it didn't wait");
        let told = Arc::new(std::sync::Mutex::new(None));
        let (ledger, socket) = (core.app().ledger.clone(), dir.path().join("9-9.sock"));
        let host = told.clone();
        crate::ledger::BEFORE_COMMIT.with(|then| {
            *then.borrow_mut() = Some(Box::new(move || {
                *host.lock().unwrap() = Some(host_at(&socket, "itstoken"));
                ledger.answers_now("lead");
            }));
        });
        assert!(core.step(now + Duration::from_secs(60)).ended);
        let told = (told.lock().unwrap().clone()).expect("SET-UP: it was never decided");
        let began = Instant::now();
        while !told.load(Ordering::SeqCst) {
            assert!(
                began.elapsed() < Duration::from_secs(10),
                "it runs on, never told (by a window: {by_a_window})"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}

/// What Don't Save threw away goes from the disk only once a Stop and Quit is decided: refused at
/// the last look, as an agent began meanwhile, the edits had been there all along, and decided,
/// they're gone (#347's gate, joined with #326).
#[cfg(unix)]
#[test]
fn what_dont_save_threw_away_goes_only_as_the_stop_is_decided() {
    for refused in [true, false] {
        let (dir, mut core) = core();
        let root = dunce::canonicalize(dir.path()).unwrap();
        core.app_mut().showing_answer = Some((0, 0));
        let mut window = attach(&mut core, (100, 30));
        let open = WireCommand::OpenFile("notes.txt".into());
        window.send(&ClientMsg::Command(open)).unwrap();
        let typed = cellix_wire::Input::Text("a".into());
        window.send(&ClientMsg::Input(typed)).unwrap();
        let now = Instant::now();
        core.step(now + TICK);
        assert!(kept_text(&root).contains("aone"), "SET-UP");
        let view = core.clients[0].view;
        core.app_mut().with_view(view, |app| {
            let shown = app.stop_shown().1;
            assert!(app.quit_choosing(false, Some(&shown)));
            app.answer_for_test("Don't Save");
        });
        let at_the_look = Arc::new(std::sync::Mutex::new(None));
        let (seen, ledger, folder) = (at_the_look.clone(), core.app().ledger.clone(), root.clone());
        crate::ledger::BEFORE_COMMIT.with(|then| {
            *then.borrow_mut() = Some(Box::new(move || {
                *seen.lock().unwrap() = Some(kept_text(&folder));
                if refused {
                    // As if the gate had been another's by then: the last look says no.
                    ledger.ends();
                }
            }));
        });
        let ended = core.step(now + TICK * 2).ended;
        let kept = at_the_look.lock().unwrap().take();
        let kept = kept.expect("SET-UP: it was never decided");
        assert!(kept.contains("aone"), "gone before it was decided: {kept}");
        assert_eq!(ended, !refused);
        assert_eq!(kept_text(&root).contains("aone"), refused, "after it");
    }
}

/// Don't Save, said for a Stop and Quit that waited and was taken back, isn't said for the Keep
/// Running that came after: the edits are kept.
#[cfg(unix)]
#[test]
fn dont_save_goes_with_the_waiting_quit_it_was_said_for() {
    let (dir, mut core, _) = core_with_a_silent_lead();
    let root = dunce::canonicalize(dir.path()).unwrap();
    core.app_mut().showing_answer = Some((0, 0));
    let mut window = attach(&mut core, (100, 30));
    let open = WireCommand::OpenFile("notes.txt".into());
    window.send(&ClientMsg::Command(open)).unwrap();
    let typed = cellix_wire::Input::Text("a".into());
    window.send(&ClientMsg::Input(typed)).unwrap();
    let now = Instant::now();
    core.step(now);
    let view = core.clients[0].view;
    core.app_mut().with_view(view, |app| {
        let shown = app.stop_shown().1;
        assert!(app.quit_choosing(false, Some(&shown)));
        app.answer_for_test("Don't Save");
    });
    assert!(!core.step(now + TICK).ended);
    assert!(
        core.app().ledger.may_begin().is_err(),
        "SET-UP: it didn't wait"
    );
    core.app_mut()
        .with_view(view, |app| assert!(app.quit_choosing(true, None)));
    core.step(now + TICK * 2);
    assert!(kept_text(&root).contains("aone"), "{}", kept_text(&root));
}

/// A Stop and Quit that waits is over once the person cancels, keeps or starts another, or its
/// window goes: at its deadline it ends nothing (codex-review on #347's gate, 4).
#[cfg(unix)]
#[test]
fn a_waiting_quit_taken_back_ends_nothing_at_its_deadline() {
    for how in ["cancel", "keep", "gone"] {
        let (dir, mut core, _) = core_with_a_silent_lead();
        let root = dunce::canonicalize(dir.path()).unwrap();
        core.app_mut().showing_answer = Some((0, 0));
        let argv = ["sh", "-c", "sleep 30"].map(String::from);
        core.app_mut().start_session("first", &argv, &[], &root);
        let window = attach(&mut core, (80, 24));
        let view = core.clients[0].view;
        core.app_mut().with_view(view, |app| {
            let shown = app.stop_shown().1;
            assert!(app.quit_choosing(false, Some(&shown)));
        });
        let now = Instant::now();
        assert!(!core.step(now).ended);
        assert!(
            core.app().ledger.may_begin().is_err(),
            "SET-UP: it didn't wait"
        );
        let mut window = Some(window);
        match how {
            "cancel" => core.app_mut().with_view(view, |app| {
                app.quit_choosing(false, None);
                app.answer_stop_for_test(false);
            }),
            "keep" => core.app_mut().with_view(view, |app| {
                app.quit_choosing(true, None);
            }),
            _ => drop(window.take()),
        }
        for now in [now, now + Duration::from_secs(60)] {
            assert!(!core.step(now).ended, "{how}: it stopped all the same");
        }
        assert!(core.app().ledger.may_begin().is_ok(), "{how}: left shut");
        let runs = running_after_a_while(&mut core);
        assert!(runs.contains(&"first".to_string()), "{how}: {runs:?}");
        core.app_mut().stop_sessions();
    }
}

/// A window on a real socket: what it sends by, the socket to end it by, and how often its
/// server's reader has had something to say.
#[cfg(unix)]
type OnASocket = (
    cellix_wire::Stream<ClientMsg, ServerMsg>,
    std::os::unix::net::UnixStream,
    Arc<AtomicUsize>,
);

#[cfg(unix)]
fn attach_by_a_socket(core: &mut Core, now: Instant) -> OnASocket {
    use cellix_wire::{Conn as _, Stream, StreamOptions};
    let (a, b) = std::os::unix::net::UnixStream::pair().unwrap();
    let woken = Arc::new(AtomicUsize::new(0));
    let wakes = woken.clone();
    core.connect(Box::new(Stream::waking(
        a.try_clone().unwrap(),
        a,
        StreamOptions::default(),
        move || {
            wakes.fetch_add(1, Ordering::SeqCst);
        },
    )))
    .unwrap();
    let end = b.try_clone().unwrap();
    let mut window = Stream::new(b.try_clone().unwrap(), b, StreamOptions::default());
    window
        .send(&hello(cellix_wire::MAJOR, None, (80, 24)))
        .unwrap();
    steps_until(core, now, |core| !core.clients.is_empty());
    (window, end, woken)
}

#[cfg(unix)]
fn steps_until(core: &mut Core, now: Instant, done: fn(&Core) -> bool) {
    let began = Instant::now();
    while !done(core) {
        assert!(began.elapsed() < Duration::from_secs(20), "SET-UP: never");
        assert!(!core.step(now).ended);
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Has that window go just as the next stop is decided, once its server's reader has seen it but
/// nobody has taken what it left. Says whether that came to pass.
#[cfg(unix)]
fn goes_as_its_decided(
    end: std::os::unix::net::UnixStream,
    woken: Arc<AtomicUsize>,
) -> Arc<AtomicBool> {
    let (went, goes) = goes(end, woken);
    crate::ledger::BEFORE_COMMIT.with(|then| *then.borrow_mut() = Some(goes));
    went
}

/// What has that window go, waiting until its server's reader has seen it, and whether it did.
#[cfg(unix)]
fn goes(
    end: std::os::unix::net::UnixStream,
    woken: Arc<AtomicUsize>,
) -> (Arc<AtomicBool>, Box<dyn FnOnce()>) {
    let went = Arc::new(AtomicBool::new(false));
    let done = went.clone();
    let goes = move || {
        let before = woken.load(Ordering::SeqCst);
        let _ = end.shutdown(std::net::Shutdown::Both);
        let began = Instant::now();
        while woken.load(Ordering::SeqCst) == before {
            assert!(began.elapsed() < Duration::from_secs(10), "SET-UP: unread");
            std::thread::sleep(Duration::from_millis(5));
        }
        done.store(true, Ordering::SeqCst);
    };
    (went, Box::new(goes))
}

/// A window that goes during the last write of its Stop and Quit, which throws away what Don't
/// Save was said for, ends nothing and loses nothing: gone before that copy takes the place of
/// the one with the edits, that one stays; gone just after, they're put back (codex-review on
/// #347's gate, joined with #326).
#[cfg(unix)]
#[test]
fn a_window_that_goes_during_the_last_write_loses_nothing() {
    use cellix_wire::Conn as _;
    for after in [false, true] {
        let (dir, mut core) = core();
        let root = dunce::canonicalize(dir.path()).unwrap();
        core.app_mut().showing_answer = Some((0, 0));
        let argv = ["sh", "-c", "sleep 30"].map(String::from);
        core.app_mut().start_session("first", &argv, &[], &root);
        let now = Instant::now();
        let (mut window, end, woken) = attach_by_a_socket(&mut core, now);
        let open = WireCommand::OpenFile("notes.txt".into());
        window.send(&ClientMsg::Command(open)).unwrap();
        let typed = cellix_wire::Input::Text("a".into());
        window.send(&ClientMsg::Input(typed)).unwrap();
        let began = Instant::now();
        let mut later = now;
        while !kept_text(&root).contains("aone") {
            assert!(began.elapsed() < Duration::from_secs(20), "SET-UP: unkept");
            later += TICK;
            core.step(later);
            std::thread::sleep(Duration::from_millis(5));
        }
        let view = core.clients[0].view;
        core.app_mut().with_view(view, |app| {
            let shown = app.stop_shown().1;
            assert!(app.quit_choosing(false, Some(&shown)));
            app.answer_for_test("Don't Save");
        });
        let (went, goes) = goes(end, woken);
        let without = Arc::new(AtomicBool::new(false));
        let (seen, folder) = (without.clone(), root.clone());
        let goes = move || {
            seen.store(!kept_text(&folder).contains("aone"), Ordering::SeqCst);
            goes();
        };
        // Gone before, no copy without the edits ever takes the place of the one with them: put
        // back afterwards, they'd be there all the same.
        let replaced = Arc::new(AtomicBool::new(false));
        let (trips, folder) = (replaced.clone(), root.clone());
        let trip = move || trips.store(!kept_text(&folder).contains("aone"), Ordering::SeqCst);
        // The write that comes once it's looked at whether that window is there.
        crate::ledger::BEFORE_COMMIT.with(|then| {
            *then.borrow_mut() = Some(Box::new(move || {
                if !after {
                    crate::durable::AFTER_RENAME
                        .with(|then| *then.borrow_mut() = Some(Box::new(trip)));
                }
                let point = match after {
                    true => &crate::durable::AFTER_RENAME,
                    false => &crate::durable::BEFORE_RENAME,
                };
                point.with(|then| *then.borrow_mut() = Some(Box::new(goes)));
            }));
        });
        assert!(
            !core.step(later + Duration::from_secs(3)).ended,
            "it ended for a window that had gone (after: {after})"
        );
        assert!(went.load(Ordering::SeqCst), "SET-UP: it never went");
        crate::durable::AFTER_RENAME.with(|then| then.borrow_mut().take());
        assert_eq!(without.load(Ordering::SeqCst), after, "SET-UP: not there");
        assert!(
            !replaced.load(Ordering::SeqCst),
            "the edits were off the disk, though the window had gone before"
        );
        assert!(!core.app().quit, "it's still to come");
        assert!(core.app().ledger.may_begin().is_ok(), "it was left shut");
        assert!(
            kept_text(&root).contains("aone"),
            "the edits are lost (after: {after})"
        );
        let runs = running_after_a_while(&mut core);
        assert!(runs.contains(&"first".to_string()), "{runs:?}");
        core.app_mut().stop_sessions();
    }
}

/// A stop's asker that goes while the workspace is written is gone as the stop is decided, though
/// what its socket's reader left hasn't been taken: nothing ends for it (codex-review on #347's
/// gate, 6).
#[cfg(unix)]
#[test]
fn a_stop_ends_nothing_for_a_command_that_went_during_the_write() {
    use cellix_wire::Conn as _;
    let (_dir, mut core, _) = core_with_a_silent_lead();
    let now = Instant::now();
    let (mut asker, end, woken) = attach_by_a_socket(&mut core, now);
    asker
        .send(&ClientMsg::Shutdown {
            keep_sessions: false,
            end_unheld: false,
            expect: Some(listed_now(&core)),
        })
        .unwrap();
    steps_until(&mut core, now, |core| !core.stopping.is_empty());
    let went = goes_as_its_decided(end, woken);
    assert!(
        !core.step(now + Duration::from_secs(3)).ended,
        "it ended for one who had gone"
    );
    assert!(went.load(Ordering::SeqCst), "SET-UP: it was never decided");
    assert!(core.app().ledger.may_begin().is_ok(), "it was left shut");
}

/// So with a window's Stop and Quit, whether it had waited or is decided at once: its window gone
/// by then, the agents run on (codex-review on #347's gate).
#[cfg(unix)]
#[test]
fn a_quit_ends_nothing_for_a_window_that_went_during_the_write() {
    for waits in [true, false] {
        let (dir, mut core) = if waits {
            let (dir, core, _) = core_with_a_silent_lead();
            (dir, core)
        } else {
            core()
        };
        let root = dunce::canonicalize(dir.path()).unwrap();
        core.app_mut().showing_answer = Some((0, 0));
        let argv = ["sh", "-c", "sleep 30"].map(String::from);
        core.app_mut().start_session("first", &argv, &[], &root);
        let now = Instant::now();
        let (_window, end, woken) = attach_by_a_socket(&mut core, now);
        let view = core.clients[0].view;
        core.app_mut().with_view(view, |app| {
            let shown = app.stop_shown().1;
            assert!(app.quit_choosing(false, Some(&shown)));
        });
        if waits {
            assert!(!core.step(now).ended);
            assert!(
                core.app().ledger.may_begin().is_err(),
                "SET-UP: it didn't wait"
            );
        }
        let went = goes_as_its_decided(end, woken);
        assert!(
            !core.step(now + Duration::from_secs(3)).ended,
            "it ended for a window that had gone (waited: {waits})"
        );
        assert!(went.load(Ordering::SeqCst), "SET-UP: it was never decided");
        assert!(!core.app().quit, "it's still to come");
        assert!(core.app().ledger.may_begin().is_ok(), "it was left shut");
        let runs = running_after_a_while(&mut core);
        assert!(runs.contains(&"first".to_string()), "{runs:?}");
        core.app_mut().stop_sessions();
    }
}

/// Opens a notebook in `dir` with words and one cell, for `run_its_cell`.
#[cfg(unix)]
fn open_a_notebook(core: &mut Core, dir: &std::path::Path) {
    let book = dir.join("run.ipynb");
    let json = serde_json::json!({"cells": [
        {"cell_type": "markdown", "id": "w", "metadata": {}, "source": ["Words"]},
        {"cell_type": "code", "id": "a", "execution_count": null, "metadata": {}, "outputs": [],
            "source": ["one()"]}],
        "metadata": {}, "nbformat": 4, "nbformat_minor": 5});
    std::fs::write(&book, json.to_string()).unwrap();
    core.app_mut().open(&book).unwrap();
}

/// Runs its cell until it's told to stop, by a stand-in for the kernel's runner: the cell prints
/// its last words only then.
#[cfg(unix)]
fn run_its_cell(core: &mut Core, dir: &std::path::Path) {
    const RUNNER: &str = "import json, sys\n\
        def say(**said): print(json.dumps(said), flush=True)\n\
        say(ready=True)\n\
        job = json.loads(sys.stdin.readline())\n\
        for line in sys.stdin: pass\n\
        words = {'output_type': 'stream', 'name': 'stdout', 'text': 'its last words'}\n\
        say(id=job['id'], output=words)\n\
        say(gone=True)\n";
    run_a_cell(core, dir, RUNNER);
}

/// Runs the notebook's cell by `code`, which stands in for the kernel's runner.
#[cfg(unix)]
fn run_a_cell(core: &mut Core, dir: &std::path::Path, code: &str) {
    let runner = dir.join("runner.py");
    std::fs::write(&runner, code).unwrap();
    let command = ["python3", "-I", runner.to_str().unwrap()].map(String::from);
    core.app_mut().run_cells_for_test(command.to_vec());
    assert_eq!(core.app().kernels_busy().len(), 1, "SET-UP: nothing runs");
}

/// A window's Stop and Quit that waited passes the one check again as it goes on: a cell run
/// meanwhile left a result its Don't Save was never about, so it's asked about, with nothing
/// stopped and all of it kept. That answered, the quit goes through (#347's gate, joined with
/// #322).
#[cfg(unix)]
#[test]
fn a_quit_that_waited_asks_about_a_result_that_came_meanwhile() {
    const RUNNER: &str = "import json, sys\n\
        def say(**said): print(json.dumps(said), flush=True)\n\
        say(ready=True)\n\
        job = json.loads(sys.stdin.readline())\n\
        words = {'output_type': 'stream', 'name': 'stdout', 'text': 'came meanwhile'}\n\
        say(id=job['id'], output=words)\n\
        say(id=job['id'], done=True, count=1)\n\
        for line in sys.stdin: pass\n\
        say(gone=True)\n";
    let (dir, mut core, _) = core_with_a_silent_lead();
    let root = dunce::canonicalize(dir.path()).unwrap();
    let recorded = || {
        let folder = crate::hold::folder_of(&root);
        std::fs::read_to_string(folder.join("state.json")).unwrap()
    };
    core.app_mut().showing_answer = Some((0, 0));
    let mut window = attach(&mut core, (100, 30));
    open_a_notebook(&mut core, dir.path());
    let typed = cellix_wire::Input::Text("mine".into());
    window.send(&ClientMsg::Input(typed)).unwrap();
    let now = Instant::now();
    core.step(now);
    let view = core.clients[0].view;
    core.app_mut().with_view(view, |app| {
        let shown = app.stop_shown().1;
        assert!(app.quit_choosing(false, Some(&shown)));
        app.answer_for_test("Don't Save");
    });
    assert!(!core.step(now).ended);
    assert!(
        core.app().ledger.may_begin().is_err(),
        "SET-UP: it didn't wait"
    );
    run_a_cell(&mut core, dir.path(), RUNNER);
    steps_until(&mut core, now, |core| core.app().kernels_busy().is_empty());

    let later = now + Duration::from_secs(3);
    assert!(!core.step(later).ended, "it went past a result nobody saw");
    assert!(core.app().question_for_test().is_some(), "it never asked");
    assert!(core.app().ledger.may_begin().is_ok(), "it was left shut");
    core.step(later + TICK);
    let record = recorded();
    assert!(record.contains("mine"), "{record}");
    assert!(record.contains("came meanwhile"), "{record}");

    (core.app_mut()).with_view(view, |app| app.answer_for_test("Don't Save"));
    assert!(!core.step(later + TICK * 2).ended, "SET-UP: it didn't wait");
    assert!(core.step(later + Duration::from_secs(9)).ended);
    assert!(!recorded().contains("mine"), "Don't Save kept it");
}

/// A window's Stop and Quit that waited gives way to a question that came up meanwhile: a
/// notebook's tab closed with its cell running, whose kernel ends only after the quit's deadline,
/// closes all the same. The quit is over, its window is told, and launches may begin again
/// (codex-review on #347's gate).
#[cfg(unix)]
#[test]
fn a_quit_that_waited_gives_way_to_a_close_that_waits_for_its_kernel() {
    const RUNNER: &str = "import json, os, sys, time\n\
        def say(**said): print(json.dumps(said), flush=True)\n\
        say(ready=True)\n\
        for line in sys.stdin: pass\n\
        while not os.path.exists(sys.argv[0] + '.go'): time.sleep(0.01)\n\
        say(gone=True)\n";
    let (dir, mut core, _) = core_with_a_silent_lead();
    core.app_mut().showing_answer = Some((0, 0));
    let mut window = attach(&mut core, (100, 30));
    open_a_notebook(&mut core, dir.path());
    let now = Instant::now();
    core.step(now);
    let view = core.clients[0].view;
    let shown = (core.app_mut()).with_view(view, |app| app.stop_shown().1);
    let stop = WireCommand::StopShown(shown);
    window.send(&ClientMsg::Command(stop)).unwrap();
    assert!(!core.step(now).ended);
    assert!(
        core.app().ledger.may_begin().is_err(),
        "SET-UP: it didn't wait"
    );
    assert_eq!(core.clients[0].quit, QuitResult::Pending, "SET-UP");
    run_a_cell(&mut core, dir.path(), RUNNER);
    core.app_mut().with_view(view, |app| {
        app.run(cellix_input::Command::CloseTab);
        app.answer_for_test("Stop and Close");
    });
    let question = core.app().question_for_test();
    assert!(question.is_some(), "SET-UP: the close doesn't wait");

    let later = now + Duration::from_secs(3);
    assert!(!core.step(later).ended);
    assert_eq!(core.app().question_for_test(), question, "it was taken");
    assert_eq!(core.clients[0].quit, QuitResult::Cancelled, "never told");
    assert!(core.app().ledger.may_begin().is_ok(), "it was left shut");
    std::fs::write(dir.path().join("runner.py.go"), "").unwrap();
    steps_until(&mut core, later, |core| !core.app().cells_run());
    assert!(core.app().question_for_test().is_none(), "it still waits");
    assert_eq!(core.app().files_for_test(), 0, "the tab stays");
    assert!(!core.step(later + Duration::from_secs(60)).ended);
}

/// Whether a quit waits, and whether it gives way to a question that's up, go by one look at what
/// was started: one that turns out never to have run just after that look leaves the quit
/// waiting, and the next look has it give way. Only the window that asked is told (codex-review
/// on #347's gate).
#[cfg(unix)]
#[test]
fn a_launch_that_never_ran_takes_no_quit_past_a_question() {
    let (_dir, mut core) = core();
    core.app_mut().showing_answer = Some((0, 0));
    let mut window = attach(&mut core, (100, 30));
    let launch = core.app().ledger.begin("late").unwrap();
    let view = core.clients[0].view;
    let shown = (core.app_mut()).with_view(view, |app| app.stop_shown().1);
    let stop = WireCommand::StopShown(shown);
    window.send(&ClientMsg::Command(stop)).unwrap();
    let now = Instant::now();
    assert!(!core.step(now).ended);
    assert!(
        core.app().ledger.may_begin().is_err(),
        "SET-UP: it didn't wait"
    );
    let open = WireCommand::OpenFile("notes.txt".into());
    window.send(&ClientMsg::Command(open)).unwrap();
    let typed = cellix_wire::Input::Text("a".into());
    window.send(&ClientMsg::Input(typed)).unwrap();
    core.step(now);
    (core.app_mut()).with_view(view, |app| app.run(cellix_input::Command::CloseTab));
    let question = core.app().question_for_test();
    assert!(question.is_some(), "SET-UP: closing it asked nothing");
    let _other = attach(&mut core, (80, 24));
    core.clients[1].quit = QuitResult::Pending;

    crate::ledger::AFTER_LOOK.with(|then| {
        *then.borrow_mut() = Some(Box::new(move || drop(launch)));
    });
    core.settle_quit(now);
    let waits = core.quitting.as_ref().is_some_and(|quit| quit.held);
    assert!(waits, "it went on by a second look");
    assert!(core.app().ledger.may_begin().is_err(), "it opened the gate");
    assert_eq!(core.clients[0].quit, QuitResult::Pending);

    core.settle_quit(now);
    assert!(core.quitting.is_none() && !core.app().quit);
    assert!(core.app().ledger.may_begin().is_ok(), "it was left shut");
    let told: Vec<_> = core.clients.iter().map(|client| client.quit).collect();
    assert_eq!(told, [QuitResult::Cancelled, QuitResult::Pending]);
    assert_eq!(core.app().question_for_test(), question, "it was taken");
}

/// A notebook's cells end only once a server's stop is decided: refused at the last look, as who
/// asked had gone, they run on (#347's gate, joined with #322).
#[cfg(unix)]
#[test]
fn a_stop_refused_at_its_last_look_ends_no_cell() {
    use cellix_wire::Conn as _;
    for refused in [true, false] {
        let (dir, mut core, _) = core_with_a_silent_lead();
        open_a_notebook(&mut core, dir.path());
        run_its_cell(&mut core, dir.path());
        let now = Instant::now();
        let (mut asker, end, woken) = attach_by_a_socket(&mut core, now);
        asker
            .send(&ClientMsg::Shutdown {
                keep_sessions: false,
                end_unheld: false,
                expect: Some(listed_now(&core)),
            })
            .unwrap();
        steps_until(&mut core, now, |core| !core.stopping.is_empty());
        let went = refused.then(|| goes_as_its_decided(end, woken));
        let ended = core.step(now + Duration::from_secs(3)).ended;
        assert_eq!(ended, !refused);
        assert_eq!(core.app().kernels_busy().len(), usize::from(refused));
        if let Some(went) = went {
            assert!(went.load(Ordering::SeqCst), "SET-UP: it was never decided");
        }
        core.app_mut().end_kernels();
    }
}

/// A server's stop that's decided, and then can't write what it leaves, is undone: no agent is
/// told to stop or noted as one that may run on, launches may begin again, and it says what was
/// stopped by then, no more. What a cell printed as it was stopped is there still: once it can
/// be written, the next stop keeps it and goes through (#347's gate, joined with #322).
#[cfg(unix)]
#[test]
fn a_stop_that_cant_write_what_it_leaves_is_undone() {
    const LAST: &str = "its last words";
    for with_a_cell in [true, false] {
        let (dir, mut core, _) = core_with_a_silent_lead();
        let root = dunce::canonicalize(dir.path()).unwrap();
        let argv = ["sh", "-c", "sleep 30"].map(String::from);
        core.app_mut().start_session("first", &argv, &[], &root);
        let folder = crate::hold::folder_of(&root);
        let recorded = || std::fs::read_to_string(folder.join("state.json")).unwrap();
        let noted = folder.join("ran-on");
        let mut now = Instant::now();
        let mut asker = attach(&mut core, (80, 24));
        if with_a_cell {
            open_a_notebook(&mut core, dir.path());
            asker
                .send(&ClientMsg::Input(cellix_wire::Input::Text("mine".into())))
                .unwrap();
            core.step(now);
            assert!(core.app().desktop_work().2, "SET-UP: nothing was typed");
            run_its_cell(&mut core, dir.path());
        }
        let listed = listed_now(&core);
        ask_to_stop(&mut asker, listed);
        assert!(!core.step(now).ended, "SET-UP: it didn't wait");
        // The edits are on disk by then: what can't be written is what follows.
        crate::ledger::BEFORE_COMMIT.with(|then| {
            *then.borrow_mut() = Some(Box::new(|| {
                crate::durable::FAIL_WRITES.with(|fail| fail.set(1000));
            }));
        });
        now += Duration::from_secs(3);
        let ended = core.step(now).ended;
        let failed = crate::durable::FAIL_WRITES.with(|fail| fail.replace(0));
        assert!((1..1000).contains(&failed), "SET-UP: no write failed");
        assert!(!ended, "it ended with that unwritten");
        assert!(!noted.exists(), "noted for the next open, though it stays");
        let (changed, why) = not_stopped(&mut asker).expect("it was never told");
        let said = if with_a_cell {
            "its notebooks' cells were stopped, but their results couldn't be kept on disk"
        } else {
            "its unsaved edits couldn't be kept on disk"
        };
        assert!(!changed && why.starts_with(said), "{why}");
        assert!(core.app().ledger.may_begin().is_ok(), "it was left shut");
        let runs = running_after_a_while(&mut core);
        assert!(runs.contains(&"first".to_string()), "{runs:?}");
        assert!(core.app().kernels_busy().is_empty(), "its cell was stopped");
        drop(asker);

        now += TICK;
        core.step(now);
        let mut asker = attach(&mut core, (80, 24));
        let listed = listed_now(&core);
        ask_to_stop(&mut asker, listed);
        assert!(!core.step(now).ended, "SET-UP: it didn't wait");
        assert!(core.step(now + Duration::from_secs(3)).ended);
        let record = recorded();
        assert_eq!(record.contains(LAST), with_a_cell, "{record}");
        assert_eq!(record.contains("mine"), with_a_cell, "{record}");
        let noted = std::fs::read_to_string(&noted).unwrap();
        assert!(noted.contains("lead may still be running"), "{noted}");
        assert!(!noted.contains("couldn't be kept"), "{noted}");
        let kept = "kept with its unsaved edits";
        assert_eq!(noted.contains(kept), with_a_cell, "{noted}");
    }
}

/// A stop whose asker went while it waited ends nothing, and lets launches begin again.
#[cfg(unix)]
#[test]
fn a_waiting_stop_goes_with_its_asker() {
    let (_dir, mut core, _) = core_with_a_silent_lead();
    let now = Instant::now();
    let mut asker = attach(&mut core, (80, 24));
    let listed = listed_now(&core);
    ask_to_stop(&mut asker, listed);
    assert!(!core.step(now).ended);
    assert!(
        core.app().ledger.may_begin().is_err(),
        "SET-UP: it didn't wait"
    );
    drop(asker);
    assert!(!core.step(now).ended);
    assert!(!core.step(now + Duration::from_secs(60)).ended);
    assert!(core.app().ledger.may_begin().is_ok(), "it was left shut");
}

/// A stop of whatever runs names nothing to anybody, so it never covers an agent that has no tab
/// yet: refused each time, saying who and what to do.
#[cfg(unix)]
#[test]
fn a_stop_of_whatever_runs_never_covers_what_has_no_tab() {
    let (dir, mut core, _) = core_with_a_silent_lead();
    let root = dunce::canonicalize(dir.path()).unwrap();
    let mut now = Instant::now();
    for _ in 0..2 {
        let (key, _) = crate::server::mint_whatever(&root, &core.runtime).unwrap();
        let mut asker = attach(&mut core, (80, 24));
        ask_to_stop(&mut asker, format!("{}{key}", cellix_wire::STOP_WHATEVER));
        assert!(!core.step(now).ended);
        now += Duration::from_secs(60);
        assert!(!core.step(now).ended, "it ended what nobody was told of");
        let (_, why) = not_stopped(&mut asker).expect("it's told");
        assert!(
            why.contains("lead") && why.contains("list the server again"),
            "{why}"
        );
    }
}

/// A window's Stop and Quit waits in the same way, and is Pending all along: `App.quit`, which
/// has every window's input dropped, isn't set meanwhile. Then it stops, or is let go.
#[cfg(unix)]
#[test]
fn a_windows_stop_waits_with_the_windows_still_taking_input() {
    for changes in [false, true] {
        let (_dir, mut core, _) = core_with_a_silent_lead();
        core.app_mut().showing_answer = Some((0, 0));
        let mut desk = attach_desktop(&mut core);
        let mut held = Held::default();
        let mut now = Instant::now() + TICK;
        core.step(now);
        held.take(&mut desk, true);
        let (token, _) = stop_shown(&held).expect("Desktop is told what Stop ends");
        desk.send(&ClientMsg::Command(WireCommand::StopShown(token)))
            .unwrap();
        for _ in 0..2 {
            assert!(!core.step(now).ended, "it didn't wait");
            assert_eq!(core.clients[0].quit, QuitResult::Pending);
            assert!(!core.app().quit, "every window's input is dropped");
            assert!(core.app().ledger.begin("late").is_err());
        }
        if changes {
            core.app_mut().showing_answer = Some((0, 1));
        }
        now += Duration::from_secs(60);
        assert_eq!(core.step(now).ended, !changes);
        if changes {
            assert_eq!(core.clients[0].quit, QuitResult::Cancelled);
            assert!(core.app().ledger.may_begin().is_ok(), "it was left shut");
        }
    }
}

/// Whether a summary Desktop was sent says its quit was cancelled, giving a reason that says
/// `why`.
fn cancelled_saying(held: &Held, why: &str) -> bool {
    held.said.iter().any(|m| {
        matches!(m, ServerMsg::Summary(s) if s.quit.result == QuitResult::Cancelled
            && s.quit.refused.as_deref().is_some_and(|said| said.contains(why)))
    })
}

/// The last look before a Stop stops is at all it agreed to: a window that came to show the
/// workspace while it was being written leaves what runs running, and Desktop is told why
/// (Codex on #107's Stop fix, 3).
#[cfg(unix)]
#[test]
fn a_stop_never_ends_work_a_window_came_to_show_while_it_was_written() {
    let (dir, mut core) = core();
    let root = dunce::canonicalize(dir.path()).unwrap();
    let argv = ["sh", "-c", "sleep 30"].map(String::from);
    core.app_mut().start_session("first", &argv, &[], &root);
    core.app_mut().showing_answer = Some((0, 0));
    let mut desk = attach_desktop(&mut core);
    let mut held = Held::default();
    let mut now = Instant::now();
    now += TICK;
    core.step(now);
    held.take(&mut desk, true);
    let (token, _) = stop_shown(&held).expect("Desktop is told what Stop ends");
    let view = core.clients[0].view;
    assert!(
        core.app_mut()
            .with_view(view, |app| app.request_desktop_quit(false, Some(&token)))
    );
    core.app_mut().showing_answer = Some((0, 1));
    now += TICK;
    assert!(!core.step(now).ended, "a window came: nothing ends");
    held.take(&mut desk, true);
    assert!(
        cancelled_saying(&held, "changed since"),
        "Desktop is told why"
    );
    assert_eq!(running_after_a_while(&mut core), ["first"]);
    core.app_mut().stop_sessions();
}

/// A Stop from Desktop that another window came to show the workspace before is never taken
/// for a close here: nothing is stopped, and Desktop is told it runs on there (Codex on
/// #107's Stop fix, 4). Each Stop is answered, though its answer is the one before's (5).
#[cfg(unix)]
#[test]
fn a_stop_another_window_came_before_is_told_it_runs_on() {
    let (dir, mut core) = core();
    let root = dunce::canonicalize(dir.path()).unwrap();
    let argv = ["sh", "-c", "sleep 30"].map(String::from);
    core.app_mut().start_session("first", &argv, &[], &root);
    let mut desk = attach_desktop(&mut core);
    let mut held = Held::default();
    let mut now = Instant::now();
    now += TICK;
    core.step(now);
    held.take(&mut desk, true);
    let (token, _) = stop_shown(&held).expect("Desktop is told what Stop ends");
    let mut other = attach(&mut core, (80, 24));
    let mut theirs = Held::default();
    for _ in 0..2 {
        desk.send(&ClientMsg::Command(WireCommand::StopShown(token.clone())))
            .unwrap();
        now += TICK;
        assert!(!core.step(now).ended);
        held.said.clear();
        held.take(&mut desk, true);
        theirs.take(&mut other, true);
        assert!(
            cancelled_saying(&held, "Another window shows this workspace"),
            "{:?}",
            held.said
        );
    }
    assert_eq!(running_after_a_while(&mut core), ["first"]);
    core.app_mut().stop_sessions();
}

/// A window that answers from its list, as the terminal's layer does from 0.40 (#172).
fn attach_answering(core: &mut Core, size: (u16, u16)) -> ClientConn {
    let (server, mut client) = Pipe::pair();
    let ClientMsg::Hello(mut said) = hello(cellix_wire::MAJOR, None, size) else {
        unreachable!()
    };
    said.caps.list_answers = true;
    said.client = ClientKind::Terminal;
    client.send(&ClientMsg::Hello(said)).unwrap();
    core.connect(server).unwrap();
    client
}

fn answer(press: u64) -> ClientMsg {
    ClientMsg::Command(WireCommand::AnswerShown {
        press,
        key: "start:helper#9".into(),
        occurrence: 1,
        allow: true,
        shown: 0,
        ms: 1000,
        whole: true,
    })
}

fn outcomes(held: &Held) -> Vec<(u64, cellix_wire::ListOutcome)> {
    (held.said.iter())
        .filter_map(|said| match said {
            ServerMsg::ListAnswered { press, outcome } => Some((*press, *outcome)),
            _ => None,
        })
        .collect()
}

/// A row's answer is taken only from a window that keeps its buttons' time itself, and what
/// came of it goes to that window alone, by its own number for the press (#172; codex-106).
#[test]
fn a_rows_answer_comes_back_to_the_window_that_pressed() {
    // The on state, which 0.40 ships off (`ROW_ALLOWS`).
    let _on = crate::app::RowAllows::set(true);
    use cellix_wire::ListOutcome;
    let (_dir, mut core) = core();
    let mut plain = attach(&mut core, (100, 24));
    let mut answering = attach_answering(&mut core, (100, 24));
    let now = Instant::now();
    core.step(now);
    let (mut held_plain, mut held_answering) = (Held::default(), Held::default());
    held_plain.take(&mut plain, true);
    held_answering.take(&mut answering, true);
    plain.send(&answer(1)).unwrap();
    answering.send(&answer(2)).unwrap();
    core.step(now + FRAME_GAP);
    held_plain.take(&mut plain, true);
    held_answering.take(&mut answering, true);
    assert_eq!(outcomes(&held_plain), [(1, ListOutcome::Refused)]);
    // Nothing waits under that key: it isn't the request the row showed.
    assert_eq!(outcomes(&held_answering), [(2, ListOutcome::Changed)]);
}

/// A window that says it answers from its list is taken at its word only as a terminal of a
/// minor that has it: another kind, or an older minor, gets the words of no request and is
/// refused, as is an answer naming no occurrence (codex-106 on 6aaa16f3, 8).
#[test]
fn a_row_answers_only_from_a_terminal_of_the_minor_that_has_it() {
    use cellix_wire::ListOutcome;
    let (_dir, mut core) = core();
    let mut said = |kind: ClientKind, minor: u16| {
        let (server, client) = Pipe::pair();
        let ClientMsg::Hello(mut hello) = hello(cellix_wire::MAJOR, None, (100, 24)) else {
            unreachable!()
        };
        hello.caps.list_answers = true;
        hello.client = kind;
        hello.minor = minor;
        let mut client = client;
        client.send(&ClientMsg::Hello(hello)).unwrap();
        core.connect(server).unwrap();
        client
    };
    let mut unknown = said(ClientKind::Unknown, cellix_wire::MINOR);
    let mut older = said(ClientKind::Terminal, cellix_wire::LIST_ANSWERS_SINCE - 1);
    let mut terminal = attach_answering(&mut core, (100, 24));
    let now = Instant::now();
    core.step(now);
    let mut held = [Held::default(), Held::default(), Held::default()];
    for (held, conn) in held
        .iter_mut()
        .zip([&mut unknown, &mut older, &mut terminal])
    {
        held.take(conn, true);
    }
    unknown.send(&answer(1)).unwrap();
    older.send(&answer(2)).unwrap();
    let mut none = answer(3);
    if let ClientMsg::Command(WireCommand::AnswerShown { occurrence, .. }) = &mut none {
        *occurrence = 0;
    }
    terminal.send(&none).unwrap();
    core.step(now + FRAME_GAP);
    for (held, conn) in held
        .iter_mut()
        .zip([&mut unknown, &mut older, &mut terminal])
    {
        held.take(conn, true);
    }
    assert_eq!(outcomes(&held[0]), [(1, ListOutcome::Refused)]);
    assert_eq!(outcomes(&held[1]), [(2, ListOutcome::Refused)]);
    assert_eq!(outcomes(&held[2]), [(3, ListOutcome::Refused)]);
}

/// A card asking in Desktop's pane at the foot, as Desktop has it through a server: a window
/// that acknowledges each frame it's sent, at Desktop's cell and type row, its pane about ten
/// rows under a file, the folder's row wrapped.
struct DesktopCard {
    _dir: tempfile::TempDir,
    root: std::path::PathBuf,
    core: Core,
    client: ClientConn,
    held: Held,
    index: usize,
    trace: Vec<String>,
}

impl DesktopCard {
    fn asked(rows: u16) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let root = dunce::canonicalize(dir.path())
            .unwrap()
            .join("northwind-orchards/checkouts/winter-release-2026/one/api");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("notes.txt"), "one\n").unwrap();
        let plan = r#"{"call": {"kind": "execute", "title": "Deploy the harvest API",
            "rawInput": {"command": "make deploy"}, "locations": []}}"#;
        std::fs::write(root.join("fake_acp_plan.json"), plan).unwrap();
        let mut app = App::new(root.clone(), (83, rows));
        app.restore_state();
        let mut core = Core::new(app, None);
        // A file no language server is offered for: with none for Python on the machine (the
        // Linux container), the corner card offering Python support stood over this card, and
        // Allow rightly stayed dark under it (0.40's Linux run, claude-1).
        core.app_mut().open(&root.join("notes.txt")).unwrap();
        let fake = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/fake_acp.py");
        core.app_mut()
            .start_acp("Fake ACP", &format!("python3 -I {fake}"));
        let index = core.app_mut().tabs_for_test() - 1;
        let deadline = Instant::now() + Duration::from_secs(30);
        let mut prompted = false;
        while !core.app().acp_ask_for_test(index).1 {
            assert!(Instant::now() < deadline, "the ask never came");
            if !prompted {
                prompted = core
                    .app_mut()
                    .acp_prompt_for_test(index, "please edit and deploy");
            }
            core.app_mut().poll();
            std::thread::sleep(Duration::from_millis(20));
        }
        // Desktop's window: its cell, type row and tier.
        let (server, mut client) = Pipe::pair();
        let ClientMsg::Hello(mut said) = hello(cellix_wire::MAJOR, None, (83, rows)) else {
            unreachable!()
        };
        said.client = ClientKind::Desktop;
        said.display.tier = cellix_wire::Tier::Desktop;
        said.display.cell = Some((17, 50));
        said.display.rows_tall = 50.0 / 36.0;
        said.display.scale = 1.0;
        said.display.interface_size = 100;
        client.send(&ClientMsg::Hello(said)).unwrap();
        core.connect(server).unwrap();
        let mut card = Self {
            _dir: dir,
            root,
            core,
            client,
            held: Held::default(),
            index,
            trace: Vec::new(),
        };
        card.until("the command", |text| text.contains("make deploy"));
        card
    }

    /// The window's screen now, frames taken and acknowledged as they come.
    fn screen(&mut self) -> String {
        self.core.step(Instant::now());
        self.held.take(&mut self.client, true);
        self.core.app_mut().poll();
        let text = text_of(self.held.mirror.grid());
        let said = (text.lines()).find_map(|row| {
            row.find("Read ")
                .map(|at| row[at..].split("  ").next().unwrap().to_string())
        });
        let now = format!("{said:?}");
        if self.trace.last().is_none_or(|t| !t.ends_with(&now)) {
            self.trace.push(now);
        }
        text
    }

    fn until(&mut self, what: &str, done: impl Fn(&str) -> bool) -> String {
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            let text = self.screen();
            if done(&text) {
                return text;
            }
            assert!(
                Instant::now() < deadline,
                "never {what}: {:#?}\n{text}",
                self.trace
            );
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// Lets the screen stand `time`, as it's shown.
    fn stand(&mut self, time: Duration) {
        let until = Instant::now() + time;
        while Instant::now() < until {
            self.screen();
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// Reads it through by Page Down, a page once each has had time to be read, until no
    /// row is left unread.
    fn read_through(&mut self) {
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            self.stand(Duration::from_millis(900));
            let text = self.screen();
            if !text.contains(" to allow") {
                // Lit: it stands its time again before a press.
                self.stand(Duration::from_millis(600));
                return;
            }
            assert!(
                Instant::now() < deadline,
                "never lit: {:#?}\n{text}",
                self.trace
            );
            let key = cellix_wire::Input::Key {
                key: cellix_wire::Key::PageDown,
                mods: cellix_wire::Mods::default(),
                repeat: false,
            };
            self.client.send(&ClientMsg::Input(key)).unwrap();
        }
    }

    /// Presses `label` on the card's buttons' row, as the window shows it.
    fn press(&mut self, label: &str) {
        let grid = self.held.mirror.grid();
        let y = (0..grid.height())
            .find(|&y| {
                grid.row_text(y).contains("Deny") && grid.row_text(y).contains("Always Allow")
            })
            .expect("the buttons' row");
        let row = grid.row_text(y);
        let at = match label {
            "Allow" => row.rfind("Allow"),
            _ => row.find(label),
        }
        .expect("the button");
        let x = row[..at].chars().count() as u16 + 1;
        for kind in [cellix_wire::MouseKind::Left, cellix_wire::MouseKind::Up] {
            self.client
                .send(&ClientMsg::Input(cellix_wire::Input::Mouse {
                    steps: 1,
                    kind,
                    x: f32::from(x) + 0.5,
                    y: f32::from(y) + 0.5,
                    mods: cellix_wire::Mods::default(),
                }))
                .unwrap();
        }
    }

    fn asks(&self) -> bool {
        self.core.app().acp_ask_for_test(self.index).1
    }

    fn notes(&self) -> String {
        std::fs::read_to_string(self.root.join("notes.txt")).unwrap_or_default()
    }

    fn answered(&mut self) {
        let deadline = Instant::now() + Duration::from_secs(20);
        while self.asks() {
            let text = self.screen();
            assert!(
                Instant::now() < deadline,
                "the press answered nothing: {:#?}\n{text}",
                self.trace
            );
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

/// In Desktop's pane at the foot, through a server, at three heights: the card is read through
/// by Page Down, Allow lights, and a press on it allows the command. Desktop's window set its
/// own fill over the pane after the card took its cells, so the card never stood whole there:
/// not a row was read, and no Allow answered (the conversation-ask-api scene, claude-1).
#[test]
#[cfg(unix)]
fn a_card_read_through_a_server_in_a_small_foot_pane_lights_allow() {
    for rows in [20u16, 22, 24] {
        let mut card = DesktopCard::asked(rows);
        card.read_through();
        card.press("Allow");
        card.answered();
        card.until("the edit", |_| true);
        let deadline = Instant::now() + Duration::from_secs(20);
        while !card.notes().contains("edited by the fake agent") {
            assert!(Instant::now() < deadline, "{rows} rows: not allowed");
            card.screen();
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

/// The same card's Always Allow allows, and its Deny denies, through a server in Desktop's pane.
#[test]
#[cfg(unix)]
fn a_cards_always_allow_and_deny_answer_through_a_server_in_desktops_pane() {
    let mut card = DesktopCard::asked(22);
    card.read_through();
    card.press("Always Allow");
    card.answered();
    let deadline = Instant::now() + Duration::from_secs(20);
    while !card.notes().contains("edited by the fake agent") {
        assert!(Instant::now() < deadline, "not allowed always");
        card.screen();
        std::thread::sleep(Duration::from_millis(20));
    }
    let mut card = DesktopCard::asked(22);
    card.stand(Duration::from_millis(600));
    card.press("Deny");
    card.answered();
    card.until("the denial", |text| text.contains("Not allowed"));
    assert_eq!(card.notes(), "one\n");
}

/// Allow pressed before the card's last row was read does nothing, through a server in
/// Desktop's pane; read through, the next press allows.
#[test]
#[cfg(unix)]
fn an_allow_before_the_last_row_is_read_does_nothing_through_a_server() {
    let mut card = DesktopCard::asked(20);
    card.stand(Duration::from_millis(1200));
    assert!(card.screen().contains(" to allow"), "{}", card.screen());
    card.press("Allow");
    card.stand(Duration::from_millis(1000));
    assert!(card.asks(), "an Allow before the reading answered");
    assert_eq!(card.notes(), "one\n");
    card.read_through();
    card.press("Allow");
    card.answered();
}

/// Two windows that answer from their lists press Deny on one agent's real request: one
/// answers it, and the other's press, come after, answers nothing (codex-106 on 6aaa16f3, 8).
#[test]
#[cfg(unix)]
fn two_windows_pressing_one_request_answer_it_once() {
    use cellix_wire::ListOutcome;
    let (dir, mut core) = core();
    let plan = r#"{"call": {"kind": "execute", "title": "Run the cleanup",
        "rawInput": {"command": "make clean"}, "locations": []}}"#;
    std::fs::write(dir.path().join("fake_acp_plan.json"), plan).unwrap();
    let fake = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/fake_acp.py");
    core.app_mut()
        .start_acp("Fake ACP", &format!("python3 -I {fake}"));
    let index = core.app_mut().tabs_for_test() - 1;
    let deadline = Instant::now() + Duration::from_secs(30);
    let mut prompted = false;
    while !core.app().acp_ask_for_test(index).1 {
        assert!(Instant::now() < deadline, "the ask never came");
        if !prompted {
            prompted = core
                .app_mut()
                .acp_prompt_for_test(index, "please edit the notes");
        }
        core.app_mut().poll();
        std::thread::sleep(Duration::from_millis(20));
    }
    let mut first = attach_answering(&mut core, (100, 24));
    let mut second = attach_answering(&mut core, (100, 24));
    let now = Instant::now();
    core.step(now);
    let (key, _) = core.app().acp_ask_for_test(index);
    let item = (core.app().summary_at(now).inbox.into_iter())
        .find(|item| item.key.starts_with(&key))
        .expect("its row");
    let deny = |press| {
        ClientMsg::Command(WireCommand::AnswerShown {
            press,
            key: core.app().listed_key(&key),
            occurrence: item.occurrence,
            allow: false,
            shown: item.shown(),
            ms: 1000,
            whole: true,
        })
    };
    let (one, two) = (deny(1), deny(2));
    let (mut held_first, mut held_second) = (Held::default(), Held::default());
    held_first.take(&mut first, true);
    held_second.take(&mut second, true);
    first.send(&one).unwrap();
    second.send(&two).unwrap();
    core.step(now + FRAME_GAP);
    held_first.take(&mut first, true);
    held_second.take(&mut second, true);
    let said: Vec<ListOutcome> = (outcomes(&held_first).into_iter())
        .chain(outcomes(&held_second))
        .map(|(_, outcome)| outcome)
        .collect();
    assert_eq!(said.len(), 2, "{said:?}");
    assert_eq!(
        said.iter().filter(|o| **o == ListOutcome::Answered).count(),
        1,
        "{said:?}"
    );
}

/// A request's words and offers go only to a window that answers from its list (#172).
#[test]
fn a_requests_words_go_only_to_a_window_that_answers_from_its_list() {
    let item = cellix_wire::InboxItem {
        kind: cellix_wire::InboxKind::Permission,
        key: "ask:a".into(),
        title: "Codex wants to run make".into(),
        detail: String::new(),
        ago_ms: 0,
        target: cellix_wire::InboxTarget::Session("Codex".into()),
        answerable: false,
        folder: String::new(),
        place: "api".into(),
        here: true,
        occurrence: 3,
        words: vec!["Codex wants to run make".into()],
        allow_once: true,
        reject_once: true,
    };
    let mut summary = Summary {
        inbox: vec![item.clone()],
        ..Summary::default()
    };
    for_answers(&mut summary, true);
    assert_eq!(summary.inbox[0], item);
    for_answers(&mut summary, false);
    let kept = &summary.inbox[0];
    assert!(kept.words.is_empty() && !kept.allow_once && !kept.reject_once);
    assert_eq!(kept.occurrence, 3, "Go to Tab and × still name it");
}

/// A window from before 1.47 says Stop ends all it's given, and reads nothing of what it may not
/// reach: that's said with the name (codex-review on #347's gate).
#[test]
fn an_older_window_is_told_by_name_what_a_stop_may_not_reach() {
    let left = |name: &str, starting| cellix_wire::MayRunOn {
        name: name.into(),
        starting,
    };
    let summary = Summary {
        quit: cellix_wire::QuitState {
            ends: ["lead", "tests", "lead"].map(String::from).to_vec(),
            may_run_on: vec![left("lead", false), left("tests", true)],
            stop: Some("t".into()),
            ..Default::default()
        },
        ..Summary::default()
    };
    let read = |minor: u16| {
        let mut read = summary.clone();
        for_peer(&mut read, minor);
        read
    };
    assert_eq!(read(cellix_wire::MAY_RUN_ON_SINCE), summary);
    let older = read(cellix_wire::MAY_RUN_ON_SINCE - 1).quit;
    assert_eq!(
        older.ends,
        [
            "lead",
            "tests (still starting, may run on)",
            "lead (not answering, may run on)"
        ]
    );
    assert!(older.may_run_on.is_empty(), "sent what it can't read");
    assert_eq!(older.stop, summary.quit.stop, "its Stop is refused");
}

/// The line over an ended lead's helpers goes to no window that would list it as an agent:
/// one from before 1.46 gets those helpers on their own (#250).
#[test]
fn an_older_window_gets_an_ended_leads_helpers_without_their_line() {
    let row = |session: &str, parent: Option<&str>, heading| cellix_wire::AgentRow {
        icon: cellix_render::Icon::AgentCodex,
        name: session.into(),
        urgency: cellix_wire::Urgency::Idle,
        ago_ms: None,
        detail: String::new(),
        session: session.into(),
        parent: parent.map(str::to_string),
        hangs: None,
        leads: None,
        folded: None,
        heading,
    };
    let summary = Summary {
        agents: vec![
            row("ended:claude-2:", None, true),
            row("gate", Some("ended:claude-2:"), false),
            row("lead", None, false),
            row("ports", Some("lead"), false),
        ],
        ..Summary::default()
    };
    let read = |minor: u16| {
        let mut read = summary.clone();
        for_peer(&mut read, minor);
        read.agents
    };
    assert_eq!(read(cellix_wire::LEADS_SINCE), summary.agents);
    let older: Vec<_> = (read(cellix_wire::LEADS_SINCE - 1).into_iter())
        .map(|row| (row.session, row.parent))
        .collect();
    let expected = [("gate", None), ("lead", None), ("ports", Some("lead"))];
    assert_eq!(
        older,
        expected.map(|(id, over)| (id.to_string(), over.map(str::to_string)))
    );
}

/// A client of `core` at `size` that says when it's covered (1.44), attached: covered until
/// it says it isn't.
fn attach_covering(core: &mut Core, size: (u16, u16)) -> ClientConn {
    let (server, mut client) = Pipe::pair();
    let ClientMsg::Hello(mut said) = hello(cellix_wire::MAJOR, None, size) else {
        unreachable!("a hello");
    };
    said.caps.covers = true;
    client.send(&ClientMsg::Hello(said)).unwrap();
    core.connect(server).unwrap();
    client
}

/// The view a client was welcomed into.
fn welcomed(held: &Held) -> ViewId {
    held.said
        .iter()
        .find_map(|said| match said {
            ServerMsg::Welcome(welcome) => Some(welcome.view),
            _ => None,
        })
        .expect("welcomed")
}

/// A change that looks like the one it replaced makes no frame, so its window still shows the
/// old one: an answer there is refused, a frame goes for that, though the foot says something
/// else and nothing on it differs, and once it's acknowledged the change is answered. The new
/// one could never be presented, or was saved unseen (codex-review on 8ae5df6da).
#[test]
fn a_change_refused_in_the_same_pixels_gets_a_frame_of_its_own() {
    let (dir, mut core) = core();
    let path = dir.path().join("notes.txt");
    let mut client = attach(&mut core, (150, 36));
    let mut held = Held::default();
    let mut now = Instant::now();
    settle(&mut core, &mut client, &mut held, &mut now);
    core.app_mut().neovim_says_for_test(":set number");
    let _old = core.app_mut().propose_for_test(&path, "a new line\n");
    // As an agent's call does, it has the window drawn again; where the pointer is changes
    // nothing on it.
    let point = ClientMsg::Input(cellix_wire::Input::Mouse {
        steps: 1,
        kind: cellix_wire::MouseKind::Move,
        x: 75.0,
        y: 20.5,
        mods: cellix_wire::Mods::default(),
    });
    client.send(&point).unwrap();
    settle(&mut core, &mut client, &mut held, &mut now);
    // Git is read off the loop, and what it says is in the pixels compared below.
    let reading = std::time::Instant::now();
    let mut before = 0;
    while held.frames != before {
        assert!(reading.elapsed() < Duration::from_secs(20), "never still");
        before = held.frames;
        std::thread::sleep(Duration::from_millis(300));
        client.send(&point).unwrap();
        settle(&mut core, &mut client, &mut held, &mut now);
    }
    let text = text_of(held.mirror.grid());
    assert!(
        text.contains("[Accept]") && text.contains(":set number"),
        "{text}"
    );
    let grid = held.mirror.grid();
    let (x, y) = (0..grid.height())
        .find_map(|y| {
            let row = grid.row_text(y);
            let at = row.find("[Accept]")?;
            Some((row[..at].chars().count() as u16 + 1, y))
        })
        .unwrap();
    let press = |client: &mut ClientConn| {
        for kind in [cellix_wire::MouseKind::Left, cellix_wire::MouseKind::Up] {
            client
                .send(&ClientMsg::Input(cellix_wire::Input::Mouse {
                    steps: 1,
                    kind,
                    x: f32::from(x),
                    y: f32::from(y) + 0.5,
                    mods: cellix_wire::Mods::default(),
                }))
                .unwrap();
        }
    };
    let new = core.app_mut().propose_for_test(&path, "a new line\n");
    let (frames, draws) = (held.frames, core.grid_draws);
    client.send(&point).unwrap();
    settle(&mut core, &mut client, &mut held, &mut now);
    assert!(core.grid_draws > draws, "it wasn't drawn");
    assert_eq!(held.frames, frames, "it looks the same: no frame");
    for time in 1..=3 {
        press(&mut client);
        now += FRAME_GAP * 2;
        core.step(now);
        assert!(new.try_recv().is_err(), "saved unseen");
        let frames = held.frames;
        // Taken, and not acknowledged: it isn't on the screen yet.
        held.take(&mut client, false);
        assert!(held.frames > frames, "no frame came of refusal {time}");
        assert_eq!(
            text_of(held.mirror.grid()),
            text,
            "the foot had room to say why"
        );
    }
    let seq = core.clients[0].sender.seq();
    client.send(&ClientMsg::Ack { seq }).unwrap();
    press(&mut client);
    now += FRAME_GAP * 2;
    core.step(now);
    assert_eq!(new.try_recv().unwrap(), ["FILE_SAVED", "a new line\n"]);
}

/// An answer that names a picture is read by its window's own acknowledgement and nothing else.
/// Come before any window showed pictures, it's looked for by a tick; there's none by that
/// name, so the draw is the same as the one shown, and one frame goes all the same: no frame
/// meant no acknowledgement, and the answer waited for something else to change (codex-review,
/// #287). One that comes with the window there is looked for before its first frame.
#[test]
fn an_answer_whose_picture_is_missing_is_read_by_the_acknowledgement() {
    let dir = tempfile::tempdir().unwrap();
    let root = dunce::canonicalize(dir.path()).unwrap();
    std::fs::write(root.join("notes.txt"), "one\n").unwrap();
    let thread = |id| cellix_review::threads::Thread {
        id,
        file: "notes.txt".into(),
        line: 1,
        quote: "one".into(),
        text: "Why one?".into(),
        ..Default::default()
    };
    cellix_review::threads::save(&root, &[thread(1), thread(2)]).unwrap();
    let mut core = Core::new(App::new(root, (80, 24)), None);
    let answer = |core: &mut Core, id, words: &str| {
        let (found, known) = std::sync::mpsc::channel();
        core.app_mut().serve(cellix_agent::Request::Reply {
            id,
            author: "Codex".into(),
            text: words.into(),
            found,
        });
        assert!(known.try_recv().unwrap());
    };
    // The one window there shows no pictures, nor the comments.
    let mut cells = attach(&mut core, (80, 24));
    let mut first = Held::default();
    let mut now = Instant::now();
    settle(&mut core, &mut cells, &mut first, &mut now);
    answer(&mut core, 1, "gone.png");
    // Another opens on them, and takes its frames without a word.
    let (server, mut client) = Pipe::pair();
    let ClientMsg::Hello(mut said) = hello(cellix_wire::MAJOR, None, (150, 40)) else {
        unreachable!("a hello");
    };
    said.display.cell = Some((10, 20));
    said.display.tier = cellix_wire::Tier::Direct;
    client.send(&ClientMsg::Hello(said)).unwrap();
    core.connect(server).unwrap();
    let mut held = Held::default();
    let mut step = |core: &mut Core, held: &mut Held, client: &mut ClientConn, by: Duration| {
        now += by;
        core.step(now);
        held.take(client, false);
    };
    step(&mut core, &mut held, &mut client, FRAME_GAP * 2);
    let view = welcomed(&held);
    core.app_mut()
        .with_view(view, |app| app.run(Command::ShowComments));
    client
        .send(&ClientMsg::Input(cellix_wire::Input::Mouse {
            steps: 1,
            kind: cellix_wire::MouseKind::Move,
            x: 75.0,
            y: 20.5,
            mods: cellix_wire::Mods::default(),
        }))
        .unwrap();
    let ack = |core: &Core, client: &mut ClientConn| {
        let seq = core.clients[1].sender.seq();
        client.send(&ClientMsg::Ack { seq }).unwrap();
    };
    step(&mut core, &mut held, &mut client, FRAME_GAP * 2);
    let text = text_of(held.mirror.grid());
    assert!(text.contains("gone.png"), "{text}");
    ack(&core, &mut client);
    step(&mut core, &mut held, &mut client, FRAME_GAP * 2);
    assert!(core.app_mut().inbox.has("reply:1"), "not looked for yet");
    // The tick looks, and nothing on the screen changes.
    let frames = held.frames;
    step(&mut core, &mut held, &mut client, TICK);
    assert_eq!(held.frames, frames + 1, "a frame of its own");
    assert_eq!(text_of(held.mirror.grid()), text, "the same");
    assert!(core.app_mut().inbox.has("reply:1"), "not acknowledged");
    ack(&core, &mut client);
    step(&mut core, &mut held, &mut client, FRAME_GAP * 2);
    assert!(!core.app_mut().inbox.has("reply:1"));
    // Asked for once: with nothing new, no more come.
    let frames = held.frames;
    step(&mut core, &mut held, &mut client, TICK);
    ack(&core, &mut client);
    step(&mut core, &mut held, &mut client, TICK);
    assert!(
        held.frames <= frames + 1,
        "only what the news' going changed"
    );
    // With the window there, the first frame that has the answer is enough.
    answer(&mut core, 2, "none.png");
    step(&mut core, &mut held, &mut client, TICK);
    assert!(text_of(held.mirror.grid()).contains("none.png"));
    ack(&core, &mut client);
    step(&mut core, &mut held, &mut client, FRAME_GAP * 2);
    assert!(!core.app_mut().inbox.has("reply:2"));
}

/// A question asked while its window is covered isn't seen there, however long its frames were
/// acknowledged; once the window is shown again and takes the frame after, it is (#185).
#[test]
fn a_question_asked_while_its_window_is_covered_is_seen_only_once_shown() {
    let (_dir, mut core) = core();
    let mut client = attach_covering(&mut core, (80, 24));
    let mut held = Held::default();
    let mut now = Instant::now();
    client.send(&ClientMsg::Covered(false)).unwrap();
    client
        .send(&ClientMsg::Command(WireCommand::OpenFile(
            "notes.txt".into(),
        )))
        .unwrap();
    client
        .send(&ClientMsg::Input(cellix_wire::Input::Text("abc".into())))
        .unwrap();
    settle(&mut core, &mut client, &mut held, &mut now);
    let view = welcomed(&held);
    client.send(&ClientMsg::Covered(true)).unwrap();
    client.send(&ctrl('w', false)).unwrap();
    settle(&mut core, &mut client, &mut held, &mut now);
    settle(&mut core, &mut client, &mut held, &mut now);
    assert!(core.app().asking(), "asked");
    assert!(text_of(held.mirror.grid()).contains("Save changes"));
    assert!(!core.app().question_seen_by(view), "seen while covered");
    client.send(&ClientMsg::Covered(false)).unwrap();
    settle(&mut core, &mut client, &mut held, &mut now);
    assert!(core.app().question_seen_by(view), "seen once shown");
}

/// A dialog drawn while its window is covered takes no press there, its frames acknowledged
/// all along; shown again, once the frame after is taken, Cancel as drawn cancels (#185).
#[test]
fn a_dialog_drawn_while_its_window_is_covered_takes_no_press_until_shown() {
    let (_dir, mut core) = core();
    let mut client = attach_covering(&mut core, (80, 24));
    let mut held = Held::default();
    let mut now = Instant::now();
    client.send(&ClientMsg::Covered(false)).unwrap();
    client
        .send(&ClientMsg::Command(WireCommand::OpenFile(
            "notes.txt".into(),
        )))
        .unwrap();
    client
        .send(&ClientMsg::Input(cellix_wire::Input::Text("abc".into())))
        .unwrap();
    settle(&mut core, &mut client, &mut held, &mut now);
    client.send(&ClientMsg::Covered(true)).unwrap();
    client.send(&ctrl('w', false)).unwrap();
    settle(&mut core, &mut client, &mut held, &mut now);
    settle(&mut core, &mut client, &mut held, &mut now);
    fn cancel(held: &Held) -> ClientMsg {
        let text = text_of(held.mirror.grid());
        let (y, row) = (text.lines().enumerate())
            .find(|(_, row)| row.contains("[Cancel]"))
            .unwrap_or_else(|| panic!("Cancel not shown:\n{text}"));
        let x = row[..row.find("[Cancel]").unwrap()].chars().count() as f32;
        ClientMsg::Input(cellix_wire::Input::Mouse {
            steps: 1,
            kind: cellix_wire::MouseKind::Left,
            x: x + 2.5,
            y: y as f32 + 0.5,
            mods: cellix_wire::Mods::default(),
        })
    }
    let press = cancel(&held);
    client.send(&press).unwrap();
    settle(&mut core, &mut client, &mut held, &mut now);
    assert!(core.app().asking(), "a press while covered took nothing");
    client.send(&ClientMsg::Covered(false)).unwrap();
    settle(&mut core, &mut client, &mut held, &mut now);
    let press = cancel(&held);
    client.send(&press).unwrap();
    settle(&mut core, &mut client, &mut held, &mut now);
    assert!(!core.app().asking(), "Cancel as shown cancels");
}

/// A window from before 1.27, which doesn't stamp its inputs, shown a dialog whose answer
/// loses work, which stood there; then Cellix goes behind another window, and a press on Don't
/// Save comes before any frame shows it again: it discards nothing, as what the window had of
/// the dialog went with the cover. Shown again and stood, Don't Save answers (codex-106 5).
#[test]
fn a_dialog_shown_before_its_window_went_behind_takes_no_answer_till_shown_again() {
    let (dir, mut core) = armed_core();
    let (server, mut client) = Pipe::pair();
    let ClientMsg::Hello(mut said) = hello(cellix_wire::MAJOR, None, (80, 24)) else {
        unreachable!("a hello");
    };
    said.caps.acks_shown = false;
    client.send(&ClientMsg::Hello(said)).unwrap();
    core.connect(server).unwrap();
    let mut held = Held::default();
    let mut now = Instant::now();
    client
        .send(&ClientMsg::Command(WireCommand::OpenFile(
            "notes.txt".into(),
        )))
        .unwrap();
    client
        .send(&ClientMsg::Input(cellix_wire::Input::Text("abc".into())))
        .unwrap();
    settle(&mut core, &mut client, &mut held, &mut now);
    client.send(&ctrl('w', false)).unwrap();
    settle(&mut core, &mut client, &mut held, &mut now);
    stand(&mut core);
    fn dont_save(held: &Held) -> ClientMsg {
        let text = text_of(held.mirror.grid());
        let (y, row) = (text.lines().enumerate())
            .find(|(_, row)| row.contains("[Don't Save]"))
            .unwrap_or_else(|| panic!("Don't Save not shown:\n{text}"));
        let x = row[..row.find("[Don't Save]").unwrap()].chars().count() as f32;
        ClientMsg::Input(cellix_wire::Input::Mouse {
            steps: 1,
            kind: cellix_wire::MouseKind::Left,
            x: x + 2.5,
            y: y as f32 + 0.5,
            mods: cellix_wire::Mods::default(),
        })
    }
    let press = dont_save(&held);
    client.send(&ClientMsg::Focus(false)).unwrap();
    now += FRAME_GAP * 2;
    core.step(now);
    stand(&mut core);
    client.send(&ClientMsg::Focus(true)).unwrap();
    client.send(&press).unwrap();
    now += FRAME_GAP * 2;
    core.step(now);
    let root = dunce::canonicalize(dir.path()).unwrap();
    assert!(
        core.app().asking(),
        "the press before it was shown again discarded"
    );
    assert_eq!(
        std::fs::read_to_string(root.join("notes.txt")).unwrap(),
        "one\n"
    );
    settle(&mut core, &mut client, &mut held, &mut now);
    stand(&mut core);
    let press = dont_save(&held);
    client.send(&press).unwrap();
    settle(&mut core, &mut client, &mut held, &mut now);
    assert!(
        !core.app().asking(),
        "Don't Save, shown again and stood, answers"
    );
}

/// A terminal's window says its display again, the same, as it changes with a button down: what
/// that view drags is let go of, and no other window's on the same server. A Desktop's says its
/// panes' sizes as a divider of its own is dragged, so its drags go on.
#[test]
fn an_unchanged_resize_lets_go_of_that_terminals_drags_alone() {
    let (_dir, mut core) = core();
    let size = (120, 30);
    let terminal = |core: &mut Core| {
        let (server, mut client) = Pipe::pair();
        let mut said = hello(cellix_wire::MAJOR, None, size);
        let ClientMsg::Hello(h) = &mut said else {
            unreachable!()
        };
        h.client = ClientKind::Terminal;
        client.send(&said).unwrap();
        core.connect(server).unwrap();
        client
    };
    let mut windows = [
        terminal(&mut core),
        terminal(&mut core),
        attach_desktop(&mut core),
    ];
    core.step(Instant::now());
    let views = windows.each_mut().map(|client| {
        let mut held = Held::default();
        held.take(client, true);
        let view = held.said.iter().find_map(|msg| match msg {
            ServerMsg::Welcome(welcome) => Some(welcome.view),
            _ => None,
        });
        let text = text_of(held.mirror.grid());
        let y = text.lines().position(|line| line.contains("notes.txt"));
        let input = |kind, x, y: usize| {
            ClientMsg::Input(cellix_wire::Input::Mouse {
                steps: 1,
                kind,
                x,
                y: y as f32 + 0.5,
                mods: Default::default(),
            })
        };
        let y = y.unwrap_or_else(|| panic!("no file in the Explorer:\n{text}"));
        client
            .send(&input(cellix_wire::MouseKind::Left, 8.0, y))
            .unwrap();
        client
            .send(&input(cellix_wire::MouseKind::Drag, 60.0, 15))
            .unwrap();
        view.expect("welcomed")
    });
    core.step(Instant::now());
    let drags = |core: &mut Core| {
        views.map(|view| {
            let mut drags = false;
            core.app_mut().with_view(view, |app| drags = app.drags());
            drags
        })
    };
    assert_eq!(drags(&mut core), [true; 3]);
    for (index, after) in [
        (2, [true, true, true]),
        (0, [false, true, true]),
        (1, [false, false, true]),
    ] {
        let mut said = hello(cellix_wire::MAJOR, None, size);
        let ClientMsg::Hello(h) = &mut said else {
            unreachable!()
        };
        if index == 2 {
            h.display.tier = cellix_wire::Tier::Desktop;
        }
        let display = h.display.clone();
        windows[index].send(&ClientMsg::Resize(display)).unwrap();
        core.step(Instant::now());
        assert_eq!(drags(&mut core), after, "after window {index}'s");
    }
}

#[cfg(unix)]
#[path = "../../tests/support/signal.rs"]
mod signal;

/// The word to stop isn't lost as the server ends: a real host is held so its queue stands, the
/// server goes by `release` and `end` in a process of its own, and the host hears it once it
/// reads on. Lost, the agent worked on with no server to stop it (#347).
#[cfg(unix)]
#[test]
fn the_word_to_stop_reaches_a_slow_host_as_the_server_ends() {
    let Some(mut server) = Stopping::new(1, Reads::Held) else {
        return;
    };
    // Held on for a moment as the server goes: one that waits for nothing is gone by then.
    let gone = server.ends_within(Duration::from_millis(500));
    server.go_on();
    server.ended();
    assert!(
        server.heard(),
        "the word to stop was lost as the server ended: it waited {}, and its agent runs on",
        !gone
    );
}

/// Nor is the word that a program was seen to end, as a server that keeps its sessions steps
/// down: lost, the host waited on for someone to hear of it (#347).
#[cfg(unix)]
#[test]
fn the_word_that_a_program_ended_reaches_a_slow_host_as_the_server_ends() {
    let Some(mut server) = Stopping::by(Ends::Seen, 1, Reads::Held) else {
        return;
    };
    let gone = server.ends_within(Duration::from_millis(500));
    server.go_on();
    server.ended();
    assert!(
        server.heard(),
        "the word that its program was seen to end was lost as the server ended: it waited {}, \
         and its host waits on",
        !gone
    );
    assert_eq!(server.ran_on(), "", "one that ended isn't running");
}

/// Hosts that never read don't keep the server from ending: it waits two seconds for them all
/// together, never for one after another, and says which agents run on, as the workspace opens
/// again (#347).
#[cfg(unix)]
#[test]
fn hosts_that_never_read_dont_keep_the_server_from_ending() {
    let Some(mut server) = Stopping::new(3, Reads::Held) else {
        return;
    };
    server.ended();
    let took = server.took();
    // One after another would be six.
    assert!(took < Duration::from_millis(4500), "it took {took:?}");
    let said = server.ran_on();
    for name in ["helper-0", "helper-1", "helper-2"] {
        let words = format!("{name} may still be running");
        assert!(said.contains(&words), "{words:?} isn't in {said:?}");
    }
    assert!(
        took > Duration::from_millis(1500),
        "it waited only {took:?}"
    );
    // Opened again, once they read on: each is named, and the bar says how many. On the bar
    // alone, only the first of the three showed (codex-review on #347, 4).
    server.go_on();
    for opening in [true, false] {
        let shown = server.reopened();
        for name in ["helper-0", "helper-1", "helper-2"] {
            let row = format!("row: {name} may still be running\n");
            assert_eq!(shown.contains(&row), opening, "{row:?} in {shown}");
        }
        let count = "3 sessions may still be running";
        assert_eq!(shown.contains(count), opening, "{count:?} in {shown}");
    }
}

/// An agent whose host let the server go is told nothing by a stop, and runs on: that's said as
/// the workspace opens again, without waiting for what can't come (codex-review on #347).
#[cfg(unix)]
#[test]
fn an_agent_whose_host_let_the_server_go_is_named_as_left_running() {
    let Some(mut server) = Stopping::new(1, Reads::Gone) else {
        return;
    };
    server.ended();
    let took = server.took();
    let said = server.ran_on();
    assert!(said.contains("helper-0 may still be running"), "{said:?}");
    assert!(server.agents[0].0.signal(0), "SET-UP: its agent ended");
    assert!(took < Duration::from_millis(1500), "it took {took:?}");
}

/// Ended by a signal, as at a logout, the server waits a second at most for a held host, which a
/// tab closed just before left a word for: launchd gives it five in all (#347).
#[cfg(unix)]
#[test]
fn a_signal_waits_a_second_at_most_for_a_held_host() {
    let Some(mut server) = Stopping::by(Ends::Signal, 1, Reads::Held) else {
        return;
    };
    server.ended();
    let took = server.took();
    assert!(took < Duration::from_millis(1800), "it took {took:?}");
    let said = server.ran_on();
    assert!(said.contains("helper-0 may still be running"), "{said:?}");
    assert!(took > Duration::from_millis(700), "it waited only {took:?}");
}

/// An ordinary stop is kept waiting by nothing: every agent hears it, one or several, and the
/// server doesn't sit its two seconds out (#347).
#[cfg(unix)]
#[test]
fn an_ordinary_stop_waits_for_nothing_and_reaches_every_agent() {
    for agents in [1, 5] {
        let Some(mut server) = Stopping::new(agents, Reads::On) else {
            return;
        };
        server.ended();
        let took = server.took();
        println!("the end of a server with {agents} agents took {took:?}");
        assert!(server.heard(), "of {agents} agents, not all were told");
        assert_eq!(server.ran_on(), "");
        assert!(took < Duration::from_millis(1500), "{agents}: {took:?}");
    }
}

/// Stop and Quit keeps an agent's record to resume, but offers it only once the agent ended:
/// with its host held behind a full queue, the word to stop never arrives and the agent runs on.
/// Its host settles the record at a late end, with no server there (#360).
#[cfg(unix)]
#[test]
fn a_quits_record_is_offered_to_resume_only_once_its_agent_ended() {
    let Some(mut server) = Stopping::by(Ends::Quit, 1, Reads::Held) else {
        return;
    };
    server.ended();
    let said = server.ran_on();
    assert!(said.contains("Codex may still be running"), "{said:?}");
    // Tied to its launch, whose token is in no words.
    let notes = std::fs::read(&server.beside("stopped", "json")[0]).unwrap();
    let notes: serde_json::Value = serde_json::from_slice(&notes).unwrap();
    assert!(!said.contains(notes["id"].as_str().unwrap()), "{said:?}");
    assert!(said.contains('\t'), "tied to no launch: {said:?}");
    assert_eq!(server.beside("stopped", "json").len(), 1, "not kept");
    let marks = server.beside("stopped", "unsure");
    assert_eq!(marks.len(), 1, "offered to resume beside the running agent");
    let shown = server.reopened();
    assert!(shown.contains("card: Codex may run"), "{shown}");
    server.go_on();
    std::thread::sleep(Duration::from_millis(500));
    assert!(server.agents[0].0.signal(0), "SET-UP: its agent ended");
    assert!(marks[0].exists(), "settled though it runs");
    std::fs::write(server.place.join("done"), "").unwrap();
    by_and_by("its record was never settled", || !marks[0].exists());
    let shown = server.reopened();
    assert!(shown.contains("card: Codex stopped"), "{shown}");
    // It was gone before it was asked again.
    assert!(!shown.contains("was still running after"), "{shown}");
}

/// A word to stop that was written proves nothing of a host that hasn't read it: opened again,
/// the agent is said to maybe run, never offered as any other, and ends once its host reads on
/// (codex-review on #360, 1).
#[cfg(unix)]
#[test]
fn a_stop_written_but_not_read_leaves_a_way_back_to_its_agent() {
    let Some(mut server) = Stopping::by(Ends::Quit, 1, Reads::Unread) else {
        return;
    };
    server.ended();
    assert!(server.agents[0].0.signal(0), "SET-UP: its agent ended");
    let shown = server.reopened();
    assert!(shown.contains("card: Codex may run"), "{shown}");
    assert!(shown.contains("row: Codex may still be running"), "{shown}");
    server.go_on();
    assert!(server.heard(), "its agent runs on");
    let shown = server.reopened();
    assert!(shown.contains("card: Codex stopped"), "{shown}");
    assert!(!shown.contains("was still running after"), "{shown}");
}

/// A host that let the server go before it read the word to stop is told again by the next
/// open, which then offers its agent to resume, with no tab for one about to go
/// (codex-review on #360, 1).
#[cfg(unix)]
#[test]
fn the_next_open_tells_an_agent_a_quit_never_reached_to_stop() {
    let Some(mut server) = Stopping::by(Ends::Quit, 1, Reads::Gone) else {
        return;
    };
    server.ended();
    std::thread::sleep(Duration::from_millis(500));
    assert!(server.agents[0].0.signal(0), "SET-UP: its agent ended");
    std::fs::write(server.place.join("settles"), "").unwrap();
    let shown = server.reopened();
    assert!(shown.contains("card: Codex stopped"), "{shown}");
    assert!(!shown.contains("live: "), "it was given a tab: {shown}");
    assert!(server.heard(), "its agent runs on");
    // It had worked on until then, and never ends without a word.
    let title = "Codex was still running after you stopped it";
    let led = server.place.join("led");
    assert!(shown.contains(&format!("row: {title}\n")), "{shown}");
    assert!(led.exists(), "its row didn't lead to its card: {shown}");
    std::fs::remove_file(&led).unwrap();
    assert!(
        !shown.contains("row: Codex may still be running"),
        "{shown}"
    );
    let shown = server.reopened();
    assert!(
        !shown.contains(title) && !led.exists(),
        "said twice: {shown}"
    );
}

/// A stopped record of one launch whose mark names another, live at that name, tells nobody to
/// stop: not where that other is a tab here, nor where it has none (codex-review on #360, 1).
#[cfg(unix)]
#[test]
fn a_mark_that_names_another_launch_stops_no_agent() {
    let Some(mut server) = Stopping::by(Ends::Keep, 2, Reads::On) else {
        return;
    };
    server.ended();
    let mut live = server.beside("", "json");
    // Beside the workspace's own state.
    live.retain(|path| path.with_extension("sock").exists());
    assert_eq!(live.len(), 2, "SET-UP: {live:?}");
    let other = std::fs::read(&live[0]).unwrap();
    let said: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&live[1]).unwrap()).unwrap();
    let aside = live[1].parent().unwrap().join("stopped");
    if !aside.exists() {
        std::os::unix::fs::DirBuilderExt::mode(&mut std::fs::DirBuilder::new(), 0o700)
            .create(&aside)
            .unwrap();
    }
    let kept = aside.join(live[1].file_name().unwrap());
    std::fs::write(&kept, other).unwrap();
    let mark = kept.with_extension("unsure");
    std::fs::write(&mark, format!("quit {}", said["id"].as_str().unwrap())).unwrap();
    let old = std::time::SystemTime::now() - Duration::from_secs(60);
    let file = std::fs::File::options().write(true).open(&mark).unwrap();
    file.set_modified(old).unwrap();
    for tab in [true, false] {
        if !tab {
            // Nothing beside its socket joins it.
            std::fs::remove_file(&live[1]).unwrap();
        }
        let shown = server.reopened();
        assert_eq!(shown.contains("may run"), !tab, "{shown}");
        std::thread::sleep(Duration::from_secs(1));
        for agent in &server.agents {
            assert!(
                agent.0.signal(0),
                "an agent was stopped, tab {tab}: {shown}"
            );
        }
        assert!(mark.exists(), "settled by another's word");
    }
}

/// Stop and Quit where no server holds the workspace leaves the same way back: with its host
/// held, the agent is never resumed beside itself; let go, it ends, and Resume brings one live
/// tab with the same conversation (codex-review on #360, 5).
#[cfg(unix)]
#[test]
fn a_quit_without_a_server_brings_back_one_agent_with_its_conversation() {
    for reads in [Reads::Held, Reads::Unread] {
        let Some(mut server) = Stopping::by(Ends::Alone, 1, reads) else {
            return;
        };
        server.ended();
        std::fs::write(server.place.join("resume"), "").unwrap();
        let shown = server.reopened();
        assert!(shown.contains("card: Codex may run"), "{shown}");
        assert!(!shown.contains("live: "), "resumed beside itself: {shown}");
        server.go_on();
        let shown = server.reopened();
        assert!(server.heard(), "the first one runs on");
        assert_eq!(shown.matches("live: Codex").count(), 1, "{shown}");
        assert!(!shown.contains("card: "), "{shown}");
        let resumed = std::fs::read_to_string(server.place.join("resumed")).unwrap();
        assert!(resumed.contains("abc-123"), "{resumed}");
        assert_eq!(resumed.lines().count(), 1, "started twice: {resumed}");
    }
}

/// An ordinary Stop and Quit waits for no agent to end: its host settles the record (#360).
#[cfg(unix)]
#[test]
fn a_quit_leaves_its_record_to_a_host_that_settles_it() {
    let Some(mut server) = Stopping::by(Ends::Quit, 1, Reads::On) else {
        return;
    };
    server.ended();
    let took = server.took();
    assert!(took < Duration::from_millis(1500), "it took {took:?}");
    assert!(server.heard(), "its agent runs on");
    assert_eq!(server.ran_on(), "");
    assert_eq!(server.beside("stopped", "json").len(), 1, "not kept");
    assert!(server.beside("stopped", "unsure").is_empty(), "not settled");
}

/// An agent that ended with only the broker watching has its last words shown by a workspace that
/// opens after, and its host let go then: a watcher proves its end, and reads it to nobody
/// (codex-review on #347's ledger, 1).
#[cfg(unix)]
#[test]
fn a_workspace_that_opens_late_shows_what_only_a_watcher_heard_end() {
    if std::env::var(Stopping::ROLE).is_ok() {
        let socket = PathBuf::from(std::env::var_os(Stopping::SOCKET).unwrap());
        crate::hold::serve(&socket).unwrap();
        return;
    }
    let dir = tempfile::Builder::new()
        .prefix("cxw-")
        .tempdir_in("/tmp")
        .unwrap();
    let place = dunce::canonicalize(dir.path()).unwrap();
    let root = place.join("work");
    std::fs::create_dir(&root).unwrap();
    let folder = crate::hold::folder_of(&root);
    let job = crate::hold::Job {
        name: "helper".into(),
        argv: ["sh", "-c", "echo it-failed-at-once; exit 3"]
            .map(String::from)
            .to_vec(),
        env: Vec::new(),
        folder: root.clone(),
        size: (80, 24),
        pixels: (0, 0),
        member: None,
    };
    let host = Stopping::host_program(&place);
    let held = crate::hold::start(&host, &folder, &job).unwrap();
    let socket = held.socket.clone();
    let mut watcher = crate::dock::Session::watch("helper", held).unwrap();
    let theme = crate::theme::Theme::default();
    by_and_by("its watcher never heard it end", || {
        watcher.poll(&theme);
        watcher.seen_to_end()
    });
    assert!(socket.exists(), "SET-UP: a watcher let its host go");
    let mut app = App::new(root, (80, 24));
    app.rejoin_sessions();
    let mut shown = false;
    by_and_by("its last words were never shown", || {
        app.poll();
        let mut lines = app.held_sessions().iter().flat_map(|s| s.lines());
        shown |= lines.any(|line| line.contains("it-failed-at-once"));
        shown
    });
    by_and_by("nobody let its host go", || {
        app.poll();
        !socket.exists()
    });
    app.poll();
    assert!(!app.ledger.unsettled(), "it's still looked for");
    let _ = std::fs::remove_dir_all(folder);
}

/// An agent the window started whose tab couldn't be made is known as one that runs from that
/// moment, before any poll, is never to be started again, and has its one tab once there's a
/// connection to be had (codex-review on #347's ledger, 4).
#[cfg(unix)]
#[test]
fn an_agent_whose_tab_failed_is_known_at_once_and_comes_back() {
    if std::env::var(Stopping::ROLE).is_ok() {
        let socket = PathBuf::from(std::env::var_os(Stopping::SOCKET).unwrap());
        crate::hold::serve(&socket).unwrap();
        return;
    }
    let dir = tempfile::Builder::new()
        .prefix("cxj-")
        .tempdir_in("/tmp")
        .unwrap();
    let place = dunce::canonicalize(dir.path()).unwrap();
    let root = place.join("work");
    std::fs::create_dir(&root).unwrap();
    let mut app = App::new(root.clone(), (80, 24));
    app.host_program = Some(Stopping::host_program(&place));
    let argv = ["sh", "-c", "echo it-runs; exec sleep 60"].map(String::from);
    crate::dock::JOIN_FAILS.with(|fails| fails.set(true));
    app.start_session("Helper", &argv, &[], &root);
    assert!(app.held_sessions().is_empty(), "SET-UP: its tab was made");
    // The words themselves, before it comes by itself: read as not started, it's started twice.
    let said = app.message_for_test();
    assert!(said.contains("Helper may be running"), "{said}");
    assert!(said.contains("Don't start it again"), "{said}");
    assert!(!said.to_lowercase().contains("could not start"), "{said}");
    assert!(app.ledger.unsettled(), "nobody knows it runs");
    by_and_by("its tab never came", || {
        app.poll();
        !app.held_sessions().is_empty()
    });
    for _ in 0..20 {
        app.poll();
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(app.held_sessions().len(), 1);
    assert!(!app.ledger.unsettled());
    let folder = crate::hold::folder_of(&root);
    // As one of this Cellix's own, not one an earlier Cellix left: a stop ends it.
    app.stop_sessions();
    drop(app);
    by_and_by("it ran on", || {
        crate::hold::left_running(&folder).is_empty()
    });
    let _ = std::fs::remove_dir_all(folder);
}

/// Whether the hosts read while their server ends.
#[cfg(unix)]
#[derive(Clone, Copy, PartialEq)]
enum Reads {
    On,
    Held,
    /// Held with nothing queued to them: what's sent is written, and not read.
    Unread,
    /// Their connections to it are gone.
    Gone,
}

/// How the server is ended: asked to stop, or by what a signal does.
#[cfg(unix)]
#[derive(Clone, Copy, PartialEq)]
enum Ends {
    Stop,
    Signal,
    /// Asked to step down, keeping sessions, as it has just seen its agents end.
    Seen,
    /// By Stop and Quit, of an agent that can be resumed.
    Quit,
    /// So, where no server holds the workspace.
    Alone,
    /// Asked to step down, keeping sessions.
    Keep,
}

#[cfg(unix)]
#[track_caller]
fn by_and_by(what: &str, mut done: impl FnMut() -> bool) {
    let start = Instant::now();
    while !done() {
        assert!(start.elapsed() < Duration::from_secs(30), "SET-UP: {what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// Ends a process a test leaves, only while it's still the one kept.
#[cfg(unix)]
struct EndsKept(signal::Kept);

#[cfg(unix)]
impl Drop for EndsKept {
    fn drop(&mut self) {
        self.0.signal(libc::SIGKILL);
    }
}

/// A server told to end with agents in real hosts: this test run again as the server, whose
/// process exits as a server's does, and as each host. Tells what became of them.
#[cfg(unix)]
struct Stopping {
    // Ended before their folder goes.
    server: std::process::Child,
    hosts: Vec<EndsKept>,
    agents: Vec<EndsKept>,
    place: PathBuf,
    _dir: tempfile::TempDir,
}

#[cfg(unix)]
impl Drop for Stopping {
    fn drop(&mut self) {
        let _ = self.server.kill();
        let _ = self.server.wait();
    }
}

#[cfg(unix)]
impl Stopping {
    const ROLE: &str = "CELLIX_TEST_STOPPING";
    const PLACE: &str = "CELLIX_TEST_PLACE";
    const SOCKET: &str = "CELLIX_TEST_SOCKET";

    /// `by`, of a server asked to stop.
    fn new(agents: usize, reads: Reads) -> Option<Self> {
        Self::by(Ends::Stop, agents, reads)
    }

    /// The server as it begins to end, or none in the processes it runs itself, whose part is
    /// played by then.
    fn by(ends: Ends, agents: usize, reads: Reads) -> Option<Self> {
        let place = || PathBuf::from(std::env::var_os(Self::PLACE).unwrap());
        match std::env::var(Self::ROLE).as_deref() {
            Ok("host") => {
                let socket = PathBuf::from(std::env::var_os(Self::SOCKET).unwrap());
                crate::hold::serve(&socket).unwrap();
                None
            }
            Ok("reopen") => Self::reopen(&place()),
            Ok(agents) => Self::serve(&place(), agents.parse().unwrap(), ends),
            Err(_) => Some(Self::start(agents, reads, ends)),
        }
    }

    /// The next open's part: its Notifications' titles, the cards of what stopped and the tabs of
    /// what runs, then its screen at 80 columns. A card that may still run is waited for until
    /// it's settled, or said in Notifications too; what stopped is resumed first where the test
    /// asks for it.
    fn reopen(place: &Path) -> ! {
        let mut app = App::new(place.join("work"), (80, 24));
        app.restore_state();
        app.rejoin_sessions();
        let within = |most: u64, app: &mut App, done: &dyn Fn(&mut App) -> bool| {
            let start = Instant::now();
            while !done(app) && start.elapsed() < Duration::from_secs(most) {
                app.poll();
                std::thread::sleep(Duration::from_millis(20));
            }
        };
        let unsure = |s: &crate::dock::Session| s.stopped.as_ref().is_some_and(|r| r.unsure);
        // Said as it opened, that's not waited for but where the test wants it settled.
        let settles = place.join("settles").exists();
        // One nobody may be told of stays as it is.
        let unknown = |s: &crate::dock::Session| {
            (s.stopped.as_ref()).is_some_and(|r| r.asked == Some(crate::hold::Asked::Unknown))
        };
        within(25, &mut app, &|app| {
            if app.held_sessions().iter().any(unknown) {
                return true;
            }
            let runs = |w: &crate::inbox::Waiting| w.title.ends_with(" may still be running");
            let unsure = app.held_sessions().iter().any(unsure);
            (!unsure && !app.telling_again())
                || (unsure && !settles && app.inbox.items.iter().any(runs))
        });
        // What's said of it is looked for twice a second.
        within(1, &mut app, &|_| false);
        if place.join("resume").exists() {
            let agent = place.join("agent.sh");
            crate::test_program::write_program(
                &agent,
                format!(
                    "#!/bin/sh\necho \"$*\" >> '{0}/resumed'\n\
                     i=0; while [ -d '{0}' ] && [ $i -lt 1200 ]; do i=$((i+1)); sleep 0.05; done\n",
                    place.display()
                ),
            )
            .unwrap();
            let count = app.resume_held(place.join("host.sh"), agent.display().to_string());
            if count > 0 {
                within(20, &mut app, &|_| place.join("resumed").exists());
            }
        }
        let mut shown: String = (app.inbox.items.iter())
            .map(|item| format!("row: {}\n", item.title))
            .collect();
        if app.row_leads_to_card("Codex was still running", "Codex") {
            std::fs::write(place.join("led"), "").unwrap();
        }
        for session in app.held_sessions() {
            shown.push_str(&match &session.stopped {
                Some(record) if record.unsure => format!("card: {} may run\n", session.name),
                Some(_) => format!("card: {} stopped\n", session.name),
                None => format!("live: {}\n", session.name),
            });
        }
        let mut grid = Grid::new(80, 24, app.background());
        app.draw(&mut grid);
        shown.push_str(&grid.text());
        std::fs::write(place.join("shown"), shown).unwrap();
        std::process::exit(0);
    }

    /// What the workspace shows, opened again.
    fn reopened(&self) -> String {
        let test = std::thread::current().name().unwrap().to_string();
        let shown = self.place.join("shown");
        let _ = std::fs::remove_file(&shown);
        let out = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", &test, "--nocapture"])
            .env(Self::ROLE, "reopen")
            .env(Self::PLACE, &self.place)
            .env("XDG_CACHE_HOME", self.place.join("cache"))
            .env(crate::apart::WAY_VAR, "session")
            .stdin(std::process::Stdio::null())
            .output()
            .unwrap();
        std::fs::read_to_string(shown).unwrap_or_else(|e| panic!("SET-UP: {e}: {out:?}"))
    }

    /// The server's part.
    fn serve(place: &Path, agents: usize, ends: Ends) -> ! {
        let mut app = App::new(place.join("work"), (80, 24));
        app.restore_state();
        let mut core = Core::new(app, None);
        for n in 0..agents {
            // Its own number and its host's, which started it.
            // Nothing it's sent is echoed. Linux echoes all of it, and with the server held, its
            // host's word that it ended stayed queued behind that as the host was held again.
            let script = format!(
                "stty -echo; echo $$ $PPID > '{0}/new-{n}'; mv '{0}/new-{n}' '{0}/agent-{n}'; \
                 i=0; while [ -d '{0}' ] && [ ! -e '{0}/done' ] && [ $i -lt 2400 ]; do \
                 i=$((i+1)); sleep 0.05; done",
                place.display()
            );
            let name = match ends {
                Ends::Quit | Ends::Alone => "Codex".to_string(),
                _ => format!("helper-{n}"),
            };
            core.app.start_held(place.join("host.sh"), &name, &script);
        }
        assert_eq!(core.app.held_sessions().len(), agents);
        if matches!(ends, Ends::Quit | Ends::Alone) {
            // What its hooks leave, which resumes it.
            for session in core.app.held_sessions() {
                let word = session.socket().unwrap().with_extension("agent");
                std::fs::write(word, r#"{"agent":"Codex","session":"abc-123"}"#).unwrap();
            }
        }
        let tell = |name: &str, said: String| {
            std::fs::write(place.join("new"), said).unwrap();
            std::fs::rename(place.join("new"), place.join(name)).unwrap();
        };
        tell("started", String::new());
        by_and_by("never told to end", || {
            place.join("fill").exists() || place.join("end").exists()
        });
        if place.join("cut").exists() {
            for session in core.app.held_sessions() {
                session.cut_off();
            }
        }
        if place.join("fill").exists() {
            for session in core.app.held_sessions() {
                // In small writes: one large one goes on inside the system.
                for _ in 0..4 << 10 {
                    session.write(&[b'x'; 1 << 10]);
                }
            }
            std::thread::sleep(Duration::from_millis(200));
            for session in core.app.held_sessions() {
                assert!(session.unwritten() > 1 << 20, "SET-UP: no queue stands");
            }
            tell("filled", String::new());
        }
        if ends == Ends::Seen {
            by_and_by("never saw its agents end", || {
                core.step(Instant::now());
                core.app.held_sessions().iter().all(|s| s.seen_to_end())
            });
            let queued = |s: &crate::dock::Session| s.unwritten() > 1 << 20;
            assert!(
                core.app.held_sessions().iter().all(queued),
                "SET-UP: no queue"
            );
        }
        tell("ending", String::new());
        if ends == Ends::Signal {
            // What closing its tab says to a host, just before.
            core.app.stop_sessions();
        }
        let began = Instant::now();
        match ends {
            Ends::Stop => {
                core.release(false, false).unwrap();
                core.end(ByeReason::Stopped);
            }
            Ends::Signal => core.leave_signalled(false).unwrap(),
            Ends::Quit => {
                core.app.stop_for_quit();
                core.end(ByeReason::Stopped);
            }
            Ends::Alone => core.app.quit_alone(),
            Ends::Seen | Ends::Keep => {
                core.release(true, false).unwrap();
                core.end(ByeReason::Upgrading);
            }
        }
        tell("took", began.elapsed().as_micros().to_string());
        drop(core);
        std::process::exit(0);
    }

    /// What a host is started as: this test run again in `place`, as `Self::ROLE` says.
    fn host_program(place: &Path) -> PathBuf {
        let program = std::env::current_exe().unwrap();
        let test = std::thread::current().name().unwrap().to_string();
        let host = place.join("host.sh");
        // Its socket is a filter that names no test, and tells this host from any other.
        crate::test_program::write_program(
            &host,
            format!(
                "#!/bin/sh\nexport {}=host {}=\"$2\"\n\
                 exec '{}' --exact '{test}' --nocapture \"$2\"\n",
                Self::ROLE,
                Self::SOCKET,
                program.display()
            ),
        )
        .unwrap();
        host
    }

    fn start(agents: usize, reads: Reads, ends: Ends) -> Self {
        let dir = tempfile::Builder::new()
            .prefix("cxw-")
            .tempdir_in("/tmp")
            .unwrap();
        let place = dunce::canonicalize(dir.path()).unwrap();
        std::fs::create_dir(place.join("work")).unwrap();
        let program = std::env::current_exe().unwrap();
        let test = std::thread::current().name().unwrap().to_string();
        Self::host_program(&place);
        let log = std::fs::File::create(place.join("server.txt")).unwrap();
        let server = std::process::Command::new(&program)
            .args(["--exact", &test, "--nocapture"])
            .env(Self::ROLE, agents.to_string())
            .env(Self::PLACE, &place)
            .env("XDG_CACHE_HOME", place.join("cache"))
            .env(crate::apart::WAY_VAR, "session")
            .stdin(std::process::Stdio::null())
            .stdout(log.try_clone().unwrap())
            .stderr(log)
            .spawn()
            .unwrap();
        let mut this = Self {
            server,
            hosts: Vec::new(),
            agents: Vec::new(),
            place: place.clone(),
            _dir: dir,
        };
        let named = place.display().to_string();
        for n in 0..agents {
            this.wait_for(&format!("agent-{n}"));
            let said = std::fs::read_to_string(place.join(format!("agent-{n}"))).unwrap();
            let mut pids = said.split_whitespace().map(|pid| pid.parse().unwrap());
            let agent = signal::Kept::new(pids.next().unwrap(), &named);
            this.agents.push(EndsKept(agent));
            let host = signal::Kept::new(pids.next().unwrap(), &named);
            this.hosts.push(EndsKept(host));
        }
        this.wait_for("started");
        if reads == Reads::Held {
            assert!(this.signal_hosts(libc::SIGSTOP), "SET-UP: no host to hold");
            std::fs::write(place.join("fill"), "").unwrap();
            if ends == Ends::Seen {
                this.wait_for("filled");
                this.agents_end_unheard(&test);
            }
        } else {
            if reads == Reads::Gone {
                std::fs::write(place.join("cut"), "").unwrap();
            }
            if reads == Reads::Unread {
                assert!(this.signal_hosts(libc::SIGSTOP), "SET-UP: no host to hold");
            }
            std::fs::write(place.join("end"), "").unwrap();
        }
        this.wait_for("ending");
        this
    }

    /// Its agents end, and their hosts say so while the server is held; each host is held again
    /// before the server hears it, so its answer waits behind what fills the queue.
    fn agents_end_unheard(&self, test: &str) {
        let server = signal::Kept::new(self.server.id(), test);
        assert!(server.signal(libc::SIGSTOP), "SET-UP: no server to hold");
        self.go_on();
        std::fs::write(self.place.join("done"), "").unwrap();
        by_and_by("the agents never ended", || {
            !self.agents.iter().any(|agent| agent.0.signal(0))
        });
        std::thread::sleep(Duration::from_millis(500));
        assert!(self.signal_hosts(libc::SIGSTOP), "SET-UP: a host went");
        assert!(server.signal(libc::SIGCONT), "SET-UP: the server went");
    }

    fn said(&self) -> String {
        std::fs::read_to_string(self.place.join("server.txt")).unwrap_or_default()
    }

    /// Waits for what the server, or an agent, leaves as it gets there.
    #[track_caller]
    fn wait_for(&mut self, name: &str) {
        by_and_by(name, || {
            let there = self.place.join(name).exists();
            let gone = self.server.try_wait().unwrap();
            assert!(
                there || gone.is_none(),
                "SET-UP: {name}: {gone:?} {}",
                self.said()
            );
            there
        });
    }

    fn signal_hosts(&self, signal: i32) -> bool {
        let hosts: Vec<&signal::Kept> = self.hosts.iter().map(|h| &h.0).collect();
        signal::Kept::signal_all(&hosts, signal).iter().all(|s| *s)
    }

    /// Lets the held hosts read on.
    fn go_on(&self) {
        assert!(self.signal_hosts(libc::SIGCONT), "SET-UP: a held host went");
    }

    /// Whether the server's process is gone within `within`.
    fn ends_within(&mut self, within: Duration) -> bool {
        let start = Instant::now();
        while self.server.try_wait().unwrap().is_none() {
            if start.elapsed() > within {
                return false;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        true
    }

    #[track_caller]
    fn ended(&mut self) {
        assert!(
            self.ends_within(Duration::from_secs(30)),
            "the server never ended: {}",
            self.said()
        );
        let how = self.server.wait().unwrap();
        assert!(how.success(), "SET-UP: {how:?} {}", self.said());
    }

    /// How long the server took from its first word to stop to having ended.
    fn took(&self) -> Duration {
        let said = std::fs::read_to_string(self.place.join("took")).unwrap();
        Duration::from_micros(said.parse().unwrap())
    }

    /// Whether every agent and its host end, given ten seconds.
    fn heard(&self) -> bool {
        let start = Instant::now();
        while (self.hosts.iter().chain(&self.agents)).any(|kept| kept.0.signal(0)) {
            if start.elapsed() > Duration::from_secs(10) {
                return false;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        true
    }

    /// The files with `extension` in `folder` of its workspace's sessions.
    fn beside(&self, folder: &str, extension: &str) -> Vec<PathBuf> {
        let sessions = std::fs::read_dir(self.place.join("cache/cellix/sessions")).unwrap();
        (sessions.flatten())
            .filter_map(|session| std::fs::read_dir(session.path().join(folder)).ok())
            .flat_map(|entries| entries.flatten().map(|entry| entry.path()))
            .filter(|path| path.extension().is_some_and(|e| e == extension))
            .collect()
    }

    /// What the server left to be said as the workspace opens again.
    fn ran_on(&self) -> String {
        let sessions = self.place.join("cache/cellix/sessions");
        let kept = std::fs::read_dir(sessions).unwrap().flatten();
        kept.filter_map(|folder| std::fs::read_to_string(folder.path().join("ran-on")).ok())
            .collect()
    }
}

/// A server's end whose messages reach the client only as the test lets them (`Holder`).
pub(super) struct Slow(std::rc::Rc<std::cell::RefCell<SlowEnd>>);

pub(super) struct SlowEnd {
    conn: cellix_wire::ServerConn,
    holds: bool,
    waiting: std::collections::VecDeque<(ServerMsg, cellix_wire::Receipt)>,
    last: cellix_wire::Receipt,
    failed: bool,
    /// Its input has ended, though it may still read, as the stdio bridge does.
    gone: bool,
    /// It goes as soon as it's been asked this many times more whether it has.
    goes_after: Option<usize>,
    /// And all it sent before that has been taken.
    drained: bool,
    /// The next message goes whole, and what comes after its bytes fails.
    unsure: bool,
    /// What it answers as it's asked whether it's behind, in turn, and then that it isn't.
    behind: std::collections::VecDeque<bool>,
    /// Bytes said once that may wait elsewhere for it.
    room: usize,
}

/// What the test holds that end by.
#[derive(Clone)]
pub(super) struct Holder(std::rc::Rc<std::cell::RefCell<SlowEnd>>);

impl Holder {
    pub(super) fn hold(&self) {
        self.0.borrow_mut().holds = true;
    }

    /// Lets the next `n` messages through.
    fn through(&self, n: usize) {
        let mut end = self.0.borrow_mut();
        for _ in 0..n {
            let (msg, receipt) = end.waiting.pop_front().expect("SET-UP: a message waits");
            end.conn.send(&msg).unwrap();
            receipt.settle(cellix_wire::Went::Written);
        }
    }

    /// Lets through all that waits, and what's sent after it.
    pub(super) fn release(&self) {
        let waits = self.waits();
        self.through(waits);
        self.0.borrow_mut().holds = false;
    }

    pub(super) fn waits(&self) -> usize {
        self.0.borrow().waiting.len()
    }

    /// The write under way fails, and so all that waits.
    fn fail(&self) {
        let mut end = self.0.borrow_mut();
        end.failed = true;
        for (_, receipt) in end.waiting.drain(..) {
            receipt.settle(cellix_wire::Went::Failed);
        }
    }

    fn goes(&self) {
        self.0.borrow_mut().gone = true;
    }

    /// It goes right after it has been asked once whether it has.
    fn goes_once_asked(&self) {
        self.0.borrow_mut().goes_after = Some(1);
    }

    fn unsure(&self) {
        self.0.borrow_mut().unsure = true;
    }

    fn behind(&self, answers: &[bool]) {
        self.0.borrow_mut().behind.extend(answers);
    }

    pub(super) fn room(&self, bytes: usize) {
        self.0.borrow_mut().room = bytes;
    }
}

impl cellix_wire::Conn<ServerMsg, ClientMsg> for Slow {
    fn set_deflate(&mut self, deflate: bool) {
        self.0.borrow_mut().conn.set_deflate(deflate);
    }

    fn enable_grid_history(&mut self) {
        self.0.borrow_mut().conn.enable_grid_history();
    }

    fn send(&mut self, msg: &ServerMsg) -> io::Result<()> {
        use cellix_wire::{Receipt, Went};
        let mut end = self.0.borrow_mut();
        if end.failed {
            end.last = Receipt::new(Went::Failed);
            return Err(io::ErrorKind::BrokenPipe.into());
        }
        if end.holds {
            end.last = Receipt::new(Went::Waiting);
            let receipt = end.last.clone();
            end.waiting.push_back((msg.clone(), receipt));
            return Ok(());
        }
        end.conn.send(msg)?;
        end.last = end.conn.receipt();
        if std::mem::take(&mut end.unsure) {
            end.failed = true;
            return Err(io::ErrorKind::BrokenPipe.into());
        }
        Ok(())
    }

    fn send_bytes(&mut self, _: &[u8]) -> io::Result<()> {
        unreachable!("a server sends none by itself")
    }

    fn receipt(&self) -> cellix_wire::Receipt {
        self.0.borrow().last.clone()
    }

    fn behind(&self) -> bool {
        self.0.borrow_mut().behind.pop_front().unwrap_or(false)
    }

    fn over(&self, more: usize) -> bool {
        more > self.0.borrow().room
    }

    fn try_recv(&mut self) -> Option<ClientMsg> {
        let mut end = self.0.borrow_mut();
        let msg = end.conn.try_recv();
        end.drained = end.gone && msg.is_none();
        msg
    }

    fn closed(&self) -> bool {
        let end = self.0.borrow();
        end.drained || end.conn.closed()
    }

    fn gone(&self) -> bool {
        let mut end = self.0.borrow_mut();
        let gone = end.failed || end.gone || end.conn.gone();
        if let Some(left) = end.goes_after {
            end.goes_after = left.checked_sub(1);
            end.gone |= left == 1;
        }
        gone
    }
}

/// Such an end, which holds from the first message if `holds`, its client's, and the test's hold.
pub(super) fn slow_pipe(holds: bool) -> (Slow, ClientConn, Holder) {
    let (conn, client) = Pipe::pair();
    let end = std::rc::Rc::new(std::cell::RefCell::new(SlowEnd {
        conn,
        holds,
        waiting: Default::default(),
        last: cellix_wire::Receipt::new(cellix_wire::Went::Written),
        failed: false,
        gone: false,
        goes_after: None,
        drained: false,
        unsure: false,
        behind: Default::default(),
        room: usize::MAX,
    }));
    (Slow(end.clone()), client, Holder(end))
}

fn say_hello(client: &mut ClientConn, window: Option<u64>, state: bool) {
    let mut said = hello(cellix_wire::MAJOR, None, (80, 24));
    if let ClientMsg::Hello(hello) = &mut said {
        hello.display.window = window;
        if state {
            hello.caps.state = cellix_wire::state::VERSION;
        }
    }
    client.send(&said).unwrap();
}

/// Connects `window` on such an end, its `Hello` said.
fn connect_slowly(
    core: &mut Core,
    window: Option<u64>,
    state: bool,
    holds: bool,
) -> (ClientConn, Holder) {
    let (end, mut client, holder) = slow_pipe(holds);
    say_hello(&mut client, window, state);
    core.connect(Box::new(end)).unwrap();
    (client, holder)
}

fn type_in(window: &mut ClientConn, c: char) {
    let key = cellix_wire::Input::Key {
        key: cellix_wire::Key::Char(c),
        mods: cellix_wire::Mods::default(),
        repeat: false,
    };
    window.send(&ClientMsg::Input(key)).unwrap();
}

/// A core with a file open that keys go to.
fn core_with_a_file() -> (tempfile::TempDir, Core) {
    let (dir, mut core) = core();
    let path = dunce::canonicalize(dir.path()).unwrap().join("notes.txt");
    core.app_mut().open(&path).unwrap();
    core.app_mut().keep_keys_in_file();
    (dir, core)
}

/// Types `c` in `window` and says whether its screen shows `text` after one step.
fn shows_typed(
    core: &mut Core,
    now: Instant,
    window: &mut ClientConn,
    held: &mut Held,
    c: char,
    text: &str,
) -> bool {
    type_in(window, c);
    assert!(!core.step(now).ended);
    held.take(window, true);
    text_of(held.mirror.grid()).contains(text)
}

/// A file opened from a shell as a window comes, its first picture sent and its greeting not
/// yet known to have arrived, is in front there, not only a tab.
#[test]
fn a_file_opened_as_a_state_window_arrives_comes_to_its_front() {
    use super::state_harness::{StateClient, core_with, settle};
    let (dir, mut core) = core_with(&[("a.txt", "first words\n"), ("b.txt", "other words\n")]);
    let (end, mut client, holder) = slow_pipe(true);
    let state = cellix_wire::state::VERSION;
    let said = super::state_harness::hello(cellix_wire::MINOR, state, (120, 30));
    client.send(&said).unwrap();
    core.connect(Box::new(end)).unwrap();
    assert_eq!((core.clients.len(), core.arriving.len()), (0, 1));
    let sizing = core.app.sizing_view();
    let (opened, _said) = std::sync::mpsc::channel();
    let path = dunce::canonicalize(dir.path()).unwrap().join("b.txt");
    let request = cellix_agent::Request::Open { path, opened };
    (core.app).with_view(sizing, |app| app.serve(request));
    holder.release();
    let mut a = StateClient::over(client, (120, 30));
    settle(&mut core, &mut [&mut a]);
    let text = a.grid.text();
    assert!(
        text.contains("other words") && !text.contains("first words"),
        "{text}"
    );
}

/// Nor is it lost where the window's own file, as the one it was started on, comes to its front
/// in the same batch.
#[test]
fn a_file_from_a_shell_beside_a_state_windows_own_comes_to_its_front() {
    use super::state_harness::{StateClient, core_with, settle};
    let (dir, mut core) = core_with(&[("a.txt", "first words\n"), ("b.txt", "other words\n")]);
    let mut a = StateClient::attach(&mut core, (120, 30));
    settle(&mut core, &mut [&mut a]);
    let root = dunce::canonicalize(dir.path()).unwrap();
    let own = core.app.state_id_of(&root.join("a.txt")).unwrap();
    let link = core.clients[0].state.as_mut().unwrap();
    (link.programs.pending).push(cellix_wire::state::Change::Opened {
        id: own,
        line: None,
    });
    let sizing = core.app.sizing_view();
    let (opened, _said) = std::sync::mpsc::channel();
    let path = root.join("b.txt");
    let request = cellix_agent::Request::Open { path, opened };
    (core.app).with_view(sizing, |app| app.serve(request));
    core.stale_all();
    settle(&mut core, &mut [&mut a]);
    let text = a.grid.text();
    assert!(
        text.contains("other words") && !text.contains("first words"),
        "{text}"
    );
}

/// A window that comes back keeps the place its earlier connection has until its greeting has
/// reached it whole: one whose greeting fails, at whichever message, takes nothing from the
/// earlier one, and one that has it takes its place (#411).
#[test]
fn a_window_coming_back_replaces_the_earlier_one_only_once_its_greeted() {
    for (state, messages) in [(false, 2), (true, 4)] {
        for written in 0..messages {
            let case = format!("state {state}, {written} written");
            let (_dir, mut core) = core_with_a_file();
            let count = Arc::new(AtomicUsize::new(2));
            core.count_in(count.clone());
            let now = Instant::now();
            let (mut earlier, _) = connect_slowly(&mut core, Some(7), false, false);
            core.step(now);
            let mut held = Held::default();
            held.take(&mut earlier, true);
            let (_coming, holder) = connect_slowly(&mut core, Some(7), state, true);
            assert_eq!(holder.waits(), messages, "{case}: its greeting");
            holder.through(written);
            assert!(!core.step(now + TICK).ended);
            assert_eq!((core.clients.len(), core.arriving.len()), (1, 1), "{case}");
            assert_eq!(core.app.other_views_staying(), 0, "{case}: no window yet");
            holder.fail();
            let now = now + 2 * TICK;
            assert!(
                shows_typed(&mut core, now, &mut earlier, &mut held, 'z', "zone"),
                "{case}: the earlier one works on"
            );
            assert!(core.arriving.is_empty(), "{case}: let go of");
            assert_eq!(count.load(Ordering::SeqCst), 1, "{case}: counted out");
        }
        let (_dir, mut core) = core_with_a_file();
        let now = Instant::now();
        let (mut earlier, _) = connect_slowly(&mut core, Some(7), false, false);
        let (_coming, holder) = connect_slowly(&mut core, Some(7), state, true);
        holder.through(messages);
        // Nothing else happens, and the turn takes it in.
        core.step(now + TICK);
        assert!(core.arriving.is_empty(), "state {state}: it's in");
        assert_eq!(core.clients.len(), 1, "state {state}: in its place");
        assert_eq!(core.clients[0].state.is_some(), state);
        while earlier.try_recv().is_some() {}
        assert!(earlier.closed(), "state {state}: the earlier one is let go");
    }
}

/// Two comings of one window may have their greetings in the other order: the newer one stays.
/// A newer one that fails puts out no window that's there (codex-review, #411).
#[test]
fn of_two_comings_of_one_window_the_newer_stays() {
    let (_dir, mut core) = core_with_a_file();
    let now = Instant::now();
    let (_older, first) = connect_slowly(&mut core, Some(7), false, true);
    let (mut newer, _) = connect_slowly(&mut core, Some(7), false, false);
    let mut held = Held::default();
    assert!(shows_typed(
        &mut core, now, &mut newer, &mut held, 'z', "zone"
    ));
    assert!(core.arriving.is_empty(), "the older one isn't waited for");
    first.release();
    let now = now + TICK;
    assert!(
        shows_typed(&mut core, now, &mut newer, &mut held, 'q', "zqone"),
        "the newer one stays, though the older one's greeting ended after it"
    );
    assert_eq!(core.clients.len(), 1);

    let (_newest, third) = connect_slowly(&mut core, Some(7), false, true);
    third.fail();
    let now = now + TICK;
    assert!(
        shows_typed(&mut core, now, &mut newer, &mut held, 'k', "zqkone"),
        "one that fails puts out nobody"
    );
    assert_eq!((core.clients.len(), core.arriving.len()), (1, 0));
}

/// A connection that came first and says who it is only once a newer one of its window is there
/// takes nothing from that one, nor a key it has just sent. A newer one that still waits for its
/// greeting rules out nobody (codex-review on b1b1a3694).
#[test]
fn a_late_hello_never_puts_out_a_newer_connection_of_its_window() {
    let late = |client: &mut ClientConn| say_hello(client, Some(7), false);
    let (_dir, mut core) = core_with_a_file();
    let count = Arc::new(AtomicUsize::new(2));
    core.count_in(count.clone());
    let now = Instant::now();
    let (first, mut older) = Pipe::pair();
    core.connect(first).unwrap();
    let (mut newer, _) = connect_slowly(&mut core, Some(7), false, false);
    core.step(now);
    let mut held = Held::default();
    held.take(&mut newer, true);
    let sizing = core.app.sizing_view();
    // Both in one turn: the key waits, and the late one is greeted before it's heard.
    late(&mut older);
    let now = now + TICK;
    assert!(
        shows_typed(&mut core, now, &mut newer, &mut held, 'z', "zone"),
        "the newer one stays, and its key counts"
    );
    assert_eq!((core.clients.len(), core.arriving.len()), (1, 0));
    assert_eq!(core.app.sizing_view(), sizing);
    assert_eq!(count.load(Ordering::SeqCst), 1);
    while older.try_recv().is_some() {}
    assert!(older.closed(), "the late one is let go");

    let (_dir, mut core) = core_with_a_file();
    let (first, mut older) = Pipe::pair();
    core.connect(first).unwrap();
    let (_newer, _holder) = connect_slowly(&mut core, Some(7), false, true);
    late(&mut older);
    let mut held = Held::default();
    assert!(
        shows_typed(&mut core, now, &mut older, &mut held, 'z', "zone"),
        "one that isn't there yet rules out nobody"
    );
    assert_eq!((core.clients.len(), core.arriving.len()), (1, 1));
}

/// A window that comes back and has gone again by the time its greeting is written puts out
/// nobody, whether its end or its greeting was seen first (codex-review on b1b1a3694).
#[test]
fn a_coming_back_that_has_gone_again_leaves_the_window_thats_there() {
    for seen_going in [false, true] {
        let (_dir, mut core) = core_with_a_file();
        let count = Arc::new(AtomicUsize::new(2));
        core.count_in(count.clone());
        let now = Instant::now();
        let (mut there, _) = connect_slowly(&mut core, Some(7), false, false);
        core.step(now);
        let mut held = Held::default();
        held.take(&mut there, true);
        let sizing = core.app.sizing_view();
        let (_coming, holder) = connect_slowly(&mut core, Some(7), false, true);
        holder.goes();
        if seen_going {
            core.step(now + TICK);
            assert!(core.arriving.is_empty(), "let go of as it went");
        } else {
            holder.release();
        }
        let now = now + 2 * TICK;
        assert!(
            shows_typed(&mut core, now, &mut there, &mut held, 'z', "zone"),
            "seen going first {seen_going}: the one that's there works on"
        );
        assert_eq!((core.clients.len(), core.arriving.len()), (1, 0));
        assert_eq!(core.app.sizing_view(), sizing);
        assert_eq!(count.load(Ordering::SeqCst), 1);
    }
}

/// Of two comings of one window with nobody there yet, one that has gone again never takes the
/// place of the one that hasn't: not where that one's greeting still waits, whichever came first
/// and whether or not a turn went by between, nor where its `Hello` comes after (codex-review on
/// 2b9613af7).
#[test]
fn one_that_has_gone_never_supersedes_a_live_coming_of_its_window() {
    for (live_first, turn_between) in [(true, false), (true, true), (false, false), (false, true)] {
        let case = format!("live first {live_first}, a turn between {turn_between}");
        let (_dir, mut core) = core_with_a_file();
        let count = Arc::new(AtomicUsize::new(2));
        core.count_in(count.clone());
        let mut now = Instant::now();
        let mut both = [(); 2].map(|()| connect_slowly(&mut core, Some(7), false, true));
        let live = usize::from(!live_first);
        let view = core.arriving[live].client.view;
        type_in(&mut both[live].0, 'q');
        both[1 - live].1.goes();
        if turn_between {
            now += TICK;
            core.step(now);
        }
        both[1 - live].1.release();
        now += TICK;
        core.step(now);
        assert_eq!((core.clients.len(), core.arriving.len()), (0, 1), "{case}");
        assert_eq!(count.load(Ordering::SeqCst), 1, "{case}");
        both[live].1.release();
        now += TICK;
        let mut held = Held::default();
        assert!(
            shows_typed(&mut core, now, &mut both[live].0, &mut held, 'z', "qzone"),
            "{case}: the key that waited, and the next"
        );
        assert_eq!((core.clients.len(), core.arriving.len()), (1, 0), "{case}");
        assert_eq!(core.clients[0].view, view, "{case}");
        assert_eq!(core.app.sizing_view(), view, "{case}");
        assert_eq!(count.load(Ordering::SeqCst), 1, "{case}");
    }

    // The gone one was let in, as nobody else was there. What it sent is still heard, and the
    // one whose `Hello` comes only now takes its place.
    let (_dir, mut core) = core_with_a_file();
    let count = Arc::new(AtomicUsize::new(2));
    core.count_in(count.clone());
    let (first, mut older) = Pipe::pair();
    core.connect(first).unwrap();
    let (mut newer, holder) = connect_slowly(&mut core, Some(7), false, false);
    assert_eq!(core.clients.len(), 1, "SET-UP: let in");
    type_in(&mut newer, 'q');
    holder.goes();
    say_hello(&mut older, Some(7), false);
    let mut held = Held::default();
    let now = Instant::now();
    assert!(
        shows_typed(&mut core, now, &mut older, &mut held, 'z', "qzone"),
        "{}",
        text_of(held.mirror.grid())
    );
    assert_eq!((core.clients.len(), core.arriving.len()), (1, 0));
    assert_eq!(count.load(Ordering::SeqCst), 1);
}

/// Which of two connections of a window stays is decided in one look. One that goes right after
/// it was looked at, before anything came of that, changes nothing: only the one decided for is
/// ever heard, never both (codex-review on e94f4dd86).
#[test]
fn one_that_goes_as_its_decided_never_has_both_of_a_window_heard() {
    #[derive(Debug, PartialEq)]
    enum Goes {
        NewerBefore,
        NewerAsDecided,
        OlderAsDecided,
    }
    for goes in [
        Goes::NewerBefore,
        Goes::NewerAsDecided,
        Goes::OlderAsDecided,
    ] {
        let (_dir, mut core) = core_with_a_file();
        let count = Arc::new(AtomicUsize::new(3));
        core.count_in(count.clone());
        let mut now = Instant::now();
        let mut watcher = attach(&mut core, (80, 24));
        let (mut older, first) = connect_slowly(&mut core, Some(7), false, false);
        core.step(now);
        let (mut newer, second) = connect_slowly(&mut core, Some(7), false, true);
        type_in(&mut older, 'q');
        type_in(&mut newer, 'k');
        match goes {
            Goes::NewerBefore => second.goes(),
            Goes::NewerAsDecided => second.goes_once_asked(),
            Goes::OlderAsDecided => first.goes_once_asked(),
        }
        second.release();
        let mut held = Held::default();
        for _ in 0..3 {
            now += TICK;
            core.step(now);
            held.take(&mut watcher, true);
        }
        let text = text_of(held.mirror.grid());
        let (heard, left) = match goes {
            Goes::NewerBefore => ("qone", 2),
            Goes::NewerAsDecided => ("kone", 1),
            Goes::OlderAsDecided => ("kone", 2),
        };
        assert!(text.contains(heard), "{goes:?}: {text}");
        for both in ["qkone", "kqone"] {
            assert!(!text.contains(both), "{goes:?}: both were heard");
        }
        assert_eq!(
            (core.clients.len(), core.arriving.len()),
            (left, 0),
            "{goes:?}"
        );
        assert_eq!(count.load(Ordering::SeqCst), left, "{goes:?}");
    }
}

/// Two connections of one window, in every order in which each says hello and has its greeting,
/// and one of them may go: with and without a turn after each step, and with and without an
/// earlier connection at work. The one left is always the one that lives, or the newer of two
/// that do, and the key it sent with its `Hello` is heard. Nobody is left only where the newer
/// one was let in while it lived, with the older one there to be let go of, and went after
/// (claude-1, #411).
#[test]
fn whatever_the_order_the_live_and_newer_connection_of_a_window_stays() {
    #[derive(Clone, Copy, Debug, PartialEq)]
    enum Turn {
        Hello(usize),
        Greeted(usize),
        Goes(usize),
    }
    use Turn::*;
    // Every order of `left` after `done` in which a connection says hello before all else.
    fn orders(done: &[Turn], left: &[Turn], all: &mut Vec<Vec<Turn>>) {
        if left.is_empty() {
            all.push(done.to_vec());
        }
        for (at, step) in left.iter().enumerate() {
            let (Hello(who) | Greeted(who) | Goes(who)) = *step;
            if *step == Hello(who) || done.contains(&Hello(who)) {
                let mut rest = left.to_vec();
                rest.remove(at);
                orders(&[done, &[*step]].concat(), &rest, all);
            }
        }
    }
    let (mut cases, mut nobody) = (0, 0);
    for goes in [None, Some(0), Some(1)] {
        let mut steps = vec![Hello(0), Hello(1), Greeted(0), Greeted(1)];
        steps.extend(goes.map(Goes));
        let mut all = Vec::new();
        orders(&[], &steps, &mut all);
        let stays = if goes == Some(1) { 0 } else { 1 };
        for (order, turns, earlier) in (all.iter())
            .flat_map(|order| [false, true].map(|turns| (order, turns)))
            .flat_map(|(order, turns)| [false, true].map(|there| (order, turns, there)))
        {
            cases += 1;
            let case = format!("{order:?}, a turn after each {turns}, one at work {earlier}");
            let (_dir, mut core) = core_with_a_file();
            let count = Arc::new(AtomicUsize::new(2 + usize::from(earlier)));
            core.count_in(count.clone());
            let mut now = Instant::now();
            let _there = earlier.then(|| connect_slowly(&mut core, Some(7), false, false));
            let mut both = [(); 2].map(|()| {
                let (end, client, holder) = slow_pipe(true);
                core.connect(Box::new(end)).unwrap();
                (client, holder)
            });
            for step in order {
                match *step {
                    Hello(who) => {
                        say_hello(&mut both[who].0, Some(7), false);
                        type_in(&mut both[who].0, ['a', 'b'][who]);
                    }
                    Greeted(who) => both[who].1.release(),
                    Goes(who) => both[who].1.goes(),
                }
                if turns {
                    now += TICK;
                    core.step(now);
                }
            }
            // Nobody left is right here: the newer one lived as it took the place, so the older one
            // was let go of then, and a window whose connection goes comes back by itself. Only
            // a turn between lets the newer one in before it goes.
            let at = |step| order.iter().position(|s| *s == step).unwrap();
            let let_in = at(Hello(1)).max(at(Greeted(1)));
            let lost = turns
                && goes == Some(1)
                && let_in < at(Goes(1))
                && (at(Hello(0)) < let_in || at(Greeted(0)) < at(Goes(1)));
            if lost {
                now += TICK;
                core.step(now);
                assert_eq!((core.clients.len(), core.arriving.len()), (0, 0), "{case}");
                assert_eq!(count.load(Ordering::SeqCst), 0, "{case}");
                nobody += 1;
                continue;
            }
            let mut held = Held::default();
            for _ in 0..2 {
                now += TICK;
                core.step(now);
                held.take(&mut both[stays].0, true);
            }
            now += TICK;
            let c = ['a', 'b'][stays];
            type_in(&mut both[stays].0, 'z');
            core.step(now);
            held.take(&mut both[stays].0, true);
            let text = text_of(held.mirror.grid());
            let line = text
                .lines()
                .find(|l| l.contains("zone"))
                .unwrap_or_default();
            assert!(line.contains(c), "{case}: the key {c} and then z: {text}");
            assert_eq!((core.clients.len(), core.arriving.len()), (1, 0), "{case}");
            assert_eq!(core.clients[0].view, core.app.sizing_view(), "{case}");
            assert_eq!(core.app.other_views_staying(), 0, "{case}");
            assert_eq!(count.load(Ordering::SeqCst), 1, "{case}");
        }
    }
    assert_eq!(cases, (6 + 20 + 20) * 4, "every order was tried");
    assert_eq!(nobody, 8 * 2, "with and without one at work");
}

/// While a window is coming it counts for nothing: the last one that goes leaves the workspace's
/// own view, not the coming one's, and nobody is welcomed back before it's there (#411).
#[test]
fn a_window_coming_never_stands_in_for_one_that_went() {
    let (_dir, mut core) = core_with_a_file();
    let now = Instant::now();
    let last = attach(&mut core, (80, 24));
    core.step(now);
    let (_coming, holder) = connect_slowly(&mut core, None, false, true);
    let view = core.arriving[0].client.view;
    let sizing = core.app.sizing_view();
    drop(last);
    core.step(now + TICK);
    assert!(
        core.clients.is_empty() && core.returning,
        "the last one went"
    );
    assert_eq!(
        core.app.sizing_view(),
        sizing,
        "its view stays the workspace's"
    );
    assert_ne!(core.app.sizing_view(), view);
    holder.fail();
    core.step(now + 2 * TICK);
    assert!(core.arriving.is_empty() && core.returning);
    assert_eq!(core.app.sizing_view(), sizing, "there's always one");

    let (mut next, holder) = connect_slowly(&mut core, None, false, true);
    let view = core.arriving[0].client.view;
    holder.release();
    let mut held = Held::default();
    let now = now + 3 * TICK;
    assert!(shows_typed(
        &mut core, now, &mut next, &mut held, 'z', "zone"
    ));
    assert!(!core.returning, "welcomed back");
    assert_eq!(core.app.sizing_view(), view, "and the stand-in went");
    assert_eq!(core.app.other_views_staying(), 0);
}

/// A server that ends says so to a window that's coming too, and counts it out (#411).
#[test]
fn a_server_that_ends_says_goodbye_to_a_window_that_is_coming() {
    let (_dir, mut core) = core();
    let count = Arc::new(AtomicUsize::new(2));
    core.count_in(count.clone());
    let _there = attach(&mut core, (80, 24));
    let (mut coming, holder) = connect_slowly(&mut core, None, false, true);
    core.end(ByeReason::Shutdown);
    holder.release();
    let mut held = Held::default();
    held.take(&mut coming, false);
    assert!(matches!(held.said.last(), Some(ServerMsg::Bye { .. })));
    assert_eq!(count.load(Ordering::SeqCst), 0);
}

fn finished(key: &str, title: &str) -> crate::inbox::Waiting {
    crate::inbox::Waiting {
        occurrence: 0,
        kind: crate::inbox::Kind::Finished,
        key: key.into(),
        title: title.into(),
        detail: String::new(),
        since: Instant::now(),
        target: crate::inbox::Target::Session(key.into()),
    }
}

/// What `window` was notified of, and what its summaries say is its to announce.
fn told(window: &mut ClientConn) -> (Vec<String>, Vec<String>) {
    let (mut told, mut announced) = (Vec::new(), Vec::new());
    while let Some(msg) = window.try_recv() {
        match msg {
            ServerMsg::Notify { body, .. } => told.push(body),
            ServerMsg::Summary(summary) => announced.extend(summary.announce.unwrap_or_default()),
            _ => {}
        }
    }
    (told, announced)
}

/// Two windows out of sight, of which the second was used last and is slow from now.
fn a_slow_one_used_last(core: &mut Core, now: Instant) -> (ClientConn, ClientConn, Holder) {
    let mut first = attach(core, (80, 24));
    let (mut slow, holder) = connect_slowly(core, None, false, false);
    for window in [&mut first, &mut slow] {
        window.send(&ClientMsg::Focus(false)).unwrap();
        window
            .send(&ClientMsg::Input(cellix_wire::Input::Text("x".into())))
            .unwrap();
        core.step(now);
    }
    told(&mut first);
    told(&mut slow);
    holder.hold();
    (first, slow, holder)
}

/// A notification stays with the last window to act, however slow it is, and another is told
/// only where it surely never went, once, if it still stands (#105, #411).
#[test]
fn a_notification_passes_on_only_when_it_surely_never_went() {
    let none = (Vec::<String>::new(), Vec::<String>::new());
    let one = |body: &str, key: &str| (vec![body.to_string()], vec![key.to_string()]);

    // Slow, and then written: nobody else hears.
    let (_dir, mut core) = core();
    let mut now = Instant::now();
    let (mut first, mut slow, holder) = a_slow_one_used_last(&mut core, now);
    core.app.inbox.note(finished("a", "A is done"));
    for _ in 0..4 {
        now += TICK;
        core.step(now);
    }
    assert_eq!(told(&mut first), none, "it waits with the last to act");
    holder.release();
    now += TICK;
    core.step(now);
    assert_eq!(told(&mut slow), one("A is done", "a"));
    assert_eq!(told(&mut first), none);

    // It surely never went: the next one is told, once.
    let (_dir, mut core) = self::core();
    let mut now = Instant::now();
    let (mut first, _slow, holder) = a_slow_one_used_last(&mut core, now);
    core.app.inbox.note(finished("a", "A is done"));
    now += TICK;
    core.step(now);
    assert_eq!(told(&mut first), none);
    holder.fail();
    for _ in 0..4 {
        now += TICK;
        core.step(now);
    }
    assert_eq!(told(&mut first), one("A is done", "a"), "once");

    // Dealt with meanwhile, and another under the same key: only that one is told.
    let (_dir, mut core) = self::core();
    let mut now = Instant::now();
    let (mut first, _slow, holder) = a_slow_one_used_last(&mut core, now);
    core.app.inbox.note(finished("a", "A is done"));
    now += TICK;
    core.step(now);
    core.app.inbox.drop_key("a");
    core.app.inbox.note(finished("a", "A is done again"));
    holder.fail();
    for _ in 0..4 {
        now += TICK;
        core.step(now);
    }
    assert_eq!(told(&mut first), one("A is done again", "a"));

    // Dealt with meanwhile, and nothing else: nobody is told.
    let (_dir, mut core) = self::core();
    let mut now = Instant::now();
    let (mut first, _slow, holder) = a_slow_one_used_last(&mut core, now);
    core.app.inbox.note(finished("a", "A is done"));
    now += TICK;
    core.step(now);
    core.app.inbox.drop_key("a");
    holder.fail();
    now += TICK;
    core.step(now);
    assert_eq!(told(&mut first), none);

    // All its bytes went, and what came after them failed: it may have been read.
    let (_dir, mut core) = self::core();
    let mut now = Instant::now();
    let (mut first, mut slow, holder) = a_slow_one_used_last(&mut core, now);
    now += TICK;
    core.step(now);
    holder.release();
    now += TICK;
    core.step(now);
    told(&mut slow);
    core.app.inbox.note(finished("a", "A is done"));
    holder.unsure();
    for _ in 0..4 {
        now += TICK;
        core.step(now);
    }
    assert_eq!(told(&mut slow).0, ["A is done"], "SET-UP: it's what went");
    assert_eq!(told(&mut first), none);
}

/// A slow window that's in front is still the one the person looks at: its inbox suffices, and
/// nobody else is told (#105, #411).
#[test]
fn a_slow_window_in_front_leaves_the_others_quiet() {
    let (_dir, mut core) = core();
    let mut now = Instant::now();
    let (mut first, mut slow, _holder) = a_slow_one_used_last(&mut core, now);
    slow.send(&ClientMsg::Focus(true)).unwrap();
    core.app.inbox.note(finished("a", "A is done"));
    for _ in 0..4 {
        now += TICK;
        core.step(now);
    }
    assert_eq!(told(&mut first), (vec![], vec![]));
}

/// A window that says hello on a real socket and never reads, with the time the route gives a
/// write (`route.rs`). Gives its end, to keep open, and the server's, to fill (`fill`).
#[cfg(unix)]
fn one_that_reads_nothing(
    core: &mut Core,
    now: Instant,
    state: bool,
    writers: &cellix_wire::Writers,
) -> [std::os::unix::net::UnixStream; 2] {
    use std::os::fd::AsRawFd as _;
    let (a, mut b) = std::os::unix::net::UnixStream::pair().unwrap();
    a.set_write_timeout(Some(Duration::from_secs(5))).unwrap();
    // Room for its greeting and first frame, which nobody reads: a Mac's holds 8 KB.
    for (end, which) in [(&a, libc::SO_SNDBUF), (&b, libc::SO_RCVBUF)] {
        let room: libc::c_int = 1 << 20;
        // SAFETY: an open socket, and a value of the size that's said, for the one call.
        let set = unsafe {
            libc::setsockopt(
                end.as_raw_fd(),
                libc::SOL_SOCKET,
                which,
                (&raw const room).cast(),
                size_of_val(&room) as libc::socklen_t,
            )
        };
        assert_eq!(set, 0, "SET-UP: room");
    }
    let full = a.try_clone().unwrap();
    core.connect(Box::new(writer_tests::queued(
        a,
        cellix_wire::Room::default(),
        writers,
    )))
    .unwrap();
    let mut said = hello(cellix_wire::MAJOR, None, (80, 24));
    if state && let ClientMsg::Hello(hello) = &mut said {
        hello.caps.state = cellix_wire::state::VERSION;
    }
    cellix_wire::write(&mut b, &said, false).unwrap();
    let (before, began) = (core.clients.len(), Instant::now());
    while core.clients.len() == before {
        assert!(
            began.elapsed() < Duration::from_secs(4),
            "SET-UP: never came"
        );
        assert!(!core.step(now).ended);
        std::thread::sleep(Duration::from_millis(5));
    }
    let client = core.clients.last().unwrap();
    assert_eq!(client.state.is_some(), state, "SET-UP: the route it's on");
    assert!(client.in_flight() < IN_FLIGHT, "SET-UP: may have a frame");
    [b, full]
}

/// Fills that socket, so the next byte the server writes to it waits.
#[cfg(unix)]
fn fill(full: &std::os::unix::net::UnixStream) {
    use std::os::fd::AsRawFd as _;
    for piece in [4096, 1] {
        let bytes = vec![0u8; piece];
        // SAFETY: a live buffer of that length and an open socket, for the one call.
        while unsafe {
            libc::send(
                full.as_raw_fd(),
                bytes.as_ptr().cast(),
                piece,
                libc::MSG_DONTWAIT,
            )
        } > 0
        {}
    }
}

/// One window that has stopped reading never holds up the others, whatever is on its way to it:
/// a key typed in another is on that one's screen at once (#411).
#[cfg(unix)]
#[test]
fn a_window_that_reads_nothing_holds_up_no_other() {
    let mut slow = Vec::new();
    let writers = cellix_wire::Writers::default();
    for (case, state) in [("a frame", false), ("a clipboard", false), ("state", true)] {
        let (dir, mut core) = core();
        let path = dunce::canonicalize(dir.path()).unwrap().join("notes.txt");
        core.app_mut().open(&path).unwrap();
        core.app_mut().keep_keys_in_file();
        let now = Instant::now();
        let mut window = attach(&mut core, (80, 24));
        core.step(now);
        let mut held = Held::default();
        held.take(&mut window, true);
        let stalled = one_that_reads_nothing(&mut core, now, state, &writers);
        core.step(now);
        held.take(&mut window, true);
        fill(&stalled[1]);
        assert_eq!(core.clients.len(), 2, "SET-UP: both are there");
        assert!(!core.clients[1].disconnected, "SET-UP: it's still there");
        assert!(
            core.clients[1].in_flight() < IN_FLIGHT,
            "SET-UP: a frame may go"
        );
        if case == "a clipboard" {
            let view = core.clients[1].view;
            core.app.with_view(view, |app| {
                app.view.outgoing_clipboard = Some("copied".into());
            });
        }
        core.app_mut().say("a word for every window");
        let key = cellix_wire::Input::Key {
            key: cellix_wire::Key::Char('z'),
            mods: cellix_wire::Mods::default(),
            repeat: false,
        };
        window.send(&ClientMsg::Input(key)).unwrap();
        let began = Instant::now();
        assert!(!core.step(now + TICK).ended);
        held.take(&mut window, true);
        let took = began.elapsed();
        let text = text_of(held.mirror.grid());
        assert!(text.contains("zone"), "{case}: {text}");
        if took >= Duration::from_secs(1) {
            slow.push((case, took));
        }
    }
    assert!(slow.is_empty(), "held up: {slow:?}");
}

/// A stop doesn't wait for the windows that have stopped reading, one after another: the one
/// that reads has its goodbye, and the server's loop is done, within the time all its last words
/// have together (#411).
#[cfg(unix)]
#[test]
fn a_stop_waits_for_no_stalled_window_in_turn() {
    let (_dir, mut core) = core();
    let now = Instant::now();
    let writers = cellix_wire::Writers::default();
    let stalled = [(); 2].map(|()| one_that_reads_nothing(&mut core, now, false, &writers));
    let mut window = attach(&mut core, (80, 24));
    let mut held = Held::default();
    core.step(now);
    held.take(&mut window, true);
    stalled.iter().for_each(|ends| fill(&ends[1]));
    assert_eq!(core.clients.len(), 3, "SET-UP: all are there");
    let began = Instant::now();
    core.end(ByeReason::Shutdown);
    assert!(began.elapsed() < LAST_WORDS, "the loop waits for nobody");
    // As `serve::run_after` ends: once for all of them, the loop done.
    writers.finish(LAST_WORDS);
    let took = began.elapsed();
    held.take(&mut window, false);
    assert!(
        held.said.iter().any(|m| matches!(m, ServerMsg::Bye { .. })),
        "its goodbye"
    );
    assert!(
        took < LAST_WORDS + Duration::from_secs(2),
        "it took {took:?}"
    );
}

/// A window behind as its summary's turn comes, and no more as its screen's does, isn't drawn for
/// in that turn: the screen that shows a change never comes before the tile that says it. The
/// next turn is at once, and has both in order; the same for one that draws from data (#411).
#[test]
fn a_window_passed_over_for_its_summary_is_not_drawn_before_it() {
    use cellix_agent::{AgentEvent, AgentState, Request};
    use cellix_wire::TileState;
    for state in [false, true] {
        let (dir, mut core) = core_with_a_file();
        let (mut window, holder) = connect_slowly(&mut core, None, state, false);
        core.app_mut().tab_for("Kiro", "k");
        // What came: a summary by its tile, and a screen or a batch.
        let mut take = || {
            let mut came = Vec::new();
            while let Some(msg) = window.try_recv() {
                let ack = match msg {
                    ServerMsg::Summary(summary) => {
                        came.push(Some(summary.tile));
                        continue;
                    }
                    ServerMsg::Frame(frame) => ClientMsg::Ack { seq: frame.seq },
                    ServerMsg::Snapshot(it) => ClientMsg::Applied { seq: it.seq },
                    ServerMsg::Delta(it) => ClientMsg::Applied { seq: it.seq },
                    _ => continue,
                };
                window.send(&ack).unwrap();
                came.push(None);
            }
            came
        };
        let mut now = Instant::now();
        for _ in 0..3 {
            now += TICK;
            core.step(now);
            take();
        }
        core.app_mut().serve(Request::Agent(AgentEvent {
            session: "k".into(),
            agent: "Kiro".into(),
            state: AgentState::NeedsYou,
            detail: "Kiro asks to run cargo publish".into(),
            folder: String::new(),
            pid: None,
            transcript: String::new(),
            name: String::new(),
            prompt: String::new(),
            by: None,
        }));
        // Something a batch carries too.
        let other = dunce::canonicalize(dir.path()).unwrap().join("other.txt");
        std::fs::write(&other, "other\n").unwrap();
        core.app_mut().open(&other).unwrap();
        core.stale_all();
        holder.behind(&[true, false]);
        now += FRAME_GAP;
        let step = core.step(now);
        assert_eq!(take(), [], "state {state}: neither yet");
        assert!(step.next.is_some_and(|at| at <= now), "the next is now");
        core.step(now);
        let came = take();
        assert_eq!(came.first(), Some(&Some(TileState::NeedsYou)), "{state}");
        assert!(came.contains(&None), "state {state}: and what shows it");
    }
}

#[cfg(unix)]
#[path = "writer_tests.rs"]
mod writer_tests;
