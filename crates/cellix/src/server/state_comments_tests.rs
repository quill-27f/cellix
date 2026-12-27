//! The comments on the state route (1.64) through the real codec: a window that reads them
//! is sent them whole once, then a thread at a time as they change, a move with no body; one
//! from before is never sent them; a batch it missed is repaired whole.

use super::state_harness::*;
use super::*;
use cellix_review::threads::Thread;
use cellix_wire::comments;

/// A comment on a file no editor holds, so the server's own following of the file in front
/// never moves it: these tests move it as an edit would.
fn thread(id: u32, line: usize, quote: &str, text: &str) -> Thread {
    Thread {
        id,
        file: "closed.md".into(),
        line,
        quote: quote.into(),
        text: text.into(),
        ..Thread::default()
    }
}

/// A workspace with a file and two comments on it.
fn commented() -> (tempfile::TempDir, Core) {
    let (dir, mut core) = core_with(&[("notes.md", "one\ntwo\nthree\n")]);
    let threads = core.app_mut().threads_for_test();
    threads.push(thread(1, 1, "one", "Say which one."));
    threads.push(thread(2, 3, "three", "Three of what?"));
    (dir, core)
}

/// The threads the window holds, as the server has them.
fn held(client: &StateClient) -> Vec<Thread> {
    let shown = client
        .state
        .replica
        .comments
        .as_ref()
        .expect("comments held");
    (shown.threads.iter()).map(|c| c.thread.clone()).collect()
}

/// Steps until a change to the comments came: one made with no event goes at the server's
/// next tick, as one read again from its file does.
fn settle_change(core: &mut Core, client: &mut StateClient) {
    let before = client.comment_changes.len();
    settle_until(core, &mut [client], |c| c[0].comment_changes.len() > before);
}

/// Steps past the server's next tick, which sends what changed with no event.
fn past_a_tick(core: &mut Core, client: &mut StateClient) {
    settle(core, &mut [&mut *client]);
    std::thread::sleep(std::time::Duration::from_millis(600));
    settle(core, &mut [client]);
}

fn revisions(client: &StateClient) -> Vec<(u32, u64)> {
    let shown = client
        .state
        .replica
        .comments
        .as_ref()
        .expect("comments held");
    shown.order_of()
}

#[test]
fn comments_come_whole_once_then_a_thread_at_a_time() {
    let (_dir, mut core) = commented();
    let mut client = StateClient::attach_at(&mut core, (100, 30), comments::SINCE);
    settle(&mut core, &mut [&mut client]);
    assert!(
        client.state.replica.kinds.iter().any(|k| k == "Comments"),
        "{:?}",
        client.state.replica.kinds
    );
    assert_eq!(held(&client), core.app_mut().threads_for_test().clone());
    let first = revisions(&client);
    assert!(client.comment_changes.is_empty(), "nothing changed yet");

    // An agent resolves the second: its body comes, with a revision of its own, and the
    // first's doesn't.
    core.app_mut().threads_for_test()[1].resolved = true;
    settle_change(&mut core, &mut client);
    let (change, _) = client.comment_changes.last().expect("a change came");
    assert_eq!(
        (change.threads.iter())
            .map(|c| c.thread.id)
            .collect::<Vec<_>>(),
        vec![2]
    );
    assert!(change.moved.is_empty(), "{change:?}");
    assert_eq!(held(&client), core.app_mut().threads_for_test().clone());
    let now = revisions(&client);
    assert_eq!(now[0], first[0], "the first is as it was");
    assert!(now[1].1 > first[1].1, "{first:?} then {now:?}");

    // A line typed above the first moves it: only where it stands comes, no body, and no
    // revision of its own changes.
    let count = client.comment_changes.len();
    core.app_mut().threads_for_test()[0].line = 2;
    settle_change(&mut core, &mut client);
    assert_eq!(client.comment_changes.len(), count + 1);
    let (change, _) = client.comment_changes.last().unwrap();
    assert!(change.threads.is_empty(), "{change:?}");
    assert!(change.order.is_none(), "{change:?}");
    assert_eq!(change.moved.len(), 1, "{change:?}");
    assert_eq!(held(&client)[0].line, 2);
    assert_eq!(revisions(&client), now);

    // Nothing changed: nothing comes, at a tick or between.
    let count = client.comment_changes.len();
    past_a_tick(&mut core, &mut client);
    assert_eq!(client.comment_changes.len(), count);

    // A new one, and one deleted.
    {
        let threads = core.app_mut().threads_for_test();
        threads.remove(0);
        threads.push(thread(3, 2, "two", "Two is fine."));
    }
    settle_change(&mut core, &mut client);
    let (change, _) = client.comment_changes.last().unwrap();
    assert!(change.order.is_some(), "{change:?}");
    assert_eq!(
        (change.threads.iter())
            .map(|c| c.thread.id)
            .collect::<Vec<_>>(),
        vec![3]
    );
    assert_eq!(held(&client), core.app_mut().threads_for_test().clone());
}

#[test]
fn a_window_before_1_64_is_never_sent_the_comments() {
    let (_dir, mut core) = commented();
    let before = comments::SINCE - 1;
    let mut client = StateClient::attach_at(&mut core, (100, 30), before);
    settle(&mut core, &mut [&mut client]);
    assert!(
        !client.state.replica.kinds.iter().any(|k| k == "Comments"),
        "{:?}",
        client.state.replica.kinds
    );
    core.app_mut().threads_for_test()[1].resolved = true;
    past_a_tick(&mut core, &mut client);
    assert!(client.state.replica.comments.is_none());
    assert!(client.comment_changes.is_empty());
}

/// A batch lost on the way is asked for again whole, and a thread that didn't change in the
/// meantime keeps its revision: a press the window composed on it still matches.
#[test]
fn a_lost_change_is_repaired_whole_and_unchanged_threads_keep_their_revisions() {
    let (_dir, mut core) = commented();
    let mut client = StateClient::attach_at(&mut core, (100, 30), comments::SINCE);
    settle(&mut core, &mut [&mut client]);
    let first = revisions(&client);

    client.drop_next = true;
    core.app_mut().threads_for_test()[1].text = "Three of what, exactly?".into();
    settle_until(&mut core, &mut [&mut client], |c| !c[0].drop_next);
    // The next batch says one was missed, and the window asks for all of it again.
    core.app_mut().threads_for_test()[0].line = 2;
    settle_until(&mut core, &mut [&mut client], |c| {
        c[0].state.replica.comments.as_ref().is_some_and(|s| {
            s.threads.len() == 2 && s.threads[1].thread.text == "Three of what, exactly?"
        })
    });
    assert_eq!(held(&client), core.app_mut().threads_for_test().clone());
    let now = revisions(&client);
    assert_eq!(now[0], first[0], "moved, not changed");
    assert!(now[1].1 > first[1].1);
}

/// A batch whose only change to the comments is one thread's line is small: no thread's
/// words go again. The number is this test's expectation, and PROGRESS says it.
#[test]
fn a_move_among_a_hundred_threads_sends_one_anchor() {
    let (_dir, mut core) = core_with(&[("notes.md", "one\ntwo\nthree\n")]);
    {
        let threads = core.app_mut().threads_for_test();
        for id in 1..=100 {
            let words = format!("Comment {id}, with words enough to weigh something on the wire.");
            threads.push(thread(id, 1, "one", &words));
        }
    }
    let mut client = StateClient::attach_at(&mut core, (100, 30), comments::SINCE);
    settle(&mut core, &mut [&mut client]);
    core.app_mut().threads_for_test()[50].line = 2;
    settle_change(&mut core, &mut client);
    let (change, bytes) = client.comment_changes.last().expect("the move came");
    assert_eq!(change.moved.len(), 1);
    assert!(change.threads.is_empty());
    assert!(*bytes < 160, "a move took {bytes} bytes");
}

fn in_view() -> (tempfile::TempDir, Core) {
    let (dir, mut core) = commented();
    for thread in core.app_mut().threads_for_test() {
        thread.file = "notes.md".into();
    }
    (dir, core)
}

fn panel(client: &mut StateClient, command: cellix_input::Command) {
    let state = &mut client.state;
    let out = state
        .window
        .command(&mut state.replica, command, &cellix_render::CellMeasure)
        .expect("panel command");
    client.out(out);
}

#[test]
fn the_comments_order_and_the_resolved_fold_belong_to_one_state_window() {
    use cellix_input::Command::ShowComments;
    let (_dir, mut core) = in_view();
    let mut a = StateClient::attach(&mut core, (134, 43));
    let mut b = StateClient::attach(&mut core, (134, 43));
    settle(&mut core, &mut [&mut a, &mut b]);
    panel(&mut a, ShowComments);
    settle(&mut core, &mut [&mut a, &mut b]);
    assert!(
        a.grid.text().contains("Three of what?"),
        "{}",
        a.grid.text()
    );
    assert!(!b.grid.text().contains("Three of what?"));
    panel(&mut b, ShowComments);
    press_word(&mut a, "Document order");
    settle(&mut core, &mut [&mut a, &mut b]);
    press_word(&mut a, "Newest first");
    settle(&mut core, &mut [&mut a, &mut b]);
    let first = |c: &StateClient| {
        let text = c.grid.text();
        text.find("Say which one.").unwrap() < text.find("Three of what?").unwrap()
    };
    assert!(!first(&a) && first(&b));
    press_word(&mut b, "Resolve");
    settle(&mut core, &mut [&mut a, &mut b]);
    assert!(core.app_mut().threads_for_test()[0].resolved);
    press_word(&mut a, "Show 1 resolved");
    settle(&mut core, &mut [&mut a, &mut b]);
    assert!(a.grid.text().contains("Say which one."));
    assert!(!b.grid.text().contains("Say which one."));
    press_word(&mut a, "Reopen");
    settle(&mut core, &mut [&mut a, &mut b]);
    assert!(!core.app_mut().threads_for_test()[0].resolved);
    assert!(!first(&a) && first(&b));
}

#[test]
fn a_resolution_cannot_apply_to_a_comment_edited_since_the_press() {
    let (_dir, mut core) = in_view();
    let mut client = StateClient::attach(&mut core, (134, 43));
    settle(&mut core, &mut [&mut client]);
    panel(&mut client, cellix_input::Command::ShowComments);
    settle(&mut core, &mut [&mut client]);
    press_word(&mut client, "Resolve");
    core.app_mut().threads_for_test()[0].text = "Changed by another reviewer".into();
    settle(&mut core, &mut [&mut client]);
    assert!(
        core.app_mut()
            .threads_for_test()
            .iter()
            .all(|t| !t.resolved)
    );
    assert!(
        client.grid.text().contains("Changed by another reviewer"),
        "{}",
        client.grid.text()
    );
    assert!(
        client.grid.text().contains("That comment has changed"),
        "{}",
        client.grid.text()
    );
}

#[test]
fn compact_comments_and_ports_keep_their_tabs_and_never_type_in_the_hidden_editor() {
    use cellix_input::Command::{ShowComments, ShowPorts};
    let (_dir, mut core) = in_view();
    let mut client = StateClient::attach(&mut core, (64, 32));
    settle(&mut core, &mut [&mut client]);
    let id = client.state.window.active().unwrap();
    panel(&mut client, ShowPorts);
    settle(&mut core, &mut [&mut client]);
    panel(&mut client, ShowComments);
    settle(&mut core, &mut [&mut client]);
    assert!(
        client.grid.text().contains("Say which one."),
        "{}",
        client.grid.text()
    );
    press_word(&mut client, "Say which one.");
    settle(&mut core, &mut [&mut client]);
    assert!(
        client.grid.text().contains("Resolve"),
        "{}",
        client.grid.text()
    );
    client.typed("hidden");
    let out = client
        .state
        .paste("never insert", &cellix_render::CellMeasure);
    client.out(out);
    press_word(&mut client, "Ports");
    settle(&mut core, &mut [&mut client]);
    assert!(!client.grid.text().contains("Say which one."));
    client.key(cellix_wire::Key::Esc, false);
    settle(&mut core, &mut [&mut client]);
    assert!(client.grid.text().contains("Say which one."));
    client.key(cellix_wire::Key::Esc, false);
    settle(&mut core, &mut [&mut client]);
    assert!(!client.grid.text().contains("Say which one."));
    assert_eq!(
        core.app().state_buffer(id).unwrap().text(),
        "one\ntwo\nthree\n"
    );
}

#[test]
fn a_comment_in_a_state_window_selects_its_distant_wrapped_quote_in_that_window_only() {
    let source = format!("{}lake α few\r\n  words here\r\n", "old\r\n".repeat(2400));
    let (_dir, mut core) = core_with(&[("notes.md", &source)]);
    let mut t = thread(8, 2401, "α few words", "Check spacing");
    t.file = "notes.md".into();
    core.app_mut().threads_for_test().push(t);
    let mut a = StateClient::attach(&mut core, (130, 32));
    let mut b = StateClient::attach(&mut core, (130, 32));
    settle(&mut core, &mut [&mut a, &mut b]);
    panel(&mut a, cellix_input::Command::ShowComments);
    settle(&mut core, &mut [&mut a, &mut b]);
    let id = a.state.window.active().unwrap();
    assert!(a.state.replica.doc(id).unwrap().line(2400).is_none());
    press_word(&mut a, "Check spacing");
    settle(&mut core, &mut [&mut a, &mut b]);
    assert_eq!(
        a.state.window.selected_text(&a.state.replica).as_deref(),
        Some("α few\r\n  words")
    );
    assert_eq!(b.state.window.selected_text(&b.state.replica), None);
    a.typed("test");
    settle(&mut core, &mut [&mut a, &mut b]);
    assert_eq!(
        core.app().state_buffer(id).unwrap().text(),
        source.replace("α few\r\n  words", "test")
    );
}
