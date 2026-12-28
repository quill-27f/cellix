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
        press_word(&mut a, where_);
        command(&mut a, Command::AddComment);
        a.typed(words);
        a.key(WireKey::Enter, false);
        settle(&mut core, &mut [&mut a]);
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

#[test]
fn a_state_post_queue_leaves_a_draft_edited_while_the_previous_post_was_running() {
    let (dir, mut core, mut a) = two_drafts();
    holding_stand_in(dir.path(), r#"{"id":"c-77"}"#);
    press_word(&mut a, "Post All Drafts");
    settle(&mut core, &mut [&mut a]);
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
