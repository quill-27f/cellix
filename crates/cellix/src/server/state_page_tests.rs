//! A Markdown file shown as its page in a state window, through the real connection (#486).

use super::state_harness::*;
use super::*;

const README: &str = "# Queue\n\nA **bounded** queue.\n\n- one\n- two\n\nLast words.\n";

fn opened(text: &str, size: (u16, u16)) -> (tempfile::TempDir, Core, StateClient) {
    let (dir, mut core) = core_with(&[("README.md", text)]);
    let mut a = StateClient::attach(&mut core, size);
    settle(&mut core, &mut [&mut a]);
    (dir, core, a)
}

fn caret(a: &StateClient) -> (u32, usize) {
    let window = &a.state.window;
    window.panes[window.focus].view().caret
}

/// The cells of the file's pane, which both routes give the same place.
fn page_of(grid: &Grid, area: cellix_render::Rect) -> Vec<String> {
    (area.y..area.bottom())
        .map(|y| {
            let cell = |x| grid.cell(x, y).symbol.as_str().to_string();
            let row: String = (area.x..area.right()).map(cell).collect();
            row.trim_end().to_string()
        })
        .collect()
}

#[test]
fn a_state_window_shows_a_readme_as_the_page_frames_show() {
    for size in [(100, 30), (56, 24)] {
        let (_dir, mut core, a) = opened(README, size);
        let area = a.state.window.layout().panes[0];
        let ours = page_of(&a.grid, area);
        let all = ours.join("\n");
        assert!(all.contains("A bounded queue."), "{all}");
        assert!(!all.contains("**") && !all.contains("# Queue"), "{all}");
        let mut frame = FrameClient::attach(&mut core, size);
        frame.settle(&mut core);
        assert_eq!(ours, page_of(frame.mirror.grid(), area), "at {size:?}");
    }
}

#[test]
fn a_letter_on_a_state_page_shows_before_the_server_answers() {
    let (_dir, mut core, mut a) = opened(README, (100, 30));
    press_word(&mut a, "Last");
    assert_eq!(caret(&a).0, 7);
    a.key(cellix_wire::Key::End, false);
    a.typed(" More");
    let text = text_of(&a.grid);
    assert!(text.contains("Last words. More"), "{text}");
    assert_eq!(buffer_text(&core, "README.md"), README, "not there yet");
    settle(&mut core, &mut [&mut a]);
    let saved = README.replace("words.", "words. More");
    assert_eq!(buffer_text(&core, "README.md"), saved);
    assert_eq!(a.state.window.pending(), 0);
}

#[test]
fn a_state_pages_list_goes_on_ends_and_numbers_itself_as_on_frames() {
    let (_dir, mut core, mut a) = opened("1. one\n2. two\n\nEnd\n", (100, 30));
    press_word(&mut a, "one");
    a.key(cellix_wire::Key::End, false);
    a.key(cellix_wire::Key::Enter, false);
    a.typed("new");
    settle(&mut core, &mut [&mut a]);
    let made = "1. one\n2. new\n3. two\n\nEnd\n";
    assert_eq!(buffer_text(&core, "README.md"), made);
    // An empty item ends the list.
    press_word(&mut a, "two");
    a.key(cellix_wire::Key::End, false);
    a.key(cellix_wire::Key::Enter, false);
    a.key(cellix_wire::Key::Enter, false);
    settle(&mut core, &mut [&mut a]);
    let ended = "1. one\n2. new\n3. two\n\n\nEnd\n";
    assert_eq!(buffer_text(&core, "README.md"), ended);
}

#[test]
fn another_windows_edit_moves_a_state_pages_caret_with_its_words() {
    let (_dir, mut core, mut a) = opened(README, (100, 30));
    let mut b = StateClient::attach(&mut core, (100, 30));
    settle(&mut core, &mut [&mut a, &mut b]);
    press_word(&mut a, "Last");
    let before = caret(&a);
    // Typed in the other window's page while this one has an edit on its way.
    press_word(&mut b, "bounded");
    b.typed("X");
    b.key(cellix_wire::Key::Enter, false);
    a.typed("Y");
    settle(&mut core, &mut [&mut a, &mut b]);
    assert_eq!(caret(&a), (before.0 + 1, before.1 + 1));
    let text = buffer_text(&core, "README.md");
    assert!(text.contains("X\n") && text.contains("Y"), "{text}");
    for client in [&a, &b] {
        assert_eq!(client.state.window.pending(), 0);
    }
    assert!(text_of(&a.grid).contains('X'), "{}", text_of(&a.grid));
}

#[test]
fn the_wheel_scrolls_a_state_page_and_leaves_its_caret() {
    let long: String = (0..80).map(|n| format!("Paragraph {n}.\n\n")).collect();
    let (_dir, mut core, mut a) = opened(&long, (100, 30));
    let area = a.state.window.layout().panes[0];
    assert!(text_of(&a.grid).contains("Paragraph 0."));
    for _ in 0..12 {
        a.input(Input::Mouse {
            kind: cellix_wire::MouseKind::ScrollDown,
            x: f32::from(area.x + 9),
            y: f32::from(area.y + 4),
            steps: 3,
            mods: Default::default(),
        });
    }
    settle(&mut core, &mut [&mut a]);
    let text = text_of(&a.grid);
    assert!(!text.contains("Paragraph 0."), "{text}");
    assert_eq!(caret(&a), (0, 0));
    // A key brings the caret back into view, as on frames.
    a.key(cellix_wire::Key::Right, false);
    assert!(
        text_of(&a.grid).contains("Paragraph 0."),
        "{}",
        text_of(&a.grid)
    );
}

#[test]
fn a_new_size_of_letters_leaves_a_state_page_where_it_was_scrolled_to() {
    let long: String = (0..80).map(|n| format!("Paragraph {n}.\n\n")).collect();
    let (_dir, _core, mut a) = opened(&long, (100, 30));
    let area = a.state.window.layout().panes[0];
    let wheel = |a: &mut StateClient| {
        a.input(Input::Mouse {
            kind: cellix_wire::MouseKind::ScrollDown,
            x: f32::from(area.x + 9),
            y: f32::from(area.y + 4),
            steps: 20,
            mods: Default::default(),
        });
    };
    wheel(&mut a);
    let before = page_of(&a.grid, area);
    assert!(!before.join("\n").contains("Paragraph 0."), "{before:?}");
    a.measure = std::rc::Rc::new(cellix_render::CellMeasure);
    // Moving the pointer draws the window again, and nothing else.
    a.input(Input::Mouse {
        kind: cellix_wire::MouseKind::Move,
        x: f32::from(area.x + 9),
        y: f32::from(area.y + 4),
        steps: 1,
        mods: Default::default(),
    });
    assert_eq!(page_of(&a.grid, area), before);
}

/// The same for a file shown as its source: a caret is on its words, not on a line's number.
#[test]
fn another_windows_lines_move_a_state_windows_caret_and_selection_with_their_words() {
    let (_dir, mut core) = core_with(&[("notes.txt", "one\ntwo\nthree\n")]);
    let mut a = StateClient::attach(&mut core, (100, 30));
    let mut b = StateClient::attach(&mut core, (100, 30));
    settle(&mut core, &mut [&mut a, &mut b]);
    press_word(&mut a, "three");
    let shift_right = Input::Key {
        key: cellix_wire::Key::Right,
        mods: cellix_wire::Mods {
            shift: true,
            ..Default::default()
        },
        repeat: false,
    };
    a.input(shift_right.clone());
    a.input(shift_right);
    let selected = |a: &StateClient| {
        let window = &a.state.window;
        window.panes[window.focus].selection()
    };
    assert_eq!(selected(&a), Some(((2, 0), (2, 2))));
    b.input(Input::Text("new\nlines\n".into()));
    settle(&mut core, &mut [&mut a, &mut b]);
    assert_eq!(selected(&a), Some(((4, 0), (4, 2))));
    // What's typed goes over the words that were selected.
    a.typed("T");
    settle(&mut core, &mut [&mut a, &mut b]);
    let text = buffer_text(&core, "notes.txt");
    assert_eq!(text, "new\nlines\none\ntwo\nTree\n");
}
