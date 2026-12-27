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
