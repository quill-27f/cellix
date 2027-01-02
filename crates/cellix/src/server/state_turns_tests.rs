//! Every turn of a big chat, a plan's versions and the review exercise in a state window.
use super::Core;
use super::state_harness::*;
use crate::transcript;
use cellix_input::Command;
use cellix_wire::{Key, ServerMsg, WorkspaceAsk};

fn run(core: &mut Core, a: &mut StateClient, command: Command) {
    let state = &mut a.state;
    let out = (state.window).command(&mut state.replica, command, &cellix_render::CellMeasure);
    a.out(out.expect("a way to run it"));
    settle(core, &mut [a]);
    a.draw();
}

/// A project with the page of a 17 MB chat, which holds only its last turns.
fn big_chat() -> (tempfile::TempDir, Core, String) {
    let (dir, mut core) = core_with(&[("a.txt", "one\n")]);
    let root = dunce::canonicalize(dir.path()).unwrap();
    let log = root.join("session.jsonl");
    let said = "the refund path goes through the paid check and leaves it as it was ".repeat(3);
    let mut text = String::new();
    let mut n = 0;
    while text.len() <= 17_000_000 {
        text.push_str(&format!(
            "{{\"type\":\"user\",\"cwd\":\"/work\",\"message\":{{\"role\":\"user\",\"content\":\"question {n} about the refund flow\"}}}}\n"
        ));
        text.push_str(&format!(
            "{{\"type\":\"assistant\",\"cwd\":\"/work\",\"message\":{{\"id\":\"m{n}\",\"model\":\"claude-opus-5-5\",\"role\":\"assistant\",\"content\":[{{\"type\":\"text\",\"text\":\"{said}\"}}]}}}}\n"
        ));
        n += 1;
    }
    std::fs::write(&log, text).unwrap();
    let pages = root.join(transcript::PAGES);
    std::fs::create_dir_all(&pages).unwrap();
    let page = pages.join("claude-abc.md");
    std::fs::write(&page, "# A big chat\n\nEarlier turns aren't shown.\n").unwrap();
    transcript::write_source(&page, &log).unwrap();
    core.app_mut().open(&page).unwrap();
    (dir, core, "Transcript · Agent".into())
}

/// The path of the file in front.
fn front(a: &StateClient) -> String {
    let id = a.state.window.active();
    let tabs = &a.state.replica.shell.tabs;
    let tab = tabs.iter().find(|t| Some(t.id) == id);
    tab.map(|t| t.path.clone()).unwrap_or_default()
}

fn says(core: &mut Core, clients: &mut [&mut StateClient], words: &str) {
    settle_until(core, clients, |c| {
        c[0].state
            .window
            .said
            .as_deref()
            .is_some_and(|s| s.contains(words))
    });
}

#[test]
fn a_state_window_reads_and_searches_every_turn_of_a_big_chat() {
    let (dir, mut core, page) = big_chat();
    let (mut a, mut b) = (
        StateClient::attach(&mut core, (140, 40)),
        StateClient::attach(&mut core, (140, 40)),
    );
    settle(&mut core, &mut [&mut a, &mut b]);
    a.press_tab(&page);
    settle(&mut core, &mut [&mut a, &mut b]);
    let other = front(&b);

    // Words in the first turn, which the page leaves out, open the turns around them.
    run(&mut core, &mut a, Command::FindAllTurns);
    assert!(a.grid.text().contains("Find in every turn"));
    a.typed("question 0 about");
    a.key(Key::Enter, false);
    settle_until(&mut core, &mut [&mut a, &mut b], |c| {
        c[0].grid.text().contains("Enter opens one")
    });
    assert!(a.grid.text().contains("Ln 1"), "{}", a.grid.text());
    assert!(!b.grid.text().contains("Enter opens one"));
    a.key(Key::Enter, false);
    settle_until(&mut core, &mut [&mut a, &mut b], |c| {
        front(c[0]).contains("-at-1")
    });
    settle_until(&mut core, &mut [&mut a, &mut b], |c| {
        c[0].grid.text().contains("question 0 about")
    });
    assert_eq!(front(&b), other, "the other window stays where it was");

    // Words that are nowhere say so, and the page found can't be searched as a chat's.
    a.press_tab(&page);
    settle(&mut core, &mut [&mut a, &mut b]);
    run(&mut core, &mut a, Command::FindAllTurns);
    a.typed("zzzznotinthechat");
    a.key(Key::Enter, false);
    says(
        &mut core,
        &mut [&mut a, &mut b],
        "No turn of the chat has those words",
    );

    // All of it opens as text.
    run(&mut core, &mut a, Command::ShowAllTurns);
    says(
        &mut core,
        &mut [&mut a, &mut b],
        "Every turn of the chat is here",
    );
    let name = front(&a);
    assert!(name.contains("-all"), "{name}");
    let whole = dir.path().join(transcript::PAGES).join("claude-abc-all.md");
    assert!(
        std::fs::read_to_string(whole)
            .unwrap()
            .contains("question 0 about")
    );
}

#[test]
fn esc_stops_the_read_of_a_chat_that_a_state_window_asked_for() {
    let (_dir, mut core, page) = big_chat();
    let mut a = StateClient::attach(&mut core, (140, 40));
    settle(&mut core, &mut [&mut a]);
    // There's no chat behind any other file.
    a.press_tab("a.txt");
    settle(&mut core, &mut [&mut a]);
    run(&mut core, &mut a, Command::ShowAllTurns);
    assert!(a.grid.text().contains("Open an agent's transcript first"));

    a.press_tab(&page);
    settle(&mut core, &mut [&mut a]);
    let file = a.state.window.file().unwrap();
    let act = |a: &mut StateClient, id, press| {
        let action = cellix_wire::state::Action::Turns(press);
        let out = a.state.window.act_on(&a.state.replica, id, action);
        a.out(out);
    };
    use cellix_wire::turns::Press;
    act(&mut a, file, Press::Find("zzzznotinthechat".into()));
    act(&mut a, cellix_wire::state::SHELL, Press::Stop);
    says(&mut core, &mut [&mut a], "Searching the chat stopped after");
    // A pick from a list that was never sent opens nothing.
    act(
        &mut a,
        cellix_wire::state::SHELL,
        Press::Pick { list: 1, index: 0 },
    );
    says(&mut core, &mut [&mut a], "That list is gone");

    // Esc is the window's own way to it: the file's bytes are read in parts, so told of the
    // start in the same turn of the server, it has time to stop it.
    act(&mut a, file, Press::All);
    settle_until(&mut core, &mut [&mut a], |c| {
        c[0].state.window.reading_turns()
    });
    a.key(Key::Esc, false);
    assert!(
        !a.state.window.reading_turns(),
        "the next Esc is the screen's"
    );
    says(&mut core, &mut [&mut a], "Reading the chat stopped");
}

#[test]
fn a_state_window_compares_a_plan_with_its_last_version() {
    let (_dir, mut core) = core_with(&[
        ("plan.md", "# Plan\n\nShip it on Friday.\n"),
        ("plan v1.md", "# Plan\n\nShip it on Monday.\n"),
        ("notes.md", "Nothing.\n"),
    ]);
    let (mut a, mut b) = (
        StateClient::attach(&mut core, (140, 40)),
        StateClient::attach(&mut core, (140, 40)),
    );
    settle(&mut core, &mut [&mut a, &mut b]);
    a.press_tab("notes.md");
    settle(&mut core, &mut [&mut a, &mut b]);
    run(&mut core, &mut a, Command::ComparePlanVersions);
    assert!(
        a.grid.text().contains("no earlier version"),
        "{}",
        a.grid.text()
    );
    a.press_tab("plan.md");
    settle(&mut core, &mut [&mut a, &mut b]);
    let other = b.label_of_active();
    run(&mut core, &mut a, Command::ComparePlanVersions);
    settle_until(&mut core, &mut [&mut a, &mut b], |c| {
        c[0].label_of_active().as_deref() == Some("plan changes.md")
    });
    settle_until(&mut core, &mut [&mut a, &mut b], |c| {
        let text = c[0].grid.text();
        text.contains("Monday") && text.contains("Friday")
    });
    assert_eq!(b.label_of_active(), other);
}

#[test]
fn a_state_window_opens_the_review_exercise_as_a_workspace() {
    let (_dir, mut core) = core_with(&[("a.txt", "one\n")]);
    let mut a = StateClient::attach(&mut core, (140, 40));
    settle(&mut core, &mut [&mut a]);
    run(&mut core, &mut a, Command::TryReview);
    let asked = a.said.iter().find_map(|msg| match msg {
        ServerMsg::Workspace(WorkspaceAsk::Open(folder)) => Some(folder.clone()),
        _ => None,
    });
    let folder = asked.expect("the exercise's workspace");
    assert!(std::path::Path::new(&folder).join("methods.md").is_file());
    assert!(
        core.app_mut().take_workspace_request().is_none(),
        "no other window goes"
    );

    // Its workspace comes with the comment in view, and the keyboard in the document.
    let mut core = Core::new(crate::App::new(folder.into(), (140, 40)), None);
    let mut a = StateClient::attach(&mut core, (140, 40));
    settle_until(&mut core, &mut [&mut a], |c| {
        c[0].grid.text().contains("suggests a rewrite")
    });
    assert!(!a.state.window.side.focused);
    // Put away, it stays so.
    a.state.window.side.put_away();
    settle(&mut core, &mut [&mut a]);
    assert!(a.state.window.layout().side.is_none());
}
