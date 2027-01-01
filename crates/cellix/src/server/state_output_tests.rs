//! Comment and Ask on output selected in a program's tab of a state window.
use super::{state_harness::*, *};
use crate::app::ask_tests::{CLAUDE, given, stand_in};
use cellix_review::About;
use cellix_wire::{Input, MouseKind};
use std::fs;

/// A window with a failing run in the side pane, all of its output selected.
fn failing(pixels: bool) -> (tempfile::TempDir, Core, StateClient) {
    let (dir, mut core) = core_with(&[("beta.rs", "fn beta() {}\n")]);
    let bin = dir.path().join("bin");
    fs::create_dir(&bin).unwrap();
    core.app_mut().check_programs_for_test(&bin);
    stand_in(dir.path(), "claude", CLAUDE);
    fs::write(dir.path().join("go"), "").unwrap();
    let script = "printf 'BOOM failed\\nat beta.rs:1 and gone.rs:3\\n'; exec cat";
    core.app_mut().start_stand_in("Build", script);
    let mut a = StateClient::attach(&mut core, (160, 42));
    if pixels {
        a.measure = std::rc::Rc::new(cellix_render::FontMeasure::new(10, 20));
    }
    wait(&mut core, &mut a, "BOOM failed");
    let (x, y) = find(&a, "BOOM failed");
    let (end, last) = find(&a, "gone.rs:3");
    mouse(&mut a, MouseKind::Left, (x, y));
    mouse(&mut a, MouseKind::Drag, (end + 8, last));
    assert!(pair(&a).is_none(), "not while it's being selected");
    mouse(&mut a, MouseKind::Up, (end + 8, last));
    (dir, core, a)
}

fn wait(core: &mut Core, a: &mut StateClient, words: &str) {
    let until = Instant::now() + std::time::Duration::from_secs(30);
    loop {
        settle(core, &mut [a]);
        a.draw();
        if a.grid.text().contains(words) {
            return;
        }
        assert!(Instant::now() < until, "no {words}: {}", a.grid.text());
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

fn find(a: &StateClient, words: &str) -> (u16, u16) {
    (0..a.grid.height())
        .find_map(|y| {
            let row = a.grid.row_text(y);
            let at = row.find(words)?;
            Some((row[..at].chars().count() as u16, y))
        })
        .unwrap_or_else(|| panic!("no {words}: {}", a.grid.text()))
}

fn mouse(a: &mut StateClient, kind: MouseKind, (x, y): (u16, u16)) {
    a.input(Input::Mouse {
        kind,
        x: f32::from(x) + 0.5,
        y: f32::from(y) + 0.5,
        steps: 1,
        mods: Default::default(),
    });
    a.draw();
}

/// Where the two buttons' words stand: the row that has both.
fn pair(a: &StateClient) -> Option<((u16, u16), (u16, u16))> {
    (1..a.grid.height()).find_map(|y| {
        let row = a.grid.row_text(y);
        let comment = row.find("Comment ")?;
        let ask = comment + row[comment..].find("Ask")?;
        let column = |at: usize| row[..at].chars().count() as u16;
        Some(((column(comment), y), (column(ask), y)))
    })
}

#[test]
fn ask_on_output_in_a_state_window_sends_all_of_it_and_the_places_it_names() {
    for pixels in [false, true] {
        let (dir, mut core, mut a) = failing(pixels);
        let (_, ask) = pair(&a).expect("the pair by the output");
        mouse(&mut a, MouseKind::Left, ask);
        settle(&mut core, &mut [&mut a]);
        a.draw();
        assert!(a.grid.text().contains("Simplify"), "{}", a.grid.text());
        a.typed("Why");
        a.key(Key::Enter, false);
        wait(&mut core, &mut a, "Follow Up");
        let (_, prompt) = given(dir.path(), "claude", 1);
        assert!(
            prompt.contains("BOOM failed\nat beta.rs:1 and gone.rs:3"),
            "{prompt}"
        );
        assert!(prompt.contains("in the terminal tab Build"), "{prompt}");
        assert!(prompt.contains("It names beta.rs:1."), "{prompt}");
        assert!(core.app_mut().threads_for_test().is_empty());
        // Its answer can be kept as a comment on the output.
        press_word(&mut a, "Make a Comment");
        settle(&mut core, &mut [&mut a]);
        let threads = core.app_mut().threads_for_test();
        assert_eq!(threads.len(), 1);
        assert!(matches!(&threads[0].about, Some(About::Output { tab, .. }) if tab == "Build"));
    }
}

#[test]
fn a_comment_on_output_in_a_state_window_keeps_it_and_the_places_it_names() {
    let (_dir, mut core, mut a) = failing(true);
    let (comment, _) = pair(&a).expect("the pair by the output");
    mouse(&mut a, MouseKind::Left, comment);
    assert!(pair(&a).is_none(), "the buttons go once pressed");
    a.typed("Fix this");
    a.key(Key::Enter, false);
    settle(&mut core, &mut [&mut a]);
    let threads = core.app_mut().threads_for_test();
    assert_eq!(threads.len(), 1, "{}", a.grid.text());
    let made = &threads[0];
    assert_eq!(
        (made.text.as_str(), made.quote.as_str()),
        ("Fix this", "BOOM failed")
    );
    assert_eq!(made.selection, "BOOM failed\nat beta.rs:1 and gone.rs:3");
    let Some(About::Output { tab, places, .. }) = &made.about else {
        panic!("{made:?}");
    };
    assert_eq!(
        (tab.as_str(), places.as_slice()),
        ("Build", &["beta.rs:1".to_string()][..])
    );
    a.draw();
    let text = a.grid.text();
    assert!(
        text.contains("Fix this") && !text.contains("Saving…"),
        "{text}"
    );
}

/// A selection from a line's start is often begun in the air before it, which is the
/// program's as on frames, not the file's beside it.
#[test]
fn a_selection_begun_in_the_air_before_a_state_windows_output_takes_its_line() {
    let (_dir, mut core, mut a) = failing(true);
    let (x, y) = find(&a, "BOOM failed");
    // Lets go of what's selected, and the file takes the keyboard.
    mouse(&mut a, MouseKind::Left, (x + 20, y + 6));
    mouse(&mut a, MouseKind::Up, (x + 20, y + 6));
    a.press_tab("beta.rs");
    settle(&mut core, &mut [&mut a]);
    mouse(&mut a, MouseKind::Left, (x - 1, y));
    mouse(&mut a, MouseKind::Drag, (x + 10, y));
    mouse(&mut a, MouseKind::Up, (x + 10, y));
    // Copied as it's let go of, as in any terminal, and said.
    assert_eq!(a.copied.last().map(String::as_str), Some("BOOM failed"));
    assert_eq!(a.state.window.said.as_deref(), Some("Copied"));
    // Shift+click takes its end further; a plain click copies nothing.
    for kind in [MouseKind::Left, MouseKind::Up] {
        a.input(Input::Mouse {
            kind,
            x: f32::from(x + 1) + 0.5,
            y: f32::from(y + 1) + 0.5,
            steps: 1,
            mods: cellix_wire::Mods {
                shift: true,
                ..Default::default()
            },
        });
    }
    assert_eq!(a.copied.last().map(String::as_str), Some("BOOM failed\nat"));
    let copies = a.copied.len();
    mouse(&mut a, MouseKind::Left, (x + 3, y + 1));
    mouse(&mut a, MouseKind::Up, (x + 3, y + 1));
    assert_eq!(a.copied.len(), copies);
}
