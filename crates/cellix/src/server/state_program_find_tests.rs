//! Find over a program's tab in a state window (#547): the editor's bar, by its keys, over what
//! the program printed, its history too, and again as it prints.
use super::state_harness::*;
use super::*;
use std::time::Duration;

/// The row of `grid` that has `words`, from its top.
fn row_of(client: &StateClient, words: &str) -> usize {
    let text = text_of(&client.grid);
    (text.lines().position(|l| l.contains(words)))
        .unwrap_or_else(|| panic!("no {words:?}:\n{text}"))
}

fn shows(core: &mut Core, client: &mut StateClient, words: &str) {
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        settle(core, &mut [client]);
        client.draw();
        let text = text_of(&client.grid);
        if text.contains(words) {
            return;
        }
        assert!(Instant::now() < deadline, "no {words:?}:\n{text}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn alt(client: &mut StateClient, c: char) {
    client.input(Input::Key {
        key: Key::Char(c),
        mods: Mods {
            alt: true,
            ..Mods::default()
        },
        repeat: false,
    });
}

#[test]
fn find_looks_through_a_program_in_a_state_window_and_keeps_its_place_as_it_prints() {
    let (dir, mut core) = two_files();
    let script = "i=1; while [ $i -le 60 ]; do echo \"row $i has a needle\"; i=$((i+1)); done; \
         while [ ! -e go ]; do sleep 0.05; done; echo 'one more needle'; exec cat";
    core.app_mut().start_stand_in("Build", script);
    let mut a = StateClient::attach_at(&mut core, (140, 30), cellix_wire::MINOR);
    shows(&mut core, &mut a, "row 60 has");
    a.press_tab("Build");
    settle(&mut core, &mut [&mut a]);

    // On the newest first, as the editor's.
    a.key(Key::Char('f'), true);
    a.typed("needle");
    shows(&mut core, &mut a, "60 of 60");
    // On to the next, which is the oldest, over the bar; the one after would be under it, and
    // is drawn below it.
    a.key(Key::Enter, false);
    shows(&mut core, &mut a, "1 of 60");
    shows(&mut core, &mut a, "row 1 has a needle");
    assert!(row_of(&a, "row 1 has a needle") < row_of(&a, "1 of 60"));
    a.key(Key::Enter, false);
    shows(&mut core, &mut a, "2 of 60");
    shows(&mut core, &mut a, "row 2 has a needle");
    assert!(row_of(&a, "row 2 has a needle") > row_of(&a, "2 of 60"));

    // What it prints is looked through too, and Find stays where it was.
    std::fs::write(dir.path().join("go"), "").unwrap();
    shows(&mut core, &mut a, "2 of 61");
    shows(&mut core, &mut a, "row 2 has a needle");

    // The switches are the file's.
    a.key(Key::Char('f'), true);
    a.typed("NEEDLE");
    shows(&mut core, &mut a, "61 of 61");
    alt(&mut a, 'c');
    shows(&mut core, &mut a, "No results");
    alt(&mut a, 'c');
    shows(&mut core, &mut a, "61 of 61");

    // Esc closes it, and the keyboard is the program's again.
    a.key(Key::Esc, false);
    settle(&mut core, &mut [&mut a]);
    a.draw();
    assert!(!text_of(&a.grid).contains("of 61"));
    a.typed("typed here");
    shows(&mut core, &mut a, "typed here");

    // With the file in front Ctrl+F is the file's.
    a.press_tab("notes.txt");
    a.key(Key::Char('f'), true);
    settle(&mut core, &mut [&mut a]);
    let finding = a.state.window.finding.as_ref().expect("the file's bar");
    assert_eq!(Some(finding.id), a.state.window.file());
}
