//! Two state windows sharing one remote document worker and independent views.
use super::*;
use crate::server::Core;
use crate::server::state_harness::{StateClient, press_word, settle};
use cellix_render::CellMeasure;
use cellix_wire::Key as WireKey;

fn command(client: &mut StateClient, command: Command) {
    let c = &mut client.state;
    let out = c
        .window
        .command(&mut c.replica, command, &CellMeasure)
        .unwrap();
    client.out(out);
}

fn paste_link(client: &mut StateClient, text: &str) {
    command(client, Command::ReviewRemoteDoc);
    let c = &mut client.state;
    let out = c.window.paste(&mut c.replica, text, &CellMeasure);
    client.out(out);
}

fn wait_for(core: &mut Core, client: &mut StateClient, words: &str) {
    let start = Instant::now();
    loop {
        settle(core, &mut [client]);
        if client.grid.text().contains(words) {
            break;
        }
        assert!(
            start.elapsed() < Duration::from_secs(12),
            "missing {words} in {}",
            client.grid.text()
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn workspace() -> (TempDir, Core) {
    let (dir, mut app) = project();
    stand_in(dir.path());
    let file = dir.path().join("local.rs");
    fs::write(&file, "fn local() {}\n").unwrap();
    app.open(&file).unwrap();
    answers(dir.path(), 1, &printed(&read_answer(json!([]))));
    (dir, Core::new(app, None))
}

#[test]
fn the_remote_picker_and_newly_read_document_stay_in_the_requesting_window() {
    let (dir, mut core) = workspace();
    let mut a = StateClient::attach(&mut core, (210, 46));
    let mut b = StateClient::attach(&mut core, (210, 46));
    settle(&mut core, &mut [&mut a, &mut b]);
    let local = b.state.window.file().unwrap();
    paste_link(&mut a, &format!("{LINK}\r\nignore"));
    settle(&mut core, &mut [&mut a, &mut b]);
    assert!(a.grid.text().contains("Link to the doc"));
    assert!(!a.grid.text().contains("ignore"));
    assert!(!b.grid.text().contains(LINK));
    a.key(WireKey::Enter, false);
    settle(&mut core, &mut [&mut a, &mut b]);
    assert!(a.grid.text().contains("tracker"), "{}", a.grid.text());
    assert!(!b.grid.text().contains("tracker"));
    assert_eq!(runs(dir.path()), 0);
    press_word(&mut a, SERVER);
    wait_for(&mut core, &mut a, "From team-docs, read by Claude Code");
    settle(&mut core, &mut [&mut a, &mut b]);
    assert_eq!(runs(dir.path()), 1);
    let (args, prompt, _) = given(dir.path(), 1);
    assert_eq!(values(&args, "--allowedTools"), ["mcp__team-docs__*"]);
    assert!(prompt.contains("Use only the tools that read") && prompt.contains(LINK));
    assert!(
        a.grid.text().contains("Where does 3x come from?"),
        "{}",
        a.grid.text()
    );
    // The end of a long paragraph must be visible beside the discussion.
    assert!(a.grid.text().contains("holiday week."), "{}", a.grid.text());
    assert_ne!(a.state.window.file(), Some(local));
    assert_eq!(b.state.window.file(), Some(local));
    assert!(b.grid.text().contains("fn local()"));
    assert!(!b.grid.text().contains("From team-docs"));
    assert!(
        b.state
            .replica
            .shell
            .remote
            .as_ref()
            .unwrap()
            .read
            .is_none()
    );
}

#[test]
fn a_remote_server_removed_while_the_picker_is_open_cannot_start_a_read() {
    let (dir, mut core) = workspace();
    let mut a = StateClient::attach(&mut core, (210, 46));
    settle(&mut core, &mut [&mut a]);
    paste_link(&mut a, LINK);
    a.key(WireKey::Enter, false);
    wait_for(&mut core, &mut a, "tracker");
    fs::write(dir.path().join("home/.claude.json"), "{}").unwrap();
    press_word(&mut a, SERVER);
    wait_for(&mut core, &mut a, "server list changed");
    assert_eq!(runs(dir.path()), 0);
    assert_eq!(core.app().settings.remote_docs_mcp, None);
}

#[test]
fn a_failed_remote_write_leaves_the_discussion_and_local_tab_untouched() {
    let (dir, mut core) = workspace();
    let mut a = StateClient::attach(&mut core, (210, 46));
    settle(&mut core, &mut [&mut a]);
    let local = a.state.window.file();
    let folder = remote::folder(dir.path(), &remote::slug(LINK));
    fs::create_dir_all(folder.join("doc.md.tmp")).unwrap();
    paste_link(&mut a, LINK);
    a.key(WireKey::Enter, false);
    wait_for(&mut core, &mut a, "tracker");
    press_word(&mut a, SERVER);
    wait_for(&mut core, &mut a, "Couldn't keep the doc");
    assert!(core.app().threads.is_empty());
    assert_eq!(a.state.window.file(), local);
    assert_eq!(runs(dir.path()), 1);
}

#[test]
fn a_state_sync_reads_the_requested_doc_again_without_switching_the_other_window() {
    let (dir, mut core) = workspace();
    let mut a = StateClient::attach(&mut core, (210, 46));
    let mut b = StateClient::attach(&mut core, (210, 46));
    settle(&mut core, &mut [&mut a, &mut b]);
    let local = b.state.window.file();
    paste_link(&mut a, LINK);
    a.key(WireKey::Enter, false);
    wait_for(&mut core, &mut a, "tracker");
    press_word(&mut a, SERVER);
    wait_for(&mut core, &mut a, "From team-docs");
    let new = json!([{"id":"c2","author":"Arun","quote":"Traffic","text":"Consider peaks too."}]);
    answers(dir.path(), 2, &printed(&read_answer(new)));
    press_word(&mut a, "Sync");
    wait_for(&mut core, &mut a, "Synced: 1 new comment");
    settle(&mut core, &mut [&mut a, &mut b]);
    assert!(
        a.grid.text().contains("Consider peaks too."),
        "{}",
        a.grid.text()
    );
    assert_eq!(b.state.window.file(), local);
    assert_eq!(runs(dir.path()), 2);
    assert!(
        given(dir.path(), 2)
            .1
            .contains("Use only the tools that read")
    );
}

#[test]
fn the_remote_link_prompt_keeps_editing_commands_off_the_file_until_cancelled() {
    let (dir, mut core) = workspace();
    let mut a = StateClient::attach(&mut core, (210, 46));
    settle(&mut core, &mut [&mut a]);
    let local = a.state.window.file().unwrap();
    paste_link(&mut a, LINK);
    command(&mut a, Command::SelectAll);
    command(&mut a, Command::Cut);
    assert_eq!(a.copied.last().map(String::as_str), Some(LINK));
    a.key(WireKey::Esc, false);
    settle(&mut core, &mut [&mut a]);
    assert!(!a.grid.text().contains("Link to the doc"));
    assert_eq!(
        core.app().state_buffer(local).unwrap().text(),
        "fn local() {}\n"
    );
    assert_eq!(runs(dir.path()), 0);
}

fn opened() -> (TempDir, Core, StateClient) {
    let (dir, mut core) = workspace();
    let mut a = StateClient::attach(&mut core, (210, 46));
    settle(&mut core, &mut [&mut a]);
    paste_link(&mut a, LINK);
    a.key(WireKey::Enter, false);
    wait_for(&mut core, &mut a, "tracker");
    press_word(&mut a, SERVER);
    wait_for(&mut core, &mut a, "From team-docs");
    (dir, core, a)
}

fn with_reply() -> (TempDir, Core, StateClient) {
    let (dir, mut core, mut a) = opened();
    press_word(&mut a, "Reply");
    a.typed("Draft on capacity");
    a.key(WireKey::Enter, false);
    wait_for(&mut core, &mut a, "Post Reply");
    assert_eq!(runs(dir.path()), 1, "Enter must only save the draft");
    (dir, core, a)
}

fn second_reader(core: &mut Core) -> StateClient {
    let mut b = StateClient::attach(core, (210, 46));
    settle(core, &mut [&mut b]);
    b.press_tab("Queue service launch");
    settle(core, &mut [&mut b]);
    if !b.grid.text().contains("Where does 3x come from?") {
        command(&mut b, Command::ShowComments);
    }
    wait_for(core, &mut b, "Where does 3x come from?");
    b
}

#[test]
fn closing_a_shared_remote_review_tells_only_the_closing_window_about_kept_replies() {
    let (dir, mut core, mut a) = with_reply();
    let mut b = second_reader(&mut core);
    settle(&mut core, &mut [&mut a, &mut b]);
    assert!(b.grid.text().contains("Draft on capacity"));
    command(&mut a, Command::CloseTab);
    settle(&mut core, &mut [&mut a, &mut b]);
    let message = "1 unsent comment kept: open the review again to send it";
    assert!(a.grid.text().contains(message), "{}", a.grid.text());
    assert!(
        !b.grid.text().contains("unsent comment kept"),
        "{}",
        b.grid.text()
    );
    for window in [&a, &b] {
        let grid = window.grid.text();
        assert!(
            !grid.contains("Draft on capacity") && !grid.contains("Queue service launch"),
            "{grid}"
        );
    }
    assert_eq!(runs(dir.path()), 1, "closing never posts");
    assert!(
        core.app()
            .threads
            .iter()
            .flat_map(|t| &t.replies)
            .any(|r| r.text == "Draft on capacity"
                && r.remote.as_ref().is_some_and(|r| r.unposted()))
    );
}

#[test]
fn two_state_windows_posting_the_same_reply_send_its_words_only_once() {
    let (dir, mut core, mut a) = with_reply();
    let mut b = second_reader(&mut core);
    // Opening the second reader can advance the first window's comment revision.
    settle(&mut core, &mut [&mut a, &mut b]);
    answers(dir.path(), 2, &printed(r#"{"id":"r-confirmed"}"#));
    press_word(&mut a, "Post Reply");
    press_word(&mut b, "Post Reply");
    let start = Instant::now();
    loop {
        settle(&mut core, &mut [&mut a, &mut b]);
        if core.app().threads[0]
            .replies
            .iter()
            .any(|r| r.remote.as_ref().is_some_and(|r| r.id == "r-confirmed"))
        {
            break;
        }
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "{}\n{:?}",
            a.grid.text(),
            a.replies
        );
        std::thread::sleep(Duration::from_millis(10));
    }
    for client in [&a, &b] {
        assert!(
            !client.grid.text().contains("Post Reply"),
            "{}",
            client.grid.text()
        );
    }
    let (args, prompt, _) = given(dir.path(), 2);
    assert_eq!(values(&args, "--allowedTools"), ["mcp__team-docs__*"]);
    assert!(
        prompt.contains("comment whose id is c1") && prompt.contains("Draft on capacity"),
        "{prompt}"
    );
    assert_eq!(runs(dir.path()), 2);
    assert!(
        a.replies
            .iter()
            .chain(&b.replies)
            .any(|r| r.outcome == cellix_wire::state::Outcome::Rejected)
    );
}

#[test]
fn a_state_post_reply_cannot_send_words_changed_after_the_card_was_drawn() {
    let (dir, mut core, mut a) = with_reply();
    press_word(&mut a, "Post Reply");
    core.app_mut().threads[0].replies.last_mut().unwrap().text = "Unseen edit".into();
    settle(&mut core, &mut [&mut a]);
    assert!(
        a.replies
            .iter()
            .any(|r| r.outcome == cellix_wire::state::Outcome::Rejected),
        "{:?}",
        a.replies
    );
    assert_eq!(runs(dir.path()), 1);
    assert!(core.app().remote.posts.is_empty());
}

#[test]
fn a_state_post_cannot_switch_servers_or_send_through_a_removed_server() {
    let (dir, mut core, mut a) = with_reply();
    fs::write(
        dir.path().join("home/.claude.json"),
        r#"{"mcpServers":{"tracker":{"command":"t"}}}"#,
    )
    .unwrap();
    press_word(&mut a, "Post Reply");
    settle(&mut core, &mut [&mut a]);
    assert!(
        a.grid.text().contains("no longer has the MCP server"),
        "{}",
        a.grid.text()
    );
    assert!(a.grid.text().contains("Post Reply"));
    assert_eq!(runs(dir.path()), 1);
    assert!(core.app().remote.posts.is_empty());
}

#[test]
fn an_uncertain_post_warns_before_retry_in_a_state_snapshot_and_a_delta() {
    let (dir, mut core, mut a) = with_reply();
    let reply = core.app_mut().threads[0].replies.last_mut().unwrap();
    let remote = reply.remote.as_mut().unwrap();
    remote.state = Sent::Posting;
    remote.doubted = true;
    wait_for(&mut core, &mut a, "May have been posted");
    let b = second_reader(&mut core);
    for client in [&a, &b] {
        let text = client.grid.text();
        assert!(
            text.contains("May have been posted") && text.contains("Retry"),
            "{text}"
        );
        let thread = &client.state.replica.comments.as_ref().unwrap().threads[0].thread;
        assert!(
            thread
                .replies
                .last()
                .unwrap()
                .remote
                .as_ref()
                .unwrap()
                .doubted
        );
        assert!(!thread.remote.as_ref().unwrap().doubted);
    }
    assert_eq!(runs(dir.path()), 1);
}

fn two_drafts() -> (TempDir, Core, StateClient) {
    let (dir, mut core, mut a) = opened();
    for (where_, words) in [
        ("Traffic and capacity", "Discuss the estimate?"),
        ("At launch", "Check the timing?"),
    ] {
        // The toolbar and comments can arrive before the first watched
        // lines. Wait for the passage the mouse is about to select.
        wait_for(&mut core, &mut a, where_);
        press_word(&mut a, where_);
        command(&mut a, Command::AddComment);
        a.typed(words);
        a.key(WireKey::Enter, false);
        // The text is visible in the composer before the saved card arrives.
        // Post All must use the revision containing both of the new cards.
        crate::server::state_harness::settle_until(&mut core, &mut [&mut a], |clients| {
            clients[0]
                .state
                .replica
                .comments
                .as_ref()
                .is_some_and(|shown| shown.threads.iter().any(|card| card.thread.text == words))
        });
        assert!(a.grid.text().contains(words), "{}", a.grid.text());
    }
    assert_eq!(runs(dir.path()), 1);
    (dir, core, a)
}

#[test]
fn post_all_confirms_only_in_the_window_that_asked_and_rejects_replaced_drafts() {
    let (dir, mut core, mut a) = two_drafts();
    let mut b = second_reader(&mut core);
    // Opening the second reader can advance the first window's comment revision.
    settle(&mut core, &mut [&mut a, &mut b]);
    let title = "Post 2 comments to the doc?";
    press_word(&mut a, "Post All Drafts");
    settle(&mut core, &mut [&mut a, &mut b]);
    assert!(a.grid.text().contains(title), "{}", a.grid.text());
    assert!(!b.grid.text().contains(title));
    a.key(WireKey::Enter, false);
    settle(&mut core, &mut [&mut a, &mut b]);
    assert!(!a.grid.text().contains(title));
    assert_eq!(runs(dir.path()), 1);
    press_word(&mut a, "Post All Drafts");
    settle(&mut core, &mut [&mut a, &mut b]);
    core.app_mut().threads.last_mut().unwrap().text = "Changed while confirming".into();
    a.key(WireKey::Char('y'), false);
    settle(&mut core, &mut [&mut a, &mut b]);
    assert!(
        a.replies
            .iter()
            .any(|r| r.outcome == cellix_wire::state::Outcome::Rejected),
        "{:?}",
        a.replies
    );
    assert_eq!(runs(dir.path()), 1);
    assert!(core.app().remote.posts.is_empty());
}

/// A tick can find the quotes for the first time while the person reads
/// the confirmation, or while the second post waits behind the first.
#[test]
fn the_first_quote_scan_keeps_an_unchanged_review_approved() {
    for confirmed in [false, true] {
        let (dir, mut core, mut a) = two_drafts();
        holding_stand_in(dir.path(), r#"{"id":"c-77"}"#);
        press_word(&mut a, "Post All Drafts");
        wait_for(&mut core, &mut a, "Post 2 comments to the doc?");
        if confirmed {
            a.key(WireKey::Char('y'), false);
            settle(&mut core, &mut [&mut a]);
            assert_eq!(core.app().remote.posts.len(), 1, "{}", a.grid.text());
        }
        let doc = core
            .app()
            .editors
            .iter()
            .position(|editor| editor.buffer.path().is_some_and(|p| p.ends_with("doc.md")))
            .unwrap();
        core.app_mut()
            .in_front(Some(doc), |app| app.follow_threads());
        if !confirmed {
            a.key(WireKey::Char('y'), false);
            settle(&mut core, &mut [&mut a]);
        }
        fs::write(dir.path().join("go"), "").unwrap();
        let start = Instant::now();
        while core.app().checks.bulk.is_some() || !core.app().remote.posts.is_empty() {
            assert!(
                start.elapsed() < Duration::from_secs(12),
                "{}",
                a.grid.text()
            );
            settle(&mut core, &mut [&mut a]);
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(
            held_runs(dir.path()),
            2,
            "confirmed={confirmed}: {}",
            a.grid.text()
        );
        assert!(!core.app().threads.iter().any(|t| t.unposted()));
    }
}

#[test]
fn a_state_post_queue_leaves_a_draft_edited_while_the_previous_post_was_running() {
    let (dir, mut core, mut a) = two_drafts();
    holding_stand_in(dir.path(), r#"{"id":"c-77"}"#);
    press_word(&mut a, "Post All Drafts");
    wait_for(&mut core, &mut a, "Post 2 comments to the doc?");
    a.key(WireKey::Char('y'), false);
    settle(&mut core, &mut [&mut a]);
    assert_eq!(core.app().remote.posts.len(), 1, "{}", a.grid.text());
    let first = core.app().remote.posts[0].thread;
    let next = core
        .app_mut()
        .threads
        .iter_mut()
        .find(|t| t.unposted() && t.id != first)
        .unwrap();
    next.text = "Still private".into();
    fs::write(dir.path().join("go"), "").unwrap();
    let start = Instant::now();
    while core.app().checks.bulk.is_some() || !core.app().remote.posts.is_empty() {
        assert!(
            start.elapsed() < Duration::from_secs(12),
            "{}",
            a.grid.text()
        );
        settle(&mut core, &mut [&mut a]);
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(held_runs(dir.path()), 1);
    assert_eq!(state_of(core.app(), "Still private"), Some(Sent::Draft));
    assert!(
        core.app()
            .threads
            .iter()
            .any(|t| t.id == first && t.remote.as_ref().unwrap().id == "c-77")
    );
}

#[test]
fn ending_a_state_review_waits_for_the_same_local_review_and_preserves_a_new_reply() {
    let (dir, mut core, mut a) = opened();
    let mut b = second_reader(&mut core);
    // Opening the second reader can advance the first window's comment revision.
    settle(&mut core, &mut [&mut a, &mut b]);
    let folder = remote::folder(dir.path(), &remote::slug(LINK));
    press_word(&mut a, "⋯");
    settle(&mut core, &mut [&mut a]);
    press_word(&mut a, "End Review");
    settle(&mut core, &mut [&mut a, &mut b]);
    assert!(
        a.grid.text().contains("End this review?"),
        "{}",
        a.grid.text()
    );
    assert!(!b.grid.text().contains("End this review?"));
    press_word(&mut b, "Reply");
    b.typed("New reply while confirming");
    b.key(WireKey::Enter, false);
    settle(&mut core, &mut [&mut a, &mut b]);
    a.key(WireKey::Char('y'), false);
    settle(&mut core, &mut [&mut a, &mut b]);
    assert!(folder.is_dir());
    assert!(
        a.replies
            .iter()
            .any(|r| r.outcome == cellix_wire::state::Outcome::Rejected)
    );
    assert!(b.grid.text().contains("New reply while confirming"));
    assert_eq!(runs(dir.path()), 1);
}

fn point_at_reply(a: &mut StateClient) {
    let (x, y) = find(&a.grid, "Draft on capacity");
    a.input(cellix_wire::Input::Mouse {
        kind: cellix_wire::MouseKind::Move,
        x: f32::from(x) + 0.5,
        y: f32::from(y) + 0.5,
        steps: 1,
        mods: Default::default(),
    });
}

#[test]
fn a_reply_being_posted_in_a_second_window_survives_an_earlier_delete_confirmation() {
    let (dir, mut core, mut a) = with_reply();
    let mut b = second_reader(&mut core);
    settle(&mut core, &mut [&mut a, &mut b]);
    holding_stand_in(dir.path(), r#"{"id":"posted-43"}"#);
    point_at_reply(&mut a);
    press_word(&mut a, "Delete");
    settle(&mut core, &mut [&mut a, &mut b]);
    assert!(
        a.grid.text().contains("Delete reply 2 on #1?"),
        "{}",
        a.grid.text()
    );
    press_word(&mut b, "Post Reply");
    settle(&mut core, &mut [&mut a, &mut b]);
    assert!(
        core.app().threads[0].replies[1]
            .remote
            .as_ref()
            .unwrap()
            .posting()
    );
    a.key(WireKey::Char('y'), false);
    settle(&mut core, &mut [&mut a, &mut b]);
    fs::write(dir.path().join("go"), "").unwrap();
    let screen = a.grid.text();
    assert!(
        screen.contains("That comment has changed") && !screen.contains("Delete reply 2"),
        "{screen}"
    );
    crate::server::state_harness::settle_until(&mut core, &mut [&mut a, &mut b], |clients| {
        clients[1].grid.text().contains("Posted")
    });
    let reply = &core.app().threads[0].replies[1];
    assert_eq!(reply.text, "Draft on capacity");
    assert_eq!(reply.remote.as_ref().unwrap().id, "posted-43");
    assert_eq!(held_runs(dir.path()), 1);
}

fn editing_a_remote_reply() -> (TempDir, Core, StateClient, StateClient) {
    let (dir, mut core, mut a) = with_reply();
    let mut b = second_reader(&mut core);
    settle(&mut core, &mut [&mut a, &mut b]);
    point_at_reply(&mut a);
    press_word(&mut a, "Edit");
    a.key(WireKey::Char('a'), true);
    a.typed("More capacity needed");
    assert!(
        a.grid.text().contains("More capacity needed"),
        "{}",
        a.grid.text()
    );
    (dir, core, a, b)
}

#[test]
fn editing_a_reply_another_state_window_posts_needs_confirmation_to_make_a_new_draft() {
    let (dir, mut core, mut a, mut b) = editing_a_remote_reply();
    holding_stand_in(dir.path(), r#"{"id":"reply-42"}"#);
    press_word(&mut b, "Post Reply");
    settle(&mut core, &mut [&mut a, &mut b]);
    a.key(WireKey::Enter, false);
    settle(&mut core, &mut [&mut a, &mut b]);
    let during = a.grid.text();
    fs::write(dir.path().join("go"), "").unwrap();
    assert!(
        during.contains("being posted") && during.contains("More capacity needed"),
        "{during}"
    );
    wait_for(&mut core, &mut a, "Already posted");
    let before = core.app().threads[0].replies.clone();
    assert_eq!(before.last().unwrap().text, "Draft on capacity");
    assert_eq!(
        before.last().unwrap().remote.as_ref().unwrap().id,
        "reply-42"
    );
    a.key(WireKey::Enter, false);
    settle(&mut core, &mut [&mut a, &mut b]);
    let text = a.grid.text();
    assert!(
        text.contains("as it was") && text.contains("More capacity needed"),
        "{text}"
    );
    assert_eq!(core.app().threads[0].replies, before);
    a.key(WireKey::Enter, false);
    settle(&mut core, &mut [&mut a, &mut b]);
    let replies = &core.app().threads[0].replies;
    assert_eq!(replies.len(), before.len() + 1);
    assert_eq!(&replies[..before.len()], &before);
    let new = replies.last().unwrap();
    assert_eq!(new.text, "More capacity needed");
    assert!(new.remote.as_ref().unwrap().unposted());
    assert_eq!(held_runs(dir.path()), 1, "the new reply stays local");
    assert!(core.app().remote.posts.is_empty());
}

#[test]
fn a_state_edit_survives_a_failed_post_but_not_an_identical_replacement_reply() {
    for replace in [false, true] {
        let (dir, mut core, mut a, mut b) = editing_a_remote_reply();
        let reply = core.app_mut().threads[0].replies.last_mut().unwrap();
        reply.remote.as_mut().unwrap().state = Sent::Posting;
        wait_for(&mut core, &mut a, "being posted");
        a.key(WireKey::Enter, false);
        assert!(a.grid.text().contains("being posted"), "{}", a.grid.text());
        let reply = core.app_mut().threads[0].replies.last_mut().unwrap();
        reply.remote.as_mut().unwrap().state = Sent::Failed {
            why: "no answer".into(),
        };
        if replace {
            reply.id = Default::default();
        }
        let before = a.comment_changes.len();
        crate::server::state_harness::settle_until(&mut core, &mut [&mut a, &mut b], |clients| {
            clients[0].comment_changes.len() > before
        });
        a.key(WireKey::Enter, false);
        settle(&mut core, &mut [&mut a, &mut b]);
        let text = a.grid.text();
        let saved = core.app().threads[0].replies.last().unwrap();
        if replace {
            assert_eq!(saved.text, "Draft on capacity");
            assert!(
                text.contains("Comment changed") && text.contains("More capacity needed"),
                "{text}"
            );
            a.key(WireKey::Char('a'), true);
            a.key(WireKey::Char('c'), true);
            assert_eq!(a.copied.last().unwrap(), "More capacity needed");
        } else {
            assert_eq!(saved.text, "More capacity needed", "{text}");
        }
        assert!(saved.remote.as_ref().unwrap().unposted());
        assert_eq!(runs(dir.path()), 1);
    }
}

#[test]
fn post_reply_waits_for_the_replacement_card_to_reach_the_screen() {
    let (dir, mut core, mut a) = with_reply();
    let mut b = second_reader(&mut core);
    settle(&mut core, &mut [&mut a, &mut b]);
    let button = find(&a.grid, "Post Reply");
    a.hold_picture = true;
    point_at_reply(&mut b);
    press_word(&mut b, "Edit");
    b.key(WireKey::Char('a'), true);
    b.typed("Different question");
    b.key(WireKey::Enter, false);
    wait_for(&mut core, &mut a, "Different question");
    assert_eq!(find(&a.grid, "Post Reply"), button);
    answers(dir.path(), 2, &printed(r#"{"id":"checked-43"}"#));
    press_word(&mut a, "Post Reply");
    settle(&mut core, &mut [&mut a, &mut b]);
    assert!(core.app().remote.posts.is_empty());
    assert!(
        core.app().threads[0]
            .replies
            .last()
            .unwrap()
            .remote
            .as_ref()
            .unwrap()
            .unposted()
    );
    assert_eq!(runs(dir.path()), 1);
    assert!(
        a.grid.text().contains("Comments changed"),
        "{}",
        a.grid.text()
    );
    a.hold_picture = false;
    settle(&mut core, &mut [&mut a, &mut b]);
    press_word(&mut a, "Post Reply");
    wait_for(&mut core, &mut a, "Posted");
    assert_eq!(runs(dir.path()), 2);
    assert!(given(dir.path(), 2).1.contains("Different question"));
    assert_eq!(
        core.app().threads[0]
            .replies
            .last()
            .unwrap()
            .remote
            .as_ref()
            .unwrap()
            .id,
        "checked-43"
    );
}
