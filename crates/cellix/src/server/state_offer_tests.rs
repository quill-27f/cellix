//! The corner's offer to install a language's support, in a state window.
use super::state_harness::*;

#[test]
fn a_state_window_offers_a_languages_support_and_takes_the_answer() {
    let (_dir, mut core) = core_with(&[("Main.java", "class Main {}\n"), ("notes.txt", "one\n")]);
    let mut a = StateClient::attach(&mut core, (120, 30));
    let mut b = StateClient::attach(&mut core, (120, 30));
    settle(&mut core, &mut [&mut a, &mut b]);
    (core.app_mut()).offer_for_test("Java", "echo no room on the disk >&2; exit 1");
    a.press_tab("Main.java");
    b.press_tab("notes.txt");
    let title = "Install Java support?";
    settle_until(&mut core, &mut [&mut a, &mut b], |c| {
        c[0].grid.text().contains(title)
    });
    // Only over the file it's for.
    assert!(!b.grid.text().contains(title), "{}", b.grid.text());
    // An install that fails says why on the card, in every window that has the file in front.
    press_word(&mut a, "[Install]");
    settle_until(&mut core, &mut [&mut a, &mut b], |c| {
        c[0].grid.text().contains("Couldn't install Java support")
    });
    b.press_tab("Main.java");
    settle_until(&mut core, &mut [&mut a, &mut b], |c| {
        c[1].grid.text().contains("Couldn't install Java support")
    });
    // Put off in one, it's gone from both.
    press_word(&mut b, "Not Now");
    settle_until(&mut core, &mut [&mut a, &mut b], |c| {
        c.iter().all(|c| !c.grid.text().contains("Java support"))
    });
}

/// Copy Command on a language's card, as where its install failed, copies that language's
/// command, closes the card in every window and says what to do next.
#[test]
fn copying_a_languages_install_command_answers_its_card_in_a_state_window() {
    let (_dir, mut core) = core_with(&[("Main.java", "class Main {}\n")]);
    let mut a = StateClient::attach(&mut core, (150, 30));
    let mut b = StateClient::attach(&mut core, (150, 30));
    settle(&mut core, &mut [&mut a, &mut b]);
    (core.app_mut()).offer_for_test("Java", "exit 1");
    settle_until(&mut core, &mut [&mut a, &mut b], |c| {
        c[0].grid.text().contains("Install Java support?")
    });
    press_word(&mut a, "[Install]");
    settle_until(&mut core, &mut [&mut a, &mut b], |c| {
        c[0].grid.text().contains("Copy Command")
    });
    press_word(&mut a, "Copy Command");
    settle_until(&mut core, &mut [&mut a, &mut b], |c| {
        c.iter().all(|c| !c.grid.text().contains("Java support"))
    });
    assert_eq!(a.copied, ["exit 1"]);
    assert!(b.copied.is_empty(), "{:?}", b.copied);
    let text = a.grid.text();
    assert!(text.contains("Copied: exit 1"), "{text}");
    assert!(!text.contains("disconnect as you like"), "{text}");
}

/// Running a cell where Python has no Jupyter offers to install it on the card, over that
/// notebook only, naming what it would run, and Install runs it in that window's side pane.
/// Frames offer it in a menu, and a state window said only that it was missing.
#[test]
fn a_state_window_offers_jupyter_where_running_a_cell_needs_it() {
    use cellix_input::Command;
    const BOOK: &str = r#"{"cells": [{"cell_type": "code", "source": ["print(1)"],
        "metadata": {}, "outputs": [], "execution_count": null}],
        "metadata": {}, "nbformat": 4, "nbformat_minor": 5}"#;
    let (dir, mut core) = core_with(&[("run.ipynb", BOOK), ("notes.txt", "one\n")]);
    // The project's own Python, which says what it was run with.
    let bin = dir.path().join(".venv/bin");
    std::fs::create_dir_all(&bin).unwrap();
    crate::test_program::write_program(
        &bin.join("python"),
        "#!/bin/sh\necho \"asked: $*\"\nsleep 30\n",
    )
    .unwrap();
    let runner = [
        "sh",
        "-c",
        "echo '{\"gone\": true}'; echo '{\"missing\": true}'",
    ];
    (core.app_mut()).run_notebooks_with(runner.map(String::from).to_vec());
    let mut a = StateClient::attach(&mut core, (150, 40));
    let mut b = StateClient::attach(&mut core, (150, 40));
    settle(&mut core, &mut [&mut a, &mut b]);
    a.press_tab("run.ipynb");
    b.press_tab("notes.txt");
    settle(&mut core, &mut [&mut a, &mut b]);
    let run_all = |core: &mut _, a: &mut StateClient, b: &mut StateClient| {
        let window = &mut a.state.window;
        let out = window.command(&mut a.state.replica, Command::RunAllCells, &*a.measure);
        a.out(out.unwrap());
        settle_until(core, &mut [a, b], |c| {
            c[0].grid.text().contains("Install Jupyter?")
        });
    };
    run_all(&mut core, &mut a, &mut b);
    let text = a.grid.text();
    assert!(text.contains(".venv/bin/python -m pip"), "{text}");
    assert!(text.contains("ipykernel"), "{text}");
    assert!(!b.grid.text().contains("Install Jupyter?"));
    press_word(&mut a, "Not Now");
    settle(&mut core, &mut [&mut a, &mut b]);
    assert!(!a.grid.text().contains("Install Jupyter?"));
    // Run again, it's offered again.
    run_all(&mut core, &mut a, &mut b);
    press_word(&mut a, "[Install]");
    settle_until(&mut core, &mut [&mut a, &mut b], |c| {
        c[0].grid.text().contains("asked: -m pip install ipykernel")
    });
    assert!(!a.grid.text().contains("Install Jupyter?"));
    assert!(!b.grid.text().contains("asked:"), "{}", b.grid.text());
}

/// With no agent, opening a transcript says what to do first, as frames do.
#[test]
fn a_state_window_says_to_start_an_agent_before_its_transcript() {
    let (_dir, mut core) = core_with(&[("notes.txt", "one\n")]);
    let mut a = StateClient::attach(&mut core, (150, 40));
    settle(&mut core, &mut [&mut a]);
    let window = &mut a.state.window;
    let command = cellix_input::Command::OpenTranscript;
    let out = window.command(&mut a.state.replica, command, &*a.measure);
    a.out(out.unwrap());
    settle(&mut core, &mut [&mut a]);
    let text = a.grid.text();
    assert!(
        text.contains("Start an agent in the side pane first"),
        "{text}"
    );
}

/// An agent's transcript is read and never changed: a state window has no writing tools over
/// it, as on frames, and typing there changes nothing on screen and says why.
#[test]
fn a_state_window_only_reads_a_transcript() {
    let page = "# Add a refund route\n\nTurn 1\n";
    let files = [
        (".cellix/transcripts/claude-s1.md", page),
        ("notes.md", "# Notes\n\nMine\n"),
    ];
    let (_dir, mut core) = core_with(&files);
    let mut a = StateClient::attach(&mut core, (150, 40));
    settle_until(&mut core, &mut [&mut a], |c| {
        c[0].grid.text().contains("Turn 1")
    });
    assert!(a.grid.text().contains("Show Source"), "{}", a.grid.text());
    assert!(!a.grid.row_text(1).contains("Heading"), "{}", a.grid.text());
    a.typed("E");
    assert!(
        a.grid.text().contains("This page is read only here"),
        "{}",
        a.grid.text()
    );
    settle(&mut core, &mut [&mut a]);
    let tabs = core.app().state_shell().tabs;
    let id = (tabs.iter().find(|tab| tab.path.ends_with("claude-s1.md")))
        .expect("its tab")
        .id;
    let kept = core.app().state_buffer(id).unwrap().text();
    assert_eq!(kept, page);
    assert!(a.grid.text().contains("Turn 1"));
    // A page of the person's own has its tools and takes what's typed.
    a.press_tab("notes.md");
    settle_until(&mut core, &mut [&mut a], |c| {
        c[0].grid.row_text(1).contains("Heading")
    });
}

/// Once a newer Cellix is installed, a state window's bar offers to restart the server, as on
/// frames (#116): whole in a wide window, its version and the button in a narrow one, clear of
/// the words before it, and a press restarts it.
#[test]
#[cfg(unix)]
fn a_newer_cellix_installed_is_offered_in_a_state_window() {
    for (size, words) in [
        ((140, 30), "Cellix 99.0.0 installed · Restart Server"),
        ((62, 30), "99.0.0 · Restart Server"),
    ] {
        let (dir, mut core) = core_with(&[("a.txt", "one\n")]);
        let elsewhere = tempfile::tempdir().unwrap();
        let program = elsewhere.path().join("cellix");
        let ran = elsewhere.path().join("ran");
        let install = |version: &str| {
            let fresh = program.with_extension("new");
            let text = format!(
                "#!/bin/sh\nif [ \"$1\" = --version ]; then echo 'cellix {version}'; else echo \"$@\" > '{}'; fi\n",
                ran.display()
            );
            crate::test_program::write_program(&fresh, text).unwrap();
            std::fs::rename(&fresh, &program).unwrap();
        };
        install(env!("CARGO_PKG_VERSION"));
        core.app_mut().watch_installed(program.clone());
        let mut a = StateClient::attach(&mut core, size);
        settle(&mut core, &mut [&mut a]);
        a.state.window.foot.framed = true;
        let foot = |a: &StateClient| a.grid.row_text(a.grid.height() - 1);
        assert!(!foot(&a).contains("Restart"), "{}", foot(&a));
        // Noted as the one this server came from, then another put in its place.
        core.app_mut().look_at_installed();
        install("99.0.0");
        core.app_mut().look_at_installed();
        settle_until(&mut core, &mut [&mut a], |all| {
            all[0]
                .grid
                .row_text(all[0].grid.height() - 1)
                .contains(words)
        });
        press_word(&mut a, "Restart Server");
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while !ran.exists() {
            settle(&mut core, &mut [&mut a]);
            assert!(std::time::Instant::now() < deadline, "{}", a.grid.text());
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        assert!(foot(&a).contains("Restart") || a.grid.text().contains("Restarting"));
        drop(dir);
    }
}

/// Where logging out would end what runs here, a state window says so on the corner's card, as
/// on frames: its command can be copied, and Turn On runs it.
#[test]
#[cfg(unix)]
fn a_state_window_offers_to_keep_agents_running_past_logout() {
    for size in [(120, 30), (60, 24)] {
        let (_dir, mut core) = core_with(&[("a.txt", "one\n")]);
        let elsewhere = tempfile::tempdir().unwrap();
        let (program, noted) = (
            elsewhere.path().join("loginctl"),
            elsewhere.path().join("ran"),
        );
        let text = format!("#!/bin/sh\necho \"$@\" > '{}'\n", noted.display());
        crate::test_program::write_program(&program, text).unwrap();
        let command = vec![program.display().to_string(), "enable-linger".to_string()];
        core.app_mut().linger_for_test(command);
        let mut a = StateClient::attach(&mut core, size);
        settle(&mut core, &mut [&mut a]);
        let text = a.grid.text();
        assert!(
            text.contains("Agents here stop when you disconnect"),
            "{text}"
        );
        assert!(text.contains("loginctl enable-linger"), "{text}");
        press_word(&mut a, "Copy Command");
        let copied = a.copied.last().cloned().unwrap_or_default();
        assert!(copied.starts_with("loginctl enable-linger "), "{copied:?}");
        settle(&mut core, &mut [&mut a]);
        let text = a.grid.text();
        assert!(
            text.contains("stop when you disconnect"),
            "the card stays: {text}"
        );
        press_word(&mut a, "Turn On");
        settle(&mut core, &mut [&mut a]);
        let ran = std::fs::read_to_string(&noted).unwrap();
        assert!(ran.starts_with("enable-linger "), "{ran}");
        let text = a.grid.text();
        assert!(!text.contains("stop when you disconnect"), "{text}");
        assert!(text.contains("Lingering is on"), "{text}");
    }
}
