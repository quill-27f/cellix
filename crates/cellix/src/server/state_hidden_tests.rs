//! The server's half of one rule (codex-review on #134's first slice, 1, 4 and 5): nothing
//! that acts on a file gets through unless that file's pane is drawn. A window keeps its own
//! input from a file a page hides; what one sends all the same, the server refuses.

use super::state_harness::*;
use super::state_review_tests::{ask_for_review, repo};
use super::*;
use cellix_wire::state::{Action, ObjectId, Outcome, Reply, SHELL};
use cellix_wire::{Dropped, FileItem, Paste, Picture, WireCommand};

const PAGES: [&str; 3] = ["Settings", "Compass", "Review"];

/// `long.txt` in front of a window, with an edit to undo and to save.
fn edited() -> (tempfile::TempDir, Core, StateClient, ObjectId) {
    edited_at(cellix_wire::MINOR)
}

fn edited_at(minor: u16) -> (tempfile::TempDir, Core, StateClient, ObjectId) {
    let (dir, mut core, _) = repo(40, 10);
    let path = dunce::canonicalize(dir.path()).unwrap().join("long.txt");
    core.app_mut().open(&path).unwrap();
    let mut client = StateClient::attach_at(&mut core, (120, 30), minor);
    settle(&mut core, &mut [&mut client]);
    // The Hello limits the server. Limit this simulated old window too:
    // a real 1.49 client cannot send a 1.88 keystroke.
    client.state.replica.minor = minor;
    client.typed("y");
    settle(&mut core, &mut [&mut client]);
    let id = client.state.window.active().expect("the file in front");
    assert!(buffer_text(&core, "long.txt").starts_with("yrow 000"));
    (dir, core, client, id)
}

/// Sends `action` past the window's own rule, as a window that lacks it would.
fn send(client: &mut StateClient, target: ObjectId, action: Action) {
    let replica = &client.state.replica;
    let out = client.state.window.act_on(replica, target, action);
    client.out(out);
}

fn answered(core: &mut Core, client: &mut StateClient) -> Option<Reply> {
    client.replies.clear();
    settle(core, &mut [client]);
    client.replies.last().cloned()
}

fn covered(client: &StateClient) -> bool {
    let window = &client.state.window;
    window.settings.is_some() || window.compass.is_open() || window.review.id.is_some()
}

fn put_over(core: &mut Core, client: &mut StateClient, page: &str) {
    match page {
        "Settings" => send(client, SHELL, Action::Command("open_settings".into())),
        "Compass" => {
            let replica = &client.state.replica;
            client.state.window.show_compass(replica, true);
            client.send(&ClientMsg::Command(WireCommand::ShowCompass(true)));
        }
        _ => ask_for_review(client),
    }
    settle_until(core, &mut [client], |c| covered(c[0]));
    settle(core, &mut [client]);
}

fn insert(text: &str) -> Action {
    Action::Edit {
        at: 0,
        remove: 0,
        insert: text.into(),
    }
}

/// Every act that changes, saves or closes the file, or asks what completes a word in it.
fn acts() -> Vec<Action> {
    let command = |id: &str| Action::Command(id.into());
    vec![
        insert("x"),
        Action::Typed {
            at: 1,
            remove: 0,
            insert: "x".into(),
            after: Some(1),
        },
        Action::Replace {
            query: "row".into(),
            case: false,
            whole: false,
            regex: false,
            with: "gone".into(),
            only: None,
        },
        command("undo"),
        command("duplicate_line"),
        Action::Suggest {
            at: 4,
            forced: true,
        },
        Action::Save,
        Action::Close,
        Action::Discard,
    ]
}

#[test]
fn the_server_refuses_what_acts_on_a_file_a_page_hides_in_that_window() {
    let mut wrong = Vec::new();
    for page in PAGES {
        for act in acts() {
            let (dir, mut core, mut client, id) = edited();
            put_over(&mut core, &mut client, page);
            let (text, disk) = (
                buffer_text(&core, "long.txt"),
                std::fs::read_to_string(dir.path().join("long.txt")).unwrap(),
            );
            send(&mut client, id, act.clone());
            let reply = answered(&mut core, &mut client);
            // A Discard nobody was asked about is refused for that, wherever the file is.
            let why = match act {
                Action::Discard => "has unsaved changes",
                _ => "behind a page",
            };
            let refused = reply.as_ref().is_some_and(|r| {
                r.outcome == Outcome::Rejected
                    && (r.correction.as_ref()).is_some_and(|c| c.contains(why))
            });
            let same = buffer_text(&core, "long.txt") == text
                && std::fs::read_to_string(dir.path().join("long.txt")).unwrap() == disk;
            if !refused || !same {
                wrong.push(format!("{page}, {act:?}: unchanged {same}, {reply:?}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// What works on the workspace goes on under a page, sent to the file as an older window does.
#[test]
fn a_command_for_the_workspace_runs_though_a_page_hides_the_file_it_names() {
    let (_dir, mut core, mut client, id) = edited();
    put_over(&mut core, &mut client, "Settings");
    send(&mut client, id, Action::Command("toggle_terminal".into()));
    let reply = answered(&mut core, &mut client);
    let refused = reply.is_some_and(|r| r.outcome == Outcome::Rejected);
    assert!(!refused, "{:?}", client.replies);
}

/// The page closed, the file takes edits again at once.
#[test]
fn the_server_takes_edits_again_once_the_page_is_closed() {
    for page in PAGES {
        let (_dir, mut core, mut client, _) = edited();
        put_over(&mut core, &mut client, page);
        client.key(Key::Esc, false);
        assert!(!covered(&client), "{page}");
        // Typed before the server has answered the close.
        client.typed("z");
        settle(&mut core, &mut [&mut client]);
        let text = buffer_text(&core, "long.txt");
        assert!(text.starts_with("yzrow 000"), "{page}: {text:.20}");
    }
}

/// What was typed while the file still showed lands, though the page it asked for was open on
/// the server by then: only a window that has the page has the file hidden.
#[test]
fn an_edit_sent_before_the_page_reached_the_window_lands() {
    for page in ["open_settings", "open_diff"] {
        let (_dir, mut core, mut client, id) = edited();
        send(&mut client, SHELL, Action::Command(page.into()));
        for _ in 0..3 {
            core.step(Instant::now());
        }
        send(&mut client, id, insert("early "));
        settle_until(&mut core, &mut [&mut client], |c| covered(c[0]));
        settle(&mut core, &mut [&mut client]);
        let text = buffer_text(&core, "long.txt");
        assert!(text.starts_with("early yrow 000"), "{page}: {text:.20}");
        send(&mut client, id, insert("late "));
        settle(&mut core, &mut [&mut client]);
        assert_eq!(buffer_text(&core, "long.txt"), text, "{page}");
    }
}

/// A page hides the file in the window that shows it, and in no other: another window's
/// Settings, Compass or Review, or the workspace's own Review on frames, keeps nothing from a
/// file this one draws.
#[test]
fn another_windows_page_keeps_nothing_from_a_file_this_one_draws() {
    for page in ["Settings", "Compass", "Review", "a frame window's Review"] {
        let (_dir, mut core, mut client, id) = edited();
        if page.starts_with("a frame") {
            core.app_mut().run(cellix_input::Command::OpenDiff);
        } else {
            let mut other = StateClient::attach(&mut core, (120, 30));
            settle(&mut core, &mut [&mut client, &mut other]);
            put_over(&mut core, &mut other, page);
        }
        settle(&mut core, &mut [&mut client]);
        assert!(!covered(&client), "{page}");
        client.typed("z");
        settle(&mut core, &mut [&mut client]);
        let text = buffer_text(&core, "long.txt");
        assert!(text.starts_with("yzrow 000"), "{page}: {text:.20}");
        send(&mut client, id, Action::Command("undo".into()));
        let reply = answered(&mut core, &mut client);
        assert_ne!(buffer_text(&core, "long.txt"), text, "{page}: {reply:?}");
    }
}

/// What Desktop sends as the person pastes or drops, past the window drawn from data
/// (`desktop/src/terminal/wire.rs`), and text, which that window takes itself.
fn pastes(root: &Path) -> Vec<(&'static str, ClientMsg)> {
    let here = root.join(".git/description").display().to_string();
    let file = || FileItem {
        name: "dropped.txt".into(),
        bytes: b"dropped".to_vec(),
    };
    let drop = |item| ClientMsg::Drop {
        x: 60.0,
        y: 10.0,
        items: vec![item],
    };
    vec![
        ("a picture", ClientMsg::Paste(Paste::Picture(picture()))),
        ("paths", ClientMsg::Paste(Paste::Paths(vec![here.clone()]))),
        ("files", ClientMsg::Paste(Paste::Files(vec![file()]))),
        ("text", ClientMsg::Paste(Paste::Text("pasted".into()))),
        ("a dropped path", drop(Dropped::Path(here))),
        ("a dropped file", drop(Dropped::File(file()))),
        ("dropped text", drop(Dropped::Text("dropped".into()))),
    ]
}

fn picture() -> Picture {
    let mut bytes = std::io::Cursor::new(Vec::new());
    image::RgbaImage::from_pixel(5, 5, image::Rgba([90, 120, 150, 255]))
        .write_to(&mut bytes, image::ImageFormat::Png)
        .unwrap();
    Picture {
        mime: "image/png".into(),
        bytes: bytes.into_inner(),
    }
}

fn root_of(core: &Core) -> PathBuf {
    core.app().workspace.root().to_path_buf()
}

/// Has the window ask for its terminal's clipboard, and gives the answer it would send.
fn clipboard_answer(core: &mut Core) -> ClientMsg {
    let client = &mut core.clients[0];
    client.caps.clipboard_read = true;
    client.reads = 7;
    let view = client.view;
    core.app_mut().with_view(view, App::ask_for_clipboard);
    ClientMsg::ClipboardAnswer {
        id: 7,
        picture: Some(picture()),
    }
}

/// Whatever a state window sends goes by what it shows, not its actions alone (codex-review
/// on 09adc8a0c, 11): Desktop's paste and drop, raw keys and text, the clipboard's answer and
/// a command by its name or shortcut change nothing in a file a page hides, keep no copy of
/// what wasn't put anywhere, and what was pasted or dropped is said to have gone nowhere.
#[test]
fn nothing_a_window_sends_changes_a_file_its_page_hides() {
    let raw = |label: &str| {
        let command = |c| ClientMsg::Command(c);
        match label {
            "typed text" => ClientMsg::Input(Input::Text("zz".into())),
            "a key" => ClientMsg::Input(Input::Key {
                key: Key::Char('z'),
                mods: Mods::default(),
                repeat: false,
            }),
            "Run" => command(WireCommand::Run("Edit: Duplicate Line".into())),
            "Run Undo" => command(WireCommand::Run("Edit: Undo".into())),
            _ => command(WireCommand::Shortcut("Edit: Undo".into())),
        }
    };
    let mut wrong = Vec::new();
    for page in PAGES {
        for what in 0..13 {
            let (_dir, mut core, mut client, _) = edited();
            let root = root_of(&core);
            put_over(&mut core, &mut client, page);
            let text = buffer_text(&core, "long.txt");
            let (label, msg, told) = match what {
                n @ 0..7 => {
                    let (label, msg) = pastes(&root).swap_remove(n);
                    (label, msg, true)
                }
                7 => ("the clipboard's answer", clipboard_answer(&mut core), true),
                n => {
                    let label = ["typed text", "a key", "Run", "Run Undo", "Shortcut"][n - 8];
                    (label, raw(label), false)
                }
            };
            client.state.window.said = None;
            client.send(&msg);
            settle(&mut core, &mut [&mut client]);
            let same = buffer_text(&core, "long.txt") == text;
            let kept = root.join(crate::app::PASTED).exists();
            let said = client.state.window.said.clone();
            let says = (said.as_ref()).is_some_and(|s| s.contains("behind a page"));
            if !same || kept || (told && !says) {
                wrong.push(format!(
                    "{page}, {label}: unchanged {same}, a copy kept {kept}, said {said:?}"
                ));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// With no page over the file, the client addresses its own paste. A raw
/// clipboard answer from an old window must still leave the file alone.
#[test]
fn what_a_window_pastes_and_drops_lands_in_a_file_it_shows() {
    let mut wrong = Vec::new();
    for what in 0..8 {
        let (_dir, mut core, mut client, _) = edited();
        let root = root_of(&core);
        let text = buffer_text(&core, "long.txt");
        let (label, msg) = match what {
            7 => {
                let raw = clipboard_answer(&mut core);
                client.send(&raw);
                settle(&mut core, &mut [&mut client]);
                assert_eq!(buffer_text(&core, "long.txt"), text);
                (
                    "the clipboard's answer",
                    ClientMsg::Paste(Paste::Picture(picture())),
                )
            }
            n => pastes(&root).swap_remove(n),
        };
        let state = &mut client.state;
        let out = match msg {
            ClientMsg::Paste(paste) => {
                state
                    .window
                    .paste_data(&mut state.replica, paste, &cellix_render::CellMeasure)
            }
            ClientMsg::Drop { x, y, items } => {
                state.window.drop_items(&mut state.replica, (x, y), &items)
            }
            _ => unreachable!(),
        };
        client.out(out);
        settle(&mut core, &mut [&mut client]);
        if buffer_text(&core, "long.txt") == text {
            wrong.push(label);
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// Review asked for by its name or its key opens in the window that asked, and neither opens
/// nor closes the workspace's own, which frame windows draw.
#[test]
fn review_run_by_its_name_or_key_is_that_windows_own() {
    const NAME: &str = "Git: Review Changes";
    for (by, open) in [("Run", false), ("Run", true), ("Shortcut", false)] {
        let (_dir, mut core, mut client, _) = edited();
        if open {
            core.app_mut().run(cellix_input::Command::OpenDiff);
        }
        client.send(&ClientMsg::Command(match by {
            "Run" => WireCommand::Run(NAME.into()),
            _ => WireCommand::Shortcut(NAME.into()),
        }));
        settle(&mut core, &mut [&mut client]);
        assert_eq!(core.app().frame_review_open(), open, "{by}, open {open}");
        assert!(client.state.window.review.id.is_some(), "{by}, open {open}");
    }
}

/// A raw key from a state window never acts on a page only frame windows show.
#[test]
fn a_raw_key_never_reaches_the_workspaces_own_review() {
    let (_dir, mut core, mut client, _) = edited();
    core.app_mut().run(cellix_input::Command::OpenDiff);
    settle(&mut core, &mut [&mut client]);
    client.send(&ClientMsg::Input(Input::Key {
        key: Key::Esc,
        mods: Mods::default(),
        repeat: false,
    }));
    settle(&mut core, &mut [&mut client]);
    assert!(core.app().frame_review_open(), "it closed a frame's Review");
}

/// The words that refuse a raw key name the page in the way and that it's another window's,
/// and answer no action of the window's own: its serials start at 1, and this one's is 0.
#[test]
fn a_refused_raw_key_says_which_page_of_another_window_is_in_the_way() {
    use cellix_input::Command;
    for (command, page) in [
        (Command::OpenDiff, "Review"),
        (Command::ShowAgentTask, "Task"),
    ] {
        let (_dir, mut core, mut client, _) = edited();
        core.app_mut().run(command);
        settle(&mut core, &mut [&mut client]);
        client.send(&ClientMsg::Input(Input::Key {
            key: Key::Esc,
            mods: Mods::default(),
            repeat: false,
        }));
        settle(&mut core, &mut [&mut client]);
        let said = client.state.window.said.clone().unwrap_or_default();
        assert!(
            said.contains(&format!("{page} is open in another window")),
            "{page}: {said:?}"
        );
    }
}

/// Steps the server without the window reading anything, until `done`.
fn unread(core: &mut Core, done: impl Fn(&mut Core) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(60);
    while !done(core) {
        assert!(Instant::now() < deadline, "the workspace never got there");
        core.step(Instant::now());
        std::thread::sleep(Duration::from_millis(5));
    }
    for _ in 0..3 {
        core.step(Instant::now());
    }
}

/// A page the server takes away hides the file until the window has taken that in (18): what
/// was sent from the old screen is refused, and what's sent after lands.
#[test]
fn a_page_taken_away_hides_the_file_until_the_window_has_applied_it() {
    for page in ["Settings", "Review"] {
        let (_dir, mut core, mut client, id) = edited();
        put_over(&mut core, &mut client, page);
        let view = core.clients[0].view;
        core.app_mut().with_view(view, |app| match page {
            "Settings" => app.state_settings_close(),
            _ => app.state_close_review(),
        });
        core.stale_all();
        unread(&mut core, |_| true);
        assert!(covered(&client), "{page}: the window hasn't heard");
        let text = buffer_text(&core, "long.txt");
        send(&mut client, id, insert("early "));
        for _ in 0..3 {
            core.step(Instant::now());
        }
        assert_eq!(buffer_text(&core, "long.txt"), text, "{page}");
        settle(&mut core, &mut [&mut client]);
        assert!(!covered(&client), "{page}");
        send(&mut client, id, insert("late "));
        settle(&mut core, &mut [&mut client]);
        let now = buffer_text(&core, "long.txt");
        assert!(now.starts_with("late yrow 000"), "{page}: {now:.20}");
    }
}

/// The same as the last change goes from under a Review: its page is still what the window
/// shows, so the file stays hidden, before the window has heard and after, till it's closed.
#[test]
fn a_review_whose_last_change_goes_hides_the_file_till_its_closed() {
    let (dir, mut core, mut client, id) = edited();
    put_over(&mut core, &mut client, "Review");
    super::state_review_tests::git(dir.path(), &["checkout", "-q", "long.txt"]);
    let view = core.clients[0].view;
    unread(&mut core, |core| {
        let shown = (core.app_mut()).with_view(view, |app| app.state_review());
        shown.is_none_or(|(head, _)| head.path.is_empty())
    });
    let text = buffer_text(&core, "long.txt");
    send(&mut client, id, insert("early "));
    for _ in 0..3 {
        core.step(Instant::now());
    }
    assert_eq!(buffer_text(&core, "long.txt"), text, "before it heard");
    settle(&mut core, &mut [&mut client]);
    assert!(covered(&client), "an empty Review is still a page");
    send(&mut client, id, insert("late "));
    settle(&mut core, &mut [&mut client]);
    assert_eq!(buffer_text(&core, "long.txt"), text, "after it heard");
    client.key(Key::Esc, false);
    client.typed("z");
    settle(&mut core, &mut [&mut client]);
    let now = buffer_text(&core, "long.txt");
    assert!(now.starts_with("yzrow 000"), "{now:.20}");
}

/// A page closed and opened again before the server has drawn once (13): the window shows it,
/// it closes, the file takes edits, and it opens again.
#[test]
fn a_page_closed_and_opened_again_in_one_breath_shows_and_closes() {
    for page in ["Settings", "Review"] {
        let (_dir, mut core, mut client, _) = edited();
        put_over(&mut core, &mut client, page);
        let ask = |client: &mut StateClient| match page {
            "Settings" => send(client, SHELL, Action::Command("open_settings".into())),
            _ => ask_for_review(client),
        };
        let first = client.state.window.review.id;
        client.key(Key::Esc, false);
        ask(&mut client);
        settle(&mut core, &mut [&mut client]);
        assert!(covered(&client), "{page} never came back");
        if page == "Review" {
            assert_ne!(client.state.window.review.id, first, "a page of its own");
        }
        client.key(Key::Esc, false);
        client.typed("z");
        settle(&mut core, &mut [&mut client]);
        assert!(!covered(&client), "{page}");
        let text = buffer_text(&core, "long.txt");
        assert!(text.starts_with("yzrow 000"), "{page}: {text:.20}");
        ask(&mut client);
        settle(&mut core, &mut [&mut client]);
        assert!(covered(&client), "{page}, opened a third time");
    }
}

/// `notes.txt` beside `long.txt`, in front of a state window with a letter typed in it.
fn beside() -> (tempfile::TempDir, Core, StateClient) {
    let (dir, mut core, _) = repo(40, 10);
    let root = root_of(&core);
    std::fs::write(root.join("notes.txt"), "one\n").unwrap();
    core.app_mut().open(&root.join("long.txt")).unwrap();
    core.app_mut().open(&root.join("notes.txt")).unwrap();
    let mut client = StateClient::attach(&mut core, (120, 30));
    settle(&mut core, &mut [&mut client]);
    client.typed("y");
    settle(&mut core, &mut [&mut client]);
    assert_eq!(buffer_text(&core, "notes.txt"), "yone\n");
    (dir, core, client)
}

/// Undo in a state window is of the file it shows (16): a hunk discarded in a frame window's
/// Review stays discarded, for that window's own Undo to put back.
#[test]
fn undo_in_a_state_window_leaves_a_frames_discarded_hunk() {
    let (_dir, mut core, mut client) = beside();
    let long = root_of(&core).join("long.txt");
    let mut frame = FrameClient::attach(&mut core, (120, 40));
    frame.settle(&mut core);
    frame.key(&mut core, Key::Char('g'), true);
    let before = std::fs::read_to_string(&long).unwrap();
    let shown = text_of(frame.mirror.grid());
    let (y, line) = (shown.lines().enumerate())
        .find(|(_, line)| line.contains("[Discard]"))
        .unwrap_or_else(|| panic!("{shown}"));
    let x = line[..line.find("[Discard]").unwrap()].chars().count();
    for kind in [MouseKind::Left, MouseKind::Up] {
        let (x, y) = (x as f32 + 1.5, y as f32 + 0.5);
        let mods = Mods::default();
        let steps = 1;
        #[rustfmt::skip]
        frame.send(&mut core, Input::Mouse { kind, steps, x, y, mods });
    }
    frame.typed(&mut core, "no");
    frame.key(&mut core, Key::Enter, false);
    let discarded = std::fs::read_to_string(&long).unwrap();
    assert_ne!(discarded, before, "{}", text_of(frame.mirror.grid()));

    settle(&mut core, &mut [&mut client]);
    client.key(Key::Char('z'), true);
    settle(&mut core, &mut [&mut client]);
    let now = std::fs::read_to_string(&long).unwrap();
    assert_eq!(now, discarded, "the frame's hunk was put back");
    assert_eq!(buffer_text(&core, "notes.txt"), "one\n", "its own undone");
    frame.settle(&mut core);
    frame.key(&mut core, Key::Char('z'), true);
    assert_eq!(std::fs::read_to_string(&long).unwrap(), before);
}

/// The same of the comments: an action on them in another window stays done.
#[test]
fn undo_in_a_state_window_leaves_the_comments_as_they_are() {
    let (_dir, mut core, mut client) = beside();
    core.app_mut().do_to_comments();
    client.key(Key::Char('z'), true);
    settle(&mut core, &mut [&mut client]);
    assert!(core.app().comments_wait_for_undo(), "it undid the comments");
    assert_eq!(buffer_text(&core, "notes.txt"), "one\n", "its own undone");
}

/// Desktop opens and closes Compass's page by the summary it's sent: the file is hidden from
/// when the window has taken that in to when it has taken in that the page went, unless it
/// closed the page itself.
#[test]
fn compass_on_desktop_hides_the_file_as_its_window_heard() {
    let (_dir, mut core, mut client, id) = edited();
    core.clients[0].kind = ClientKind::Desktop;
    let view = core.clients[0].view;
    core.app_mut()
        .with_view(view, |app| app.view.desktop = true);
    let show = |open| ClientMsg::Command(WireCommand::ShowCompass(open));
    let starts = |core: &Core, with: &str| {
        let text = buffer_text(core, "long.txt");
        assert!(text.starts_with(with), "{with}: {text:.24}");
    };
    client.send(&show(true));
    unread(&mut core, |_| true);
    send(&mut client, id, insert("a"));
    unread(&mut core, |_| true);
    starts(&core, "ayrow 000");
    // A summary waits its turn, and the batch after it is what says the window has it.
    let taken = |core: &mut Core, client: &mut StateClient| {
        let end = Instant::now() + Duration::from_millis(600);
        while Instant::now() < end {
            settle(core, &mut [client]);
            std::thread::sleep(Duration::from_millis(5));
        }
    };
    taken(&mut core, &mut client);
    send(&mut client, id, insert("b"));
    settle(&mut core, &mut [&mut client]);
    starts(&core, "ayrow 000");
    // Another way took the page from it.
    (core.app_mut()).with_view(view, |app| app.set_compass_visible(false));
    core.stale_all();
    unread(&mut core, |_| true);
    send(&mut client, id, insert("c"));
    unread(&mut core, |_| true);
    starts(&core, "ayrow 000");
    taken(&mut core, &mut client);
    send(&mut client, id, insert("d"));
    settle(&mut core, &mut [&mut client]);
    starts(&core, "dayrow 000");
    // Opened, and closed by the window itself, by its key.
    client.send(&show(true));
    taken(&mut core, &mut client);
    let replica = &client.state.replica;
    client.state.window.show_compass(replica, true);
    client.key(Key::Char('w'), true);
    assert!(!covered(&client));
    send(&mut client, id, insert("e"));
    settle(&mut core, &mut [&mut client]);
    starts(&core, "edayrow 000");
}

/// What the server sent a window, handed over a message at a time, or lost. Where it's
/// Desktop's, a summary that says something new of Compass opens or closes its page, as
/// Desktop does.
#[derive(Default)]
struct Held {
    msgs: std::collections::VecDeque<ServerMsg>,
    /// Compass, as the last summary it took said, whatever became of that summary since
    /// (Desktop hands each on): one with nothing new changes nothing.
    compass: Option<bool>,
    /// It opened Compass by a summary, and hasn't taken the batch after it.
    opening: bool,
}

impl Held {
    fn hear(&mut self, client: &mut StateClient) {
        while let Some(msg) = client.conn.try_recv() {
            self.msgs.push_back(msg);
        }
    }

    /// Hands the next message over.
    fn next(&mut self, client: &mut StateClient) {
        let Some(msg) = self.msgs.pop_front() else {
            return;
        };
        if let ServerMsg::Summary(summary) = &msg {
            if self.compass != Some(summary.compass) {
                let replica = &client.state.replica;
                client.state.window.show_compass(replica, summary.compass);
                self.opening = summary.compass;
            }
            self.compass = Some(summary.compass);
        }
        if cellix_components::state::Client::wants(&msg) {
            let batch = matches!(msg, ServerMsg::Delta(_) | ServerMsg::Snapshot(_));
            let out = client.state.take(msg);
            let applied = |o: &Out| matches!(o, Out::Send(ClientMsg::Applied { .. }));
            self.opening &= !(batch && out.iter().any(applied));
            client.out(out);
        }
    }

    fn all(&mut self, client: &mut StateClient) {
        self.hear(client);
        while !self.msgs.is_empty() {
            self.next(client);
        }
    }

    /// Loses the next message, where it's a delta.
    fn lose(&mut self) {
        if matches!(self.msgs.front(), Some(ServerMsg::Delta(_))) {
            self.msgs.pop_front();
        }
    }
}

/// A page is over the file from the batch that brought it, as the window took it in, whatever
/// was sent since (codex-review on f0a1f1907, 20): two snapshots one after the other, the
/// first alone taken in, and the act that follows goes by that one.
#[test]
fn a_page_counts_by_the_snapshot_the_window_took_in_not_by_a_later_one() {
    use cellix_wire::state::Object;
    for opens in [true, false] {
        let (_dir, mut core, mut client, id) = edited();
        let view = core.clients[0].view;
        if !opens {
            put_over(&mut core, &mut client, "Review");
        }
        core.app_mut().with_view(view, |app| {
            if opens {
                app.state_open_review();
            } else {
                app.state_close_review();
            }
        });
        // Every batch that tells of it is lost, till a snapshot asked for has it so.
        let (mut held, deadline) = (Held::default(), Instant::now() + Duration::from_secs(60));
        let resync = ClientMsg::Resync(cellix_wire::state::Resync {
            last_good: client.state.replica.seq,
            ids: Vec::new(),
        });
        let tells = |msg: &ServerMsg| {
            let ServerMsg::Snapshot(snapshot) = msg else {
                return false;
            };
            let review = |o: &Object| matches!(o, Object::Diff { .. });
            snapshot.objects.iter().any(review) == opens
        };
        let first = loop {
            assert!(Instant::now() < deadline, "opens {opens}");
            core.stale_all();
            unread(&mut core, |_| true);
            held.hear(&mut client);
            held.msgs.clear();
            client.send(&resync);
            core.step(Instant::now());
            held.hear(&mut client);
            if let Some(at) = held.msgs.iter().position(tells) {
                break held.msgs.remove(at).unwrap();
            }
        };
        // Another is sent before it's taken in.
        client.send(&resync);
        core.step(Instant::now());
        held.hear(&mut client);
        assert!(
            held.msgs.iter().any(tells),
            "a second snapshot, opens {opens}"
        );
        held.msgs = [first].into();
        held.next(&mut client);
        assert_eq!(covered(&client), opens);
        let text = buffer_text(&core, "long.txt");
        send(&mut client, id, insert("now "));
        core.step(Instant::now());
        let taken = buffer_text(&core, "long.txt") != text;
        assert_eq!(taken, !opens, "opens {opens}");
    }
}

/// A Desktop window with an edited file in front.
fn desktop() -> (tempfile::TempDir, Core, StateClient, ObjectId) {
    let (dir, mut core, client, id) = edited();
    core.clients[0].kind = ClientKind::Desktop;
    let view = core.clients[0].view;
    core.app_mut()
        .with_view(view, |app| app.view.desktop = true);
    (dir, core, client, id)
}

/// A Desktop window with Compass's page up, as its summary said, and taken in.
fn desktop_compass() -> (tempfile::TempDir, Core, StateClient, ObjectId, Held) {
    let (dir, mut core, mut client, id) = desktop();
    client.send(&ClientMsg::Command(WireCommand::ShowCompass(true)));
    let mut held = Held::default();
    passing(&mut core, &mut client, &mut held);
    assert!(covered(&client), "Compass never opened");
    (dir, core, client, id, held)
}

/// Two seconds of the server's clock pass, and the window takes all that came.
fn passing(core: &mut Core, client: &mut StateClient, held: &mut Held) {
    let now = Instant::now();
    for quarter in 0..8 {
        core.step(now + Duration::from_millis(250 * quarter));
        held.all(client);
    }
}

/// Desktop's Show Compass put away from outside the window only asks: the page is there till
/// the summary says it went (21). A picture, a path or an edit in between reaches no file, and
/// asked away and back at once, the page never went at all.
#[test]
fn compass_asked_away_on_desktop_hides_the_file_till_the_window_heard() {
    let ask = |open| ClientMsg::Command(WireCommand::ShowCompass(open));
    let mut wrong = Vec::new();
    for what in 0..7 {
        let (_dir, mut core, mut client, _, _held) = desktop_compass();
        let root = root_of(&core);
        let text = buffer_text(&core, "long.txt");
        let (label, msg) = pastes(&root).swap_remove(what);
        client.send(&ask(false));
        client.send(&msg);
        core.step(Instant::now());
        if buffer_text(&core, "long.txt") != text || root.join(crate::app::PASTED).exists() {
            wrong.push(label);
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");

    let (_dir, mut core, mut client, id, mut held) = desktop_compass();
    let text = buffer_text(&core, "long.txt");
    client.send(&ask(false));
    client.send(&ask(true));
    for _ in 0..2 {
        passing(&mut core, &mut client, &mut held);
        assert!(covered(&client), "nothing told it to go");
        send(&mut client, id, insert("under "));
        core.step(Instant::now());
        assert_eq!(buffer_text(&core, "long.txt"), text);
    }
    client.send(&ask(false));
    passing(&mut core, &mut client, &mut held);
    assert!(!covered(&client));
    send(&mut client, id, insert("shown "));
    core.step(Instant::now());
    assert!(buffer_text(&core, "long.txt").starts_with("shown "));
}

/// A paste or a drop while Compass's page is up on Desktop says why it went nowhere (21), and
/// so does one that came before the window had heard that the page opened.
#[test]
fn a_paste_over_desktops_compass_says_why_it_went_nowhere() {
    let mut wrong = Vec::new();
    for heard in [true, false] {
        for what in 0..7 {
            let (_dir, mut core, mut client, _, _held) = desktop_compass();
            let view = core.clients[0].view;
            if !heard {
                (core.app_mut()).with_view(view, |app| app.set_compass_visible(false));
                let mut held = Held::default();
                passing(&mut core, &mut client, &mut held);
                client.send(&ClientMsg::Command(WireCommand::ShowCompass(true)));
            }
            let root = root_of(&core);
            let text = buffer_text(&core, "long.txt");
            let (label, msg) = pastes(&root).swap_remove(what);
            client.state.window.said = None;
            client.send(&msg);
            settle(&mut core, &mut [&mut client]);
            let said = client.state.window.said.clone().unwrap_or_default();
            if !said.contains("nothing was pasted") || buffer_text(&core, "long.txt") != text {
                wrong.push(format!("{label}, heard {heard}: {said:?}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// Pages shown and closed by the server and by the window, batches late, lost and asked for
/// again, in orders drawn from fixed seeds (20 and 21): the server never takes an edit sent
/// while the window showed a page over the file, and takes one once no page is left.
#[test]
fn no_order_of_pages_and_batches_opens_a_hidden_file_or_shuts_one_for_good() {
    for seed in 1..=10u64 {
        let (_dir, mut core, mut client, id, mut held) = desktop_compass();
        let view = core.clients[0].view;
        let mut state = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15);
        let mut random = move |most: u64| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state % most
        };
        let mut now = Instant::now();
        let mut trace = Vec::new();
        for turn in 0..250 {
            let op = random(16);
            trace.push(op);
            match op {
                // Something else changed: a summary with nothing new of Compass.
                12 => core.clients[0].summary = None,
                0 => core.app_mut().with_view(view, |app| {
                    app.state_open_review();
                }),
                1 => core.app_mut().with_view(view, App::state_close_review),
                2 => core.app_mut().with_view(view, App::state_settings_close),
                3 => send(&mut client, SHELL, Action::Command("open_settings".into())),
                4 => send(&mut client, SHELL, Action::Command("open_diff".into())),
                5 | 6 if covered(&client) => client.key(Key::Char('w'), true),
                7 => client.send(&ClientMsg::Command(WireCommand::ShowCompass(true))),
                8 => client.send(&ClientMsg::Command(WireCommand::ShowCompass(false))),
                9 => client.send(&ClientMsg::Resync(cellix_wire::state::Resync {
                    last_good: client.state.replica.seq,
                    ids: Vec::new(),
                })),
                10 => held.lose(),
                11 => {
                    let words = format!("t{turn} ");
                    let over = client.state.window.over();
                    send(&mut client, id, insert(&words));
                    core.step(now);
                    let taken = buffer_text(&core, "long.txt").contains(&words);
                    assert!(
                        over.is_none() || !taken,
                        "seed {seed}, turn {turn}: taken under {over:?}, after {trace:?}"
                    );
                }
                _ => {
                    held.hear(&mut client);
                    held.next(&mut client);
                }
            }
            if random(3) == 0 {
                core.stale_all();
                now += Duration::from_millis(random(400));
                core.step(now);
                held.hear(&mut client);
            }
        }
        // All of them put away, and heard of.
        core.app_mut().with_view(view, |app| {
            app.state_close_review();
            app.state_settings_close();
        });
        client.send(&ClientMsg::Command(WireCommand::ShowCompass(false)));
        let left = |client: &StateClient| client.state.window.over();
        for _ in 0..12 {
            core.stale_all();
            now += Duration::from_millis(300);
            core.step(now);
            held.all(&mut client);
            if left(&client).is_some() {
                client.key(Key::Char('w'), true);
            }
        }
        assert_eq!(left(&client), None, "seed {seed}");
        send(&mut client, id, insert("last "));
        core.step(now);
        assert!(
            buffer_text(&core, "long.txt").starts_with("last "),
            "seed {seed}: refused for good after {trace:?}"
        );
    }
}

/// An agent's proposal waiting in a frame window is never settled from a state window, by a
/// command's name, its shortcut or an act on another file, whatever that window shows
/// (codex-review on f0a1f1907, 19), and the refusal says why.
#[test]
fn a_state_window_never_answers_a_proposal() {
    let mut wrong = Vec::new();
    for (id_of, name) in [
        ("accept_proposal", "Agent: Accept Proposed Change"),
        ("reject_proposal", "Agent: Reject Proposed Change"),
    ] {
        for by in ["Run", "Shortcut", "Act"] {
            for shown in [false, true] {
                let (dir, mut core, mut client, id) = edited();
                // A key of its own, or the shortcut would go nowhere whatever the rule.
                let view = core.clients[0].view;
                let keybindings = [(name.to_string(), vec!["Ctrl+Alt+F9".to_string()])];
                core.app_mut().with_view(view, |app| {
                    app.use_keyboard(cellix_wire::Keyboard {
                        keybindings: keybindings.into(),
                        keymap: None,
                        vscode_imported: None,
                        vscode_found: false,
                        mac: false,
                    });
                    assert!(app.has_shortcut(name), "{name}");
                });
                std::fs::write(dir.path().join("other.txt"), "theirs\n").unwrap();
                let (_caller, answer) =
                    (core.app_mut()).propose_to(Path::new("other.txt"), "changed\n");
                if shown {
                    put_over(&mut core, &mut client, "Review");
                }
                settle(&mut core, &mut [&mut client]);
                client.state.window.said = None;
                match by {
                    "Run" => client.send(&ClientMsg::Command(WireCommand::Run(name.into()))),
                    "Shortcut" => {
                        client.send(&ClientMsg::Command(WireCommand::Shortcut(name.into())));
                    }
                    _ => send(&mut client, id, Action::Command(id_of.into())),
                }
                settle(&mut core, &mut [&mut client]);
                let settled = answer.try_recv();
                let waits = settled == Err(std::sync::mpsc::TryRecvError::Empty);
                let said = client.state.window.said.clone();
                let refused = said
                    .as_deref()
                    .is_some_and(|s| s.contains("so nothing was"));
                if !waits || !refused {
                    wrong.push(format!("{by} {name}, shown {shown}: {settled:?}, {said:?}"));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// Close Tab closes what's in front in that window: the page, however it's asked for, and the
/// file behind it is neither closed nor asked about, changed or not (19).
#[test]
fn close_tab_from_a_state_window_closes_its_page_not_the_file_behind() {
    let mut wrong = Vec::new();
    for page in ["Settings", "Review"] {
        for changed in [true, false] {
            for by in ["Run", "Act"] {
                let (_dir, mut core, mut client, id) = edited();
                if !changed {
                    send(&mut client, id, Action::Save);
                    settle(&mut core, &mut [&mut client]);
                }
                put_over(&mut core, &mut client, page);
                match by {
                    "Run" => client.send(&ClientMsg::Command(WireCommand::Run(
                        "View: Close Tab".into(),
                    ))),
                    _ => send(&mut client, id, Action::Command("close_tab".into())),
                }
                settle(&mut core, &mut [&mut client]);
                let open = core.app().state_buffer(id).is_some();
                let asked = !client.state.replica.questions.is_empty();
                let over = client.state.window.over();
                if !open || asked || over.is_some() {
                    wrong.push(format!(
                        "{by} over {page}, changed {changed}: open {open}, asked {asked}, {over:?}"
                    ));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// Desktop opens Compass by a summary, ahead of the batch after it. From that summary on, the
/// page counts, whatever the App's own view says by then (codex-review on cae95130e, 23): a
/// picture, a path or a drop sent under it reaches no file, and lands once the page went.
#[test]
fn compass_counts_on_desktop_from_the_summary_that_opens_it() {
    let ask = |open| ClientMsg::Command(WireCommand::ShowCompass(open));
    let mut wrong = Vec::new();
    for what in 0..7 {
        let (_dir, mut core, mut client, id) = desktop();
        let mut held = Held::default();
        passing(&mut core, &mut client, &mut held);
        client.send(&ask(true));
        let mut now = Instant::now() + Duration::from_secs(3);
        for _ in 0..40 {
            now += Duration::from_millis(100);
            core.step(now);
            held.hear(&mut client);
        }
        while !covered(&client) {
            assert!(!held.msgs.is_empty(), "no summary opened it");
            held.next(&mut client);
        }
        assert!(held.opening, "the batch after it was taken too");
        let root = root_of(&core);
        let text = buffer_text(&core, "long.txt");
        let (label, msg) = pastes(&root).swap_remove(what);
        client.send(&ask(false));
        client.send(&msg);
        core.step(now);
        if buffer_text(&core, "long.txt") != text || root.join(crate::app::PASTED).exists() {
            wrong.push(label);
            continue;
        }
        for _ in 0..12 {
            now += Duration::from_millis(300);
            core.step(now);
            held.all(&mut client);
        }
        assert!(!covered(&client), "{label}: it never went");
        send(&mut client, id, insert("after "));
        core.step(now);
        assert!(
            buffer_text(&core, "long.txt").starts_with("after "),
            "{label}"
        );
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// What frame window `frame` shows, once it's up to date.
fn seen_by(core: &mut Core, client: &mut StateClient, frame: &mut FrameClient) -> String {
    for _ in 0..3 {
        settle(core, &mut [client]);
        frame.settle(core);
    }
    text_of(frame.mirror.grid())
}

/// Whether frame window `frame`'s bar comes to say `words`: it's drawn again only so often.
fn bar_says(
    core: &mut Core,
    client: &mut StateClient,
    frame: &mut FrameClient,
    words: &str,
) -> bool {
    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline {
        core.stale_all();
        if seen_by(core, client, frame).contains(words) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    false
}

/// Whether raw input from the state window is refused for `page`, up in another window.
fn another_shows(core: &mut Core, client: &mut StateClient, page: &str) -> bool {
    client.state.window.said = None;
    client.send(&ClientMsg::Input(Input::Key {
        key: Key::Esc,
        mods: Mods::default(),
        repeat: false,
    }));
    settle(core, &mut [client]);
    let said = client.state.window.said.clone().unwrap_or_default();
    said.contains(&format!("{page} is open in another window"))
}

/// Settings opened and closed in a state window leaves the Review a frame window shows, and
/// the proposal waiting in it: the frame still shows the change and accepts its very text
/// (codex-review on cae95130e, 24).
#[test]
fn settings_in_a_state_window_leaves_a_frame_windows_review_and_proposal() {
    let named = |name: &str| ClientMsg::Command(WireCommand::Run(name.into()));
    let mut wrong = Vec::new();
    for by in ["Run", "OpenSettings", "Act"] {
        for proposed in [true, false] {
            let (dir, mut core, mut client, _) = edited();
            std::fs::write(dir.path().join("other.txt"), "theirs\n").unwrap();
            let mut frame = FrameClient::attach(&mut core, (120, 40));
            let answer = if proposed {
                Some((core.app_mut()).propose_to(Path::new("other.txt"), "changed by it\n"))
            } else {
                frame.conn.send(&named("Git: Review Changes")).unwrap();
                None
            };
            let shown = if proposed { "changed by it" } else { "Discard" };
            let before = seen_by(&mut core, &mut client, &mut frame);
            assert!(before.contains(shown), "{by}: {before}");
            match by {
                "Run" => client.send(&named("Preferences: Open Settings")),
                "OpenSettings" => client.send(&ClientMsg::Command(WireCommand::OpenSettings(
                    cellix_wire::SettingsScope::Machine,
                ))),
                _ => send(&mut client, SHELL, Action::Command("open_settings".into())),
            }
            settle_until(&mut core, &mut [&mut client], |c| {
                c[0].state.window.settings.is_some()
            });
            client.key(Key::Char('w'), true);
            settle_until(&mut core, &mut [&mut client], |c| {
                c[0].state.window.settings.is_none()
            });
            let after = seen_by(&mut core, &mut client, &mut frame);
            if !after.contains(shown) {
                wrong.push(format!("{by}, proposed {proposed}: gone from the frame"));
            }
            let Some((_caller, answer)) = answer else {
                continue;
            };
            let accept = named("Agent: Accept Proposed Change");
            frame.conn.send(&accept).unwrap();
            seen_by(&mut core, &mut client, &mut frame);
            let got = answer.try_recv();
            if got
                != Ok(vec![
                    "FILE_SAVED".to_string(),
                    "changed by it\n".to_string(),
                ])
            {
                wrong.push(format!("{by}: accepted {got:?}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// What opens a page, a list or a picker only frames can draw is refused from a state window,
/// in words, by every way it can be asked: it would be up there unseen, with nothing to close
/// it, and it closed what a frame window showed (codex-review on cae95130e, 24).
#[test]
fn a_state_window_opens_nothing_only_frames_can_draw() {
    use cellix_input::Command as C;
    let named = |command: C| {
        let found = crate::palette::COMMANDS.iter().find(|(_, c)| *c == command);
        found.map(|(name, _)| ClientMsg::Command(WireCommand::Run((*name).into())))
    };
    let root = |core: &Core| root_of(core).display().to_string();
    let mut wrong = Vec::new();
    for what in 0..6 {
        for by in ["Run", "Wire", "Act"] {
            for theirs in ["", "Review", "Compass"] {
                // Before 1.50 the three setup commands are frame-only too.
                let minor = if what < 3 {
                    cellix_wire::state::SETUP_SINCE - 1
                } else {
                    cellix_wire::MINOR
                };
                let (dir, mut core, mut client, id) = edited_at(minor);
                let (command, wire, act) = match what {
                    0 => (
                        Some(C::SetupProjectHarness),
                        Some(WireCommand::SetupProjectHarness),
                        "setup_project_harness",
                    ),
                    1 => (
                        Some(C::AdoptProjectHarness),
                        Some(WireCommand::AdoptProjectHarness),
                        "adopt_project_harness",
                    ),
                    2 => (
                        Some(C::ManageProjectHarness),
                        Some(WireCommand::ManageProjectHarness),
                        "manage_project_harness",
                    ),
                    3 => (Some(C::OpenWorkspace), Some(WireCommand::OpenWorkspace), ""),
                    4 => (Some(C::ListAgents), None, ""),
                    _ => (None, Some(WireCommand::OpenProjectCompass(root(&core))), ""),
                };
                let mut frame = FrameClient::attach(&mut core, (120, 40));
                std::fs::write(dir.path().join("other.txt"), "theirs\n").unwrap();
                let mut answer = None;
                match theirs {
                    "Review" => {
                        let other = Path::new("other.txt");
                        answer = Some(core.app_mut().propose_to(other, "changed by it\n"));
                    }
                    "Compass" => {
                        let (view, root) = (core.clients[1].view, root_of(&core));
                        core.app_mut()
                            .with_view(view, |app| app.open_project_compass(root));
                    }
                    _ => {}
                }
                seen_by(&mut core, &mut client, &mut frame);
                let label = format!("{what} by {by}, {theirs:?} up");
                if !theirs.is_empty() {
                    assert!(another_shows(&mut core, &mut client, theirs), "{label}");
                }
                // What the bar every frame window shares says, which a refusal is none of.
                let status = "Orchard's own status";
                core.app().say(status);
                assert!(
                    bar_says(&mut core, &mut client, &mut frame, status),
                    "{label}"
                );
                client.state.window.said = None;
                let msg = match by {
                    "Run" => command.and_then(named),
                    "Wire" => wire.map(ClientMsg::Command),
                    _ if act.is_empty() => None,
                    _ => {
                        send(&mut client, id, Action::Command(act.into()));
                        None
                    }
                };
                match msg {
                    Some(msg) => client.send(&msg),
                    None if by == "Act" && !act.is_empty() => {}
                    None => continue,
                }
                settle(&mut core, &mut [&mut client]);
                let said = client.state.window.said.clone().unwrap_or_default();
                if !said.contains("isn't something this window can do yet") {
                    wrong.push(format!("{label}: said {said:?}"));
                }
                let kept = core.app().take_said();
                core.app().say(&kept);
                if kept != status || !bar_says(&mut core, &mut client, &mut frame, status) {
                    wrong.push(format!("{label}: the frame's own status is gone"));
                }
                let view = core.clients[0].view;
                if core.app_mut().with_view(view, |app| app.overlay_is_open()) {
                    wrong.push(format!("{label}: a list is up"));
                }
                for page in ["Review", "Compass", "Set Up"] {
                    if another_shows(&mut core, &mut client, page) != (page == theirs) {
                        wrong.push(format!("{label}: {page} up isn't as it was"));
                    }
                }
                if let Some((_caller, answer)) = answer {
                    let still = answer.try_recv();
                    if still != Err(std::sync::mpsc::TryRecvError::Empty) {
                        wrong.push(format!("{label}: {still:?}"));
                    }
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// Compass closed by its × and asked for again before a summary could say it went: the
/// person's own request is news, so it opens on that one press, and counts as shown.
#[test]
fn compass_asked_for_again_right_after_its_close_opens() {
    for apart in [false, true] {
        let (_dir, mut core, mut client, id, mut held) = desktop_compass();
        let root = root_of(&core);
        let mut now = Instant::now() + Duration::from_secs(3);
        client.key(Key::Char('w'), true);
        assert!(!covered(&client), "closed here");
        if apart {
            core.step(now);
            now += Duration::from_millis(1);
        }
        client.send(&ClientMsg::Command(WireCommand::ShowCompass(true)));
        for _ in 0..12 {
            core.step(now);
            held.all(&mut client);
            now += Duration::from_millis(300);
        }
        assert!(covered(&client), "apart {apart}: it never opened");
        let text = buffer_text(&core, "long.txt");
        let (_, msg) = pastes(&root).swap_remove(1);
        client.send(&msg);
        core.step(now);
        assert_eq!(buffer_text(&core, "long.txt"), text, "apart {apart}");
        client.key(Key::Char('w'), true);
        for _ in 0..12 {
            now += Duration::from_millis(300);
            core.step(now);
            held.all(&mut client);
        }
        assert!(!covered(&client), "apart {apart}: closed again");
        send(&mut client, id, insert("after "));
        core.step(now);
        assert!(buffer_text(&core, "long.txt").starts_with("after "));
    }
}

/// A file opened or closed from a state window leaves the page a frame window shows, and the
/// answers typed into it, and the file is opened or closed all the same (codex-review on
/// cc8f92229, 24).
#[test]
fn a_file_opened_or_closed_in_a_state_window_leaves_a_frames_page() {
    use cellix_input::Command as C;
    let mut wrong = Vec::new();
    for page in ["Set Up", "Compass", "Task"] {
        for by in ["open", "open again", "OpenFile", "close_tab", "Close"] {
            let label = format!("{by}, {page} up");
            let (dir, mut core, mut client, _) = edited();
            std::fs::write(dir.path().join("other.txt"), "theirs\n").unwrap();
            let open = |name: &str| Action::Open(name.into());
            let opened = |core: &Core| {
                let shell = core.app().state_shell();
                shell.tabs.iter().any(|t| t.label == "other.txt")
            };
            // The window's own file, with nothing unsaved, before the page comes up.
            let already = !matches!(by, "open" | "OpenFile");
            if already {
                send(&mut client, SHELL, open("other.txt"));
                settle_until(&mut core, &mut [&mut client], |c| {
                    let tabs = &c[0].state.replica.shell.tabs;
                    tabs.iter().any(|t| t.label == "other.txt")
                });
            }
            let mut frame = FrameClient::attach(&mut core, (120, 40));
            seen_by(&mut core, &mut client, &mut frame);
            let view = core.clients[1].view;
            let root = root_of(&core);
            core.app_mut().with_view(view, |app| match page {
                "Set Up" => app.run(C::SetupProjectHarness),
                "Compass" => app.open_project_compass(root),
                _ => app.run(C::ShowAgentTask),
            });
            let typed = "Orchard ripens";
            if page == "Set Up" {
                frame.typed(&mut core, typed);
                assert!(
                    bar_says(&mut core, &mut client, &mut frame, typed),
                    "{label}"
                );
            }
            assert!(another_shows(&mut core, &mut client, page), "{label}");
            let shell = &client.state.replica.shell;
            let id = (shell.tabs.iter().find(|t| t.label == "other.txt")).map(|t| t.id);
            match by {
                "open" | "open again" => send(&mut client, SHELL, open("other.txt")),
                "OpenFile" => client.send(&ClientMsg::Command(WireCommand::OpenFile(
                    "other.txt".into(),
                ))),
                "close_tab" => send(
                    &mut client,
                    id.unwrap(),
                    Action::Command("close_tab".into()),
                ),
                _ => send(&mut client, id.unwrap(), Action::Close),
            }
            settle(&mut core, &mut [&mut client]);
            if opened(&core) != !matches!(by, "close_tab" | "Close") {
                wrong.push(format!("{label}: the window's own file"));
            }
            if !another_shows(&mut core, &mut client, page) {
                wrong.push(format!("{label}: the page is gone"));
            }
            if page == "Set Up" && !bar_says(&mut core, &mut client, &mut frame, typed) {
                wrong.push(format!("{label}: the answers are gone"));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}
