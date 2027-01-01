//! Agent Context in a state window (#534): read by the server, opened by row.
use super::Core;
use super::state_harness::*;
use crate::app::App;
use cellix_input::Command;
use cellix_wire::context::{Press, Row};
use cellix_wire::state::{Action, SHELL};
use std::path::PathBuf;

fn put(path: PathBuf, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

/// A project with instructions, a skill and one Claude Code session, and homes of its own.
fn project() -> (tempfile::TempDir, Core, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let base = dunce::canonicalize(dir.path()).unwrap();
    let (root, home) = (base.join("project"), base.join("home"));
    put(
        root.join("AGENTS.md"),
        "# Rules\n\nNever run the tests twice.\n",
    );
    put(root.join("CLAUDE.md"), "@AGENTS.md\n@gone.md\n");
    put(root.join("src/app.rs"), "fn main() {}\n");
    let claude = home.join(".claude");
    put(
        claude.join("skills/tidy/SKILL.md"),
        "---\nname: tidy\ndescription: Tidies up\n---\n",
    );
    let read = serde_json::json!({"type": "assistant", "message": {"model": "claude-opus-5-5",
        "content": [{"type": "tool_use", "id": "t1", "name": "Read",
            "input": {"file_path": root.join("src/app.rs")}}],
        "usage": {"input_tokens": 10, "cache_read_input_tokens": 118_000}}});
    let result = serde_json::json!({"type": "user", "message": {"content": [
        {"type": "tool_result", "tool_use_id": "t1", "content": "x".repeat(400)}]}});
    put(
        cellix_agent::context::transcript_path(&claude, &root, "s1"),
        &format!("{read}\n{result}\n"),
    );
    put(root.join("notes.md"), "Notes.\n");
    let mut app = App::new(root.clone(), (140, 44));
    app.open(&root.join("notes.md")).unwrap();
    app.set_context_homes(cellix_agent::context::Homes {
        claude: Some(claude),
        claude_json: Some(home.join(".claude.json")),
        codex: Some(home.join(".codex")),
        gemini: Some(home.join(".gemini")),
        managed: None,
    });
    (dir, Core::new(app, None), root)
}

fn run(a: &mut StateClient, command: Command) {
    let state = &mut a.state;
    let out = (state.window).command(&mut state.replica, command, &cellix_render::CellMeasure);
    a.out(out.expect("a way to run it"));
}

fn act(a: &mut StateClient, press: Press) {
    let out = (a.state.window).act_on(&a.state.replica, SHELL, Action::Context(press));
    a.out(out);
}

fn until(core: &mut Core, clients: &mut [&mut StateClient], words: &str) {
    settle_until(core, clients, |c| c[0].grid.text().contains(words));
}

#[test]
fn a_state_window_shows_what_the_agent_works_from_and_opens_it() {
    let (_dir, mut core, root) = project();
    let mut a = StateClient::attach(&mut core, (140, 44));
    let mut b = StateClient::attach(&mut core, (140, 44));
    settle(&mut core, &mut [&mut a, &mut b]);
    run(&mut a, Command::ShowAgentContext);
    until(&mut core, &mut [&mut a, &mut b], "READ LAST SESSION");
    let text = a.grid.text();
    for words in [
        "AGENT CONTEXT",
        "Claude Code",
        "118k of 1M · 11%",
        "INSTRUCTIONS",
        "AGENTS.md",
        "tidy",
        "app.rs",
    ] {
        assert!(text.contains(words), "{words:?} missing:\n{text}");
    }
    assert!(
        !b.grid.text().contains("AGENT CONTEXT"),
        "in one window alone"
    );

    press_word(&mut a, "app.rs");
    settle_until(&mut core, &mut [&mut a, &mut b], |c| {
        c[0].label_of_active().as_deref() == Some("app.rs")
    });
    assert_eq!(
        b.label_of_active().as_deref(),
        Some("notes.md"),
        "the other window stays where it was"
    );
    // A skill of the person's own, outside the project, opens as it does in the editor.
    press_word(&mut a, "tidy");
    settle_until(&mut core, &mut [&mut a, &mut b], |c| {
        c[0].label_of_active()
            .is_some_and(|l| l.contains("SKILL.md"))
    });
    run(&mut a, Command::GoBack);
    settle(&mut core, &mut [&mut a, &mut b]);
    assert_eq!(a.label_of_active().as_deref(), Some("app.rs"));

    // The agent after it, with no session to read here.
    press_word(&mut a, "Claude Code");
    until(&mut core, &mut [&mut a, &mut b], "What Codex would load");
    settle_until(&mut core, &mut [&mut a, &mut b], |c| {
        c[0].grid.text().contains("AGENTS.md") && c[0].grid.text().contains("INSTRUCTIONS")
    });
    assert!(!a.grid.text().contains("READ LAST SESSION"));

    // Asked for again it's put away, and the files come back with their button.
    run(&mut a, Command::ShowAgentContext);
    settle(&mut core, &mut [&mut a, &mut b]);
    a.draw();
    assert!(!a.grid.text().contains("AGENT CONTEXT"));
    assert!(root.join("AGENTS.md").exists());
}

#[test]
fn a_row_of_agent_context_opens_only_from_the_list_it_was_pressed_in() {
    let (_dir, mut core, _root) = project();
    let mut a = StateClient::attach(&mut core, (140, 44));
    settle(&mut core, &mut [&mut a]);
    let says = |core: &mut Core, a: &mut StateClient, press: Press, words: &str| {
        act(a, press);
        settle(core, &mut [a]);
        a.draw();
        assert!(a.grid.text().contains(words), "{words}: {}", a.grid.text());
        assert_eq!(
            a.label_of_active().as_deref(),
            Some("notes.md"),
            "nothing opened"
        );
        a.state.window.said = None;
    };
    // Never opened here: there's no list to open from.
    let open = |serial, row| Press::Open { serial, row };
    says(
        &mut core,
        &mut a,
        open(0, Row::File(0)),
        "Agent Context isn't open",
    );
    run(&mut a, Command::ShowAgentContext);
    until(&mut core, &mut [&mut a], "READ LAST SESSION");
    let serial = core_serial(&mut a);
    let changed = "Agent Context changed";
    says(&mut core, &mut a, open(serial + 1, Row::File(0)), changed);
    for row in [
        Row::File(900),
        Row::Check(900),
        Row::Item(900),
        Row::Unknown,
    ] {
        says(&mut core, &mut a, open(serial, row), changed);
    }
    // One that's named and not there says so.
    let gone = (a.state.window.agent_context().instructions.iter())
        .position(|i| !i.exists)
        .expect("the import that's missing");
    let row = Row::Instruction(gone as u32);
    says(&mut core, &mut a, open(serial, row), "doesn't exist yet");
}

fn core_serial(a: &mut StateClient) -> u64 {
    a.state.window.agent_context().serial
}

#[test]
fn a_window_from_before_agent_context_is_never_sent_it() {
    let (_dir, mut core, _root) = project();
    let before = cellix_wire::context::SINCE - 1;
    let mut old = StateClient::attach_at(&mut core, (140, 44), before);
    settle(&mut core, &mut [&mut old]);
    old.state.replica.minor = before;
    let state = &mut old.state;
    let command = Command::ShowAgentContext;
    let out = (state.window).command(&mut state.replica, command, &cellix_render::CellMeasure);
    assert!(out.is_none_or(|out| out.is_empty()));
    settle(&mut core, &mut [&mut old]);
    old.draw();
    assert!(!old.grid.text().contains("AGENT CONTEXT"));
}
