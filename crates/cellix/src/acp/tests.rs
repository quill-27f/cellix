use super::*;

/// A session that has said `initialize` and opened `sess-1`, its queue emptied.
fn ready() -> Session {
    let mut session = Session::new(PathBuf::from("/work"));
    session.start();
    session.receive(json!({"jsonrpc": "2.0", "id": 1, "result": {
        "protocolVersion": 1,
        "agentCapabilities": {},
        "agentInfo": {"name": "fake", "title": "Fake Agent", "version": "1"},
        "authMethods": [],
    }}));
    session.receive(json!({"jsonrpc": "2.0", "id": 2, "result": {"sessionId": "sess-1"}}));
    session.outbox.clear();
    session.news.clear();
    session
}

fn update(session: &mut Session, update: Value) {
    session.receive(json!({"jsonrpc": "2.0", "method": "session/update",
        "params": {"sessionId": "sess-1", "update": update}}));
}

#[test]
fn it_says_initialize_then_opens_a_session_in_its_folder() {
    let mut session = Session::new(PathBuf::from("/work"));
    session.start();
    let init = &session.outbox[0];
    assert_eq!(init["method"], "initialize");
    assert_eq!(init["params"]["protocolVersion"], 1);
    assert_eq!(
        init["params"]["clientCapabilities"]["fs"]["writeTextFile"],
        true
    );
    assert_eq!(init["params"]["clientCapabilities"]["terminal"], true);
    session.outbox.clear();
    session.receive(json!({"jsonrpc": "2.0", "id": 1, "result": {
        "protocolVersion": 1, "agentInfo": {"name": "fake", "title": "Fake Agent"}}}));
    assert_eq!(session.agent_title.as_deref(), Some("Fake Agent"));
    let new = &session.outbox[0];
    assert_eq!(new["method"], "session/new");
    assert_eq!(new["params"]["cwd"], "/work");
    assert_eq!(new["params"]["mcpServers"], json!([]));
    assert_eq!(session.status(), Status::Running);
    session.receive(json!({"jsonrpc": "2.0", "id": 2, "result": {"sessionId": "s"}}));
    assert_eq!(session.phase, Phase::Ready);
    assert_eq!(session.status(), Status::Done);
}

#[test]
fn another_protocol_version_fails_in_words() {
    let mut session = Session::new(PathBuf::from("/work"));
    session.start();
    session.receive(json!({"jsonrpc": "2.0", "id": 1, "result": {"protocolVersion": 2}}));
    assert!(matches!(&session.phase, Phase::Failed(why) if why.contains("version 2")));
    assert_eq!(session.status(), Status::Failed);
}

#[test]
fn a_prompt_streams_a_reply_tools_and_a_plan_then_ends() {
    let mut session = ready();
    assert!(session.send("Fix the test"));
    let prompt = session.outbox.pop().unwrap();
    assert_eq!(prompt["method"], "session/prompt");
    assert_eq!(prompt["params"]["sessionId"], "sess-1");
    assert_eq!(prompt["params"]["prompt"][0]["text"], "Fix the test");
    assert_eq!(session.status(), Status::Running);
    assert!(!session.send("again"), "one turn at a time");
    update(
        &mut session,
        json!({"sessionUpdate": "agent_message_chunk",
        "content": {"type": "text", "text": "Looking "}}),
    );
    update(
        &mut session,
        json!({"sessionUpdate": "agent_message_chunk",
        "content": {"type": "text", "text": "now."}}),
    );
    update(
        &mut session,
        json!({"sessionUpdate": "tool_call", "toolCallId": "t1",
        "title": "Read lib.rs", "kind": "read", "status": "pending",
        "locations": [{"path": "/work/lib.rs"}]}),
    );
    update(
        &mut session,
        json!({"sessionUpdate": "tool_call_update", "toolCallId": "t1",
        "status": "completed",
        "content": [{"type": "diff", "path": "/work/lib.rs", "oldText": "a\nb\n", "newText": "a\nc\nd\n"}]}),
    );
    update(
        &mut session,
        json!({"sessionUpdate": "plan", "entries": [
        {"content": "Read", "priority": "high", "status": "completed"},
        {"content": "Fix", "priority": "high", "status": "in_progress"}]}),
    );
    update(
        &mut session,
        json!({"sessionUpdate": "plan", "entries": [
        {"content": "Read", "priority": "high", "status": "completed"},
        {"content": "Fix", "priority": "high", "status": "completed"}]}),
    );
    assert_eq!(session.entries[1], Entry::Agent("Looking now.".to_string()));
    let Entry::Tool(tool) = &session.entries[2] else {
        panic!("a tool: {:?}", session.entries);
    };
    assert_eq!(tool.title, "Read lib.rs");
    assert_eq!(tool.status, ToolStatus::Completed);
    assert_eq!(tool.paths, vec!["/work/lib.rs".to_string()]);
    assert_eq!(tool.output, "+2 −1");
    let plans: Vec<_> = (session.entries.iter())
        .filter(|e| matches!(e, Entry::Plan(_)))
        .collect();
    assert_eq!(plans.len(), 1, "the plan is replaced, not added to");
    let id = prompt["id"].clone();
    session.receive(json!({"jsonrpc": "2.0", "id": id, "result": {"stopReason": "end_turn"}}));
    assert_eq!(session.phase, Phase::Ready);
    assert_eq!(
        session.news,
        vec![
            News::TurnStarted("Fix the test".to_string()),
            News::TurnEnded("end_turn".to_string())
        ]
    );
}

#[test]
fn a_permission_waits_for_the_person_and_their_answer_picks_its_option() {
    let mut session = ready();
    session.send("Edit it");
    session.outbox.clear();
    session.receive(
        json!({"jsonrpc": "2.0", "id": "p1", "method": "session/request_permission",
        "params": {"sessionId": "sess-1",
            "toolCall": {"toolCallId": "t9", "title": "Edit lib.rs", "kind": "edit"},
            "options": [
                {"optionId": "yes", "name": "Allow", "kind": "allow_once"},
                {"optionId": "always", "name": "Always", "kind": "allow_always"},
                {"optionId": "no", "name": "Reject", "kind": "reject_once"}]}}),
    );
    assert_eq!(session.status(), Status::NeedsYou);
    let ask = session.ask.clone().unwrap();
    assert_eq!(ask.title, "Edit lib.rs");
    assert!(ask.offers(Answer::AlwaysAllow));
    assert!(
        session.tool("t9").is_some(),
        "the call it's about shows too"
    );
    assert!(session.answer(Answer::Deny));
    assert_eq!(
        session.outbox.pop().unwrap(),
        json!({"jsonrpc": "2.0", "id": "p1", "result": {"outcome": {"outcome": "selected", "optionId": "no"}}})
    );
    assert_eq!(session.status(), Status::Running);
}

/// An answer picks exactly the option it names, or none: an agent offering only to allow for
/// good isn't allowed for good by Allow, nor refused for good by Deny, and the ask still waits
/// for an answer it offers. Each ask Cellix takes is numbered afresh, even where the agent's
/// own id repeats (claude-5 and codex-106, for 0.39.2).
#[test]
fn an_answer_picks_exactly_its_option_and_each_ask_is_numbered_afresh() {
    let mut session = ready();
    session.send("Edit it");
    let ask = |session: &mut Session, id: &str| {
        session.outbox.clear();
        session.receive(
            json!({"jsonrpc": "2.0", "id": id, "method": "session/request_permission",
            "params": {"sessionId": "sess-1",
                "toolCall": {"toolCallId": "t9", "title": "Edit lib.rs", "kind": "edit"},
                "options": [
                    {"optionId": "always", "name": "Always", "kind": "allow_always"},
                    {"optionId": "never", "name": "Never", "kind": "reject_always"}]}}),
        );
        session.ask.clone().unwrap()
    };
    let first = ask(&mut session, "p1");
    assert!(!first.offers(Answer::Allow) && !first.offers(Answer::Deny));
    assert!(first.offers(Answer::AlwaysAllow) && first.offers(Answer::AlwaysDeny));
    assert!(!session.answer(Answer::Allow), "Allow doesn't mean always");
    assert!(!session.answer(Answer::Deny), "nor Deny never again");
    assert!(session.outbox.is_empty(), "nothing sent");
    assert_eq!(session.status(), Status::NeedsYou, "it still asks");
    assert!(session.answer(Answer::AlwaysDeny));
    assert_eq!(
        session.outbox.pop().unwrap(),
        json!({"jsonrpc": "2.0", "id": "p1", "result": {"outcome": {"outcome": "selected", "optionId": "never"}}})
    );
    // The agent asks again under the same id of its own: another ask, numbered afresh.
    let again = ask(&mut session, "p1");
    assert_ne!(again.request(), first.request());
}

/// An ask is the request as a whole: what its tool call said before it, what the ask says
/// over that, and each update after; the title and kind it's drawn by follow (codex-106 on
/// 6aaa16f3, 2).
#[test]
fn an_ask_is_its_tool_call_as_announced_and_as_updated() {
    let mut session = ready();
    session.send("Go");
    update(
        &mut session,
        json!({"sessionUpdate": "tool_call", "toolCallId": "t1", "title": "Run it",
            "kind": "execute", "rawInput": {"command": "rm -rf build"}}),
    );
    session.receive(
        json!({"jsonrpc": "2.0", "id": "p1", "method": "session/request_permission",
        "params": {"sessionId": "sess-1", "toolCall": {"toolCallId": "t1"},
            "options": [{"optionId": "ok", "name": "Allow", "kind": "allow_once"}]}}),
    );
    let ask = session.ask.clone().unwrap();
    assert_eq!(
        ask.field("rawInput"),
        Some(&json!({"command": "rm -rf build"}))
    );
    assert_eq!(
        (ask.title.as_str(), ask.kind.as_str()),
        ("Run it", "execute")
    );
    update(
        &mut session,
        json!({"sessionUpdate": "tool_call_update", "toolCallId": "t1", "title": "Edit lib.rs",
            "kind": "edit"}),
    );
    let ask = session.ask.clone().unwrap();
    assert_eq!(
        (ask.title.as_str(), ask.kind.as_str()),
        ("Edit lib.rs", "edit")
    );
    assert_eq!(ask.changed(), 1);
}

#[test]
fn stop_cancels_the_turn_and_any_ask() {
    let mut session = ready();
    session.send("Go");
    let prompt = session.outbox.pop().unwrap();
    session.receive(
        json!({"jsonrpc": "2.0", "id": 7, "method": "session/request_permission",
        "params": {"sessionId": "sess-1", "toolCall": {"toolCallId": "t"},
            "options": [{"optionId": "y", "name": "Allow", "kind": "allow_once"}]}}),
    );
    assert!(session.cancel());
    let sent = std::mem::take(&mut session.outbox);
    assert_eq!(sent[0]["result"]["outcome"]["outcome"], "cancelled");
    assert_eq!(sent[1]["method"], "session/cancel");
    assert!(session.ask.is_none());
    assert!(session.is_cancelling());
    session.receive(
        json!({"jsonrpc": "2.0", "id": prompt["id"], "result": {"stopReason": "end_turn"}}),
    );
    assert_eq!(
        session.entries.last(),
        Some(&Entry::Note("Stopped.".to_string(), Tone::Quiet))
    );
    assert_eq!(
        session.news.last(),
        Some(&News::TurnEnded("cancelled".to_string()))
    );
}

#[test]
fn files_are_asked_of_the_editor_and_unknown_methods_refused() {
    let mut session = ready();
    session.receive(
        json!({"jsonrpc": "2.0", "id": 3, "method": "fs/read_text_file",
        "params": {"sessionId": "sess-1", "path": "src/a.rs", "line": 2, "limit": 1}}),
    );
    session.receive(
        json!({"jsonrpc": "2.0", "id": 4, "method": "fs/write_text_file",
        "params": {"sessionId": "sess-1", "path": "/work/b.rs", "content": "x"}}),
    );
    session.receive(json!({"jsonrpc": "2.0", "id": 5, "method": "nope/what", "params": {}}));
    assert_eq!(
        session.wants,
        vec![
            Want::Read {
                id: json!(3),
                path: PathBuf::from("/work/src/a.rs"),
                line: Some(2),
                limit: Some(1)
            },
            Want::Write {
                id: json!(4),
                path: PathBuf::from("/work/b.rs"),
                content: "x".to_string()
            }
        ]
    );
    assert_eq!(session.outbox[0]["error"]["code"], METHOD_NOT_FOUND);
    assert_eq!(lines_of("a\nb\nc\n", Some(2), Some(1)), "b\n");
    assert_eq!(lines_of("a\nb\nc\n", Some(2), None), "b\nc\n");
}

#[test]
fn a_session_that_wants_signing_in_offers_its_ways() {
    let mut session = Session::new(PathBuf::from("/work"));
    session.start();
    session.receive(
        json!({"jsonrpc": "2.0", "id": 1, "result": {"protocolVersion": 1,
        "authMethods": [{"id": "login", "name": "Log in", "description": "With a browser"}]}}),
    );
    session.receive(json!({"jsonrpc": "2.0", "id": 2, "error": {"code": -32000, "message": "Authentication required"}}));
    assert!(matches!(&session.phase, Phase::SignIn(ways) if ways[0].id == "login"));
    assert_eq!(session.status(), Status::NeedsYou);
    session.outbox.clear();
    session.sign_in("login");
    assert_eq!(session.outbox[0]["method"], "authenticate");
    session.receive(json!({"jsonrpc": "2.0", "id": 3, "result": {}}));
    assert_eq!(session.outbox[1]["method"], "session/new");
}

#[test]
fn command_lines_split_as_a_shell_splits_plain_words() {
    assert_eq!(
        split_command("npx -y @agentclientprotocol/claude-agent-acp"),
        vec!["npx", "-y", "@agentclientprotocol/claude-agent-acp"]
    );
    assert_eq!(
        split_command("'/my tools/agent' --acp \"a b\" c\\ d"),
        vec!["/my tools/agent", "--acp", "a b", "c d"]
    );
    assert_eq!(split_command("  "), Vec::<String>::new());
}

/// Parts of one version add up to the whole; a part of another version begins again.
#[test]
fn what_an_agent_was_given_is_whole_only_when_every_part_of_it_was() {
    let (old, new) = ("one\ntwo\nthree", "one\ntwo\nfour!");
    let part = |text: &str, line, limit| Given::new(text).part(lines_in(text, line, limit));
    assert!(part(old, None, None).whole() && part("", None, None).whole());
    assert!(part(old, Some(1), None).whole() && !part(old, Some(1), Some(1)).whole());
    let mut given = part(old, Some(3), Some(1));
    given.add(part(old, Some(1), Some(1)));
    assert!(!given.whole());
    given.add(part(old, Some(1), Some(2)));
    assert!(given.whole());
    given.add(part(old, Some(2), Some(1)));
    assert!(given.whole(), "a part read again takes nothing away");
    given.add(part(new, Some(1), Some(1)));
    assert!(!given.whole());
}

/// Read by two names in turn, what was given stays as few parts as there are gaps in it: each
/// read copied the other's list, which doubled and more with every one (#304).
#[test]
fn what_an_agent_was_given_stays_small_however_often_it_reads() {
    let text = "one\ntwo\nthree\nfour\nfive\n";
    let part = |line, limit| Given::new(text).part(lines_in(text, line, limit));
    let mut names = [Given::new(text), Given::new(text)];
    let mut read = |nth: usize, given: Given| {
        let mut all = given.clone();
        for known in &mut names {
            known.add(given.clone());
            all.add(known.clone());
        }
        names[nth % 2] = all;
        (
            names[0].pieces().max(names[1].pieces()),
            names[nth % 2].whole(),
        )
    };
    for nth in 0..10 {
        let line = if nth % 2 == 0 { 1 } else { 4 };
        let (pieces, whole) = read(nth, part(Some(line), Some(2)));
        assert!(pieces <= 2 && !whole, "line 3 was never given");
    }
    assert_eq!(read(0, part(Some(3), Some(1))), (1, true), "the gap filled");
    for nth in 0..10 {
        assert_eq!(read(nth, part(None, None)), (1, true));
    }
}
