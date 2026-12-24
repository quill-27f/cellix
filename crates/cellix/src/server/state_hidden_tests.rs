//! The server's half of one rule (codex-review on #134's first slice, 1, 4 and 5): nothing
//! that acts on a file gets through unless that file's pane is drawn. A window keeps its own
//! input from a file a page hides; what one sends all the same, the server refuses.

use super::state_harness::*;
use super::state_review_tests::{ask_for_review, repo};
use super::*;
use cellix_wire::WireCommand;
use cellix_wire::state::{Action, ObjectId, Outcome, Reply, SHELL};

const PAGES: [&str; 3] = ["Settings", "Compass", "Review"];

/// `long.txt` in front of a window, with an edit to undo and to save.
fn edited() -> (tempfile::TempDir, Core, StateClient, ObjectId) {
    let (dir, mut core, _) = repo(40, 10);
    let path = dunce::canonicalize(dir.path()).unwrap().join("long.txt");
    core.app_mut().open(&path).unwrap();
    let mut client = StateClient::attach(&mut core, (120, 30));
    settle(&mut core, &mut [&mut client]);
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
            let refused = reply.as_ref().is_some_and(|r| {
                r.outcome == Outcome::Rejected
                    && (r.correction.as_ref()).is_some_and(|c| c.contains("behind a page"))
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
