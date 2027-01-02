//! The comments on the state route (1.64) through the real codec: a window that reads them
//! is sent them whole once, then a thread at a time as they change, a move with no body; one
//! from before is never sent them; a batch it missed is repaired whole.

use super::state_harness::*;
use super::*;
use cellix_review::threads::Thread;
use cellix_wire::comments;

/// A comment on a file no editor holds, so the server's own following of the file in front
/// never moves it: these tests move it as an edit would.
pub(super) fn thread(id: u32, line: usize, quote: &str, text: &str) -> Thread {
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

/// In a window too short for the pane to stand under the file, it covers it.
#[test]
fn compact_comments_and_ports_keep_their_tabs_and_never_type_in_the_hidden_editor() {
    use cellix_input::Command::{ShowComments, ShowPorts};
    let (_dir, mut core) = in_view();
    let mut client = StateClient::attach(&mut core, (64, 16));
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
    // As source from the start: a page has the whole file, and its far line is to be unread.
    core.app_mut().run(cellix_input::Command::MarkdownPreview);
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

/// Shows the file as its source, where a caret's rows are the file's lines.
fn show_source(core: &mut Core, client: &mut StateClient) {
    panel(client, cellix_input::Command::MarkdownPreview);
    settle(core, &mut [client]);
}

fn comments_window(core: &mut Core) -> StateClient {
    let mut client = StateClient::attach(core, (138, 46));
    settle(core, &mut [&mut client]);
    panel(&mut client, cellix_input::Command::ShowComments);
    settle(core, &mut [&mut client]);
    client
}

#[test]
fn a_state_reply_stays_local_until_enter_and_never_types_in_the_document() {
    use cellix_wire::Key;
    let (_dir, mut core) = in_view();
    let mut a = comments_window(&mut core);
    let mut b = comments_window(&mut core);
    let id = a.state.window.active().unwrap();
    press_word(&mut a, "Reply");
    a.typed("One ");
    let client = &mut a.state;
    let out = client.window.drop_items(
        &mut client.replica,
        (43.0, 3.0),
        &[cellix_wire::Dropped::Text("do not insert".into())],
    );
    assert!(out.is_empty());
    let pasted = a.state.paste("line\nsecond", &cellix_render::CellMeasure);
    a.out(pasted);
    settle(&mut core, &mut [&mut a, &mut b]);
    assert!(a.grid.text().contains("second"), "{}", a.grid.text());
    assert!(!b.grid.text().contains("second"));
    assert!(core.app_mut().threads_for_test()[0].replies.is_empty());
    assert_eq!(
        core.app().state_buffer(id).unwrap().text(),
        "one\ntwo\nthree\n"
    );
    a.key(Key::Enter, false);
    a.key(Key::Enter, false);
    settle(&mut core, &mut [&mut a, &mut b]);
    let replies = &core.app_mut().threads_for_test()[0].replies;
    assert_eq!(replies.len(), 1);
    assert_eq!(replies[0].text, "One line\nsecond");
    assert!(b.grid.text().contains("second"));
    assert_eq!(
        core.app().state_buffer(id).unwrap().text(),
        "one\ntwo\nthree\n"
    );
}

#[test]
fn a_changed_comment_keeps_an_unsent_state_reply_available_to_copy() {
    use cellix_wire::Key;
    let (_dir, mut core) = in_view();
    let mut a = comments_window(&mut core);
    press_word(&mut a, "Reply");
    a.typed("my draft :rocke");
    a.key(Key::Enter, false);
    core.app_mut().threads_for_test()[0].text = "Changed in another window".into();
    settle(&mut core, &mut [&mut a]);
    assert!(core.app_mut().threads_for_test()[0].replies.is_empty());
    assert!(
        a.grid.text().contains("my draft :rocke"),
        "{}",
        a.grid.text()
    );
    assert!(
        a.grid.text().contains("Comment changed"),
        "{}",
        a.grid.text()
    );
    assert!(!a.grid.text().contains("Enter sends"));
    a.key(Key::Char('a'), true);
    a.key(Key::Char('c'), true);
    settle(&mut core, &mut [&mut a]);
    assert_eq!(a.copied.last().map(String::as_str), Some("my draft :rocke"));
    a.key(Key::Enter, false);
    settle(&mut core, &mut [&mut a]);
    assert!(core.app_mut().threads_for_test()[0].replies.is_empty());
    a.key(Key::Esc, false);
    settle(&mut core, &mut [&mut a]);
    assert!(!a.grid.text().contains("my draft :rocke"));
    assert!(a.grid.text().contains("Changed in another window"));
}

#[test]
fn a_state_comment_edit_changes_only_its_original_thread() {
    use cellix_wire::Key;
    let (_dir, mut core) = in_view();
    let mut a = comments_window(&mut core);
    if !a.grid.text().contains("Edit") {
        press_word(&mut a, "⋯");
    }
    press_word(&mut a, "Edit");
    a.key(Key::Char('a'), true);
    a.typed("Just the first");
    press_word(&mut a, "Evidence");
    a.key(Key::Enter, false);
    settle(&mut core, &mut [&mut a]);
    let threads = core.app_mut().threads_for_test();
    assert_eq!(threads[0].text, "Just the first");
    assert_eq!(threads[0].kind, "Evidence");
    assert_eq!(threads[1].text, "Three of what?");
    assert!(threads[0].replies.is_empty());
}

#[test]
fn reconnecting_keeps_a_state_reply_for_copying_but_never_submits_it_again() {
    use cellix_wire::Key;
    let (_dir, mut core) = in_view();
    let mut first = comments_window(&mut core);
    press_word(&mut first, "Reply");
    first.typed("words to keep");
    let kept = first.state.kept();
    let mut back = StateClient::attach(&mut core, (138, 46));
    back.state = cellix_components::state::Client::resuming((138, 46), kept)
        .with_card_markdown(&crate::card_page::Pages);
    settle(&mut core, &mut [&mut back]);
    assert!(
        back.grid.text().contains("words to keep"),
        "{}",
        back.grid.text()
    );
    back.key(Key::Enter, false);
    settle(&mut core, &mut [&mut back]);
    assert!(core.app_mut().threads_for_test()[0].replies.is_empty());
    assert!(back.grid.text().contains("words to keep"));
    back.key(Key::Char('a'), true);
    back.key(Key::Char('c'), true);
    assert_eq!(
        back.copied.last().map(String::as_str),
        Some("words to keep")
    );
}

fn change_words(client: &mut StateClient, mode: comments::Write, text: &str) {
    use cellix_wire::state::{Act, Action, COMMENTS};
    let card = client
        .state
        .replica
        .comments
        .as_ref()
        .unwrap()
        .card(1)
        .unwrap();
    client.send(&cellix_wire::ClientMsg::Act(Act {
        epoch: client.state.replica.epoch,
        serial: client.state.replica.through + 1,
        target: COMMENTS,
        revision: card.revision,
        action: Action::Comment {
            thread: 1,
            press: comments::Press::Write {
                kind: None,
                mode,
                text: text.into(),
            },
        },
    }));
}

#[test]
fn a_state_edit_of_a_reply_refuses_identical_replacement_words_and_other_authors() {
    use cellix_review::threads::{Reply, YOU};
    let (_dir, mut core) = in_view();
    core.app_mut().threads_for_test()[0].replies =
        vec![Reply::new(YOU, "old"), Reply::new("agent", "theirs")];
    let mut client = comments_window(&mut core);
    change_words(&mut client, comments::Write::EditReply(0), "new");
    let old = &mut core.app_mut().threads_for_test()[0].replies[0];
    old.id = Default::default();
    settle(&mut core, &mut [&mut client]);
    assert_eq!(core.app_mut().threads_for_test()[0].replies[0].text, "old");
    change_words(&mut client, comments::Write::EditReply(1), "mine");
    settle(&mut core, &mut [&mut client]);
    assert_eq!(
        core.app_mut().threads_for_test()[0].replies[1].text,
        "theirs"
    );
    change_words(&mut client, comments::Write::EditReply(0), "revised");
    settle(&mut core, &mut [&mut client]);
    assert_eq!(
        core.app_mut().threads_for_test()[0].replies[0].text,
        "revised"
    );
}

#[test]
fn replying_on_a_remote_card_keeps_a_local_draft_and_never_rewrites_posted_words() {
    use cellix_review::threads::Remote;
    let (_dir, mut core) = in_view();
    core.app_mut().threads_for_test()[0].remote = Some(Remote::posted("on-doc", 12));
    let mut client = comments_window(&mut core);
    change_words(&mut client, comments::Write::Edit, "changed");
    settle(&mut core, &mut [&mut client]);
    assert_eq!(core.app_mut().threads_for_test()[0].text, "Say which one.");
    change_words(&mut client, comments::Write::Reply, "private reply");
    settle(&mut core, &mut [&mut client]);
    let replies = &core.app_mut().threads_for_test()[0].replies;
    assert_eq!(replies.len(), 1);
    assert_eq!(replies[0].text, "private reply");
    assert!(replies[0].remote.as_ref().unwrap().unposted());
}

#[test]
fn double_click_on_a_word_in_a_state_reply_copies_only_that_word() {
    let (_dir, mut core) = in_view();
    let mut client = comments_window(&mut core);
    press_word(&mut client, "Reply");
    client.typed("One canal bridge");
    press_word(&mut client, "canal");
    press_word(&mut client, "canal");
    client.key(cellix_wire::Key::Char('c'), true);
    assert_eq!(client.copied.last().map(String::as_str), Some("canal"));
}

#[test]
fn a_state_comment_completes_an_emoji_name_only_while_typing() {
    use cellix_wire::Key;
    let (_dir, mut core) = in_view();
    let mut a = comments_window(&mut core);
    press_word(&mut a, "Reply");
    a.typed(":rocke");
    a.key(Key::Tab, false);
    a.typed(" :rocket: ");
    a.input(cellix_wire::Input::Text(":rocket:".into()));
    a.key(Key::Enter, false);
    settle(&mut core, &mut [&mut a]);
    assert_eq!(
        core.app_mut().threads_for_test()[0].replies[0].text,
        "🚀 🚀 :rocket:"
    );
}

#[test]
fn typing_during_a_state_reply_save_keeps_the_new_words_for_copying() {
    use cellix_wire::Key;
    let (_dir, mut core) = in_view();
    let mut a = comments_window(&mut core);
    press_word(&mut a, "Reply");
    a.typed("First");
    a.key(Key::Enter, false);
    a.typed(" and second");
    settle(&mut core, &mut [&mut a]);
    a.key(Key::Char('a'), true);
    a.key(Key::Char('c'), true);
    a.key(Key::Enter, false);
    settle(&mut core, &mut [&mut a]);
    assert_eq!(
        a.copied.last().map(String::as_str),
        Some("First and second")
    );
    let replies = &core.app_mut().threads_for_test()[0].replies;
    assert_eq!(replies.len(), 1);
    assert_eq!(replies[0].text, "First");
}

fn open_delete(a: &mut StateClient) {
    if !a.grid.text().contains("Delete") {
        press_word(a, "⋯");
    }
    press_word(a, "Delete");
}

#[test]
fn a_state_comment_deletion_confirms_and_offers_undo_in_just_its_own_window() {
    use cellix_wire::Key;
    let (_dir, mut core) = in_view();
    let mut a = comments_window(&mut core);
    let mut b = comments_window(&mut core);
    open_delete(&mut a);
    settle(&mut core, &mut [&mut a, &mut b]);
    assert!(
        a.grid.text().contains("Delete comment #1?"),
        "{}",
        a.grid.text()
    );
    assert!(!b.grid.text().contains("Delete comment #1?"));
    a.key(Key::Enter, false);
    settle(&mut core, &mut [&mut a, &mut b]);
    assert!(!a.grid.text().contains("Delete comment #1?"));
    assert_eq!(held(&a).len(), 2);
    open_delete(&mut a);
    settle(&mut core, &mut [&mut a, &mut b]);
    a.key(Key::Char('y'), false);
    settle(&mut core, &mut [&mut a, &mut b]);
    assert_eq!(held(&b).len(), 1, "{}", a.grid.text());
    assert_eq!(held(&b)[0].id, 2);
    assert!(!b.grid.text().contains("Undo"));
    press_word(&mut a, "Undo");
    settle(&mut core, &mut [&mut a, &mut b]);
    assert_eq!(held(&b).len(), 2);
    assert_eq!(held(&b)[0].text, "Say which one.");
}

#[test]
fn state_delete_refuses_an_early_answer_and_a_comment_changed_in_another_window() {
    use cellix_wire::state::{Act, Action};
    let (_dir, mut core) = in_view();
    let mut a = comments_window(&mut core);
    let mut b = comments_window(&mut core);
    open_delete(&mut a);
    settle(&mut core, &mut [&mut a, &mut b]);
    let target = a
        .state
        .replica
        .comments
        .as_ref()
        .unwrap()
        .checks
        .deleting
        .as_ref()
        .unwrap()
        .id;
    let answer = |client: &mut StateClient, ms: u32| {
        client.send(&cellix_wire::ClientMsg::Act(Act {
            epoch: client.state.replica.epoch,
            serial: client.state.replica.through + 1,
            target,
            revision: 0,
            action: Action::AnswerSeen { index: 0, ms },
        }));
    };
    answer(&mut a, 299);
    answer(&mut b, 310);
    settle(&mut core, &mut [&mut a, &mut b]);
    assert_eq!(held(&a).len(), 2);
    assert!(a.grid.text().contains("Delete comment #1?"));
    change_words(&mut b, comments::Write::Edit, "New words");
    settle(&mut core, &mut [&mut a, &mut b]);
    answer(&mut a, 310);
    settle(&mut core, &mut [&mut a, &mut b]);
    assert_eq!(held(&a).len(), 2);
    assert_eq!(held(&a)[0].text, "New words");
    assert!(!a.grid.text().contains("Delete comment #1?"));
}

#[test]
fn a_state_undo_never_takes_back_another_windows_newer_edit() {
    let (_dir, mut core) = in_view();
    let mut a = comments_window(&mut core);
    let mut b = comments_window(&mut core);
    if !a.grid.text().contains("Edit") {
        press_word(&mut a, "⋯");
    }
    press_word(&mut a, "Edit");
    a.key(cellix_wire::Key::Char('a'), true);
    a.typed("First edit");
    a.key(cellix_wire::Key::Enter, false);
    settle(&mut core, &mut [&mut a, &mut b]);
    assert!(a.grid.text().contains("Undo"));
    assert!(!b.grid.text().contains("Undo"));
    change_words(&mut b, comments::Write::Edit, "Later edit");
    settle(&mut core, &mut [&mut b]);
    let through = a.state.replica.through;
    press_word(&mut a, "Undo");
    settle(&mut core, &mut [&mut a, &mut b]);
    assert!(a.state.replica.through > through);
    assert_eq!(held(&a)[0].text, "Later edit");
    assert!(!a.grid.text().contains("Undo"));
    assert!(b.grid.text().contains("Undo"));
}

#[test]
fn deleting_a_posted_reply_from_state_only_removes_it_here_and_can_be_undone() {
    use cellix_review::threads::{Remote, Reply};
    let (_dir, mut core) = in_view();
    let mut reply = Reply::new("other", "posted reply");
    reply.remote = Some(Remote::posted("on-doc", 12));
    core.app_mut().threads_for_test()[0].replies = vec![reply, Reply::new("agent", "keep this")];
    let mut a = comments_window(&mut core);
    let (x, y) = (0..a.grid.height())
        .find_map(|y| {
            let line = a.grid.row_text(y);
            line.find("posted reply")
                .map(|i| (line[..i].chars().count(), y))
        })
        .unwrap();
    a.input(cellix_wire::Input::Mouse {
        kind: cellix_wire::MouseKind::Move,
        x: x as f32 + 0.5,
        y: y as f32 + 0.5,
        steps: 1,
        mods: Default::default(),
    });
    press_word(&mut a, "Delete");
    settle(&mut core, &mut [&mut a]);
    assert!(
        a.grid.text().contains("Delete reply 1 on #1?"),
        "{}",
        a.grid.text()
    );
    assert!(
        a.grid.text().contains("Sync can bring"),
        "{}",
        a.grid.text()
    );
    a.key(cellix_wire::Key::Char('y'), false);
    settle(&mut core, &mut [&mut a]);
    let threads = held(&a);
    assert_eq!(threads[0].replies.len(), 1);
    assert_eq!(threads[0].replies[0].text, "keep this");
    press_word(&mut a, "Undo");
    settle(&mut core, &mut [&mut a]);
    let threads = held(&a);
    assert_eq!(threads[0].replies.len(), 2);
    assert_eq!(threads[0].replies[0].text, "posted reply");
    assert_eq!(
        threads[0].replies[0].remote,
        Some(Remote::posted("on-doc", 12))
    );
}

#[test]
fn copying_a_state_comment_uses_the_visible_words_and_refuses_a_replaced_card() {
    let (_dir, mut core) = in_view();
    let mut a = comments_window(&mut core);
    press_word(&mut a, "⋯");
    press_word(&mut a, "Copy");
    assert_eq!(a.copied, ["Say which one."]);
    press_word(&mut a, "⋯");
    core.app_mut().threads_for_test()[0].text = "Other words".into();
    // With no input to the server, the replacement goes on its next tick.
    settle_until(&mut core, &mut [&mut a], |clients| {
        held(clients[0])[0].text == "Other words"
    });
    press_word(&mut a, "Copy");
    assert_eq!(a.copied, ["Say which one."]);
    assert_eq!(held(&a)[0].text, "Other words");
}

#[test]
fn successive_state_undos_restore_a_deleted_edit_then_the_original_words() {
    use cellix_wire::Key;
    let (_dir, mut core) = in_view();
    let mut a = comments_window(&mut core);
    if !a.grid.text().contains("Edit") {
        press_word(&mut a, "⋯");
    }
    press_word(&mut a, "Edit");
    a.key(Key::Char('a'), true);
    a.typed("Revised");
    a.key(Key::Enter, false);
    settle(&mut core, &mut [&mut a]);
    assert_eq!(held(&a)[0].text, "Revised");
    open_delete(&mut a);
    settle(&mut core, &mut [&mut a]);
    a.key(Key::Char('y'), false);
    settle(&mut core, &mut [&mut a]);
    assert_eq!(held(&a).len(), 1);
    press_word(&mut a, "Undo");
    settle(&mut core, &mut [&mut a]);
    assert_eq!(held(&a)[0].text, "Revised");
    assert!(a.grid.text().contains("Ctrl+Z"), "{}", a.grid.text());
    a.key(Key::Char('z'), true);
    settle(&mut core, &mut [&mut a]);
    assert_eq!(held(&a)[0].text, "Say which one.");
}

fn received(dir: &tempfile::TempDir, name: &str) -> String {
    std::fs::read_to_string(dir.path().join(name)).unwrap_or_default()
}

#[test]
fn sending_a_state_card_uses_that_windows_agent_then_only_the_rest_wait() {
    let (dir, mut core) = in_view();
    core.app_mut()
        .start_stand_in("Codex", "printf FIRST; exec cat > first.txt");
    core.app_mut()
        .start_stand_in("Claude Code", "printf SECOND; exec cat > second.txt");
    let mut a = StateClient::attach(&mut core, (164, 48));
    let mut b = StateClient::attach(&mut core, (164, 48));
    settle_until(&mut core, &mut [&mut a, &mut b], |c| {
        c.iter().all(|w| w.state.replica.shell.programs.len() == 2)
    });
    press_word(&mut a, "Codex");
    press_word(&mut b, "Claude");
    settle(&mut core, &mut [&mut a, &mut b]);
    assert_ne!(a.state.window.side.active, b.state.window.side.active);
    panel(&mut a, cellix_input::Command::ShowComments);
    panel(&mut b, cellix_input::Command::ShowComments);
    settle(&mut core, &mut [&mut a, &mut b]);
    assert!(
        a.grid.text().contains("Send 2 to Codex"),
        "{}",
        a.grid.text()
    );
    assert!(
        b.grid.text().contains("Send 2 to Claude Code"),
        "{}",
        b.grid.text()
    );
    press_word(&mut a, "Send to Codex");
    press_word(&mut a, "Send to Codex");
    settle(&mut core, &mut [&mut a, &mut b]);
    assert_eq!(held(&a)[0].told, Some(0), "{}", a.grid.text());
    assert!(held(&a)[1].waiting());
    settle_until(&mut core, &mut [&mut a, &mut b], |_| {
        received(&dir, "first.txt").contains("Say which one.")
    });
    let first = received(&dir, "first.txt");
    assert_eq!(first.matches("Say which one.").count(), 1);
    assert!(!first.contains("Three of what?"));
    assert!(received(&dir, "second.txt").is_empty());
    press_word(&mut b, "Send 1 to Claude Code");
    settle(&mut core, &mut [&mut a, &mut b]);
    assert!(!held(&b)[1].waiting(), "{}", b.grid.text());
    settle_until(&mut core, &mut [&mut a, &mut b], |_| {
        received(&dir, "second.txt").contains("Three of what?")
    });
    assert!(!received(&dir, "second.txt").contains("Say which one."));
}

#[test]
fn checking_a_review_in_a_state_window_hands_over_only_the_documents_eligible_cards() {
    let (dir, mut core) = in_view();
    let threads = core.app_mut().threads_for_test();
    threads[1].for_plan = true;
    threads.push(thread(3, 1, "other", "Private to another file"));
    core.app_mut()
        .start_stand_in("Codex", "printf READY; exec cat > heard.txt");
    let mut a = comments_window(&mut core);
    press_word(&mut a, "Check My Review");
    settle(&mut core, &mut [&mut a]);
    assert_eq!(held(&a)[0].told, Some(0), "{}", a.grid.text());
    settle_until(&mut core, &mut [&mut a], |_| {
        received(&dir, "heard.txt").contains("Say which one.")
    });
    let prompt = received(&dir, "heard.txt");
    assert_eq!(prompt.matches("Say which one.").count(), 1);
    assert!(
        !prompt.contains("Three of what?") && !prompt.contains("Private to another file"),
        "{prompt}"
    );
    assert!(held(&a)[1].for_plan);
    assert!(held(&a)[2].waiting());
}

#[test]
fn changed_comments_are_never_sent_by_a_stale_state_button() {
    let (dir, mut core) = in_view();
    core.app_mut()
        .start_stand_in("Codex", "printf READY; exec cat > heard.txt");
    let mut a = comments_window(&mut core);
    let through = a.state.replica.through;
    press_word(&mut a, "Send to Codex ");
    core.app_mut().threads_for_test()[0].text = "New words not seen".into();
    settle(&mut core, &mut [&mut a]);
    assert!(
        a.state.replica.through > through,
        "no send pressed: {}",
        a.grid.text()
    );
    assert!(held(&a).iter().all(Thread::waiting));
    assert!(received(&dir, "heard.txt").is_empty());
    assert!(
        a.replies
            .iter()
            .any(|r| r.outcome == cellix_wire::state::Outcome::Conflict),
        "replies: {:?}",
        a.replies
    );
}

/// Sending one comment goes by that comment: another that changed as the press was on its way,
/// sent to the window already or not, doesn't turn it down. Its own change does.
#[test]
fn one_comment_is_sent_whatever_happened_to_another() {
    use cellix_wire::comments::{Destination, Press, SendWhat};
    use cellix_wire::state::{Act, Action, COMMENTS, Outcome};
    for (changed, sent) in [(1, true), (1, false), (0, true), (0, false)] {
        let (dir, mut core) = in_view();
        core.app_mut()
            .start_stand_in("Codex", "printf READY; exec cat > heard.txt");
        let mut a = comments_window(&mut core);
        let program = &a.state.replica.shell.programs[0];
        let to = Destination::Program {
            id: program.id,
            serial: program.serial,
            name: program.name.clone(),
        };
        let first = held(&a)[0].id;
        // As the card's button sends it, by the list the window shows.
        let act = cellix_wire::ClientMsg::Act(Act {
            epoch: a.state.replica.epoch,
            serial: 1_000,
            target: COMMENTS,
            revision: a.state.replica.comments.as_ref().unwrap().revision,
            action: Action::Comment {
                thread: first,
                press: Press::Deliver {
                    to,
                    what: SendWhat::One,
                },
            },
        });
        core.app_mut().threads_for_test()[changed].text = "New words not seen".into();
        if sent {
            settle_change(&mut core, &mut a);
            assert_eq!(held(&a)[changed].text, "New words not seen");
        }
        a.send(&act);
        settle(&mut core, &mut [&mut a]);
        let case = format!("changed {changed}, sent {sent}: {:?}", a.replies);
        let refused = a.replies.iter().any(|r| r.outcome == Outcome::Conflict);
        assert_eq!(refused, changed == 0, "{case}");
        assert_eq!(held(&a)[0].waiting(), changed == 0, "{case}");
        assert!(held(&a)[1].waiting(), "{case}");
        if changed == 1 {
            settle_until(&mut core, &mut [&mut a], |_| {
                received(&dir, "heard.txt").contains("Say which one.")
            });
        }
        let heard = received(&dir, "heard.txt");
        assert_eq!(heard.matches("Say which one.").count(), changed, "{case}");
        assert!(!heard.contains("New words"), "{case}");
    }
}

#[test]
fn starting_an_agent_from_a_state_card_delivers_only_after_its_own_program_is_ready() {
    let (dir, mut core) = in_view();
    let program = dir.path().join("comment-agent");
    crate::test_program::write_program(
        &program,
        "#!/bin/sh\necho COMMENT_AGENT\nexec cat > heard.txt\n",
    )
    .unwrap();
    core.app_mut()
        .stand_in_for_agents(&program.display().to_string());
    let mut a = comments_window(&mut core);
    let mut b = comments_window(&mut core);
    // The card also says "Send to Agent starts one." Aim at the button
    // followed by the gap before Reply, regardless of the prose wrapping.
    press_word(&mut a, "Send to Agent  ");
    press_word(&mut a, "Open Codex");
    settle(&mut core, &mut [&mut a, &mut b]);
    assert!(a.state.window.side.active.is_some(), "{}", a.grid.text());
    assert!(b.state.window.side.active.is_none());
    assert!(held(&a)[0].waiting());
    assert!(received(&dir, "heard.txt").is_empty());
    settle_until(&mut core, &mut [&mut a, &mut b], |clients| {
        assert!(clients[0].replies.is_empty(), "{:?}", clients[0].replies);
        received(&dir, "heard.txt").contains("Say which one.")
    });
    settle(&mut core, &mut [&mut a, &mut b]);
    assert!(!held(&b)[0].waiting());
    assert!(held(&b)[1].waiting());
    assert!(!received(&dir, "heard.txt").contains("Three of what?"));
    let area = a.state.window.layout().side.unwrap().body;
    let id = a.state.window.side.active.unwrap();
    assert_eq!(
        core.app().state_session(id).unwrap().size(),
        (area.w, area.h)
    );
}

#[test]
fn editing_a_comment_during_state_agent_startup_cancels_the_delivery() {
    let (dir, mut core) = in_view();
    let program = dir.path().join("comment-agent");
    crate::test_program::write_program(
        &program,
        "#!/bin/sh\necho COMMENT_AGENT\nexec cat > heard.txt\n",
    )
    .unwrap();
    core.app_mut()
        .stand_in_for_agents(&program.display().to_string());
    let mut a = comments_window(&mut core);
    // The card also says "Send to Agent starts one." Aim at the button
    // followed by the gap before Reply, regardless of the prose wrapping.
    press_word(&mut a, "Send to Agent  ");
    press_word(&mut a, "Open Codex");
    settle(&mut core, &mut [&mut a]);
    assert!(a.state.window.side.active.is_some());
    core.app_mut().threads_for_test()[0].text = "Do not deliver".into();
    settle_until(&mut core, &mut [&mut a], |c| !c[0].replies.is_empty());
    assert!(a.replies.iter().any(|r| {
        r.correction
            .as_deref()
            .is_some_and(|s| s.contains("Nothing sent"))
    }));
    assert!(held(&a)[0].waiting());
    assert!(received(&dir, "heard.txt").is_empty());
}

#[test]
fn the_state_review_commands_work_even_with_the_comments_tab_closed() {
    let (dir, mut core) = in_view();
    core.app_mut()
        .start_stand_in("Codex", "printf READY; exec cat > heard.txt");
    let mut a = StateClient::attach(&mut core, (150, 42));
    settle(&mut core, &mut [&mut a]);
    panel(&mut a, cellix_input::Command::SendToAgent);
    settle(&mut core, &mut [&mut a]);
    assert!(!held(&a).iter().any(Thread::waiting), "{}", a.grid.text());
    settle_until(&mut core, &mut [&mut a], |_| {
        received(&dir, "heard.txt").contains("Three of what?")
    });
    let first = received(&dir, "heard.txt");
    assert_eq!(first.matches("Say which one.").count(), 1);
    panel(&mut a, cellix_input::Command::CheckReview);
    settle_until(&mut core, &mut [&mut a], |c| {
        assert!(c[0].replies.is_empty(), "{:?}", c[0].replies);
        received(&dir, "heard.txt")
            .matches("Three of what?")
            .count()
            == 2
    });
}

#[test]
fn sending_comments_does_not_submit_a_prompt_being_typed_in_another_window() {
    let (dir, mut core) = in_view();
    core.app_mut().start_stand_in(
        "Codex",
        "printf WAITING_FOR_INPUT; exec cat > agent-input.txt",
    );
    let mut a = StateClient::attach(&mut core, (160, 46));
    let mut b = comments_window(&mut core);
    settle_until(&mut core, &mut [&mut a, &mut b], |c| {
        c[0].grid.text().contains("WAITING_FOR_INPUT")
    });
    press_word(&mut a, "Codex");
    a.typed("unfinished");
    settle_until(&mut core, &mut [&mut a, &mut b], |clients| {
        clients[0].grid.text().contains("unfinished")
    });
    assert!(a.grid.text().contains("unfinished"), "{}", a.grid.text());
    press_word(&mut b, "Send 2 to Codex");
    settle(&mut core, &mut [&mut a, &mut b]);
    assert!(
        b.replies.iter().any(|r| r
            .correction
            .as_deref()
            .is_some_and(|s| s.contains("Finish typing"))),
        "{:?}",
        b.replies
    );
    assert!(held(&b).iter().all(Thread::waiting));
    assert!(received(&dir, "agent-input.txt").is_empty());
}

#[test]
fn a_state_comment_send_refuses_a_mismatched_program_identity() {
    use cellix_wire::state::{Act, Action, COMMENTS};
    let (dir, mut core) = in_view();
    core.app_mut()
        .start_stand_in("Codex", "printf READY; exec cat > agent-input.txt");
    let mut a = comments_window(&mut core);
    let replica = &a.state.replica;
    let p = &replica.shell.programs[0];
    a.send(&cellix_wire::ClientMsg::Act(Act {
        epoch: replica.epoch,
        serial: replica.through + 1,
        target: COMMENTS,
        revision: replica.comments.as_ref().unwrap().revision,
        action: Action::Comment {
            thread: 1,
            press: comments::Press::Deliver {
                to: comments::Destination::Program {
                    id: p.id,
                    serial: p.serial + 1,
                    name: p.name.clone(),
                },
                what: comments::SendWhat::One,
            },
        },
    }));
    settle(&mut core, &mut [&mut a]);
    assert!(a.replies.iter().any(|r| {
        r.correction
            .as_deref()
            .is_some_and(|s| s.contains("recipient"))
    }));
    assert!(held(&a).iter().all(Thread::waiting));
    assert!(received(&dir, "agent-input.txt").is_empty());
}

fn check_workspace(answer: &str) -> (tempfile::TempDir, Core) {
    let (dir, mut core) = in_view();
    crate::app::holding_stand_in(dir.path(), answer);
    core.app_mut()
        .check_programs_for_test(&dir.path().join("bin"));
    (dir, core)
}

fn finish_checks(dir: &tempfile::TempDir) {
    std::fs::write(dir.path().join("go"), "").unwrap();
}

// Skip the header's Validate All and Polish All. On narrow cards the
// individual buttons are in the card's menu.
fn check_card(client: &mut StateClient, action: &str) {
    let locate = |client: &StateClient| {
        (0..client.grid.height()).find_map(|y| {
            let row = client.grid.row_text(y);
            let x = row.find(action)?;
            let suffix = &row[x + action.len()..];
            (!suffix.starts_with(" All") && !suffix.starts_with(" failed"))
                .then(|| (row[..x].chars().count(), y))
        })
    };
    if locate(client).is_none() {
        press_word(client, "⋯");
    }
    let (x, y) =
        locate(client).unwrap_or_else(|| panic!("missing {action} in {}", client.grid.text()));
    for kind in [cellix_wire::MouseKind::Left, cellix_wire::MouseKind::Up] {
        client.input(cellix_wire::Input::Mouse {
            kind,
            x: x as f32 + 0.5,
            y: y as f32 + 0.5,
            steps: 1,
            mods: Default::default(),
        });
    }
}

#[test]
fn validating_a_state_card_shows_progress_and_dismissal_can_be_undone_only_by_its_window() {
    let (dir, mut core) = check_workspace("Holds up (Clarity): It needs a noun.");
    let mut a = comments_window(&mut core);
    let mut b = comments_window(&mut core);
    check_card(&mut a, "Validate");
    settle(&mut core, &mut [&mut a, &mut b]);
    assert!(b.grid.text().contains("Validating"), "{}", b.grid.text());
    finish_checks(&dir);
    settle_until(&mut core, &mut [&mut a, &mut b], |c| {
        held(c[0])[0].validation.is_some()
    });
    assert!(
        b.grid.text().contains("It needs a noun."),
        "{}",
        b.grid.text()
    );
    assert_eq!(held(&a)[0].text, "Say which one.");
    press_word(&mut b, "Dismiss");
    settle(&mut core, &mut [&mut a, &mut b]);
    assert!(held(&a)[0].validation.is_none());
    assert!(
        a.state
            .replica
            .comments
            .as_ref()
            .unwrap()
            .checks
            .undo_token
            .is_none()
    );
    press_word(&mut b, "Undo");
    settle(&mut core, &mut [&mut a, &mut b]);
    assert!(held(&a)[0].validation.is_some());
    assert_eq!(crate::app::held_runs(dir.path()), 1);
}

#[test]
fn polishing_a_state_card_only_changes_the_words_on_use_this() {
    let (dir, mut core) = check_workspace("Please name one.");
    let mut a = comments_window(&mut core);
    let mut b = comments_window(&mut core);
    finish_checks(&dir);
    check_card(&mut a, "Polish");
    settle_until(&mut core, &mut [&mut a, &mut b], |c| {
        held(c[1])[0].polished.is_some()
    });
    assert_eq!(held(&b)[0].text, "Say which one.");
    press_word(&mut a, "Use This");
    settle(&mut core, &mut [&mut a, &mut b]);
    assert_eq!(held(&b)[0].text, "Please name one.");
    press_word(&mut a, "Undo");
    settle(&mut core, &mut [&mut a, &mut b]);
    assert_eq!(held(&b)[0].text, "Say which one.");
    press_word(&mut b, "Keep Mine");
    settle(&mut core, &mut [&mut a, &mut b]);
    let first = &held(&a)[0];
    assert_eq!(first.text, "Say which one.");
    assert!(first.polished.is_none());
}

#[test]
fn state_validate_all_takes_only_the_listed_document_and_stop_leaves_started_checks_to_finish() {
    let (dir, mut core) = check_workspace("Holds up (Clarity): It needs a noun.");
    let threads = core.app_mut().threads_for_test();
    threads.push(thread(3, 3, "three", "Not listed"));
    let mut fourth = thread(4, 3, "three", "After the first two.");
    fourth.file = "notes.md".into();
    threads.push(fourth);
    let mut a = comments_window(&mut core);
    let mut b = comments_window(&mut core);
    press_word(&mut a, "Validate All");
    settle(&mut core, &mut [&mut a, &mut b]);
    assert!(
        b.grid.text().contains("Validating 2 of 3"),
        "{}",
        b.grid.text()
    );
    press_word(&mut b, "Stop");
    settle(&mut core, &mut [&mut a, &mut b]);
    finish_checks(&dir);
    settle_until(&mut core, &mut [&mut a, &mut b], |c| {
        c[0].state
            .replica
            .comments
            .as_ref()
            .unwrap()
            .checks
            .bulk
            .is_none()
    });
    assert_eq!(crate::app::held_runs(dir.path()), 2);
    assert_eq!(
        held(&b)
            .iter()
            .filter(|t| t.validation.is_some())
            .map(|t| t.id)
            .collect::<Vec<_>>(),
        [1, 2]
    );
}

#[test]
fn state_polish_all_respects_the_windows_category_and_skips_changed_queued_words() {
    let (dir, mut core) = check_workspace("A shorter question?");
    let threads = core.app_mut().threads_for_test();
    for (id, kind) in [(3, "Clarity"), (4, "Evidence")] {
        let mut t = thread(id, 3, "three", "One more.");
        t.file = "notes.md".into();
        t.kind = kind.into();
        threads.push(t);
    }
    threads[0].kind = "Clarity".into();
    threads[1].kind = "Clarity".into();
    let mut a = comments_window(&mut core);
    let mut b = comments_window(&mut core);
    press_word(&mut a, "Clarity 3");
    press_word(&mut a, "Polish All");
    settle(&mut core, &mut [&mut a, &mut b]);
    assert!(
        a.grid.text().contains("Polishing 2 of 3"),
        "{}",
        a.grid.text()
    );
    assert!(b.grid.text().contains("Evidence 1"), "{}", b.grid.text());
    core.app_mut().threads_for_test()[2].text = "New words not approved for sending".into();
    finish_checks(&dir);
    settle_until(&mut core, &mut [&mut a, &mut b], |c| {
        c[0].state
            .replica
            .comments
            .as_ref()
            .unwrap()
            .checks
            .bulk
            .is_none()
    });
    assert_eq!(crate::app::held_runs(dir.path()), 2);
    assert_eq!(
        held(&b)
            .iter()
            .filter(|t| t.polished.is_some())
            .map(|t| t.id)
            .collect::<Vec<_>>(),
        [1, 2]
    );
}

#[test]
fn stale_state_check_buttons_never_send_replacement_words_to_the_agent() {
    let (dir, mut core) = check_workspace("A shorter question?");
    let mut a = comments_window(&mut core);
    let mut b = comments_window(&mut core);
    finish_checks(&dir);
    let through = a.state.replica.through;
    check_card(&mut a, "Polish");
    press_word(&mut b, "Validate All");
    core.app_mut().threads_for_test()[0].text = "A private change".into();
    settle(&mut core, &mut [&mut a, &mut b]);
    assert!(a.state.replica.through > through);
    for client in [&a, &b] {
        assert!(
            client
                .replies
                .iter()
                .any(|r| r.outcome == cellix_wire::state::Outcome::Rejected
                    && r.correction
                        .as_deref()
                        .is_some_and(|why| why.contains("changed"))),
            "{:?}",
            client.replies
        );
    }
    assert_eq!(crate::app::held_runs(dir.path()), 0);
}

#[test]
fn polishing_a_state_reply_uses_the_thread_for_context_and_replaces_only_that_reply() {
    use cellix_review::threads::{Reply, YOU};
    let (dir, mut core) = check_workspace("Just the first one.");
    let t = &mut core.app_mut().threads_for_test()[0];
    t.author = "another reviewer".into();
    t.replies
        .push(Reply::new(YOU, "I meant the very first one."));
    let mut a = comments_window(&mut core);
    let mut b = comments_window(&mut core);
    finish_checks(&dir);
    check_card(&mut a, "Polish");
    settle_until(&mut core, &mut [&mut a, &mut b], |c| {
        held(c[0])[0].replies[0].polished.is_some()
    });
    let prompt = std::fs::read_to_string(dir.path().join("bin/claude.prompt.1")).unwrap();
    assert!(
        prompt.contains("Say which one.") && prompt.contains("I meant the very first one."),
        "{prompt}"
    );
    press_word(&mut a, "Use This");
    settle(&mut core, &mut [&mut a, &mut b]);
    let first = &held(&b)[0];
    assert_eq!(first.text, "Say which one.");
    assert_eq!(first.replies[0].text, "Just the first one.");
}

#[test]
fn an_old_stop_button_cannot_stop_a_different_state_check_batch() {
    use cellix_wire::state::{Act, Action, COMMENTS, Outcome};
    let (dir, mut core) = check_workspace("Holds up (Clarity): It needs a noun.");
    let mut a = comments_window(&mut core);
    let mut b = comments_window(&mut core);
    press_word(&mut a, "Validate All");
    settle(&mut core, &mut [&mut a, &mut b]);
    let first = b
        .state
        .replica
        .comments
        .as_ref()
        .unwrap()
        .checks
        .bulk
        .as_ref()
        .unwrap()
        .serial;
    finish_checks(&dir);
    settle_until(&mut core, &mut [&mut a, &mut b], |c| {
        c[0].state
            .replica
            .comments
            .as_ref()
            .unwrap()
            .checks
            .bulk
            .is_none()
    });
    std::fs::remove_file(dir.path().join("go")).unwrap();
    press_word(&mut a, "Polish All");
    settle(&mut core, &mut [&mut a, &mut b]);
    let shown = b.state.replica.comments.as_ref().unwrap();
    assert_ne!(shown.checks.bulk.as_ref().unwrap().serial, first);
    b.send(&cellix_wire::ClientMsg::Act(Act {
        epoch: b.state.replica.epoch,
        serial: b.state.replica.through + 1,
        target: COMMENTS,
        revision: shown.revision,
        action: Action::Comment {
            thread: 0,
            press: comments::Press::StopChecks(first),
        },
    }));
    settle(&mut core, &mut [&mut a, &mut b]);
    assert!(b.replies.iter().any(|r| r.outcome == Outcome::Rejected));
    assert!(
        a.state
            .replica
            .comments
            .as_ref()
            .unwrap()
            .checks
            .bulk
            .as_ref()
            .unwrap()
            .stop
    );
    finish_checks(&dir);
    settle_until(&mut core, &mut [&mut a, &mut b], |c| {
        c[0].state
            .replica
            .comments
            .as_ref()
            .unwrap()
            .checks
            .bulk
            .is_none()
    });
}

#[test]
fn state_checks_validate_a_posted_reply_but_never_polish_its_words() {
    use cellix_review::threads::{Remote, Reply, YOU};
    let (dir, mut core) = check_workspace("Already answered (Evidence): See the first paragraph.");
    let t = &mut core.app_mut().threads_for_test()[0];
    t.author = "another reviewer".into();
    let mut reply = Reply::new(YOU, "Which one was first?");
    reply.remote = Some(Remote::posted("on-doc", 12));
    t.replies.push(reply);
    let mut a = comments_window(&mut core);
    let mut b = comments_window(&mut core);
    finish_checks(&dir);
    check_card(&mut a, "Validate");
    settle_until(&mut core, &mut [&mut a, &mut b], |c| {
        held(c[1])[0].replies[0].validation.is_some()
    });
    let card = held(&b).remove(0);
    assert_eq!(card.replies[0].text, "Which one was first?");
    assert!(card.replies[0].remote.as_ref().unwrap().fixed());
    let refused = core.app_mut().state_comment_press(
        &card,
        comments::Press::Check {
            reply: Some(0),
            step: comments::CheckStep::Run(comments::CheckKind::Polish),
        },
    );
    assert!(refused.is_err());
    assert_eq!(crate::app::held_runs(dir.path()), 1);
}

#[test]
fn a_state_card_can_repeat_validation_and_retry_an_unreadable_verdict() {
    let (dir, mut core) = check_workspace("Holds up (Clarity): It needs a noun.");
    let mut a = comments_window(&mut core);
    finish_checks(&dir);
    check_card(&mut a, "Validate");
    settle_until(&mut core, &mut [&mut a], |c| {
        held(c[0])[0].validation.is_some()
    });
    crate::app::holding_stand_in(dir.path(), "No answer");
    check_card(&mut a, "Validate");
    settle_until(&mut core, &mut [&mut a], |c| {
        c[0].state
            .replica
            .comments
            .as_ref()
            .unwrap()
            .checks
            .validate
            .iter()
            .any(|v| !v.running)
    });
    assert!(
        a.grid.text().contains("Validate failed"),
        "{}",
        a.grid.text()
    );
    crate::app::holding_stand_in(dir.path(), "Already answered (Evidence): See the opening.");
    check_card(&mut a, "Validate");
    settle_until(&mut core, &mut [&mut a], |c| {
        c[0].grid.text().contains("See the opening.")
    });
    assert_eq!(crate::app::held_runs(dir.path()), 3);
    assert_eq!(held(&a)[0].text, "Say which one.");
}

#[test]
fn the_state_comment_emoji_picker_keeps_search_and_paste_out_of_the_draft_until_enter() {
    use cellix_wire::Key;
    let (_dir, mut core) = in_view();
    let mut a = comments_window(&mut core);
    let mut b = comments_window(&mut core);
    press_word(&mut a, "Reply");
    a.typed("Ready ");
    press_word(&mut a, ":)");
    assert!(a.grid.text().contains("MOST USED"), "{}", a.grid.text());
    a.typed("something");
    a.key(Key::Char('a'), true);
    let client = &mut a.state;
    let out = client.paste("rocket\n", &cellix_render::CellMeasure);
    a.out(out);
    a.key(Key::Enter, false);
    settle(&mut core, &mut [&mut a, &mut b]);
    assert!(held(&b)[0].replies.is_empty());
    assert!(!b.grid.text().contains("Ready"));
    assert!(a.grid.text().contains("Ready 🚀"), "{}", a.grid.text());
    press_word(&mut a, ":)");
    a.typed("discard this search");
    a.key(Key::Esc, false);
    a.key(Key::Enter, false);
    settle(&mut core, &mut [&mut a, &mut b]);
    assert_eq!(held(&b)[0].replies[0].text, "Ready 🚀");
}

#[test]
fn a_state_comment_picks_an_emoji_by_name_and_remembers_it_in_this_window_only() {
    use cellix_wire::Key;
    let (_dir, mut core) = in_view();
    let mut a = comments_window(&mut core);
    let mut b = comments_window(&mut core);
    press_word(&mut a, "Reply");
    press_word(&mut a, ":)");
    a.typed("unic");
    press_word(&mut a, "unicorn");
    a.key(Key::Enter, false);
    settle(&mut core, &mut [&mut a, &mut b]);
    assert_eq!(held(&b)[0].replies[0].text, "🦄");
    for client in [&mut a, &mut b] {
        press_word(client, "Reply");
    }
    let first = |c: &StateClient| {
        (0..c.grid.height())
            .find_map(|y| {
                let line = c.grid.row_text(y);
                line.contains(":)").then(|| line.trim().to_owned())
            })
            .unwrap()
    };
    // On the cell tier the two-column shortcuts show the first letters of a name.
    assert!(first(&a).starts_with("un +1"), "{}", a.grid.text());
    assert!(first(&b).starts_with("+1 OK"), "{}", b.grid.text());
    press_word(&mut a, "un +1");
    a.key(Key::Enter, false);
    settle(&mut core, &mut [&mut a, &mut b]);
    assert_eq!(held(&b)[0].replies[1].text, "🦄");
}

fn picture_bytes() -> Vec<u8> {
    let mut bytes = Vec::new();
    image::RgbImage::new(4, 3)
        .write_to(
            &mut std::io::Cursor::new(&mut bytes),
            image::ImageFormat::Png,
        )
        .unwrap();
    bytes
}

fn paste_attachment(client: &mut StateClient, paste: cellix_wire::Paste) {
    let s = &mut client.state;
    let out = s
        .window
        .paste_data(&mut s.replica, paste, &cellix_render::CellMeasure);
    client.out(out);
}

fn paste_png(client: &mut StateClient) {
    paste_attachment(
        client,
        cellix_wire::Paste::Picture(cellix_wire::Picture {
            mime: "image/png".into(),
            bytes: picture_bytes(),
        }),
    );
}

#[test]
fn a_state_comment_waits_for_a_pasted_picture_and_uses_a_relative_name_only_in_that_draft() {
    use cellix_wire::Key;
    let (dir, mut core) = in_view();
    let mut a = comments_window(&mut core);
    let mut b = comments_window(&mut core);
    press_word(&mut a, "Reply");
    a.typed("See");
    paste_png(&mut a);
    a.key(Key::Enter, false);
    settle(&mut core, &mut [&mut a, &mut b]);
    assert!(held(&b)[0].replies.is_empty());
    assert!(
        a.grid.text().contains(".cellix/pasted"),
        "{}",
        a.grid.text()
    );
    assert!(!b.grid.text().contains(".cellix/pasted"));
    a.key(Key::Enter, false);
    settle(&mut core, &mut [&mut a, &mut b]);
    let first = &held(&b)[0].replies[0].text;
    let path = first.strip_prefix("See ").unwrap().trim();
    assert!(
        path.starts_with(".cellix/pasted/") && path.ends_with(".png"),
        "{path}"
    );
    assert_eq!(
        std::fs::read(dir.path().join(path)).unwrap(),
        picture_bytes()
    );
    assert_eq!(
        std::fs::read_to_string(dir.path().join(".cellix/pasted/.gitignore")).unwrap(),
        "*\n"
    );
    assert_eq!(buffer_text(&core, "notes.md"), "one\ntwo\nthree\n");
}

#[test]
fn a_picture_never_lands_in_another_opening_of_the_same_state_draft() {
    use cellix_wire::Key;
    let (_dir, mut core) = in_view();
    let mut a = comments_window(&mut core);
    press_word(&mut a, "Reply");
    a.typed("Here");
    paste_png(&mut a);
    a.key(Key::Esc, false);
    press_word(&mut a, "Reply");
    a.typed("Here");
    settle(&mut core, &mut [&mut a]);
    assert!(!a.grid.text().contains(".cellix/pasted"));
    paste_png(&mut a);
    a.key(Key::Backspace, false);
    a.typed("o");
    settle(&mut core, &mut [&mut a]);
    a.key(Key::Enter, false);
    settle(&mut core, &mut [&mut a]);
    assert_eq!(held(&a)[0].replies[0].text, "Hero");
}

#[test]
fn split_state_comment_picture_drops_replace_the_selection_once_and_ignore_nonpictures() {
    use cellix_wire::{Dropped, FileItem, Key};
    let (dir, mut core) = in_view();
    let mut a = comments_window(&mut core);
    press_word(&mut a, "Reply");
    a.typed("replace me");
    a.key(Key::Char('a'), true);
    let area = a.state.window.layout().side.unwrap().body;
    for name in ["one two.png", "three.png", "not-a-picture.txt"] {
        let item = Dropped::File(FileItem {
            name: name.into(),
            bytes: picture_bytes(),
        });
        let s = &mut a.state;
        let out = s.window.drop_items(
            &mut s.replica,
            (f32::from(area.x + 1), f32::from(area.y + 1)),
            &[item],
        );
        a.out(out);
    }
    settle(&mut core, &mut [&mut a]);
    a.key(Key::Enter, false);
    settle(&mut core, &mut [&mut a]);
    assert_eq!(
        held(&a)[0].replies[0].text,
        ".cellix/pasted/one-two.png .cellix/pasted/three.png"
    );
    assert!(!dir.path().join(".cellix/pasted/not-a-picture.txt").exists());
    for name in ["one-two.png", "three.png"] {
        assert_eq!(
            std::fs::read(dir.path().join(".cellix/pasted").join(name)).unwrap(),
            picture_bytes()
        );
    }
}

#[test]
fn equally_sized_different_pictures_never_reuse_the_first_attachment() {
    use cellix_wire::{Key, Paste};
    let (dir, mut core) = in_view();
    let elsewhere = tempfile::tempdir().unwrap();
    let files = [
        dir.path().join("chart.png"),
        elsewhere.path().join("chart one.svg"),
        dir.path().join("chart one.svg"),
    ];
    let left = b"<svg><text>A</text></svg>";
    let right = b"<svg><text>B</text></svg>";
    std::fs::write(&files[0], picture_bytes()).unwrap();
    std::fs::write(&files[1], left).unwrap();
    std::fs::write(&files[2], right).unwrap();
    let mut a = comments_window(&mut core);
    press_word(&mut a, "Reply");
    let paths = [0, 1, 2, 1]
        .iter()
        .map(|&i| files[i].display().to_string())
        .collect();
    paste_attachment(&mut a, Paste::Paths(paths));
    settle(&mut core, &mut [&mut a]);
    a.key(Key::Enter, false);
    settle(&mut core, &mut [&mut a]);
    assert_eq!(
        held(&a)[0].replies[0].text,
        "chart.png .cellix/pasted/chart-one.svg .cellix/pasted/chart-one-2.svg .cellix/pasted/chart-one.svg"
    );
    assert_eq!(
        std::fs::read(dir.path().join(".cellix/pasted/chart-one.svg")).unwrap(),
        left
    );
    assert_eq!(
        std::fs::read(dir.path().join(".cellix/pasted/chart-one-2.svg")).unwrap(),
        right
    );
}

#[test]
fn a_state_terminal_drop_recognizes_a_quoted_picture_and_preserves_a_missing_path_verbatim() {
    use cellix_wire::{Key, Paste};
    let (dir, mut core) = in_view();
    let file = dir.path().join("named chart.png");
    std::fs::write(&file, picture_bytes()).unwrap();
    let mut a = comments_window(&mut core);
    press_word(&mut a, "Reply");
    a.typed("See");
    paste_attachment(&mut a, Paste::Text(format!("'{}'", file.display())));
    settle(&mut core, &mut [&mut a]);
    let literal = format!("'{}'", dir.path().join("missing chart.png").display());
    paste_attachment(&mut a, Paste::Text(literal.clone()));
    settle(&mut core, &mut [&mut a]);
    a.key(Key::Enter, false);
    settle(&mut core, &mut [&mut a]);
    assert_eq!(
        held(&a)[0].replies[0].text,
        format!("See .cellix/pasted/named-chart.png {literal}")
    );
    assert_eq!(
        std::fs::read(dir.path().join(".cellix/pasted/named-chart.png")).unwrap(),
        picture_bytes()
    );
}

fn picture_window(core: &mut Core) -> StateClient {
    let mut client =
        StateClient::attach_with_cell(core, (138, 46), cellix_wire::MINOR, Some((16, 36)));
    settle(core, &mut [&mut client]);
    panel(&mut client, cellix_input::Command::ShowComments);
    settle(core, &mut [&mut client]);
    client
}

fn thumbnails(client: &StateClient) -> &[comments::Thumbnail] {
    &client.state.replica.comments.as_ref().unwrap().pictures
}

#[test]
fn state_comment_thumbnails_stay_in_the_project_and_follow_replaced_files_only_in_pixel_windows() {
    let (dir, mut core) = in_view();
    let outside = tempfile::tempdir().unwrap();
    let file = dir.path().join("chart.png");
    std::fs::write(&file, picture_bytes()).unwrap();
    std::fs::write(outside.path().join("other.png"), picture_bytes()).unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(outside.path(), dir.path().join("away")).unwrap();
    core.app_mut().threads_for_test()[0].text = format!(
        "See chart.png away/other.png ../chart.png {}",
        outside.path().join("other.png").display()
    );
    let mut a = picture_window(&mut core);
    let mut b = comments_window(&mut core);
    settle_until(&mut core, &mut [&mut a, &mut b], |c| {
        !thumbnails(c[0]).is_empty()
    });
    assert_eq!(thumbnails(&a).len(), 1);
    let first = &thumbnails(&a)[0];
    assert_eq!(first.name, "chart.png");
    let id = first.bitmap;
    assert!(a.said.iter().any(
        |m| matches!(m,ServerMsg::Bitmap(head) if head.id==id && (head.width,head.height)==(4,3))
    ));
    assert!(thumbnails(&b).is_empty());
    assert!(b.grid.text().contains("chart.png"));
    image::RgbImage::new(72, 36).save(&file).unwrap();
    settle_until(&mut core, &mut [&mut a, &mut b], |c| {
        thumbnails(c[0]).iter().any(|p| p.bitmap != id)
    });
    assert_eq!(thumbnails(&a)[0].height, 64);
    assert!(thumbnails(&b).is_empty());
    panel(&mut a, cellix_input::Command::ShowComments);
    settle(&mut core, &mut [&mut a]);
    assert!(thumbnails(&a).is_empty());
}

#[test]
fn a_state_comment_picture_is_previewed_only_in_its_own_draft_until_sent() {
    let (_dir, mut core) = in_view();
    let mut a = picture_window(&mut core);
    let mut b = picture_window(&mut core);
    press_word(&mut a, "Reply");
    paste_png(&mut a);
    settle_until(&mut core, &mut [&mut a, &mut b], |c| {
        !thumbnails(c[0]).is_empty()
    });
    let picture = thumbnails(&a)[0].clone();
    assert!(picture.name.starts_with(".cellix/pasted/"));
    assert!(thumbnails(&b).is_empty());
    assert!(held(&b)[0].replies.is_empty());
    a.key(cellix_wire::Key::Enter, false);
    settle_until(&mut core, &mut [&mut a, &mut b], |c| {
        !thumbnails(c[1]).is_empty()
    });
    assert_eq!(thumbnails(&b), [picture]);
    assert_eq!(thumbnails(&a), thumbnails(&b));
}

#[test]
fn a_state_comment_picture_link_shows_file_details_in_cells_without_typing_through() {
    let (dir, mut core) = in_view();
    let bytes = picture_bytes();
    std::fs::write(dir.path().join("chart.png"), &bytes).unwrap();
    core.app_mut().threads_for_test()[0].text = "See chart.png and missing.png".into();
    let mut a = comments_window(&mut core);
    let mut b = comments_window(&mut core);
    // The same filename also appears in Explorer. Hit the link in the sentence.
    press_word(&mut a, "chart.png and");
    a.typed("keep out");
    let out = a.state.paste("keep out too", &cellix_render::CellMeasure);
    a.out(out);
    paste_png(&mut a);
    settle(&mut core, &mut [&mut a, &mut b]);
    assert!(
        a.grid.text().contains(&format!("{} bytes", bytes.len())),
        "{}",
        a.grid.text()
    );
    assert!(a.grid.text().contains("Images need"));
    assert!(thumbnails(&a).is_empty());
    assert!(!b.grid.text().contains("Images need"));
    assert!(!dir.path().join(".cellix/pasted").exists());
    assert_eq!(buffer_text(&core, "notes.md"), "one\ntwo\nthree\n");
    press_word(&mut a, "Close");
    settle(&mut core, &mut [&mut a]);
    assert!(a.grid.text().contains("See chart.png"));
    press_word(&mut a, "missing.png");
    settle(&mut core, &mut [&mut a]);
    assert!(
        a.grid.text().contains("Picture unavailable"),
        "{}",
        a.grid.text()
    );
    a.key(cellix_wire::Key::Esc, false);
    settle(&mut core, &mut [&mut a]);
    assert_eq!(
        a.state.replica.comments.as_ref().unwrap().inspection,
        comments::Inspection::Closed
    );
    assert!(a.grid.text().contains("See chart.png"));
}

struct PictureMeasure;
impl cellix_render::Measure for PictureMeasure {
    fn advances(&self, text: &str, font: cellix_render::Font) -> std::rc::Rc<Vec<f32>> {
        cellix_render::CellMeasure.advances(text, font)
    }
    fn in_cells(&self) -> bool {
        false
    }
}
fn drawn_picture(client: &mut StateClient, bitmap_id: u64) -> cellix_render::Bounds {
    client
        .state
        .window
        .draw(&client.state.replica, &mut client.grid, &PictureMeasure);
    // Present the pixel layout before clicking it. The cell layout that
    // settle presented places the rail beside the tree instead of above it.
    client.state.presented();
    client
        .grid
        .paint
        .iter()
        .find_map(|p| match p {
            cellix_render::Paint::Image { bounds, bitmap, .. } if bitmap.id == bitmap_id => {
                Some(*bounds)
            }
            _ => None,
        })
        .unwrap_or_else(|| panic!("missing picture in {}", client.grid.text()))
}

#[test]
fn clicking_a_state_thumbnail_gets_a_larger_picture_in_one_window_then_restores_the_card() {
    let (dir, mut core) = in_view();
    image::RgbImage::new(840, 600)
        .save(dir.path().join("chart.png"))
        .unwrap();
    core.app_mut().threads_for_test()[0].text = "See chart.png".into();
    let mut a = picture_window(&mut core);
    let mut b = picture_window(&mut core);
    settle_until(&mut core, &mut [&mut a, &mut b], |c| {
        c.iter().all(|w| !thumbnails(w).is_empty())
    });
    let first = thumbnails(&a)[0].clone();
    assert_eq!(first.height, 8 * 64);
    let small = drawn_picture(&mut a, first.bitmap);
    for kind in [MouseKind::Left, MouseKind::Up] {
        let out = a.state.input(
            &Input::Mouse {
                kind,
                x: (small.x + small.w / 2) as f32 / 64.,
                y: (small.y + small.h / 2) as f32 / 64.,
                steps: 1,
                mods: Default::default(),
            },
            &PictureMeasure,
        );
        a.out(out);
    }
    settle(&mut core, &mut [&mut a, &mut b]);
    assert!(a.grid.text().contains("Close"), "{}", a.grid.text());
    settle_until(&mut core, &mut [&mut a, &mut b], |c| {
        matches!(
            c[0].state.replica.comments.as_ref().unwrap().inspection,
            comments::Inspection::File { .. }
        )
    });
    let large = thumbnails(&a)[0].clone();
    assert!(large.height > first.height);
    assert_ne!(large.bitmap, first.bitmap);
    let bounds = drawn_picture(&mut a, large.bitmap);
    assert!(a.grid.row_text(2).contains("bytes"));
    assert_eq!(a.grid.cell(40, 45).style.bg, b.grid.cell(40, 45).style.bg);
    assert!(!a.grid.row_text(45).contains("Ln 1"));
    assert!(bounds.h > small.h && bounds.w > small.w);
    assert!(
        bounds.x >= 0
            && bounds.y >= 0
            && bounds.x + bounds.w <= 138 * 64
            && bounds.y + bounds.h <= 46 * 64
    );
    assert_eq!(thumbnails(&b), std::slice::from_ref(&first));
    a.key(cellix_wire::Key::Esc, false);
    settle_until(&mut core, &mut [&mut a, &mut b], |c| {
        thumbnails(c[0]) == std::slice::from_ref(&first)
    });
    assert_eq!(drawn_picture(&mut a, first.bitmap), small);
}

fn picture_menu(client: &mut StateClient) {
    press_word(client, "▣");
    assert!(
        client.grid.text().contains("From This Project"),
        "{}",
        client.grid.text()
    );
    assert!(client.grid.text().contains("Paste from Clipboard"));
}

#[test]
fn the_state_picture_chooser_searches_only_this_project_and_places_a_name_in_just_this_draft() {
    let (dir, mut core) = in_view();
    std::fs::create_dir(dir.path().join("figures")).unwrap();
    std::fs::write(dir.path().join("figures/rain map.png"), picture_bytes()).unwrap();
    std::fs::write(dir.path().join("figures/stations.png"), picture_bytes()).unwrap();
    std::fs::write(dir.path().join("figures/rain map.txt"), "wrong").unwrap();
    let mut a = comments_window(&mut core);
    let mut b = comments_window(&mut core);
    press_word(&mut a, "Reply");
    a.typed("See");
    picture_menu(&mut a);
    press_word(&mut a, "From This Project");
    let out = a
        .state
        .paste("rain map\nwrong", &cellix_render::CellMeasure);
    a.out(out);
    settle_until(&mut core, &mut [&mut a, &mut b], |clients| {
        clients[0].grid.text().contains("figures/rain map.png")
    });
    assert!(!a.grid.text().contains("figures/rain map.txt"));
    assert!(!a.grid.text().contains("figures/stations.png"));
    assert!(!b.grid.text().contains("figures/rain map.png"));
    a.key(cellix_wire::Key::Enter, false);
    settle(&mut core, &mut [&mut a, &mut b]);
    assert!(
        a.grid.text().contains("See") && a.grid.text().contains(".cellix/pasted/"),
        "{}",
        a.grid.text()
    );
    assert!(held(&b)[0].replies.is_empty());
    a.key(cellix_wire::Key::Enter, false);
    settle(&mut core, &mut [&mut a, &mut b]);
    let cards = held(&b);
    let name = cards[0].replies[0]
        .text
        .trim()
        .strip_prefix("See ")
        .unwrap();
    assert!(!name.contains(' '));
    assert_eq!(
        std::fs::read(dir.path().join(name)).unwrap(),
        picture_bytes()
    );
    assert_eq!(buffer_text(&core, "notes.md"), "one\ntwo\nthree\n");
}

#[test]
fn escape_from_the_state_picture_list_keeps_the_draft_and_ignores_late_results() {
    let (dir, mut core) = in_view();
    std::fs::write(dir.path().join("rain.png"), picture_bytes()).unwrap();
    let mut a = comments_window(&mut core);
    press_word(&mut a, "Reply");
    a.typed("Stay");
    picture_menu(&mut a);
    press_word(&mut a, "From This Project");
    a.key(cellix_wire::Key::Esc, false);
    a.typed(" here");
    settle(&mut core, &mut [&mut a]);
    assert!(a.grid.text().contains("Stay here"));
    picture_menu(&mut a);
    press_word(&mut a, "From This Project");
    settle_until(&mut core, &mut [&mut a], |c| {
        c[0].grid.text().contains("Find a project picture")
            && c[0].grid.text().matches("rain.png").count() >= 2
    });
    a.key(cellix_wire::Key::Enter, false);
    settle(&mut core, &mut [&mut a]);
    assert!(
        a.grid.text().contains("Stay here rain.png"),
        "{}",
        a.grid.text()
    );
    assert!(!dir.path().join(".cellix/pasted").exists());
    assert!(held(&a)[0].replies.is_empty());
}

fn clipboard_picture(client: &mut StateClient, number: u64) {
    let state = &mut client.state;
    let out = state.window.comment_clipboard(
        &state.replica,
        number,
        Some(cellix_wire::Picture {
            bytes: picture_bytes(),
            mime: "image/png".into(),
        }),
    );
    client.out(out);
}

#[test]
fn a_state_comment_only_uploads_a_requested_clipboard_picture_for_the_original_selection() {
    let (dir, mut core) = in_view();
    let mut a = comments_window(&mut core);
    let mut b = comments_window(&mut core);
    press_word(&mut a, "Reply");
    a.typed("See");
    picture_menu(&mut a);
    assert!(a.picture_reads.is_empty());
    press_word(&mut a, "Paste from Clipboard");
    let old = a.picture_reads.pop().unwrap();
    a.typed(" this");
    clipboard_picture(&mut a, old);
    settle(&mut core, &mut [&mut a, &mut b]);
    assert!(!dir.path().join(".cellix/pasted").exists());
    assert!(a.grid.text().contains("See this"));
    picture_menu(&mut a);
    press_word(&mut a, "Paste from Clipboard");
    let number = a.picture_reads.pop().unwrap();
    assert_ne!(number, old);
    a.key(cellix_wire::Key::Enter, false);
    clipboard_picture(&mut a, number);
    clipboard_picture(&mut a, number);
    settle(&mut core, &mut [&mut a, &mut b]);
    assert!(
        a.grid.text().contains("See this") && !a.grid.text().contains("Wait for the picture"),
        "{}",
        a.grid.text()
    );
    assert_eq!(a.grid.text().matches(".cellix/pasted/").count(), 1);
    assert!(b.picture_reads.is_empty());
    assert!(held(&b)[0].replies.is_empty());
    assert!(!b.grid.text().contains(".cellix/pasted"));
    a.key(cellix_wire::Key::Enter, false);
    settle(&mut core, &mut [&mut a, &mut b]);
    assert!(
        held(&b)[0].replies[0]
            .text
            .starts_with("See this .cellix/pasted/")
    );
}

#[test]
fn a_project_picture_is_rechecked_if_its_folder_was_swapped_before_selection() {
    let (dir, mut core) = in_view();
    let outside = tempfile::tempdir().unwrap();
    std::fs::write(outside.path().join("map.png"), picture_bytes()).unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(outside.path(), dir.path().join("moved")).unwrap();
    let mut a = comments_window(&mut core);
    press_word(&mut a, "Reply");
    paste_attachment(
        &mut a,
        cellix_wire::Paste::Paths(vec!["moved/map.png".into(), "../map.png".into()]),
    );
    settle(&mut core, &mut [&mut a]);
    assert!(!a.grid.text().contains(".cellix/pasted"));
    assert!(!dir.path().join(".cellix/pasted").exists());
    assert!(held(&a)[0].replies.is_empty());
}

fn addressed_examples() -> (tempfile::TempDir, Core) {
    use cellix_review::threads::Reply;
    let (dir, mut core) = in_view();
    let threads = core.app_mut().threads_for_test();
    for (id, kind) in [(3, "Clarity"), (4, "Evidence"), (5, "Clarity")] {
        let mut t = thread(id, 3, "three", "Check this too.");
        if id != 5 {
            t.file = "notes.md".into();
        }
        t.kind = kind.into();
        threads.push(t);
    }
    threads[0].kind = "Clarity".into();
    threads[1].kind = "Clarity".into();
    for t in threads.iter_mut().filter(|t| t.id != 3) {
        t.replies
            .push(Reply::new("agent", "Addressed: fixed the text."));
    }
    (dir, core)
}

#[test]
fn not_done_begins_an_unsent_state_reply_and_the_agents_answer_stays_open() {
    let (_dir, mut core) = in_view();
    core.app_mut().threads_for_test()[0]
        .replies
        .push(cellix_review::threads::Reply::new(
            "agent",
            "Addressed: added the price.",
        ));
    let mut a = comments_window(&mut core);
    let mut b = comments_window(&mut core);
    press_word(&mut a, "Not Done");
    assert!(a.grid.text().contains("Not done:"), "{}", a.grid.text());
    a.typed("still missing units");
    settle(&mut core, &mut [&mut a, &mut b]);
    assert!(!b.grid.text().contains("still missing units"));
    assert_eq!(held(&b)[0].replies.len(), 1);
    a.key(cellix_wire::Key::Enter, false);
    settle(&mut core, &mut [&mut a, &mut b]);
    let cards = held(&b);
    assert_eq!(cards[0].replies[1].text, "Not done: still missing units");
    assert!(!cards[0].resolved);
    assert!(cards[0].addressed_by().is_none());
    assert_eq!(buffer_text(&core, "notes.md"), "one\ntwo\nthree\n");
}

#[test]
fn resolving_addressed_comments_uses_the_state_windows_document_and_category_and_undoes_together() {
    let (_dir, mut core) = addressed_examples();
    let mut a = comments_window(&mut core);
    let mut b = comments_window(&mut core);
    assert!(a.grid.text().contains("Resolve 3"), "{}", a.grid.text());
    press_word(&mut a, "Clarity 3");
    assert!(a.grid.text().contains("Resolve 2"), "{}", a.grid.text());
    assert!(b.grid.text().contains("Resolve 3"));
    press_word(&mut a, "Resolve 2");
    settle(&mut core, &mut [&mut a, &mut b]);
    assert_eq!(
        held(&b)
            .iter()
            .filter(|t| t.resolved)
            .map(|t| t.id)
            .collect::<Vec<_>>(),
        [1, 2],
        "{}",
        a.grid.text()
    );
    assert!(!b.grid.text().contains("Undo"));
    press_word(&mut a, "Undo");
    settle(&mut core, &mut [&mut a, &mut b]);
    assert!(held(&b).iter().all(|t| !t.resolved));
    assert!(a.grid.text().contains("Resolve 2"));
}

#[test]
fn resolving_addressed_is_atomic_when_a_new_reply_overtakes_the_state_press() {
    use cellix_review::threads::{Reply, YOU};
    let (_dir, mut core) = addressed_examples();
    let mut a = comments_window(&mut core);
    press_word(&mut a, "Resolve 3");
    core.app_mut().threads_for_test()[1]
        .replies
        .push(Reply::new(YOU, "One more thing."));
    settle(&mut core, &mut [&mut a]);
    assert!(held(&a).iter().all(|t| !t.resolved));
    assert!(
        a.grid.text().contains("comments changed"),
        "{}",
        a.grid.text()
    );
    assert!(a.grid.text().contains("Resolve 2"));
}

fn suggested_card() -> (tempfile::TempDir, Core) {
    let (dir, mut core) = in_view();
    let t = &mut core.app_mut().threads_for_test()[0];
    t.suggested_by = "Codex".into();
    t.told = Some(0);
    (dir, core)
}

#[test]
fn keeping_a_suggested_state_comment_queues_it_for_the_reviewer_and_undo_restores_the_original() {
    let (_dir, mut core) = suggested_card();
    let mut a = comments_window(&mut core);
    let mut b = comments_window(&mut core);
    assert!(
        a.grid.text().contains("Suggested by Codex"),
        "{}",
        a.grid.text()
    );
    let original = held(&b);
    press_word(&mut a, "Keep");
    settle(&mut core, &mut [&mut a, &mut b]);
    assert!(held(&b)[0].suggested_by.is_empty());
    assert_eq!(held(&b)[0].told, None);
    assert_eq!(held(&b)[0].text, original[0].text);
    assert!(!b.grid.text().contains("Undo"));
    press_word(&mut a, "Undo");
    settle(&mut core, &mut [&mut a, &mut b]);
    assert_eq!(held(&b), original);
    assert!(b.grid.text().contains("Dismiss"));
}

#[test]
fn dismissing_a_state_suggestion_never_sends_it_and_can_be_undone_in_its_own_window() {
    let (_dir, mut core) = suggested_card();
    let mut a = comments_window(&mut core);
    let mut b = comments_window(&mut core);
    let original = held(&a);
    press_word(&mut b, "Dismiss");
    settle(&mut core, &mut [&mut a, &mut b]);
    let cards = held(&a);
    assert!(cards[0].resolved);
    assert_eq!(cards[0].suggested_by, "Codex");
    assert_eq!(cards[0].told, Some(0));
    assert!(!a.grid.text().contains("Undo"));
    press_word(&mut b, "Undo");
    settle(&mut core, &mut [&mut a, &mut b]);
    assert_eq!(held(&a), original);
}

#[test]
fn a_newer_suggestion_cannot_be_kept_or_dismissed_from_an_older_state_card() {
    let (_dir, mut core) = suggested_card();
    let mut a = comments_window(&mut core);
    let mut b = comments_window(&mut core);
    press_word(&mut a, "Keep");
    press_word(&mut b, "Dismiss");
    core.app_mut().threads_for_test()[0].text = "Ask a different question.".into();
    settle(&mut core, &mut [&mut a, &mut b]);
    for client in [&a, &b] {
        let cards = held(client);
        assert!(!cards[0].resolved);
        assert_eq!(cards[0].suggested_by, "Codex");
        assert_eq!(cards[0].text, "Ask a different question.");
        assert_eq!(cards[0].told, Some(0));
        assert!(
            client.grid.text().contains("That comment has changed"),
            "{}",
            client.grid.text()
        );
    }
}

fn rewrite_example() -> (tempfile::TempDir, Core) {
    let (dir, mut core) = in_view();
    let t = &mut core.app_mut().threads_for_test()[0];
    t.replies.push(cellix_review::threads::Reply::new(
        "agent",
        "Rewrite: début",
    ));
    (dir, core)
}

#[test]
fn accepting_a_state_rewrite_replaces_the_whole_quote_and_only_moves_the_deciding_caret() {
    let (dir, mut core) = rewrite_example();
    core.app_mut().threads_for_test()[0].quote = "one\ntwo".into();
    let mut a = comments_window(&mut core);
    let mut b = comments_window(&mut core);
    press_word(&mut a, "Accept Rewrite");
    settle(&mut core, &mut [&mut a, &mut b]);
    assert_eq!(
        buffer_text(&core, "notes.md"),
        "début\nthree\n",
        "{}",
        a.grid.text()
    );
    assert_eq!(
        std::fs::read_to_string(dir.path().join("notes.md")).unwrap(),
        "one\ntwo\nthree\n"
    );
    let cards = held(&b);
    assert!(cards[0].resolved);
    assert_eq!(cards[0].replies[1].text, "Accepted the rewrite.");
    assert!(!cards[1].resolved);
    a.typed("!");
    settle(&mut core, &mut [&mut a, &mut b]);
    assert_eq!(buffer_text(&core, "notes.md"), "début!\nthree\n");
    b.typed("B");
    settle(&mut core, &mut [&mut a, &mut b]);
    assert_eq!(buffer_text(&core, "notes.md"), "Bdébut!\nthree\n");
}

#[test]
fn a_state_rewrite_can_remain_a_tracked_suggestion_and_editor_undo_restores_the_original() {
    let (_dir, mut core) = rewrite_example();
    let mut a = comments_window(&mut core);
    press_word(&mut a, "Apply as");
    settle(&mut core, &mut [&mut a]);
    assert_eq!(
        buffer_text(&core, "notes.md"),
        "{~~one~>début~~}\ntwo\nthree\n",
        "{}",
        a.grid.text()
    );
    let cards = held(&a);
    assert!(!cards[0].resolved);
    assert_eq!(
        cards[0].replies[1].text,
        "Applied the rewrite as a suggestion."
    );
    a.key(cellix_wire::Key::Char('z'), true);
    settle(&mut core, &mut [&mut a]);
    assert_eq!(
        buffer_text(&core, "notes.md"),
        "one\ntwo\nthree\n",
        "{}",
        a.grid.text()
    );
}

#[test]
fn declining_a_state_rewrite_only_replies_and_keeps_the_file_and_thread_open() {
    let (_dir, mut core) = rewrite_example();
    let mut a = comments_window(&mut core);
    let mut b = comments_window(&mut core);
    press_word(&mut a, "Not This");
    settle(&mut core, &mut [&mut a, &mut b]);
    assert_eq!(buffer_text(&core, "notes.md"), "one\ntwo\nthree\n");
    let cards = held(&b);
    assert!(!cards[0].resolved);
    assert_eq!(cards[0].replies[1].text, "Not taking this rewrite.");
    assert!(!b.grid.text().contains("Accept Rewrite"));
}

#[test]
fn a_state_rewrite_refuses_a_newer_file_even_if_the_quote_is_unchanged() {
    let (_dir, mut core) = rewrite_example();
    let mut a = comments_window(&mut core);
    let mut b = comments_window(&mut core);
    b.key(cellix_wire::Key::End, true);
    b.typed("extra");
    settle(&mut core, &mut [&mut b]);
    let changed = buffer_text(&core, "notes.md");
    assert!(
        changed.contains("extra") && changed.starts_with("one"),
        "{changed}"
    );
    press_word(&mut a, "Accept Rewrite");
    settle(&mut core, &mut [&mut a, &mut b]);
    assert_eq!(buffer_text(&core, "notes.md"), changed);
    assert_eq!(held(&a)[0].replies.len(), 1);
    assert!(!held(&b)[0].resolved);
    assert!(a.grid.text().contains("changed"), "{}", a.grid.text());
}

#[test]
fn a_state_rewrite_refuses_replacement_words_or_a_newer_answer_before_either_decision() {
    for which in ["Accept Rewrite", "Apply as", "Not This"] {
        let (_dir, mut core) = rewrite_example();
        let mut a = comments_window(&mut core);
        press_word(&mut a, which);
        core.app_mut().threads_for_test()[0].replies[0].text = "Rewrite: new words".into();
        settle(&mut core, &mut [&mut a]);
        let cards = held(&a);
        assert_eq!(cards[0].replies.len(), 1, "{which}");
        assert!(!cards[0].resolved);
        assert_eq!(cards[0].replies[0].text, "Rewrite: new words");
        assert_eq!(buffer_text(&core, "notes.md"), "one\ntwo\nthree\n");
    }
}

#[test]
fn a_long_state_rewrite_keeps_its_end_and_caret_visible_and_clickable() {
    let (_dir, mut core) = rewrite_example();
    let words = format!("{} finish", "界".repeat(55));
    core.app_mut().threads_for_test()[0].replies[0].text = format!("Rewrite: {words}");
    let mut a = comments_window(&mut core);
    show_source(&mut core, &mut a);
    press_word(&mut a, "Apply as");
    settle(&mut core, &mut [&mut a]);
    let (x, y) = a.grid.cursor.expect("editor caret");
    let row = a.grid.row_text(y);
    assert!(row.contains("finish~~}"), "{}", a.grid.text());
    assert_eq!(a.grid.cell(x - 1, y).symbol, "}");
    for kind in [cellix_wire::MouseKind::Left, cellix_wire::MouseKind::Up] {
        a.input(cellix_wire::Input::Mouse {
            kind,
            x: f32::from(x) - 3.5,
            y: f32::from(y) + 0.5,
            steps: 1,
            mods: Default::default(),
        });
    }
    a.typed("!");
    settle(&mut core, &mut [&mut a]);
    assert!(buffer_text(&core, "notes.md").contains("finis!h~~}"));
    a.key(cellix_wire::Key::Home, false);
    settle(&mut core, &mut [&mut a]);
    assert!(a.grid.row_text(y).contains("{~~one~>"));
}

#[test]
fn the_state_comments_pane_steps_through_existing_suggestions_with_tracking_off() {
    let (_dir, mut core) = core_with(&[("notes.md", "Intro {--before--}{++after++}\n")]);
    let mut a = comments_window(&mut core);
    let mut b = comments_window(&mut core);
    assert!(a.state.replica.shell.tracked.is_empty());
    assert!(a.grid.text().contains("2 suggestions"), "{}", a.grid.text());
    for place in ["1 of 2", "2 of 2"] {
        let (x, y) = (0..a.grid.height())
            .find_map(|y| {
                let row = a.grid.row_text(y);
                row.find("Next").map(|at| (row[..at].chars().count(), y))
            })
            .expect("Next suggestion button");
        // On a fast link the reply arrives while the mouse is still down.
        for kind in [
            cellix_wire::MouseKind::Left,
            cellix_wire::MouseKind::Up,
            cellix_wire::MouseKind::Move,
        ] {
            a.input(cellix_wire::Input::Mouse {
                kind,
                x: x as f32 + 1.5,
                y: f32::from(y) + 0.5,
                steps: 1,
                mods: Default::default(),
            });
            settle(&mut core, &mut [&mut a, &mut b]);
            assert!(a.grid.text().contains(place), "{kind:?}\n{}", a.grid.text());
        }
    }
    assert!(b.grid.text().contains("Col 1"), "{}", b.grid.text());
    panel(&mut a, cellix_input::Command::AcceptChange);
    settle(&mut core, &mut [&mut a, &mut b]);
    assert_eq!(buffer_text(&core, "notes.md"), "Intro {--before--}after\n");
    assert!(b.grid.text().contains("1 suggestion"));
}

#[test]
fn either_bulk_decision_in_state_comments_settles_rewrites_and_can_be_undone() {
    for (choice, want) in [("Accept All", "début"), ("Reject All", "one")] {
        let (_dir, mut core) = rewrite_example();
        let mut a = comments_window(&mut core);
        let mut b = comments_window(&mut core);
        press_word(&mut a, "Apply as");
        settle(&mut core, &mut [&mut a, &mut b]);
        press_word(&mut b, choice);
        settle(&mut core, &mut [&mut a, &mut b]);
        assert_eq!(
            buffer_text(&core, "notes.md"),
            format!("{want}\ntwo\nthree\n"),
            "{}",
            b.grid.text()
        );
        assert!(!a.grid.text().contains("Accept All"));
        b.key(cellix_wire::Key::Char('z'), true);
        settle(&mut core, &mut [&mut a, &mut b]);
        assert_eq!(
            buffer_text(&core, "notes.md"),
            "{~~one~>début~~}\ntwo\nthree\n"
        );
        assert!(a.grid.text().contains("Accept All"));
    }
}

#[test]
fn a_state_comment_bulk_button_cannot_decide_newer_changes_in_the_same_document() {
    for choice in ["Accept All", "Reject All"] {
        let (_dir, mut core) = core_with(&[("notes.md", "First {++one++} and {--two--}.\n")]);
        let mut a = comments_window(&mut core);
        let mut b = comments_window(&mut core);
        b.typed("New ");
        settle(&mut core, &mut [&mut b]);
        press_word(&mut a, choice);
        settle(&mut core, &mut [&mut a, &mut b]);
        assert_eq!(
            buffer_text(&core, "notes.md"),
            "New First {++one++} and {--two--}.\n"
        );
        assert!(a.grid.text().contains("2 suggestions"));
    }
}

fn card_point(
    client: &mut StateClient,
    kind: cellix_wire::MouseKind,
    word: &str,
    offset: usize,
    shift: bool,
) {
    let (x, y) = (0..client.grid.height())
        .find_map(|y| {
            let row = client.grid.row_text(y);
            row.find(word)
                .map(|i| (row[..i].chars().count() + offset, y))
        })
        .unwrap_or_else(|| panic!("missing {word} in {}", client.grid.text()));
    client.input(cellix_wire::Input::Mouse {
        kind,
        x: x as f32 + 0.5,
        y: y as f32 + 0.5,
        steps: 1,
        mods: cellix_wire::Mods {
            shift,
            ..Default::default()
        },
    });
}

#[test]
fn dragging_on_a_state_card_tints_and_copies_only_its_words_in_this_window() {
    use cellix_wire::MouseKind::*;
    let (_dir, mut core) = in_view();
    let mut a = comments_window(&mut core);
    let mut b = comments_window(&mut core);
    card_point(&mut a, Left, "which", 0, false);
    card_point(&mut a, Drag, "which", 5, false);
    card_point(&mut a, Up, "which", 5, false);
    settle(&mut core, &mut [&mut a, &mut b]);
    let (col, row) = (0..a.grid.height())
        .find_map(|y| {
            let line = a.grid.row_text(y);
            line.find("which")
                .map(|i| (line[..i].chars().count() as u16, y))
        })
        .unwrap();
    assert_ne!(
        a.grid.cell(col, row).style.bg,
        a.grid.cell(col + 5, row).style.bg
    );
    a.key(cellix_wire::Key::Char('c'), true);
    assert_eq!(a.copied, ["which"]);
    card_point(&mut a, Right, "which", 2, false);
    press_word(&mut a, "Copy");
    assert_eq!(a.copied, ["which", "which"]);
    assert!(b.copied.is_empty());
    assert_eq!(buffer_text(&core, "notes.md"), "one\ntwo\nthree\n");
}

#[test]
fn a_state_card_double_click_selects_a_word_a_third_the_line_and_shift_extends_it() {
    use cellix_wire::MouseKind::*;
    let (_dir, mut core) = in_view();
    let mut a = comments_window(&mut core);
    for _ in 0..2 {
        card_point(&mut a, Left, "which", 2, false);
        card_point(&mut a, Up, "which", 2, false);
    }
    panel(&mut a, cellix_input::Command::Copy);
    assert_eq!(a.copied, ["which"]);
    card_point(&mut a, Left, "which", 2, false);
    card_point(&mut a, Up, "which", 2, false);
    panel(&mut a, cellix_input::Command::Copy);
    assert_eq!(a.copied.last().unwrap(), "Say which one.");
    card_point(&mut a, Left, "which", 5, true);
    card_point(&mut a, Up, "which", 5, true);
    panel(&mut a, cellix_input::Command::Copy);
    assert_eq!(a.copied.last().unwrap(), "Say which");
}

#[test]
fn a_state_card_context_menu_copies_the_comment_selection_quote_and_link_without_opening_it() {
    use cellix_wire::MouseKind::*;
    let (_dir, mut core) = in_view();
    let t = &mut core.app_mut().threads_for_test()[0];
    t.selection = "one\ntwo".into();
    t.text = "Follow https://example.com/canal".into();
    let mut a = comments_window(&mut core);
    for (choice, want) in [
        ("Copy Comment", "Follow https://example.com/canal"),
        ("Copy Quote", "one\ntwo"),
        ("Copy Link", "https://example.com/canal"),
    ] {
        card_point(&mut a, Right, "example.com", 2, false);
        card_point(&mut a, Up, "example.com", 2, false);
        press_word(&mut a, choice);
        assert_eq!(a.copied.last().map(String::as_str), Some(want));
    }
}

#[test]
fn a_state_card_never_copies_different_words_after_a_reply_or_comment_is_replaced() {
    use cellix_wire::MouseKind::*;
    let (_dir, mut core) = in_view();
    let mut a = comments_window(&mut core);
    card_point(&mut a, Left, "which", 0, false);
    card_point(&mut a, Drag, "which", 5, false);
    card_point(&mut a, Up, "which", 5, false);
    settle(&mut core, &mut [&mut a]);
    core.app_mut().threads_for_test()[0].text = "New words".into();
    settle_until(&mut core, &mut [&mut a], |c| {
        held(c[0])[0].text == "New words"
    });
    a.key(cellix_wire::Key::Char('c'), true);
    assert!(a.copied.is_empty(), "{:?}", a.copied);
    card_point(&mut a, Right, "New words", 1, false);
    core.app_mut().threads_for_test()[0].quote = "two".into();
    settle_until(&mut core, &mut [&mut a], |c| held(c[0])[0].quote == "two");
    press_word(&mut a, "Copy Quote");
    assert!(a.copied.is_empty());
}

#[test]
fn the_state_card_context_menu_copies_the_visible_pictures_path() {
    let (dir, mut core) = in_view();
    image::RgbImage::new(840, 600)
        .save(dir.path().join("chart.png"))
        .unwrap();
    core.app_mut().threads_for_test()[0].text = "See chart.png".into();
    let mut a = picture_window(&mut core);
    settle_until(&mut core, &mut [&mut a], |c| !thumbnails(c[0]).is_empty());
    let bitmap = thumbnails(&a)[0].bitmap;
    let small = drawn_picture(&mut a, bitmap);
    for kind in [MouseKind::Right, MouseKind::Up] {
        let out = a.state.input(
            &Input::Mouse {
                kind,
                x: (small.x + small.w / 2) as f32 / 64.,
                y: (small.y + small.h / 2) as f32 / 64.,
                steps: 1,
                mods: Default::default(),
            },
            &PictureMeasure,
        );
        a.out(out);
    }
    a.state
        .window
        .draw(&a.state.replica, &mut a.grid, &PictureMeasure);
    assert!(a.grid.text().contains("Open Picture"), "{}", a.grid.text());
    press_word(&mut a, "Copy Path");
    assert_eq!(a.copied, ["chart.png"]);
    assert!(!a.grid.text().contains("bytes"));
}

fn linked_todo(core: &mut Core) -> StateClient {
    let mut a = comments_window(core);
    card_point(&mut a, cellix_wire::MouseKind::Right, "Say which", 1, false);
    press_word(&mut a, "Make a To-do");
    assert!(a.grid.text().contains("New To-do"), "{}", a.grid.text());
    a
}

#[test]
fn a_state_comment_becomes_one_linked_to_do_with_edited_words() {
    use cellix_review::todos;
    use cellix_wire::Key;
    let (dir, mut core) = in_view();
    let mut a = linked_todo(&mut core);
    let mut b = comments_window(&mut core);
    let file = a.state.window.active().unwrap();
    a.key(Key::Char('a'), true);
    let pasted = a
        .state
        .paste("Café notes\nextra", &cellix_render::CellMeasure);
    a.out(pasted);
    a.key(Key::Enter, false);
    a.key(Key::End, false);
    let pasted = a.state.paste("\nAdd details", &cellix_render::CellMeasure);
    a.out(pasted);
    press_word(&mut a, "High");
    settle(&mut core, &mut [&mut a, &mut b]);
    assert!(todos::list(dir.path()).is_empty());
    assert!(!b.grid.text().contains("Café notes"));
    a.key(Key::Enter, true);
    a.key(Key::Enter, true);
    settle(&mut core, &mut [&mut a, &mut b]);
    let items = todos::list(dir.path());
    assert_eq!(items.len(), 1, "{}", a.grid.text());
    let saved = &items[0];
    assert_eq!(saved.text, "Café notes");
    assert_eq!(saved.description, "> one\nAdd details");
    assert_eq!(saved.priority, todos::Priority::High);
    assert_eq!(saved.owner, todos::YOU);
    let link = saved.comment.as_ref().unwrap();
    assert_eq!(link.file, "notes.md");
    assert_eq!(link.comment, 1);
    assert!(!a.grid.text().contains("New To-do"));
    assert_eq!(
        core.app().state_buffer(file).unwrap().text(),
        "one\ntwo\nthree\n"
    );
}

#[test]
fn a_state_comment_to_do_can_be_cancelled_or_corrected_before_adding() {
    use cellix_wire::Key;
    let (dir, mut core) = in_view();
    let mut a = comments_window(&mut core);
    press_word(&mut a, "⋯");
    press_word(&mut a, "Make a To-do");
    a.key(Key::Char('a'), true);
    a.key(Key::Char('x'), true);
    assert_eq!(a.copied.last().map(String::as_str), Some("Say which one."));
    a.key(Key::Enter, true);
    assert!(
        a.grid.text().contains("Name the to-do"),
        "{}",
        a.grid.text()
    );
    a.typed("keep local");
    a.key(Key::Esc, false);
    settle(&mut core, &mut [&mut a]);
    assert!(!a.grid.text().contains("New To-do"));
    assert!(cellix_review::todos::list(dir.path()).is_empty());
}

#[test]
fn changing_a_comment_in_flight_refuses_the_state_to_do_and_keeps_its_title() {
    use cellix_wire::Key;
    let (dir, mut core) = in_view();
    let mut a = linked_todo(&mut core);
    a.key(Key::Char('a'), true);
    a.typed("keep local");
    a.key(Key::Enter, true);
    core.app_mut().threads_for_test()[0].text = "New words".into();
    settle(&mut core, &mut [&mut a]);
    a.key(Key::Enter, true);
    a.key(Key::Char('a'), true);
    a.key(Key::Char('c'), true);
    settle(&mut core, &mut [&mut a]);
    assert_eq!(a.copied.last().map(String::as_str), Some("keep local"));
    assert!(cellix_review::todos::list(dir.path()).is_empty());
}

#[test]
fn a_state_to_do_save_is_never_replayed_after_a_disconnect() {
    use cellix_wire::Key;
    let (dir, mut core) = in_view();
    let mut first = linked_todo(&mut core);
    first.key(Key::Enter, true);
    // The server received the save but this client has not received its reply.
    core.step(Instant::now());
    assert_eq!(cellix_review::todos::list(dir.path()).len(), 1);
    let kept = first.state.kept();
    let mut back = StateClient::attach(&mut core, (138, 46));
    back.state = cellix_components::state::Client::resuming((138, 46), kept)
        .with_card_markdown(&crate::card_page::Pages);
    settle(&mut core, &mut [&mut back]);
    back.key(Key::Enter, true);
    back.key(Key::Char('a'), true);
    back.key(Key::Char('c'), true);
    settle(&mut core, &mut [&mut back]);
    assert_eq!(
        back.copied.last().map(String::as_str),
        Some("Say which one.")
    );
    assert_eq!(cellix_review::todos::list(dir.path()).len(), 1);
}

#[test]
fn direct_edit_commands_stay_in_the_state_comment_to_do() {
    use cellix_input::Command;
    let (dir, mut core) = in_view();
    let mut a = linked_todo(&mut core);
    let file = a.state.window.active().unwrap();
    panel(&mut a, Command::SelectAll);
    panel(&mut a, Command::Cut);
    assert_eq!(a.copied.last().map(String::as_str), Some("Say which one."));
    panel(&mut a, Command::Type('Z'));
    panel(&mut a, Command::SelectAll);
    panel(&mut a, Command::Copy);
    panel(&mut a, Command::Save);
    settle(&mut core, &mut [&mut a]);
    assert_eq!(a.copied.last().map(String::as_str), Some("Z"));
    assert_eq!(
        core.app().state_buffer(file).unwrap().text(),
        "one\ntwo\nthree\n"
    );
    assert!(cellix_review::todos::list(dir.path()).is_empty());
}

#[test]
fn the_state_comment_to_do_assigns_an_owner_without_sending_the_agent_a_message() {
    use cellix_wire::Key;
    let (dir, mut core) = in_view();
    core.app_mut()
        .start_stand_in("Codex", "printf READY; exec cat > agent-input.txt");
    let mut a = linked_todo(&mut core);
    press_word(&mut a, "you  ");
    a.key(Key::Up, false);
    a.key(Key::Enter, false);
    press_word(&mut a, "Add");
    settle(&mut core, &mut [&mut a]);
    let items = cellix_review::todos::list(dir.path());
    assert_eq!(items.len(), 1, "{}", a.grid.text());
    assert_eq!(items[0].owner, "Codex");
    assert_eq!(items[0].source, cellix_review::todos::YOU);
    assert!(received(&dir, "agent-input.txt").is_empty());
}

#[test]
fn a_state_comment_to_do_refuses_a_replaced_or_renamed_owner() {
    use cellix_wire::state::{Act, Action, COMMENTS};
    let (dir, mut core) = in_view();
    core.app_mut()
        .start_stand_in("Codex", "printf READY; exec cat > agent-input.txt");
    let mut a = comments_window(&mut core);
    let p = &a.state.replica.shell.programs[0];
    for owner in [
        (p.serial + 1, p.label.clone()),
        (p.serial, "Elsewhere".to_string()),
    ] {
        let replica = &a.state.replica;
        let serial = replica.through + 1;
        a.send(&cellix_wire::ClientMsg::Act(Act {
            epoch: replica.epoch,
            serial,
            target: COMMENTS,
            revision: replica.comments.as_ref().unwrap().card(1).unwrap().revision,
            action: Action::Comment {
                thread: 1,
                press: comments::Press::MakeTodo {
                    title: "Follow up".into(),
                    description: String::new(),
                    priority: Default::default(),
                    owner: Some(owner),
                },
            },
        }));
        settle(&mut core, &mut [&mut a]);
        assert!(
            a.replies.iter().any(|r| r.serial == serial
                && r.correction.as_deref().is_some_and(|s| s.contains("owner")))
        );
    }
    assert!(cellix_review::todos::list(dir.path()).is_empty());
}

#[test]
fn a_terminal_state_card_selects_rendered_markdown_and_copies_the_original_on_request() {
    use cellix_wire::MouseKind::*;
    let (_dir, mut core) = in_view();
    let source = "Read **canal** notes and `depth`.";
    core.app_mut().threads_for_test()[0].text = source.into();
    let mut a = comments_window(&mut core);
    let shown = a.grid.text();
    assert!(shown.contains("Read canal notes"), "{shown}");
    assert!(!shown.contains("**canal**"));
    card_point(&mut a, Left, "canal", 0, false);
    card_point(&mut a, Drag, "canal", 5, false);
    card_point(&mut a, Up, "canal", 5, false);
    a.key(cellix_wire::Key::Char('c'), true);
    assert_eq!(a.copied.last().map(String::as_str), Some("canal"));
    card_point(&mut a, Right, "depth", 1, false);
    press_word(&mut a, "Copy Comment");
    assert_eq!(a.copied.last().map(String::as_str), Some(source));
}

#[test]
fn terminal_state_card_markdown_survives_reconnection_and_preserves_reply_text() {
    let (_dir, mut core) = in_view();
    let mut first = comments_window(&mut core);
    press_word(&mut first, "Reply");
    first.typed("It is **shallow** here.");
    first.key(cellix_wire::Key::Enter, false);
    settle(&mut core, &mut [&mut first]);
    let kept = first.state.kept();
    let mut back = StateClient::attach(&mut core, (138, 46));
    back.state = cellix_components::state::Client::resuming((138, 46), kept)
        .with_card_markdown(&crate::card_page::Pages);
    settle(&mut core, &mut [&mut back]);
    // Only unsent drafts reopen Comments automatically after reconnecting.
    panel(&mut back, cellix_input::Command::ShowComments);
    settle(&mut core, &mut [&mut back]);
    let shown = back.grid.text();
    assert!(shown.contains("It is shallow here"), "{shown}");
    assert!(!shown.contains("**shallow**"));
    assert_eq!(held(&back)[0].replies[0].text, "It is **shallow** here.");
}

fn add_on_selection(a: &mut StateClient) {
    a.input(cellix_wire::Input::Key {
        key: cellix_wire::Key::Char('c'),
        mods: cellix_wire::Mods {
            alt: true,
            ..Default::default()
        },
        repeat: false,
    });
}

fn extend_comment_selection(a: &mut StateClient, key: cellix_wire::Key) {
    a.input(cellix_wire::Input::Key {
        key,
        mods: cellix_wire::Mods {
            shift: true,
            ..Default::default()
        },
        repeat: false,
    });
}

#[test]
fn alt_c_comments_on_the_exact_occurrence_selected_in_this_state_window() {
    use cellix_wire::Key;
    let (_dir, mut core) = core_with(&[("notes.md", "before\nécho et écho\n")]);
    let mut a = StateClient::attach(&mut core, (148, 46));
    let mut b = comments_window(&mut core);
    settle(&mut core, &mut [&mut a, &mut b]);
    show_source(&mut core, &mut a);
    a.key(Key::Down, false);
    a.key(Key::End, false);
    for _ in 0..4 {
        extend_comment_selection(&mut a, Key::Left);
    }
    assert_eq!(
        a.state.window.selected_text(&a.state.replica).as_deref(),
        Some("écho")
    );
    add_on_selection(&mut a);
    a.typed("Second echo");
    settle(&mut core, &mut [&mut a, &mut b]);
    assert!(a.grid.text().contains("Second echo"), "{}", a.grid.text());
    assert!(!b.grid.text().contains("Second echo"));
    assert!(held(&b).is_empty());
    a.key(Key::Enter, false);
    settle(&mut core, &mut [&mut a, &mut b]);
    let saved = held(&b);
    assert_eq!(saved.len(), 1, "{}", a.grid.text());
    assert_eq!(saved[0].line, 2);
    assert_eq!(saved[0].quote, "écho");
    assert_eq!(saved[0].copy, (2, 2));
    assert_eq!(saved[0].text, "Second echo");
    assert_eq!(buffer_text(&core, "notes.md"), "before\nécho et écho\n");
}

#[test]
fn a_new_state_comment_captures_the_whole_multiline_selection_and_its_kind() {
    use cellix_wire::Key;
    let (_dir, mut core) = in_view();
    let mut a = StateClient::attach(&mut core, (148, 46));
    settle(&mut core, &mut [&mut a]);
    show_source(&mut core, &mut a);
    extend_comment_selection(&mut a, Key::Down);
    extend_comment_selection(&mut a, Key::End);
    panel(&mut a, cellix_input::Command::AddComment);
    settle(&mut core, &mut [&mut a]);
    press_word(&mut a, "Evidence");
    let out = a.state.paste("Line A\nLine B", &cellix_render::CellMeasure);
    a.out(out);
    settle(&mut core, &mut [&mut a]);
    assert_eq!(held(&a).len(), 2);
    a.key(Key::Enter, false);
    settle(&mut core, &mut [&mut a]);
    let saved = held(&a);
    let t = saved
        .iter()
        .find(|t| t.text == "Line A\nLine B")
        .unwrap_or_else(|| panic!("{}", a.grid.text()));
    assert_eq!(t.line, 1);
    assert_eq!(t.quote, "one\ntwo");
    assert_eq!(t.selection, t.quote);
    assert_eq!(t.kind, "Evidence");
}

#[test]
fn adding_a_state_comment_at_the_caret_uses_that_line_and_escape_discards_only_the_draft() {
    use cellix_wire::Key;
    let (_dir, mut core) = in_view();
    let mut a = StateClient::attach(&mut core, (148, 46));
    settle(&mut core, &mut [&mut a]);
    show_source(&mut core, &mut a);
    a.key(Key::Down, false);
    add_on_selection(&mut a);
    a.typed("Not yet");
    a.key(Key::Esc, false);
    settle(&mut core, &mut [&mut a]);
    assert_eq!(held(&a).len(), 2);
    assert!(!a.grid.text().contains("Not yet"));
    add_on_selection(&mut a);
    a.typed("Current line");
    a.key(Key::Enter, false);
    settle(&mut core, &mut [&mut a]);
    let saved = held(&a);
    let t = saved
        .iter()
        .find(|t| t.text == "Current line")
        .unwrap_or_else(|| panic!("{}", a.grid.text()));
    assert_eq!(t.line, 2);
    assert_eq!(t.quote, "two");
    assert_eq!(buffer_text(&core, "notes.md"), "one\ntwo\nthree\n");
}

#[test]
fn a_second_state_window_editing_the_file_keeps_the_new_comment_for_copy_only() {
    use cellix_wire::Key;
    let (_dir, mut core) = in_view();
    let mut a = StateClient::attach(&mut core, (148, 46));
    let mut b = StateClient::attach(&mut core, (148, 46));
    settle(&mut core, &mut [&mut a, &mut b]);
    add_on_selection(&mut a);
    a.typed("Keep this draft");
    b.typed("new ");
    settle(&mut core, &mut [&mut a, &mut b]);
    a.key(Key::Enter, false);
    a.key(Key::Char('a'), true);
    a.key(Key::Char('c'), true);
    settle(&mut core, &mut [&mut a, &mut b]);
    assert_eq!(a.copied.last().map(String::as_str), Some("Keep this draft"));
    assert_eq!(held(&a).len(), 2);
    assert_eq!(buffer_text(&core, "notes.md"), "new one\ntwo\nthree\n");
}

#[test]
fn the_state_file_menu_keeps_a_selection_and_rejects_a_changed_target() {
    use cellix_wire::MouseKind::*;
    let (_dir, mut core) = in_view();
    let mut a = StateClient::attach(&mut core, (148, 46));
    let mut b = StateClient::attach(&mut core, (148, 46));
    settle(&mut core, &mut [&mut a, &mut b]);
    card_point(&mut a, Left, "three", 0, false);
    card_point(&mut a, Drag, "three", 3, false);
    card_point(&mut a, Up, "three", 3, false);
    card_point(&mut a, Right, "three", 1, false);
    press_word(&mut a, "Add Comment");
    a.typed("Only the start");
    a.key(cellix_wire::Key::Enter, false);
    settle(&mut core, &mut [&mut a, &mut b]);
    assert!(
        held(&a)
            .iter()
            .any(|t| t.line == 3 && t.quote == "thr" && t.text == "Only the start"),
        "{}",
        a.grid.text()
    );
    card_point(&mut a, Right, "two", 1, false);
    b.typed("new ");
    settle(&mut core, &mut [&mut a, &mut b]);
    press_word(&mut a, "Add Comment");
    settle(&mut core, &mut [&mut a, &mut b]);
    assert!(
        a.grid.text().contains("selection changed"),
        "{}",
        a.grid.text()
    );
    assert_eq!(held(&a).len(), 3);
}

#[test]
fn state_add_comment_checks_the_watched_revision_file_and_utf8_quote() {
    use cellix_wire::state::{Act, Action};
    let (_dir, mut core) = core_with(&[("notes.md", "écho\n")]);
    let mut a = comments_window(&mut core);
    let id = a.state.window.active().unwrap();
    let revision = a.state.replica.doc(id).unwrap().head.revision;
    for (file, at, to, quote, rev) in [
        ("other.md", 0, 5, "écho", revision),
        ("notes.md", 0, 5, "other", revision),
        ("notes.md", 0, 5, "écho", revision + 1),
        ("notes.md", 1, 5, "cho", revision),
        ("notes.md", 5, 0, "", revision),
        ("notes.md", 0, u64::MAX, "", revision),
    ] {
        let serial = a.state.replica.through + 1;
        a.send(&cellix_wire::ClientMsg::Act(Act {
            epoch: a.state.replica.epoch,
            serial,
            target: id,
            revision: rev,
            action: Action::AddComment(comments::NewComment {
                file: file.into(),
                from: at,
                to,
                quote: quote.into(),
                text: "not about this".into(),
                kind: String::new(),
            }),
        }));
        settle(&mut core, &mut [&mut a]);
        assert!(
            a.replies
                .iter()
                .any(|r| r.serial == serial && r.correction.is_some())
        );
        assert!(held(&a).is_empty());
    }
}

#[test]
fn a_new_comment_on_a_state_remote_document_stays_a_local_draft_in_both_windows() {
    let dir = tempfile::tempdir().unwrap();
    let root = dunce::canonicalize(dir.path()).unwrap();
    let file = root.join(".cellix/remote/notes/doc.md");
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(&file, "This is our copy.\n").unwrap();
    let mut app = App::new(root, (148, 46));
    app.open(&file).unwrap();
    let mut core = Core::new(app, None);
    let mut a = StateClient::attach(&mut core, (148, 46));
    let mut b = comments_window(&mut core);
    settle(&mut core, &mut [&mut a, &mut b]);
    add_on_selection(&mut a);
    a.typed("Only a draft");
    settle(&mut core, &mut [&mut a, &mut b]);
    assert!(held(&b).is_empty());
    assert!(
        a.grid.text().contains("Enter saves draft"),
        "{}",
        a.grid.text()
    );
    press_word(&mut a, "Save Draft");
    settle(&mut core, &mut [&mut a, &mut b]);
    let saved = held(&b);
    assert_eq!(saved.len(), 1, "{}", a.grid.text());
    assert_eq!(saved, held(&a));
    assert_eq!(
        saved[0].remote,
        Some(cellix_review::threads::Remote::draft())
    );
    assert_eq!(saved[0].quote, "This is our copy.");
    assert_eq!(
        std::fs::read_to_string(&file).unwrap(),
        "This is our copy.\n"
    );
}

#[test]
fn direct_edit_commands_stay_in_a_new_state_comment_while_the_file_has_a_selection() {
    use cellix_input::Command;
    let (_dir, mut core) = in_view();
    let mut a = StateClient::attach(&mut core, (148, 46));
    settle(&mut core, &mut [&mut a]);
    show_source(&mut core, &mut a);
    extend_comment_selection(&mut a, cellix_wire::Key::End);
    add_on_selection(&mut a);
    a.typed("Draft words");
    panel(&mut a, Command::SelectAll);
    panel(&mut a, Command::Cut);
    assert_eq!(a.copied.last().map(String::as_str), Some("Draft words"));
    a.typed("Replacement");
    panel(&mut a, Command::SelectAll);
    panel(&mut a, Command::Copy);
    assert_eq!(a.copied.last().map(String::as_str), Some("Replacement"));
    a.key(cellix_wire::Key::Enter, false);
    settle(&mut core, &mut [&mut a]);
    assert!(
        held(&a)
            .iter()
            .any(|t| t.quote == "one" && t.text == "Replacement")
    );
    assert_eq!(buffer_text(&core, "notes.md"), "one\ntwo\nthree\n");
}

#[test]
fn a_direct_tab_command_fetches_the_file_before_adding_a_comment() {
    let (_dir, mut core) = two_files();
    let mut a = StateClient::attach(&mut core, (148, 46));
    settle(&mut core, &mut [&mut a]);
    let tabs = tabs_of(&a.grid);
    let at = tabs
        .iter()
        .position(|(name, _, _)| name == "other.txt")
        .unwrap();
    assert!(!tabs[at].1, "{tabs:?}");
    panel(&mut a, cellix_input::Command::ShowTab((at + 1) as u8));
    settle(&mut core, &mut [&mut a]);
    assert!(a.grid.text().contains("alpha"), "{}", a.grid.text());
    add_on_selection(&mut a);
    a.typed("On the new tab");
    a.key(cellix_wire::Key::Enter, false);
    settle(&mut core, &mut [&mut a]);
    let cards = held(&a);
    assert_eq!(cards.len(), 1, "{}", a.grid.text());
    assert_eq!(cards[0].file, "other.txt");
    assert_eq!(cards[0].quote, "alpha");
    assert_eq!(cards[0].text, "On the new tab");
}

#[test]
fn a_wide_delete_confirmation_leaves_the_comments_pane_clear_and_cancel_still_works() {
    let (_dir, mut core) = in_view();
    let mut client = StateClient::attach(&mut core, (190, 46));
    settle(&mut core, &mut [&mut client]);
    panel(&mut client, cellix_input::Command::ShowComments);
    settle(&mut core, &mut [&mut client]);
    open_delete(&mut client);
    settle(&mut core, &mut [&mut client]);
    let tabs = client.state.window.layout().tabs;
    let grid = &client.grid;
    let right = (0..grid.height())
        .find_map(|y| {
            let row = grid.row_text(y);
            let at = row.find("Cancel")?;
            Some(row[..at].chars().count() + "Cancel".len())
        })
        .expect("a visible Cancel button");
    let end = tabs.x + (tabs.w + cellix_components::dialog::WIDTH) / 2;
    assert!(
        right <= usize::from(end) && right + 10 >= usize::from(end),
        "{}",
        grid.text()
    );
    assert!(grid.text().contains("Delete comment #1?"));
    press_word(&mut client, "Cancel");
    settle(&mut core, &mut [&mut client]);
    assert!(!client.grid.text().contains("Delete comment #1?"));
    assert_eq!(held(&client).len(), 2);
}

#[test]
fn the_undo_button_restores_another_deleted_card_while_a_state_reply_keeps_the_keyboard() {
    use cellix_wire::Key;
    let (_dir, mut core) = in_view();
    let mut client = comments_window(&mut core);
    press_word(&mut client, "Reply");
    client.typed("Still writing");
    open_delete(&mut client);
    settle(&mut core, &mut [&mut client]);
    assert!(
        client.grid.text().contains("Delete comment #2?"),
        "{}",
        client.grid.text()
    );
    client.key(Key::Char('y'), false);
    settle(&mut core, &mut [&mut client]);
    assert_eq!(held(&client).len(), 1);
    let text = client.grid.text();
    assert!(
        text.contains("Undo is at the top of Comments") && !text.contains("Ctrl+Z"),
        "{text}"
    );
    assert_eq!(client.state.window.comment_draft(), Some("Still writing"));
    // Ctrl+Z undoes the last word in the text box, not the card deletion.
    client.key(Key::Char('z'), true);
    settle(&mut core, &mut [&mut client]);
    assert_eq!(held(&client).len(), 1);
    assert_eq!(client.state.window.comment_draft(), Some("Still "));
    client.typed("writing");
    press_word(&mut client, "Undo");
    settle(&mut core, &mut [&mut client]);
    assert_eq!(held(&client).len(), 2);
    assert_eq!(client.state.window.comment_draft(), Some("Still writing"));
    client.typed(" here");
    client.key(Key::Enter, false);
    settle(&mut core, &mut [&mut client]);
    let cards = held(&client);
    assert_eq!(cards[0].replies.last().unwrap().text, "Still writing here");
    assert!(cards[1].replies.is_empty());
}

#[test]
fn the_state_comments_warning_keeps_both_files_and_one_windows_choice_reaches_both() {
    use cellix_review::threads::{load, save};
    use cellix_wire::Key;

    let (dir, mut core) = in_view();
    let mut a = comments_window(&mut core);
    let mut b = comments_window(&mut core);
    press_word(&mut a, "Reply");
    a.typed("Keep the reply");
    let previous = b.state.replica.comments.as_ref().unwrap().revision;
    // A competing file with a reused number arrives just before Enter.
    let other = thread(1, 1, "one", "A different comment");
    save(dir.path(), std::slice::from_ref(&other)).unwrap();
    a.key(Key::Enter, false);
    settle(&mut core, &mut [&mut a, &mut b]);
    assert_eq!(load(dir.path()).unwrap()[0].text, other.text);
    assert_eq!(held(&b)[0].replies.len(), 1);
    assert_eq!(
        a.state.window.comment_draft(),
        None,
        "already kept in the copy"
    );
    let copy = dir.path().join(".cellix/threads.mine-1.json");
    assert!(
        std::fs::read_to_string(&copy)
            .unwrap()
            .contains("Keep the reply")
    );
    for client in [&a, &b] {
        let grid = client.grid.text();
        assert!(
            grid.contains("Choose whose") && grid.contains("threads.mine-1.json"),
            "{grid}"
        );
    }
    // A click for an older picture cannot even raise the question.
    use cellix_wire::state::{Act, Action, COMMENTS};
    b.send(&cellix_wire::ClientMsg::Act(Act {
        epoch: b.state.replica.epoch,
        serial: b.state.replica.through + 1,
        target: COMMENTS,
        revision: previous,
        action: Action::Comment {
            thread: 0,
            press: comments::Press::ChooseComments,
        },
    }));
    settle(&mut core, &mut [&mut a, &mut b]);
    assert!(core.app().state_question().is_none());
    press_word(&mut a, "Choose…");
    settle(&mut core, &mut [&mut a, &mut b]);
    assert!(
        b.grid.text().contains("Keep your comments or theirs?"),
        "{}",
        b.grid.text()
    );
    press_word(&mut a, "Take Theirs");
    settle(&mut core, &mut [&mut a, &mut b]);
    for client in [&a, &b] {
        assert_eq!(held(client)[0].text, other.text, "{}", client.grid.text());
        assert!(!client.grid.text().contains("Choose whose"));
    }
    assert!(
        std::fs::read_to_string(&copy)
            .unwrap()
            .contains("Keep the reply")
    );
    assert_eq!(load(dir.path()).unwrap()[0].text, other.text);
}

#[test]
fn an_unwritable_state_reply_without_a_backup_keeps_the_local_words_to_copy() {
    use cellix_wire::Key;
    let (dir, mut core) = in_view();
    let mut a = comments_window(&mut core);
    press_word(&mut a, "Reply");
    a.typed("Keep even without a backup");
    let folder = dir.path().join(".cellix");
    if folder.exists() {
        std::fs::rename(&folder, dir.path().join("aside")).unwrap();
    }
    std::fs::write(&folder, "blocked").unwrap();
    a.key(Key::Enter, false);
    settle(&mut core, &mut [&mut a]);
    assert_eq!(
        a.state.window.comment_draft(),
        Some("Keep even without a backup")
    );
    let warning = a
        .state
        .replica
        .comments
        .as_ref()
        .unwrap()
        .checks
        .warning
        .as_ref()
        .unwrap();
    assert_eq!(warning.kept, None);
    assert!(a.grid.text().contains("aren't saved"), "{}", a.grid.text());
    a.key(Key::Enter, false);
    settle(&mut core, &mut [&mut a]);
    assert_eq!(held(&a)[0].replies.len(), 1);
    a.key(Key::Char('a'), true);
    a.key(Key::Char('c'), true);
    assert_eq!(
        a.copied.last().map(String::as_str),
        Some("Keep even without a backup")
    );
}

#[test]
fn the_state_backup_path_survives_a_narrow_window_and_save_mine_restores_the_reply() {
    let (dir, mut core) = in_view();
    let mut a = comments_window(&mut core);
    press_word(&mut a, "Reply");
    a.typed("Before sunrise");
    let folder = dir.path().join(".cellix");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("threads.json"), "{broken").unwrap();
    a.key(cellix_wire::Key::Enter, false);
    settle(&mut core, &mut [&mut a]);
    let out = a.state.resize((64, 40));
    a.out(out);
    settle(&mut core, &mut [&mut a]);
    if a.state.window.shown_comments().is_none() {
        panel(&mut a, cellix_input::Command::ShowComments);
        settle(&mut core, &mut [&mut a]);
    }
    let text = a.grid.text();
    assert!(text.contains("threads.mine-1.json"), "{text}");
    press_word(&mut a, "Save Mine…");
    settle(&mut core, &mut [&mut a]);
    assert!(
        a.grid.text().contains("Put the comments file aside?"),
        "{}",
        a.grid.text()
    );
    a.key(cellix_wire::Key::Tab, false);
    a.key(cellix_wire::Key::Enter, false);
    settle(&mut core, &mut [&mut a]);
    assert!(
        !a.grid.text().contains("threads.mine-1.json"),
        "{}",
        a.grid.text()
    );
    let saved = cellix_review::threads::load(dir.path()).unwrap();
    assert_eq!(saved[0].replies.len(), 1);
    assert_eq!(saved[0].replies[0].text, "Before sunrise");
    assert!(std::fs::read_dir(folder).unwrap().flatten().any(|entry| {
        std::fs::read_to_string(entry.path())
            .as_deref()
            .is_ok_and(|s| s == "{broken")
    }));
}

#[test]
fn a_state_reply_held_over_delete_waits_for_the_new_picture_and_never_uses_an_undone_card() {
    use cellix_wire::Key;
    let (dir, mut core) = in_view();
    let mut a = comments_window(&mut core);
    let mut b = comments_window(&mut core);
    press_word(&mut a, "Reply");
    a.typed("Still yours to send");
    settle(&mut core, &mut [&mut a, &mut b]);
    assert!(!b.grid.text().contains("Still yours to send"));
    open_delete(&mut b);
    settle(&mut core, &mut [&mut a, &mut b]);
    a.hold_picture = true;
    b.key(Key::Char('y'), false);
    settle(&mut core, &mut [&mut a, &mut b]);
    a.key(Key::Enter, false);
    settle(&mut core, &mut [&mut a, &mut b]);
    assert_eq!(held(&b).len(), 1);
    assert_eq!(a.state.window.comment_draft(), Some("Still yours to send"));
    press_word(&mut b, "Undo");
    settle(&mut core, &mut [&mut a, &mut b]);
    assert_eq!(held(&b).len(), 2);
    a.hold_picture = false;
    a.state.presented();
    let picture = a.grid.text();
    assert!(picture.contains("new comment"), "{picture}");
    assert!(
        picture
            .lines()
            .any(|row| row.contains("Comment") && row.contains("Cancel")),
        "{picture}"
    );
    a.key(Key::Enter, false);
    a.key(Key::Enter, false);
    settle(&mut core, &mut [&mut a, &mut b]);
    let saved = cellix_review::threads::load(dir.path()).unwrap();
    assert_eq!(saved.len(), 3, "{}", a.grid.text());
    assert!(saved.iter().all(|t| t.replies.is_empty()));
    assert_eq!(saved[2].text, "Still yours to send");
    assert_eq!(saved[2].quote, "one");
    assert_eq!(saved[2].file, "notes.md");
    assert_eq!(saved[2].line, 1);
    assert!(b.grid.text().contains("Still yours to send"));
}

#[test]
fn cancelling_or_losing_a_state_draft_lets_the_comments_file_refresh_again() {
    for cancel in [true, false] {
        let (dir, mut core) = in_view();
        let mut a = comments_window(&mut core);
        let mut b = comments_window(&mut core);
        press_word(&mut a, "Reply");
        a.typed("Unpublished");
        settle(&mut core, &mut [&mut a, &mut b]);
        cellix_review::threads::save(dir.path(), &[thread(1, 1, "other", "From disk")]).unwrap();
        past_a_tick(&mut core, &mut b);
        assert_eq!(held(&b)[0].text, "Say which one.");
        if cancel {
            a.key(cellix_wire::Key::Esc, false);
            settle(&mut core, &mut [&mut a, &mut b]);
        } else {
            drop(a);
        }
        past_a_tick(&mut core, &mut b);
        assert_eq!(held(&b)[0].text, "From disk", "cancel={cancel}");
        assert!(held(&b)[0].replies.is_empty());
    }
}

#[test]
fn state_todo_give_sends_a_linked_task_once_and_only_after_a_menu_choice() {
    use cellix_review::todos;
    use cellix_wire::Key;
    let (dir, mut core) = in_view();
    core.app_mut()
        .start_stand_in("Codex", "printf READY; exec cat > agent-input.txt");
    let mut a = linked_todo(&mut core);
    let mut b = StateClient::attach(&mut core, (150, 42));
    settle(&mut core, &mut [&mut a, &mut b]);
    let open = |window: &mut StateClient| {
        let grid = &window.grid;
        let y = (0..grid.height())
            .find(|y| grid.row_text(*y).contains("[Give"))
            .unwrap_or_else(|| panic!("{}", grid.text()));
        let x = (0..grid.width())
            .rev()
            .find(|x| grid.cell(*x, y).symbol.as_str() == "▾")
            .unwrap();
        for kind in [cellix_wire::MouseKind::Left, cellix_wire::MouseKind::Up] {
            window.input(cellix_wire::Input::Mouse {
                kind,
                x: x as f32 + 0.5,
                y: y as f32 + 0.5,
                steps: 1,
                mods: Default::default(),
            });
        }
    };
    open(&mut a);
    a.key(Key::Esc, false);
    settle(&mut core, &mut [&mut a, &mut b]);
    assert!(a.state.window.todo_form().is_some());
    assert!(todos::list(dir.path()).is_empty());
    assert!(received(&dir, "agent-input.txt").is_empty());
    open(&mut a);
    assert!(
        a.state
            .window
            .menu
            .as_ref()
            .unwrap()
            .labels()
            .contains(&"Codex".to_owned())
    );
    a.key(Key::Down, false);
    assert_eq!(
        a.state.window.menu.as_ref().unwrap().selected_label(),
        Some("Codex")
    );
    a.key(Key::Enter, false);
    settle(&mut core, &mut [&mut a, &mut b]);
    assert!(a.state.window.todo_form().is_none(), "{}", a.grid.text());
    assert_eq!(
        todos::list(dir.path())[0].state,
        todos::State::Doing,
        "{}",
        a.grid.text()
    );
    settle_until(&mut core, &mut [&mut a, &mut b], |_| {
        received(&dir, "agent-input.txt").contains("Say which one.")
    });
    assert_eq!(
        received(&dir, "agent-input.txt")
            .matches("Say which one.")
            .count(),
        1
    );
    let list = todos::list(dir.path());
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].comment.as_ref().unwrap().comment, 1);
    assert_eq!(list[0].state, todos::State::Doing);
    assert_eq!(list[0].owner, "Codex");
    assert!(a.state.window.todo_form().is_none());
    assert!(b.state.window.menu.is_none());
}

/// Next Comment and Previous Comment go through the file's comments in the order their words
/// stand in, round at the ends: each selects its words, shows its card and says which of how
/// many, as on frames.
#[test]
fn a_state_window_goes_through_a_files_comments_in_their_order() {
    use cellix_input::Command;
    let text = "Alpha one here.\n\nBeta two here.\n\nGamma three here.\n";
    let (_dir, mut core) = core_with(&[("note.md", text)]);
    for (id, line, quote, said) in [
        (1, 5, "Gamma", "Third"),
        (2, 1, "Alpha", "First"),
        (3, 3, "Beta", "Second"),
    ] {
        let mut made = thread(id, line, quote, said);
        made.file = "note.md".into();
        core.app_mut().threads_for_test().push(made);
    }
    let mut a = StateClient::attach(&mut core, (150, 40));
    settle(&mut core, &mut [&mut a]);
    for (command, says, quote, said) in [
        (Command::NextComment, "Comment 2 of 3", "Beta", "Second"),
        (Command::NextComment, "Comment 3 of 3", "Gamma", "Third"),
        (Command::NextComment, "Comment 1 of 3", "Alpha", "First"),
        (Command::PreviousComment, "Comment 3 of 3", "Gamma", "Third"),
    ] {
        let window = &mut a.state.window;
        let out = window.command(&mut a.state.replica, command, &*a.measure);
        a.out(out.unwrap());
        settle(&mut core, &mut [&mut a]);
        let shown = a.grid.text();
        assert!(shown.contains(says), "{says}: {shown}");
        assert!(shown.contains(said), "its card shows: {shown}");
        let (start, end) = a.state.window.panes[0].selection().expect("its words");
        assert_eq!(start.0, end.0, "{says}");
        let line = text.lines().nth(start.0 as usize).unwrap();
        assert!(line.contains(quote), "{says}: {line}");
        assert_eq!(end.1 - start.1, quote.len(), "{says}");
    }
}

/// Ctrl+F after a press on the Comments list looks through every card, past those in view, and
/// a press on the file gives Find back to the file.
#[test]
fn find_in_a_state_window_looks_through_the_comments_list() {
    let (_dir, mut core) = core_with(&[("note.md", "Alpha one here.\n\nneedle there\n")]);
    for id in 1..=12 {
        let said = if id % 6 == 0 {
            "a needle in it"
        } else {
            "plain words"
        };
        let mut made = thread(id, 1, "Alpha", said);
        made.file = "note.md".into();
        core.app_mut().threads_for_test().push(made);
    }
    let mut a = StateClient::attach(&mut core, (150, 40));
    settle(&mut core, &mut [&mut a]);
    panel(&mut a, cellix_input::Command::ShowComments);
    settle(&mut core, &mut [&mut a]);
    press_word(&mut a, "plain words");
    a.key(Key::Char('f'), true);
    a.typed("needle");
    settle(&mut core, &mut [&mut a]);
    let text = a.grid.text();
    assert!(text.contains("1 of 2"), "{text}");
    assert!(text.contains("a needle in it"), "{text}");
    a.key(Key::Enter, false);
    settle(&mut core, &mut [&mut a]);
    let text = a.grid.text();
    assert!(
        text.contains("2 of 2") && text.contains("a needle in it"),
        "{text}"
    );
    a.key(Key::Esc, false);
    press_word(&mut a, "there");
    a.key(Key::Char('f'), true);
    a.typed("needle");
    settle(&mut core, &mut [&mut a]);
    assert!(a.grid.text().contains("1 of 1"), "{}", a.grid.text());
}

/// The project's pictures open over a pane under its file too, where the window is narrow.
#[test]
fn a_narrow_state_windows_reply_lists_the_projects_pictures() {
    let (dir, mut core) = in_view();
    std::fs::create_dir(dir.path().join("figures")).unwrap();
    std::fs::write(dir.path().join("figures/rain map.png"), picture_bytes()).unwrap();
    for cell in [None, Some((10, 28))] {
        let minor = cellix_wire::MINOR;
        let mut a = StateClient::attach_with_cell(&mut core, (64, 34), minor, cell);
        settle(&mut core, &mut [&mut a]);
        if !a.grid.text().contains("2 of yours") && !a.grid.text().contains("1 of yours") {
            let window = &mut a.state.window;
            let show = cellix_input::Command::ShowComments;
            let out = window.command(&mut a.state.replica, show, &*a.measure);
            a.out(out.unwrap());
            settle(&mut core, &mut [&mut a]);
        }
        press_word(&mut a, "Say which one.");
        settle(&mut core, &mut [&mut a]);
        press_word(&mut a, "Reply");
        a.typed("See");
        picture_menu(&mut a);
        press_word(&mut a, "From This Project");
        settle_until(&mut core, &mut [&mut a], |c| {
            c[0].grid.text().contains("rain map.png")
        });
    }
}
