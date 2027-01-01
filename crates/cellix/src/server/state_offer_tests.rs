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
