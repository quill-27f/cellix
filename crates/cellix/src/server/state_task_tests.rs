//! Drive the project command picker over two independent state connections.
use super::state_harness::*;
use cellix_wire::state::{Action, SHELL, TaskPress};

fn tasks(dir: &std::path::Path, command: &str) {
    let path = dir.join(".vscode");
    std::fs::create_dir_all(&path).unwrap();
    let config = serde_json::json!({"tasks":[
        {"label":"Build manual", "command":command,"group":"build"},
        {"label":"Check spelling","command":"echo checked"}
    ]});
    std::fs::write(path.join("tasks.json"), config.to_string()).unwrap();
}

fn choose(client: &mut StateClient, command: &str) {
    client.input(Input::Key {
        key: Key::Char('p'),
        mods: Mods {
            ctrl: true,
            shift: true,
            ..Default::default()
        },
        repeat: false,
    });
    client.typed(command);
    client.key(Key::Enter, false);
}

fn action(client: &mut StateClient, id: u64, action: Action) {
    let out = client
        .state
        .window
        .act_on(&client.state.replica, id, action);
    client.out(out);
}

#[test]
fn the_state_task_picker_filters_early_text_and_refuses_a_stale_command() {
    let (dir, mut core) = two_files();
    tasks(dir.path(), "echo original");
    let mut a = StateClient::attach(&mut core, (140, 38));
    let mut b = StateClient::attach(&mut core, (140, 38));
    settle(&mut core, &mut [&mut a, &mut b]);
    choose(&mut a, "Run Project Command");
    a.key(Key::Esc, false);
    settle(&mut core, &mut [&mut a, &mut b]);
    assert!(!a.state.window.palette.is_open());
    choose(&mut a, "Run Task");
    a.typed("manual");
    settle(&mut core, &mut [&mut a, &mut b]);
    let shown = text_of(&a.grid);
    assert!(
        shown.contains("Build manual") && shown.contains("echo original"),
        "{shown}"
    );
    assert!(!shown.contains("Check spelling"));
    assert!(!b.state.window.palette.is_open());
    let serial = a.state.replica.through;
    action(
        &mut b,
        SHELL,
        Action::ProjectTask(TaskPress::Pick { serial, index: 1 }, (48, 30)),
    );
    settle(&mut core, &mut [&mut a, &mut b]);
    assert!(b.state.replica.shell.programs.is_empty());
    tasks(dir.path(), "echo replacement");
    a.key(Key::Enter, false);
    settle(&mut core, &mut [&mut a, &mut b]);
    assert!(a.state.replica.shell.programs.is_empty());
    assert!(
        a.state
            .window
            .said
            .as_deref()
            .is_some_and(|s| s.contains("changed")),
        "{:?}",
        a.state.window.said
    );
    tasks(dir.path(), "echo original");
    action(
        &mut a,
        SHELL,
        Action::ProjectTask(TaskPress::Pick { serial, index: 1 }, (48, 30)),
    );
    settle(&mut core, &mut [&mut a, &mut b]);
    assert!(a.state.replica.shell.programs.is_empty());
}

#[test]
fn the_state_task_picker_skips_headings_and_stays_off_older_links() {
    let (dir, mut core) = two_files();
    tasks(dir.path(), "echo original");
    let size = (140, 38);
    let mut a = StateClient::attach(&mut core, size);
    let minor = cellix_wire::state::PROJECT_TASKS_SINCE - 1;
    let mut b = StateClient::attach_at(&mut core, size, minor);
    settle(&mut core, &mut [&mut a, &mut b]);
    b.state.replica.minor = minor;
    let light = crate::theme::Theme::named(Some("light"));
    a.state.window.theme = light;
    choose(&mut a, "Run Project Command");
    settle(&mut core, &mut [&mut a, &mut b]);
    let shown = text_of(&a.grid);
    for label in [
        "TASKS.JSON",
        "Build manual",
        "Check spelling",
        "default build",
    ] {
        assert!(shown.contains(label), "{label}: {shown}");
    }
    let row_bg = |words: &str| {
        let y = (0..a.grid.height())
            .find(|&y| a.grid.row_text(y).contains(words))
            .unwrap();
        a.grid.cell(a.grid.width() / 2, y).style.bg
    };
    let paper = row_bg("Check spelling");
    assert_ne!(paper, light.text.bg);
    assert!(cellix_components::theme::contrast(paper, row_bg("Build manual")) > 1.2);
    let serial = a.state.replica.through;
    action(
        &mut a,
        SHELL,
        Action::ProjectTask(TaskPress::Pick { serial, index: 0 }, (48, 30)),
    );
    settle(&mut core, &mut [&mut a, &mut b]);
    assert!(a.state.replica.shell.programs.is_empty());
    assert!(a.state.window.said.is_some());
    let before = b.up;
    b.input(Input::Key {
        key: Key::Char('b'),
        mods: Mods {
            ctrl: true,
            shift: true,
            ..Default::default()
        },
        repeat: false,
    });
    settle(&mut core, &mut [&mut a, &mut b]);
    assert_eq!(b.up, before);
    assert!(!b.state.window.palette.is_open());
    assert!(b.state.replica.shell.programs.is_empty());
}

#[cfg_attr(not(unix), ignore = "the long-running command is a local shell script")]
#[test]
fn a_state_build_keeps_editor_focus_and_reruns_only_for_the_asking_window() {
    #[cfg(unix)]
    {
        let (dir, mut core) = two_files();
        tasks(dir.path(), "echo BUILD_RUNNING; exec sleep 60");
        let mut a = StateClient::attach(&mut core, (150, 40));
        let mut b = StateClient::attach(&mut core, (150, 40));
        settle(&mut core, &mut [&mut a, &mut b]);
        a.input(Input::Key {
            key: Key::Char('b'),
            mods: Mods {
                ctrl: true,
                shift: true,
                ..Default::default()
            },
            repeat: false,
        });
        settle(&mut core, &mut [&mut a, &mut b]);
        assert_eq!(
            a.state.replica.shell.programs.len(),
            1,
            "{}",
            text_of(&a.grid)
        );
        settle_until(&mut core, &mut [&mut a, &mut b], |clients| {
            text_of(&clients[0].grid).contains("BUILD_RUNNING")
        });
        let first = a.state.window.side.active.unwrap();
        assert!(!a.state.window.side.focused);
        a.typed("editing");
        settle(&mut core, &mut [&mut a, &mut b]);
        assert!(buffer_text(&core, "notes.txt").contains("editing"));
        choose(&mut a, "Run Project Command");
        settle(&mut core, &mut [&mut a, &mut b]);
        let text = text_of(&a.grid);
        assert!(
            text.contains("RECENTLY RUN") && text.find("Build manual") < text.find("TASKS.JSON"),
            "{text}"
        );
        a.key(Key::Enter, false);
        settle(&mut core, &mut [&mut a, &mut b]);
        let text = text_of(&a.grid);
        assert!(text.contains("Stop and Run Again"), "{text}");
        assert!(b.state.replica.questions.is_empty());
        let question = a.state.replica.questions[0].id;
        action(&mut b, question, Action::AnswerSeen { index: 1, ms: 500 });
        action(&mut a, question, Action::AnswerSeen { index: 1, ms: 0 });
        settle(&mut core, &mut [&mut a, &mut b]);
        assert_eq!(a.state.replica.questions[0].id, question);
        a.key(Key::Enter, false);
        settle(&mut core, &mut [&mut a, &mut b]);
        assert!(a.state.replica.questions.is_empty());
        assert_eq!(a.state.window.side.active, Some(first));
        choose(&mut a, "Rerun Last Task");
        settle(&mut core, &mut [&mut a, &mut b]);
        tasks(dir.path(), "echo REPLACEMENT");
        a.key(Key::Right, false);
        a.key(Key::Enter, false);
        settle(&mut core, &mut [&mut a, &mut b]);
        assert!(a.state.replica.questions.is_empty());
        assert_eq!(a.state.window.side.active, Some(first));
        assert!(core.app().state_session(first).unwrap().busy());
        tasks(dir.path(), "echo BUILD_RUNNING; exec sleep 60");
        choose(&mut a, "Rerun Last Task");
        settle(&mut core, &mut [&mut a, &mut b]);
        assert_eq!(a.state.replica.questions.len(), 1);
        a.key(Key::Right, false);
        a.key(Key::Enter, false);
        settle(&mut core, &mut [&mut a, &mut b]);
        assert!(a.state.replica.questions.is_empty());
        settle_until(&mut core, &mut [&mut a, &mut b], |clients| {
            clients[0]
                .state
                .window
                .side
                .active
                .is_some_and(|id| id != first)
                && text_of(&clients[0].grid).contains("BUILD_RUNNING")
        });
        assert_eq!(a.state.replica.shell.programs.len(), 1);
        assert!(!a.state.window.side.focused);
        assert!(b.state.replica.questions.is_empty());
    }
}

#[cfg_attr(not(unix), ignore = "the simulated compiler runs under the shell")]
#[test]
fn the_first_line_of_a_fast_state_task_wraps_and_its_status_reaches_its_owner() {
    #[cfg(unix)]
    {
        let (dir, mut core) = two_files();
        tasks(
            dir.path(),
            "echo 'notes.txt:1:3: error: a long diagnostic ends with FINAL_WORD'; exit 2",
        );
        let mut a = StateClient::attach(&mut core, (120, 40));
        let mut b = StateClient::attach(&mut core, (150, 40));
        settle(&mut core, &mut [&mut a, &mut b]);
        choose(&mut a, "Run Build Task");
        settle_until(&mut core, &mut [&mut a, &mut b], |clients| {
            clients[0]
                .state
                .replica
                .shell
                .programs
                .iter()
                .any(|tab| tab.exited)
                && clients[0].state.replica.shell.problems.0 == 1
        });
        settle(&mut core, &mut [&mut a, &mut b]);
        let text = text_of(&a.grid);
        assert!(text.contains("FINAL_WORD"), "{text}");
        assert_eq!(
            a.state.window.said.as_deref(),
            Some("⊗ Build manual failed, with 1 problem in Problems")
        );
        assert!(
            !b.state
                .window
                .said
                .as_deref()
                .is_some_and(|s| s.contains("Build manual failed"))
        );
    }
}
