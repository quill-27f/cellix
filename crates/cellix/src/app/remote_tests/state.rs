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
