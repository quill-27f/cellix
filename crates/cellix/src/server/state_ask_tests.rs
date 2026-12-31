//! Ask through the client and the connection. The programs are the frame
//! tests' stand-ins, found on a path containing only this test's files.
use super::{state_harness::*, state_page_tests::select_for_bar, *};
use crate::app::ask_tests::{CLAUDE, given, runs, stand_in};
use cellix_wire::{
    ask::{Ask, Event},
    state::Action,
};
use std::fs;
use tempfile::TempDir;

const SIZE: (u16, u16) = (140, 42);
fn setup(name: &str, text: &str) -> (TempDir, Core, StateClient) {
    let (dir, mut core) = core_with(&[(name, text), ("other.txt", "Other")]);
    let bin = dir.path().join("bin");
    fs::create_dir(&bin).unwrap();
    core.app_mut().check_programs_for_test(&bin);
    let mut a = StateClient::attach(&mut core, SIZE);
    settle(&mut core, &mut [&mut a]);
    (dir, core, a)
}

fn field(a: &mut StateClient) {
    select_for_bar(a, "alpha");
    press_word(a, "Ask (Alt+A)");
    assert!(a.grid.text().contains("Simplify"), "{}", a.grid.text());
}
fn send(a: &mut StateClient, question: &str) {
    a.typed(question);
    a.key(Key::Enter, false);
}
fn go(dir: &TempDir) {
    fs::write(dir.path().join("go"), "").unwrap()
}
fn wait(core: &mut Core, a: &mut StateClient, words: &str) {
    let until = Instant::now() + std::time::Duration::from_secs(30);
    while !a.grid.text().contains(words) {
        settle(core, &mut [a]);
        assert!(
            Instant::now() < until,
            "missing {words} in {}",
            a.grid.text()
        );
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}
fn turn(a: &StateClient) -> u64 {
    a.answers
        .iter()
        .rev()
        .find(|msg| matches!(msg.event, Event::Started(_)))
        .expect("a private turn")
        .turn
}
fn act(a: &mut StateClient, action: Action) {
    let id = a.state.window.file().unwrap();
    let out = a.state.window.act_on(&a.state.replica, id, action);
    a.out(out)
}

#[test]
fn state_ask_reads_the_host_quote_and_copies_the_private_answer_on_each_surface() {
    for (name, text) in [
        ("main.rs", "fn alpha() {}\n"),
        ("notes.md", "# Learn\n\nAbout alpha here.\n"),
        ("data.csv", "model,loss\nalpha,0.12\n"),
        ("data.tsv", "model\tloss\nalpha\t0.12\n"),
    ] {
        let (dir, mut core, mut a) = setup(name, text);
        stand_in(dir.path(), "claude", CLAUDE);
        go(&dir);
        field(&mut a);
        press_word(&mut a, "Define");
        wait(&mut core, &mut a, "Follow Up");
        let (args, prompt) = given(dir.path(), "claude", 1);
        assert!(args.contains(&"--disallowedTools".into()));
        assert!(
            prompt.contains("⟦alpha⟧") && prompt.contains("Define this term"),
            "{name} {prompt}"
        );
        assert_eq!(
            fs::read_to_string(dir.path().join("bin/claude.side")).unwrap(),
            "1"
        );
        press_word(&mut a, "Copy");
        assert!(a.copied.last().unwrap().contains("examples in its prompt"));
        assert!(core.app_mut().threads_for_test().is_empty());
        press_word(&mut a, "Dismiss");
        assert!(!a.grid.text().contains("Follow Up"));
    }
}

#[test]
fn a_state_ask_stream_survives_an_edit_but_its_turn_is_private() {
    let (dir, mut core, mut a) = setup("notes.md", "About alpha here.\n");
    stand_in(dir.path(), "claude", CLAUDE);
    let mut b = StateClient::attach(&mut core, SIZE);
    settle(&mut core, &mut [&mut a, &mut b]);
    field(&mut a);
    send(&mut a, "What?");
    wait(&mut core, &mut a, "In-context");
    let serial = turn(&a);
    b.typed("New ");
    act(&mut b, Action::CancelAsk { turn: serial });
    act(
        &mut b,
        Action::Ask(Ask::Follow {
            turn: serial,
            question: "steal".into(),
        }),
    );
    settle(&mut core, &mut [&mut a, &mut b]);
    assert!(buffer_text(&core, "notes.md").contains("New "));
    assert_eq!(
        b.replies
            .iter()
            .filter(|r| r
                .correction
                .as_ref()
                .is_some_and(|s| s.contains("no longer open")))
            .count(),
        2
    );
    go(&dir);
    wait(&mut core, &mut a, "Follow Up");
    press_word(&mut a, "Follow Up");
    send(&mut a, "Why?");
    wait(&mut core, &mut a, "Follow Up");
    let (args, prompt) = given(dir.path(), "claude", 2);
    assert!(
        args.contains(&"--resume".into())
            && prompt.contains("Why?")
            && !prompt.contains("About alpha"),
        "{args:?} {prompt}"
    );
    settle(&mut core, &mut [&mut a, &mut b]);
    assert!(b.answers.is_empty());
}

#[test]
fn state_ask_refuses_a_changed_revision_without_losing_the_typed_question() {
    let (dir, mut core, mut a) = setup("main.rs", "fn alpha() {}");
    stand_in(dir.path(), "claude", CLAUDE);
    let mut b = StateClient::attach(&mut core, SIZE);
    settle(&mut core, &mut [&mut a, &mut b]);
    field(&mut a);
    b.typed(" ");
    // The host has accepted the edit but A is still reading the old screen.
    settle(&mut core, &mut [&mut b]);
    assert_eq!(buffer_text(&core, "main.rs"), " fn alpha() {}");
    send(&mut a, "Keep my words");
    settle(&mut core, &mut [&mut a, &mut b]);
    let text = a.grid.text();
    assert!(
        text.contains("Keep my words") && text.contains("selection changed"),
        "{text}"
    );
    assert_eq!(runs(dir.path(), "claude"), 0);
}

#[test]
fn state_ask_resumes_the_file_and_keeps_parallel_runs_out_of_its_session() {
    let (dir, mut core, mut a) = setup("notes.md", "About alpha here.\n");
    stand_in(dir.path(), "claude", CLAUDE);
    go(&dir);
    field(&mut a);
    send(&mut a, "First");
    wait(&mut core, &mut a, "Follow Up");
    press_word(&mut a, "Dismiss");
    fs::remove_file(dir.path().join("go")).unwrap();
    let mut b = StateClient::attach(&mut core, SIZE);
    settle(&mut core, &mut [&mut a, &mut b]);
    field(&mut b);
    send(&mut b, "Later");
    wait(&mut core, &mut b, "In-context");
    let (args, prompt) = given(dir.path(), "claude", 2);
    assert!(
        args.contains(&"--resume".into()) && prompt.contains("Another side question"),
        "{args:?} {prompt}"
    );
    let other: Vec<_> = CLAUDE
        .iter()
        .map(|line| line.replace("side-1", "private"))
        .collect();
    fs::write(dir.path().join("bin/claude.out"), other.join("\n") + "\n").unwrap();
    field(&mut a);
    send(&mut a, "Parallel");
    wait(&mut core, &mut a, "In-context");
    assert!(
        !given(dir.path(), "claude", 3)
            .0
            .contains(&"--resume".into())
    );
    go(&dir);
    wait(&mut core, &mut a, "Follow Up");
    wait(&mut core, &mut b, "Follow Up");
    assert_eq!(
        crate::ask::load(&dunce::canonicalize(dir.path()).unwrap())["notes.md"].session,
        "side-1"
    );
}

#[test]
fn state_ask_stop_dismiss_and_disconnect_release_the_four_host_slots() {
    let (dir, mut core, mut a) = setup("main.rs", "fn alpha() {}\n");
    stand_in(dir.path(), "claude", CLAUDE);
    let mut others = Vec::new();
    for _ in 0..4 {
        let mut b = StateClient::attach(&mut core, SIZE);
        settle(&mut core, &mut [&mut b]);
        field(&mut b);
        send(&mut b, "Busy");
        wait(&mut core, &mut b, "In-context");
        others.push(b);
    }
    field(&mut a);
    send(&mut a, "Last");
    settle(&mut core, &mut [&mut a]);
    assert!(
        a.grid.text().contains("Four questions"),
        "{}",
        a.grid.text()
    );
    press_word(&mut others[0], "Stop");
    press_word(&mut others[1], "Dismiss");
    drop(others.pop());
    settle(&mut core, &mut [&mut a, &mut others[0]]);
    assert!(others[0].grid.text().contains("Try Again"));
    a.key(Key::Enter, false);
    wait(&mut core, &mut a, "In-context");
    go(&dir);
    press_word(&mut others[0], "Try Again");
    wait(&mut core, &mut others[0], "Follow Up");
    wait(&mut core, &mut a, "Follow Up");
    let mut new = StateClient::attach(&mut core, SIZE);
    settle(&mut core, &mut [&mut new]);
    assert!(!new.grid.text().contains("Follow Up"));
    assert_eq!(runs(dir.path(), "claude"), 6);
}

#[test]
fn state_ask_reports_missing_agents_and_opens_integrations() {
    let (_dir, mut core, mut a) = setup("main.rs", "fn alpha() {}");
    field(&mut a);
    // The local preview can be open before a remote host reports no CLI.
    press_word(&mut a, "Preview");
    assert!(a.grid.text().contains("What Ask will send"));
    settle(&mut core, &mut [&mut a]);
    assert!(
        a.grid.text().contains("Ask needs an agent"),
        "{}",
        a.grid.text()
    );
    press_word(&mut a, "Open Integrations");
    settle(&mut core, &mut [&mut a]);
    assert!(a.grid.text().contains("Default agent"), "{}", a.grid.text());
}

#[test]
fn state_ask_is_absent_before_107() {
    let (_dir, mut core, _a) = setup("main.rs", "fn alpha() {}");
    let mut old = StateClient::attach_at(&mut core, SIZE, 106);
    settle(&mut core, &mut [&mut old]);
    // attach_at names the client minor. Its counterpart, an older server,
    // would also announce its own minor to this current client.
    old.state.replica.minor = 106;
    select_for_bar(&mut old, "alpha");
    let text = old.grid.text();
    assert!(
        text.contains("Comment (Alt+C)") && !text.contains("Ask ("),
        "{text}"
    );
    act(&mut old, Action::Ask(Ask::Agent));
    settle(&mut core, &mut [&mut old]);
    assert!(old.answers.is_empty());
    assert!(
        old.replies
            .last()
            .unwrap()
            .correction
            .as_ref()
            .unwrap()
            .contains("Not something")
    );
}

#[test]
fn state_ask_caps_the_question_and_answer_and_chunks_a_slow_readers_text() {
    let (dir, mut core, mut a) = setup("main.rs", "fn alpha() {}\n");
    let reply = "é ".repeat(12000);
    let result = |text: &str| {
        format!(r#"{{"type":"result","subtype":"success","is_error":false,"result":"{text}"}}"#)
    };
    stand_in(dir.path(), "claude", &[&result(&reply)]);
    field(&mut a);
    a.input(Input::Text("x".repeat(8193)));
    a.key(Key::Enter, false);
    settle(&mut core, &mut [&mut a]);
    assert_eq!(runs(dir.path(), "claude"), 0);
    assert!(a.grid.text().contains("8 KiB"));
    a.key(Key::Esc, false);
    field(&mut a);
    send(&mut a, "Long");
    for _ in 0..15 {
        core.step(Instant::now());
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    wait(&mut core, &mut a, "Follow Up");
    let mut held = String::new();
    for msg in &a.answers {
        if let Event::Text { at, words } = &msg.event {
            assert_eq!(*at as usize, held.len());
            assert!(words.len() <= 16 * 1024);
            held.push_str(words);
        }
    }
    assert_eq!(held.trim(), reply.trim());
    press_word(&mut a, "Dismiss");
    stand_in(
        dir.path(),
        "claude",
        &[&result(&"x".repeat(256 * 1024 + 1))],
    );
    field(&mut a);
    send(&mut a, "Too long");
    wait(&mut core, &mut a, "256 KiB");
}

#[test]
fn state_ask_handles_sign_in_and_a_forgotten_session() {
    let (dir, mut core, mut a) = setup("main.rs", "fn alpha() {}");
    let sign_out = r#"{"type":"result","subtype":"success","is_error":true,"result":"Not logged in · Please run /login"}"#;
    stand_in(dir.path(), "claude", &[sign_out]);
    field(&mut a);
    send(&mut a, "First");
    wait(&mut core, &mut a, "Open Integrations");
    assert!(a.grid.text().contains("isn't signed in"));
    stand_in(dir.path(), "claude", CLAUDE);
    go(&dir);
    press_word(&mut a, "Try Again");
    wait(&mut core, &mut a, "Follow Up");
    press_word(&mut a, "Dismiss");
    let fail =
        r#"{"type":"result","subtype":"success","is_error":true,"result":"Unknown session"}"#;
    stand_in(dir.path(), "claude", &[fail]);
    field(&mut a);
    send(&mut a, "Remember?");
    wait(&mut core, &mut a, "Try Again");
    assert_eq!(runs(dir.path(), "claude"), 4);
    assert!(
        given(dir.path(), "claude", 3)
            .0
            .contains(&"--resume".into())
    );
    assert!(
        !given(dir.path(), "claude", 4)
            .0
            .contains(&"--resume".into())
    );
}

#[test]
fn closing_the_file_ends_a_state_ask_and_a_late_answer_cannot_reopen_it() {
    let (dir, mut core, mut a) = setup("main.rs", "fn alpha() {}\n");
    stand_in(dir.path(), "claude", CLAUDE);
    field(&mut a);
    send(&mut a, "Who?");
    wait(&mut core, &mut a, "In-context");
    act(&mut a, Action::Close);
    settle(&mut core, &mut [&mut a]);
    assert!(a.grid.text().contains("Other"));
    assert!(!a.grid.text().contains("In-context"));
    go(&dir);
    a.input(Input::Key {
        key: Key::Char('a'),
        mods: Mods {
            alt: true,
            ..Default::default()
        },
        repeat: false,
    });
    send(&mut a, "Next file");
    wait(&mut core, &mut a, "Follow Up");
    assert_eq!(runs(dir.path(), "claude"), 2);
    assert!(given(dir.path(), "claude", 2).1.contains("⟦Other⟧"));
}

#[test]
fn state_ask_checks_utf8_bytes_and_limits_on_the_host() {
    use cellix_wire::ask::{QUESTION, SELECTION};
    let (dir, mut core, mut a) = setup("notes.txt", "éclair\n");
    stand_in(dir.path(), "claude", CLAUDE);
    for (from, to, question) in [
        (1, 3, "x".into()),
        (0, 1, "x".into()),
        (0, SELECTION + 1, "x".into()),
        (0, 2, "x".repeat(QUESTION + 1)),
        (2, 0, "x".into()),
    ] {
        act(
            &mut a,
            Action::Ask(Ask::Start {
                from,
                to,
                question,
                copy_of: None,
            }),
        );
    }
    settle(&mut core, &mut [&mut a]);
    assert_eq!(a.replies.len(), 5);
    assert!(
        a.replies
            .iter()
            .any(|r| r.correction.as_ref().is_some_and(|s| s.contains("1 MiB")))
    );

    assert_eq!(runs(dir.path(), "claude"), 0);
}

#[test]
fn a_state_ask_never_resumes_a_conversation_a_frame_is_using() {
    let (dir, mut core, mut a) = setup("main.rs", "fn alpha() {}\n");
    stand_in(dir.path(), "claude", CLAUDE);
    let mut frame = FrameClient::attach(&mut core, SIZE);
    frame.settle(&mut core);
    frame.send(
        &mut core,
        Input::Key {
            key: Key::Char('a'),
            mods: Mods {
                alt: true,
                ..Default::default()
            },
            repeat: false,
        },
    );
    frame.typed(&mut core, "Frame");
    frame.key(&mut core, Key::Enter, false);
    let until = Instant::now() + std::time::Duration::from_secs(30);
    while !frame.mirror.grid().text().contains("In-context") {
        frame.settle(&mut core);
        assert!(Instant::now() < until, "{}", frame.mirror.grid().text());
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert_eq!(
        crate::ask::load(&dunce::canonicalize(dir.path()).unwrap())["main.rs"].session,
        "side-1"
    );
    let other: Vec<_> = CLAUDE
        .iter()
        .map(|line| line.replace("side-1", "private"))
        .collect();
    fs::write(dir.path().join("bin/claude.out"), other.join("\n") + "\n").unwrap();
    settle(&mut core, &mut [&mut a]);
    field(&mut a);
    send(&mut a, "State");
    wait(&mut core, &mut a, "In-context");
    assert!(
        !given(dir.path(), "claude", 2)
            .0
            .contains(&"--resume".into())
    );
    assert_eq!(
        crate::ask::load(&dunce::canonicalize(dir.path()).unwrap())["main.rs"].session,
        "side-1"
    );
    go(&dir);
    wait(&mut core, &mut a, "Follow Up");
}

#[test]
fn state_ask_drag_replaces_only_the_selected_words_in_the_field() {
    let (dir, mut core, mut a) = setup("main.rs", "fn alpha() {}");
    stand_in(dir.path(), "claude", CLAUDE);
    go(&dir);
    field(&mut a);
    a.typed("Explain this");
    settle(&mut core, &mut [&mut a]);
    let (x, y) = (0..a.grid.height())
        .find_map(|y| {
            let row = a.grid.row_text(y);
            row.find("Explain this")
                .map(|i| (row[..i].chars().count(), y))
        })
        .unwrap();
    for (kind, col) in [
        (MouseKind::Left, x + 8),
        (MouseKind::Drag, x + 12),
        (MouseKind::Up, x + 12),
    ] {
        a.input(Input::Mouse {
            kind,
            x: col as f32 + 0.1,
            y: f32::from(y) + 0.5,
            steps: 1,
            mods: Default::default(),
        });
    }
    send(&mut a, "alpha");
    wait(&mut core, &mut a, "Follow Up");
    let prompt = given(dir.path(), "claude", 1).1;
    assert!(
        prompt.lines().any(|s| s.ends_with(": Explain alpha")),
        "{prompt}"
    );
    assert_eq!(buffer_text(&core, "main.rs"), "fn alpha() {}");
}

#[test]
fn state_ask_previews_the_quote_without_running_or_losing_the_question() {
    let (dir, mut core, mut a) = setup("notes.md", "About alpha here.");
    stand_in(dir.path(), "claude", CLAUDE);
    field(&mut a);
    a.typed("Which one?");
    press_word(&mut a, "Preview");
    settle(&mut core, &mut [&mut a]);
    let text = a.grid.text();
    for word in [
        "What Ask will send",
        "notes.md",
        "The words the question is on: alpha",
        "The whole document is sent",
    ] {
        assert!(text.contains(word), "{text}");
    }
    press_word(&mut a, "Back");
    assert!(a.grid.text().contains("Which one?"));
    assert_eq!(runs(dir.path(), "claude"), 0);
    press_word(&mut a, "Preview");
    go(&dir);
    a.key(Key::Enter, false);
    assert!(!a.grid.text().contains("What Ask will send"));
    a.key(Key::Enter, false);
    wait(&mut core, &mut a, "Follow Up");
    let prompt = given(dir.path(), "claude", 1).1;
    assert!(
        prompt.contains("Which one?") && prompt.contains("⟦alpha⟧"),
        "{prompt}"
    );
}

#[test]
fn state_ask_makes_one_comment_from_the_hosts_own_answer_only_on_its_link() {
    let (dir, mut core, mut a) = setup("data.csv", "model,loss\nalpha,0.12\n");
    let mut b = StateClient::attach(&mut core, SIZE);
    settle(&mut core, &mut [&mut a, &mut b]);
    stand_in(dir.path(), "claude", CLAUDE);
    go(&dir);
    field(&mut a);
    send(&mut a, "Which one?");
    wait(&mut core, &mut a, "Make a Comment");
    let turn = turn(&a);
    act(&mut b, Action::Ask(Ask::Comment { turn }));
    settle(&mut core, &mut [&mut b]);
    assert!(b.replies.iter().any(|r| {
        r.correction
            .as_ref()
            .is_some_and(|s| s.contains("no longer open"))
    }));
    assert!(core.app_mut().threads_for_test().is_empty());
    press_word(&mut a, "Make a Comment");
    wait(&mut core, &mut a, "Check My");
    act(&mut a, Action::Ask(Ask::Comment { turn }));
    settle(&mut core, &mut [&mut a, &mut b]);
    assert!(!b.grid.text().contains("Check My"));
    assert!(a.grid.text().contains("Which one?"), "{}", a.grid.text());
    assert!(!a.grid.text().contains("Make a Comment"));
    let threads = core.app_mut().threads_for_test();
    assert_eq!(threads.len(), 1);
    let thread = &threads[0];
    assert_eq!(thread.file, "data.csv");
    assert_eq!(thread.quote, "alpha");
    assert_eq!(thread.line, 2);
    assert_eq!(thread.text, "Which one?");
    assert_eq!(thread.kind, "Clarity");
    assert_eq!(thread.replies.len(), 1);
    assert_eq!(thread.replies[0].author, "Claude Code");
    assert!(thread.replies[0].text.contains("learns from examples"));
    assert!(!thread.waiting());
    assert_eq!(a.state.window.lit_comment(), Some(thread.id));
}

#[test]
fn state_ask_without_a_session_never_marks_a_replacement_for_a_follow_up_or_comment() {
    let (dir, mut core, mut a) = setup("main.rs", "fn alpha() {}");
    let mut b = StateClient::attach(&mut core, SIZE);
    settle(&mut core, &mut [&mut a, &mut b]);
    // The result arrived without a session id.
    stand_in(dir.path(), "claude", &CLAUDE[1..]);
    go(&dir);
    field(&mut a);
    send(&mut a, "Who?");
    wait(&mut core, &mut a, "Make a Comment");
    b.typed(" ");
    settle(&mut core, &mut [&mut b, &mut a]);
    assert_eq!(buffer_text(&core, "main.rs"), " fn alpha() {}");
    press_word(&mut a, "Make a Comment");
    settle(&mut core, &mut [&mut a]);
    assert!(
        a.grid.text().contains("selection changed"),
        "{}",
        a.grid.text()
    );
    assert!(core.app_mut().threads_for_test().is_empty());
    press_word(&mut a, "Follow Up");
    send(&mut a, "Tell me more");
    settle(&mut core, &mut [&mut a]);
    let text = a.grid.text();
    assert!(
        text.contains("Tell me more") && text.contains("selection changed"),
        "{text}"
    );
    assert_eq!(runs(dir.path(), "claude"), 1);
}

#[test]
fn state_ask_forks_only_the_offered_conversation_and_follows_up_in_its_copy() {
    use cellix_agent::{AgentEvent, AgentState, Request};
    let (dir, mut core, mut a) = setup("notes.md", "About alpha here.");
    stand_in(dir.path(), "claude", CLAUDE);
    go(&dir);
    let choice = cellix_components::ask::WITH_AGENT;
    // Use a different word here. A second press on alpha in quick
    // succession would select the word before Shift+Right extended it.
    select_for_bar(&mut a, "here");
    press_word(&mut a, "Ask (Alt+A)");
    settle(&mut core, &mut [&mut a]);
    assert!(!a.grid.text().contains(choice));
    a.key(Key::Esc, false);
    let root = dunce::canonicalize(dir.path()).unwrap();
    core.app_mut().start_session(
        "Claude Code",
        &["sh".into(), "-c".into(), "exec /bin/cat >/dev/null".into()],
        &[],
        &root,
    );
    let report = |core: &mut Core, session: &str| {
        core.app_mut().serve(Request::Agent(AgentEvent {
            session: session.into(),
            agent: "Claude Code".into(),
            state: AgentState::Working,
            detail: "Working".into(),
            folder: root.display().to_string(),
            pid: None,
            transcript: String::new(),
            name: String::new(),
            prompt: String::new(),
            by: None,
        }))
    };
    report(&mut core, "main-7");
    settle(&mut core, &mut [&mut a]);
    field(&mut a);
    wait(&mut core, &mut a, choice);
    press_word(&mut a, choice);
    send(&mut a, "Ask in a copy");
    wait(&mut core, &mut a, "Follow Up");
    let (args, prompt) = given(dir.path(), "claude", 1);
    assert!(
        args.windows(2).any(|p| p == ["--resume", "main-7"])
            && args.iter().any(|s| s == "--fork-session"),
        "{args:?}"
    );
    assert!(args.contains(&"Read,Grep,Glob".into()));
    assert!(
        prompt.contains("copy of the conversation") && prompt.contains("⟦alpha⟧"),
        "{prompt}"
    );
    press_word(&mut a, "Follow Up");
    send(&mut a, "Again?");
    wait(&mut core, &mut a, "Follow Up");
    let args = given(dir.path(), "claude", 2).0;
    assert!(
        args.windows(2).any(|p| p == ["--resume", "side-1"])
            && !args.iter().any(|s| s == "--fork-session"),
        "{args:?}"
    );
    assert!(crate::ask::load(&root).is_empty());
    press_word(&mut a, "Dismiss");
    act(
        &mut a,
        Action::Ask(Ask::Start {
            from: 6,
            to: 11,
            question: "Again".into(),
            copy_of: Some(0),
        }),
    );
    settle(&mut core, &mut [&mut a]);
    assert!(a.replies.iter().any(|r| {
        r.correction
            .as_ref()
            .is_some_and(|s| s.contains("conversation changed"))
    }));
    assert_eq!(runs(dir.path(), "claude"), 2);
}
