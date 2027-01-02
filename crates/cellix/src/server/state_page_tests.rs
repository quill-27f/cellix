//! A Markdown file shown as its page in a state window, through the real connection (#486).

use super::state_harness::*;
use super::*;
use cellix_components::toolbar::Bar;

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

/// The bar beside a paragraph that differs from the last commit, as on frames, and beside the
/// one just typed in.
#[test]
fn a_state_page_marks_the_paragraphs_changed_since_the_last_commit() {
    use super::state_review_tests::git;
    let dir = tempfile::tempdir().unwrap();
    let root = dunce::canonicalize(dir.path()).unwrap();
    std::fs::write(root.join("README.md"), README).unwrap();
    git(&root, &["init", "-q"]);
    git(&root, &["config", "user.email", "t@example.com"]);
    git(&root, &["config", "user.name", "Tester"]);
    git(&root, &["add", "."]);
    git(&root, &["commit", "-q", "-m", "base"]);
    let changed = README.replace("queue.", "queue, changed.");
    std::fs::write(root.join("README.md"), changed).unwrap();
    let mut app = App::new(root.clone(), (100, 30));
    app.open(&root.join("README.md")).unwrap();
    let mut core = Core::new(app, None);
    let mut a = StateClient::attach(&mut core, (100, 30));
    let barred = |grid: &Grid, words: &str| {
        let row = (0..grid.height()).map(|y| grid.row_text(y));
        let mut row = row.filter(|r| r.contains(words));
        row.next().is_some_and(|r| r.contains('▎'))
    };
    settle_until(&mut core, &mut [&mut a], |c| {
        barred(&c[0].grid, "bounded queue")
    });
    assert!(!barred(&a.grid, "Last words"), "{}", text_of(&a.grid));
    press_word(&mut a, "Last");
    a.typed("The ");
    settle_until(&mut core, &mut [&mut a], |c| {
        barred(&c[0].grid, "Last words")
    });
    assert!(barred(&a.grid, "bounded queue"));
    let area = a.state.window.layout().panes[0];
    let mut frame = FrameClient::attach(&mut core, (100, 30));
    frame.settle(&mut core);
    let theirs = frame.mirror.grid();
    assert_eq!(page_of(&a.grid, area), page_of(theirs, area));
    let bars = |grid: &Grid| -> Vec<_> {
        (area.y..area.bottom())
            .flat_map(|y| (area.x..area.right()).map(move |x| (x, y)))
            .filter(|&(x, y)| grid.cell(x, y).symbol == "▎")
            .map(|(x, y)| (x, y, grid.cell(x, y).style.fg))
            .collect()
    };
    assert_eq!(bars(&a.grid), bars(theirs));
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
fn a_state_pages_scrollbar_and_a_drag_over_its_words_work_as_on_frames() {
    use cellix_wire::MouseKind;
    let mouse = |a: &mut StateClient, kind, x: f32, y: u16| {
        a.input(Input::Mouse {
            kind,
            x,
            y: f32::from(y) + 0.5,
            steps: 1,
            mods: Default::default(),
        });
    };
    let long: String = (0..80).map(|n| format!("Paragraph {n}.\n\n")).collect();
    let (_dir, mut core, mut a) = opened(&long, (100, 30));
    let area = a.state.window.layout().panes[0];
    let first = (area.y..area.bottom())
        .find(|y| a.grid.row_text(*y).contains("Paragraph 0."))
        .expect("the first paragraph");
    // Over the words, from their start to the row's end.
    let start = (area.x..area.right())
        .find(|x| a.grid.cell(*x, first).symbol == "P")
        .expect("its first letter");
    mouse(&mut a, MouseKind::Left, f32::from(start) + 0.1, first);
    mouse(&mut a, MouseKind::Drag, f32::from(start) + 9.1, first);
    mouse(&mut a, MouseKind::Up, f32::from(start) + 9.1, first);
    settle(&mut core, &mut [&mut a]);
    let chosen = a.state.window.selected_text(&a.state.replica);
    assert_eq!(chosen.as_deref(), Some("Paragraph"));
    // Down the bar, from its thumb to the foot of the page.
    let bar = f32::from(area.right()) - 0.5;
    mouse(&mut a, MouseKind::Left, bar, first);
    mouse(&mut a, MouseKind::Drag, bar, area.bottom() - 1);
    mouse(&mut a, MouseKind::Up, bar, area.bottom() - 1);
    settle(&mut core, &mut [&mut a]);
    let text = text_of(&a.grid);
    assert!(text.contains("Paragraph 79."), "{text}");
    // Scrolling isn't choosing: what was selected still is.
    let still = a.state.window.selected_text(&a.state.replica);
    assert_eq!(still, chosen);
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

#[test]
fn a_comment_on_a_state_pages_words_quotes_them_as_they_read() {
    let (_dir, mut core, mut a) = opened(README, (148, 46));
    press_word(&mut a, "words");
    let shift = cellix_wire::Mods {
        shift: true,
        ..Default::default()
    };
    for _ in 0.."words".len() {
        a.input(Input::Key {
            key: cellix_wire::Key::Right,
            mods: shift,
            repeat: false,
        });
    }
    // Words chosen have no caret beside them, as on frames.
    assert_eq!((a.grid.caret, a.grid.cursor), (None, None));
    let marked = |a: &StateClient| {
        let text = text_of(&a.grid);
        let row = text.lines().find(|row| row.contains("Last words."));
        row.is_some_and(|row| row.contains('◆'))
    };
    assert!(!marked(&a), "{}", text_of(&a.grid));
    command(&mut a, cellix_input::Command::AddComment);
    settle(&mut core, &mut [&mut a]);
    a.typed("By what?");
    a.key(cellix_wire::Key::Enter, false);
    settle(&mut core, &mut [&mut a]);
    let threads = core.app_mut().threads_for_test();
    assert_eq!(threads.len(), 1, "{}", text_of(&a.grid));
    assert_eq!((threads[0].line, threads[0].quote.as_str()), (8, "words"));
    assert_eq!(buffer_text(&core, "README.md"), README);
    // Its line is marked in the page's margin.
    assert!(marked(&a), "{}", text_of(&a.grid));
    // Its source and back, from the same command as on frames.
    command(&mut a, cellix_input::Command::MarkdownPreview);
    settle(&mut core, &mut [&mut a]);
    assert!(
        text_of(&a.grid).contains("A **bounded** queue."),
        "{}",
        text_of(&a.grid)
    );
    command(&mut a, cellix_input::Command::MarkdownPreview);
    settle(&mut core, &mut [&mut a]);
    assert!(
        text_of(&a.grid).contains("A bounded queue."),
        "{}",
        text_of(&a.grid)
    );
}

/// A page's source has the button that shows the page again at the end of the row under the tabs,
/// as on frames, where a page has its tools. A file with no page has none, and nor does a window
/// too narrow for that row.
#[test]
fn a_state_pages_source_has_the_button_that_shows_the_page() {
    let files = [("README.md", README), ("main.rs", "fn main() {}\n")];
    let (_dir, mut core) = core_with(&files);
    let mut a = StateClient::attach(&mut core, (120, 30));
    let mut small = StateClient::attach(&mut core, (46, 30));
    settle(&mut core, &mut [&mut a, &mut small]);
    a.press_tab("README.md");
    small.press_tab("README.md");
    settle(&mut core, &mut [&mut a, &mut small]);
    let source = |a: &StateClient| text_of(&a.grid).contains("**bounded**");
    assert!(!a.grid.row_text(1).contains("Show "));
    command(&mut a, cellix_input::Command::MarkdownPreview);
    settle(&mut core, &mut [&mut a, &mut small]);
    assert!(source(&a) && source(&small), "{}", text_of(&small.grid));
    assert!(!text_of(&small.grid).contains("Show Page"));
    let row = a.grid.row_text(1);
    assert!(
        row.contains("README.md") && row.contains("Show Page"),
        "{row}"
    );
    press_word(&mut a, "Show Page");
    settle(&mut core, &mut [&mut a, &mut small]);
    assert!(!source(&a), "{}", text_of(&a.grid));
    a.press_tab("main.rs");
    settle(&mut core, &mut [&mut a, &mut small]);
    assert!(!a.grid.row_text(1).contains("Show "));
}

/// How a file is laid out is every window's, so one from before pages, which would show its
/// source either way, can't change it for the others.
#[test]
fn a_window_from_before_pages_cant_switch_a_file_to_its_source() {
    use cellix_wire::state::{Action, Outcome};
    for (minor, refused) in [(106, true), (107, false)] {
        let (_dir, mut core) = core_with(&[("README.md", README)]);
        let mut a = StateClient::attach_at(&mut core, (100, 30), minor);
        settle(&mut core, &mut [&mut a]);
        for command in ["markdown_preview", "toggle_word_wrap"] {
            a.replies.clear();
            let id = a.state.window.active().unwrap();
            let act = Action::Command(command.into());
            let out = a.state.window.act_on(&a.state.replica, id, act);
            a.out(out);
            settle(&mut core, &mut [&mut a]);
            let rejected = (a.replies.iter()).any(|r| r.outcome == Outcome::Rejected);
            assert_eq!(rejected, refused, "{command} at 1.{minor}");
        }
    }
}

/// Runs a command as the palette does.
fn command(a: &mut StateClient, named: cellix_input::Command) {
    let state = &mut a.state;
    let out = (state.window).command(&mut state.replica, named, &cellix_render::CellMeasure);
    a.out(out.expect("a command a state window has"));
}

/// Presses `name` on the bar over the page.
fn press(a: &mut StateClient, name: &str) {
    press_on(a, Bar::Page, name);
}

fn press_on(a: &mut StateClient, bar: Bar, name: &str) {
    let tabs = a.state.window.layout().tabs;
    let row = cellix_render::Rect::new(tabs.x, 1, tabs.w, 1);
    let button = (cellix_components::toolbar::layout(row, bar).into_iter())
        .find(|b| b.name == name)
        .unwrap_or_else(|| panic!("no {name}"));
    for kind in [cellix_wire::MouseKind::Left, cellix_wire::MouseKind::Up] {
        a.input(Input::Mouse {
            kind,
            x: f32::from(button.x) + 1.0,
            y: 1.5,
            steps: 1,
            mods: Default::default(),
        });
    }
}

/// The bar over a page is the one frames have, and what it does shows before the server
/// answers.
#[test]
fn a_state_pages_toolbar_formats_and_puts_in_as_on_frames() {
    let (_dir, mut core, mut a) = opened(README, (120, 40));
    press_word(&mut a, "queue");
    settle(&mut core, &mut [&mut a]);
    let mut frame = FrameClient::attach(&mut core, (120, 40));
    frame.settle(&mut core);
    let tabs = a.state.window.layout().tabs;
    let buttons = |grid: &Grid| -> String {
        let end = tabs.right() - 1;
        (tabs.x + 14..end)
            .map(|x| grid.cell(x, 1).symbol.as_str().to_string())
            .collect()
    };
    assert_eq!(buttons(&a.grid), buttons(frame.mirror.grid()));
    // The word at the caret, bold at once.
    press(&mut a, "Bold");
    assert_eq!(buffer_text(&core, "README.md"), README, "not there yet");
    assert!(!text_of(&a.grid).contains("**"), "{}", text_of(&a.grid));
    settle(&mut core, &mut [&mut a]);
    let bold = README.replace("queue.", "**queue**.");
    assert_eq!(buffer_text(&core, "README.md"), bold);
    // A heading, from the menu of styles.
    press_word(&mut a, "Last");
    press(&mut a, "Paragraph Style");
    press_word(&mut a, "Heading 2");
    settle(&mut core, &mut [&mut a]);
    let headed = bold.replace("Last words", "## Last words");
    assert_eq!(buffer_text(&core, "README.md"), headed);
    // A link asks where to.
    press(&mut a, "Link");
    assert!(
        text_of(&a.grid).contains("Link address"),
        "{}",
        text_of(&a.grid)
    );
    a.typed("https://example.com");
    a.key(cellix_wire::Key::Enter, false);
    settle(&mut core, &mut [&mut a]);
    let text = buffer_text(&core, "README.md");
    assert!(text.contains("](https://example.com)"), "{text}");
    // A table of the size the arrows choose.
    a.key(cellix_wire::Key::End, false);
    press(&mut a, "Table");
    a.key(cellix_wire::Key::Left, false);
    a.key(cellix_wire::Key::Enter, false);
    settle(&mut core, &mut [&mut a]);
    let text = buffer_text(&core, "README.md");
    let rows: Vec<_> = text.lines().filter(|l| l.starts_with('|')).collect();
    assert_eq!(rows.len(), 4, "{text}");
    assert!(rows.iter().all(|r| r.matches('|').count() == 3), "{text}");
    assert_eq!(a.state.window.pending(), 0);
    assert!(a.state.problems.is_empty());
}

/// A picture of the project goes in by its path from the page, and the server, which has the
/// file, makes the Word document beside it, asking before it writes over one.
#[test]
fn a_state_pages_toolbar_puts_in_pictures_and_exports() {
    let dir = tempfile::tempdir().unwrap();
    let root = dunce::canonicalize(dir.path()).unwrap();
    for (name, text) in [("docs/PLAN.md", README), ("art/one.png", "")] {
        std::fs::create_dir(root.join(name).parent().unwrap()).unwrap();
        std::fs::write(root.join(name), text).unwrap();
    }
    let mut app = App::new(root.clone(), (100, 30));
    app.open(&root.join("docs/PLAN.md")).unwrap();
    let mut core = Core::new(app, None);
    let mut a = StateClient::attach(&mut core, (120, 40));
    settle(&mut core, &mut [&mut a]);
    press_word(&mut a, "Last");
    press(&mut a, "Image");
    // The page's caret doesn't show through what's over it.
    assert_eq!((a.grid.caret, a.grid.cursor), (None, None));
    press_word(&mut a, "From This Project");
    settle_until(&mut core, &mut [&mut a], |c| {
        text_of(&c[0].grid).contains("one.png")
    });
    a.key(cellix_wire::Key::Enter, false);
    settle(&mut core, &mut [&mut a]);
    let text = buffer_text(&core, "PLAN.md");
    assert!(text.contains("\n![](../art/one.png)\n"), "{text}");
    press(&mut a, "Image");
    press_word(&mut a, "Type a Path");
    assert!(text_of(&a.grid).contains("Image file"));
    a.typed("two.png");
    a.key(cellix_wire::Key::Enter, false);
    settle(&mut core, &mut [&mut a]);
    let text = buffer_text(&core, "PLAN.md");
    assert!(text.contains("![](two.png)"), "{text}");
    let word = root.join("docs/PLAN.docx");
    press(&mut a, "Export");
    press_word(&mut a, "Export to Word");
    settle_until(&mut core, &mut [&mut a], |_| word.is_file());
    press(&mut a, "Export");
    press_word(&mut a, "Export to Word");
    settle_until(&mut core, &mut [&mut a], |c| {
        text_of(&c[0].grid).contains("Replace the Word document?")
    });
}

/// The list of pictures is for the page it was opened over. Another window can show that file as
/// its source meanwhile, and then the choice changes nothing.
#[test]
fn a_picture_chosen_after_its_page_went_is_not_put_in() {
    let (dir, mut core) = core_with(&[("README.md", README)]);
    std::fs::write(dir.path().join("one.png"), "").unwrap();
    let mut a = StateClient::attach(&mut core, (120, 40));
    let mut b = StateClient::attach(&mut core, (120, 40));
    settle(&mut core, &mut [&mut a, &mut b]);
    press_word(&mut a, "Last");
    press(&mut a, "Image");
    press_word(&mut a, "From This Project");
    settle_until(&mut core, &mut [&mut a, &mut b], |c| {
        text_of(&c[0].grid).contains("one.png")
    });
    command(&mut b, cellix_input::Command::MarkdownPreview);
    settle(&mut core, &mut [&mut a, &mut b]);
    a.key(cellix_wire::Key::Enter, false);
    settle(&mut core, &mut [&mut a, &mut b]);
    assert_eq!(buffer_text(&core, "README.md"), README);
    let text = text_of(&a.grid);
    assert!(text.contains("The page changed"), "{text}");
}

/// A menu that opens over words covers each whole or clears it, as every menu does on frames.
#[test]
fn a_state_windows_menu_leaves_no_word_as_a_shard_beside_it() {
    let (_dir, mut core) = core_with(&[("README.md", README)]);
    let mut a = StateClient::attach(&mut core, (120, 40));
    a.measure = std::rc::Rc::new(cellix_render::FontMeasure::new(17, 37));
    settle(&mut core, &mut [&mut a]);
    // At the heading, whose mark stands in the margin the Style menu opens over.
    a.key(cellix_wire::Key::Home, true);
    for tool in ["Paragraph Style", "Image", "Diagram", "Export"] {
        press(&mut a, tool);
        assert!(a.grid.caret.is_none(), "{tool} is open");
        let cut = a.grid.layer_hazards(&*a.measure);
        assert!(cut.is_empty(), "{tool}: {cut:#?}");
        a.key(cellix_wire::Key::Esc, false);
    }
}

fn page_mouse(a: &mut StateClient, word: &str, kind: MouseKind, mods: Mods) {
    let area = a.state.window.layout().panes[0];
    let (x, y) = (area.y..area.bottom())
        .find_map(|y| {
            let row = a.grid.row_text(y);
            row.find(word).map(|i| (row[..i].chars().count(), y))
        })
        .unwrap_or_else(|| panic!("missing {word} in {}", a.grid.text()));
    a.input(Input::Mouse {
        kind,
        // The left edge is the insertion point before this letter, as in App::mouse.
        x: x as f32,
        y: y as f32 + 0.5,
        steps: 1,
        mods,
    });
}

#[test]
fn a_state_pages_menu_keeps_the_selection_and_folds_its_tools_when_docked() {
    for size in [(70, 32), (120, 45)] {
        let (_dir, mut core, mut a) = opened(README, size);
        press_word(&mut a, "words");
        for _ in 0..5 {
            a.input(Input::Key {
                key: Key::Right,
                mods: Mods {
                    shift: true,
                    ..Default::default()
                },
                repeat: false,
            });
        }
        page_mouse(&mut a, "ords", MouseKind::Right, Default::default());
        let shown = a.grid.text();
        for label in [
            "Cut",
            "Copy",
            "Paste",
            "Show Source",
            "Add Comment",
            "Send Selection to Agent",
        ] {
            assert!(shown.contains(label), "{label} missing in {shown}");
        }
        if size.0 < 80 {
            assert!(
                shown.contains("Format") && shown.contains("Insert") && !shown.contains("Bold"),
                "{shown}"
            );
            press_word(&mut a, "Format");
            assert!(a.grid.text().contains("Code Block"), "{}", a.grid.text());
        } else {
            assert!(shown.contains("Insert Table"), "{shown}");
        }
        press_word(&mut a, "Bold");
        settle(&mut core, &mut [&mut a]);
        assert_eq!(
            buffer_text(&core, "README.md"),
            README.replace("words", "**words**")
        );
    }
}

#[test]
fn a_state_pages_menu_never_edits_a_replacement() {
    let (_dir, mut core, mut a) = opened(README, (120, 45));
    let mut b = StateClient::attach(&mut core, (120, 45));
    settle(&mut core, &mut [&mut a, &mut b]);
    page_mouse(&mut a, "words", MouseKind::Right, Default::default());
    b.typed("Replaced ");
    settle(&mut core, &mut [&mut a, &mut b]);
    press_word(&mut a, "Bold");
    settle(&mut core, &mut [&mut a, &mut b]);
    assert_eq!(
        buffer_text(&core, "README.md"),
        README.replacen("# ", "# Replaced ", 1)
    );
    assert!(a.grid.text().contains("page changed"), "{}", a.grid.text());
}

#[test]
fn a_state_pages_table_conversion_waits_for_its_own_answer() {
    let table = "| Alpha | Beta |\n|---|---|\n| one | two |\n";
    let (_dir, mut core, mut a) = opened(table, (150, 44));
    let mut b = StateClient::attach(&mut core, (150, 44));
    settle(&mut core, &mut [&mut a, &mut b]);
    for key in [Key::Esc, Key::Enter] {
        page_mouse(&mut a, "two", MouseKind::Right, Default::default());
        press_word(&mut a, "Cell Colour");
        press_word(&mut a, "Green");
        settle(&mut core, &mut [&mut a, &mut b]);
        assert!(a.grid.text().contains("Write as HTML"), "{}", a.grid.text());
        assert!(!b.grid.text().contains("Write as HTML"));
        assert_eq!(buffer_text(&core, "README.md"), table);
        a.key(key, false);
        settle(&mut core, &mut [&mut a, &mut b]);
    }
    let text = buffer_text(&core, "README.md");
    assert!(
        text.contains("<td style=\"background:#ccffcc\">two</td>"),
        "{text}"
    );
    a.key(Key::Char('z'), true);
    settle(&mut core, &mut [&mut a]);
    assert_eq!(buffer_text(&core, "README.md"), table);
}

#[test]
fn a_state_page_does_not_offer_an_unseen_rows_menu() {
    let (_dir, mut core, mut a) = opened(README, (120, 45));
    let mut b = StateClient::attach(&mut core, (120, 45));
    settle(&mut core, &mut [&mut a, &mut b]);
    a.hold_picture = true;
    b.typed("Replaced ");
    settle(&mut core, &mut [&mut a, &mut b]);
    page_mouse(&mut a, "words", MouseKind::Right, Default::default());
    assert!(!a.grid.text().contains("Insert Table"), "{}", a.grid.text());
}

#[test]
fn the_page_menu_cuts_copies_and_pastes_the_same_words() {
    let source = "alpha beta gamma\n";
    let (_dir, mut core, mut a) = opened(source, (120, 44));
    press_word(&mut a, "beta");
    // Take the trailing space too so the paste target has one unambiguous boundary.
    for _ in 0..5 {
        a.input(Input::Key {
            key: Key::Right,
            mods: Mods {
                shift: true,
                ..Default::default()
            },
            repeat: false,
        });
    }
    for (i, pick) in ["Send Selection to Agent", "Copy", "Cut"]
        .iter()
        .enumerate()
    {
        page_mouse(&mut a, "eta", MouseKind::Right, Default::default());
        press_word(&mut a, pick);
        settle(&mut core, &mut [&mut a]);
        if i == 0 {
            assert!(
                a.grid.text().contains("Claude Code isn't connected"),
                "{}",
                a.grid.text()
            );
        } else {
            assert_eq!(a.copied.last().map(String::as_str), Some("beta "));
        }
    }
    assert_eq!(buffer_text(&core, "README.md"), "alpha gamma\n");
    page_mouse(&mut a, "gamma", MouseKind::Right, Default::default());
    press_word(&mut a, "Paste");
    settle(&mut core, &mut [&mut a]);
    assert_eq!(buffer_text(&core, "README.md"), source);
}

#[test]
fn a_page_link_opens_from_the_documents_folder_in_only_the_asking_window() {
    let source = "Read [these notes](notes.md#L3) or see the file notes.md:3.\n";
    for (word, menu) in [("these", true), ("these", false), ("notes.md", false)] {
        let (dir, mut core, mut a) = opened(source, (120, 44));
        let notes = dir.path().join("notes.md");
        std::fs::write(&notes, "# Notes\n\nMore here.\n").unwrap();
        let mut b = StateClient::attach(&mut core, (120, 44));
        settle(&mut core, &mut [&mut a, &mut b]);
        if menu {
            page_mouse(&mut a, word, MouseKind::Right, Default::default());
            press_word(&mut a, "Copy Path");
            settle(&mut core, &mut [&mut a, &mut b]);
            let copied = a.copied.last().expect("the file's name");
            assert_eq!(
                dunce::canonicalize(copied).unwrap(),
                dunce::canonicalize(&notes).unwrap()
            );
            assert!(b.copied.is_empty());
            page_mouse(&mut a, word, MouseKind::Right, Default::default());
            press_word(&mut a, "Open File");
        } else {
            page_mouse(
                &mut a,
                word,
                MouseKind::Left,
                Mods {
                    ctrl: true,
                    ..Default::default()
                },
            );
        }
        settle(&mut core, &mut [&mut a, &mut b]);
        assert!(a.grid.text().contains("More here"), "{}", a.grid.text());
        assert_eq!(caret(&a), (2, 0));
        assert!(b.grid.text().contains("these notes"), "{}", b.grid.text());
    }
}

#[test]
fn a_state_page_link_may_open_a_regular_file_outside_the_workspace_but_never_a_custom_scheme() {
    let outside = tempfile::tempdir().unwrap();
    let path = outside.path().join("manual.txt");
    std::fs::write(&path, "Other project guide\n").unwrap();
    let text = format!(
        "[application](custom://one) or [manual]({})\n",
        path.display()
    );
    let (_dir, mut core, mut a) = opened(&text, (120, 44));
    let ctrl = Mods {
        ctrl: true,
        ..Default::default()
    };
    page_mouse(&mut a, "application", MouseKind::Left, ctrl);
    settle(&mut core, &mut [&mut a]);
    assert!(
        a.grid.text().contains("only opens http and https"),
        "{}",
        a.grid.text()
    );
    page_mouse(&mut a, "manual", MouseKind::Left, ctrl);
    settle(&mut core, &mut [&mut a]);
    assert!(
        a.grid.text().contains("Other project guide"),
        "{}",
        a.grid.text()
    );
}

#[test]
fn a_page_link_is_resolved_against_the_pressed_revision_on_the_host() {
    let source = "See [these notes](notes.txt)\n";
    let (dir, mut core, mut a) = opened(source, (120, 44));
    std::fs::write(dir.path().join("notes.txt"), "Unseen target\n").unwrap();
    let id = a.state.window.active().unwrap();
    let revision = a.state.replica.doc(id).unwrap().head.revision;
    core.app_mut().state_edit(id, 0, 0, " ").unwrap();
    assert!(
        core.app_mut()
            .state_page_link(id, revision, 7, false)
            .unwrap_err()
            .contains("changed")
    );
    settle(&mut core, &mut [&mut a]);
    assert!(!a.grid.text().contains("Unseen target"));
}

#[test]
fn the_web_address_on_a_state_pages_menu_is_the_link_behind_the_words() {
    let source = "Read [the notes](https://example.org/notes) first.\n";
    let (_dir, mut core, mut a) = opened(source, (130, 44));
    page_mouse(&mut a, "notes", MouseKind::Right, Default::default());
    let row = |word: &str| {
        (0..a.grid.height())
            .find(|&y| a.grid.row_text(y).contains(word))
            .unwrap()
    };
    assert!(row("Open Link") < row("Copy Link") && row("Copy Link") < row("Show Source"));
    press_word(&mut a, "Copy Link");
    settle(&mut core, &mut [&mut a]);
    assert_eq!(
        a.copied.last().map(String::as_str),
        Some("https://example.org/notes")
    );
}

#[test]
fn a_state_page_checkbox_is_one_undoable_edit_of_the_displayed_task() {
    let source = "Start\n\n- [ ] first\n- [ ] next\n\nEnd\n";
    let (_dir, mut core, mut a) = opened(source, (120, 44));
    let mut b = StateClient::attach(&mut core, (120, 44));
    settle(&mut core, &mut [&mut a, &mut b]);
    page_mouse(&mut a, "☐ next", MouseKind::Left, Default::default());
    assert!(a.grid.text().contains("☑ next"), "{}", a.grid.text());
    assert_eq!(buffer_text(&core, "README.md"), source);
    settle(&mut core, &mut [&mut a, &mut b]);
    assert!(b.grid.text().contains("☑ next"), "{}", b.grid.text());
    assert_eq!(
        buffer_text(&core, "README.md"),
        source.replace("[ ] next", "[x] next")
    );
    a.key(Key::Char('z'), true);
    settle(&mut core, &mut [&mut a, &mut b]);
    assert_eq!(buffer_text(&core, "README.md"), source);
    a.hold_picture = true;
    b.typed("- [ ] added\n");
    settle(&mut core, &mut [&mut a, &mut b]);
    page_mouse(&mut a, "☐ first", MouseKind::Left, Default::default());
    settle(&mut core, &mut [&mut a, &mut b]);
    assert_eq!(
        buffer_text(&core, "README.md"),
        format!("- [ ] added\n{source}")
    );
}

#[test]
fn a_state_sheet_and_its_source_share_the_text_and_one_undo_history() {
    for (name, sep) in [("runs.csv", ","), ("runs.tsv", "\t")] {
        let source = format!("model{sep}loss\nalpha{sep}1\n");
        let (_dir, mut core) = core_with(&[(name, &source)]);
        let mut a = StateClient::attach(&mut core, (150, 44));
        settle(&mut core, &mut [&mut a]);
        let area = a.state.window.layout().panes[0];
        let mut frame = FrameClient::attach(&mut core, (150, 44));
        frame.settle(&mut core);
        assert_eq!(page_of(&a.grid, area), page_of(frame.mirror.grid(), area));
        assert!(a.grid.text().contains("Show Source"), "{}", a.grid.text());
        page_mouse(&mut a, "alpha", MouseKind::Right, Default::default());
        assert!(!a.grid.text().contains("Bold"));
        press_word(&mut a, "Insert Row Below");
        settle(&mut core, &mut [&mut a]);
        assert_eq!(buffer_text(&core, name), format!("{source}{sep}\n"));
        press_word(&mut a, "Show Source");
        settle(&mut core, &mut [&mut a]);
        assert!(a.grid.text().contains("Show Page"), "{}", a.grid.text());
        a.key(Key::Char('z'), true);
        settle(&mut core, &mut [&mut a]);
        assert_eq!(buffer_text(&core, name), source);
        press_word(&mut a, "Show Page");
        settle(&mut core, &mut [&mut a]);
        assert_eq!(page_of(&a.grid, area), page_of(frame.mirror.grid(), area));
    }
}

#[test]
fn add_comment_on_a_state_sheet_quotes_the_selected_cell() {
    for (name, sep) in [("runs.csv", ","), ("runs.tsv", "\t")] {
        let source = format!("model{sep}loss\nalpha{sep}0.25\n");
        let (_dir, mut core) = core_with(&[(name, &source)]);
        let mut a = StateClient::attach(&mut core, (150, 44));
        settle(&mut core, &mut [&mut a]);
        for kind in [MouseKind::Left, MouseKind::Up] {
            page_mouse(&mut a, "alpha", kind, Default::default());
        }
        for _ in 0..5 {
            a.input(Input::Key {
                key: Key::Right,
                mods: Mods {
                    shift: true,
                    ..Default::default()
                },
                repeat: false,
            });
        }
        command(&mut a, cellix_input::Command::AddComment);
        settle(&mut core, &mut [&mut a]);
        a.typed("Odd value");
        a.key(Key::Enter, false);
        settle(&mut core, &mut [&mut a]);
        let threads = core.app_mut().threads_for_test();
        assert_eq!(threads.len(), 1, "{}", a.grid.text());
        assert_eq!(threads[0].quote, "alpha");
        assert_eq!(threads[0].file, name);
        assert_eq!(threads[0].line, 2);
        assert_eq!(buffer_text(&core, name), source);
    }
}

#[test]
fn a_decimal_in_a_page_table_does_not_offer_to_open_a_file() {
    for (name, source) in [
        ("runs.csv", "model,accuracy\nAlpha,92.0\n"),
        ("runs.tsv", "model\taccuracy\nAlpha\t92.0\n"),
        (
            "README.md",
            "| model | accuracy |\n|---|---|\n| Alpha | 92.0 |\n",
        ),
    ] {
        let (_dir, mut core) = core_with(&[(name, source)]);
        let mut a = StateClient::attach(&mut core, (150, 44));
        settle(&mut core, &mut [&mut a]);
        page_mouse(&mut a, "92.0", MouseKind::Right, Default::default());
        let shown = a.grid.text();
        assert!(shown.contains("Insert Row Below"), "{shown}");
        assert!(
            !shown.contains("Open File") && !shown.contains("Copy Path"),
            "{shown}"
        );
    }
}

pub(super) fn select_for_bar(a: &mut StateClient, word: &str) {
    for kind in [MouseKind::Left, MouseKind::Up] {
        page_mouse(a, word, kind, Default::default());
    }
    for _ in word.chars() {
        a.input(Input::Key {
            key: Key::Right,
            mods: Mods {
                shift: true,
                ..Default::default()
            },
            repeat: false,
        });
    }
}

#[test]
fn the_state_selection_bar_comments_on_source_pages_and_sheets() {
    for (name, source) in [
        (
            "main.rs",
            "fn alpha() {}
",
        ),
        (
            "words.md",
            "# Test

About alpha here.
",
        ),
        (
            "runs.csv",
            "model,loss
alpha,0.25
",
        ),
        (
            "runs.tsv",
            "model	loss
alpha	0.25
",
        ),
    ] {
        let (_dir, mut core) = core_with(&[(name, source)]);
        let mut a = StateClient::attach(&mut core, (130, 42));
        let mut b = StateClient::attach(&mut core, (130, 42));
        settle(&mut core, &mut [&mut a, &mut b]);
        select_for_bar(&mut a, "alpha");
        let text = a.grid.text();
        assert!(
            text.contains("Comment (Alt+C)") && text.contains("Ask (Alt+A)"),
            "{name} {text}"
        );
        assert!(!b.grid.text().contains("Comment (Alt+C)"));
        press_word(&mut a, "Comment (Alt+C)");
        settle(&mut core, &mut [&mut a, &mut b]);
        assert!(!a.grid.text().contains("Comment (Alt+C)"));
        a.typed("Odd value");
        assert!(!b.grid.text().contains("Odd value"));
        a.key(Key::Enter, false);
        settle(&mut core, &mut [&mut a, &mut b]);
        let threads = core.app_mut().threads_for_test();
        assert_eq!(threads.len(), 1, "{name} {}", a.grid.text());
        assert_eq!(threads[0].quote, "alpha");
        assert_eq!(threads[0].file, name);
        assert_eq!(buffer_text(&core, name), source);
    }
}

#[test]
fn the_state_selection_bar_refuses_an_unseen_selection_or_revision() {
    for edit in [false, true] {
        let (_dir, mut core, mut a) = opened("About alpha here.", (130, 42));
        let mut b = StateClient::attach(&mut core, (130, 42));
        settle(&mut core, &mut [&mut a, &mut b]);
        select_for_bar(&mut a, "alpha");
        let (x, y) = (0..a.grid.height())
            .find_map(|y| {
                let row = a.grid.row_text(y);
                row.find("Comment (Alt+C)")
                    .map(|i| (row[..i].chars().count(), y))
            })
            .unwrap();
        a.hold_picture = true;
        if edit {
            // Even the same quote at the same offsets in a new revision is stale.
            b.key(Key::End, false);
            b.typed("!");
            settle(&mut core, &mut [&mut a, &mut b]);
            assert_eq!(buffer_text(&core, "README.md"), "About alpha here.!");
        } else {
            a.input(Input::Key {
                key: Key::Right,
                mods: Mods {
                    shift: true,
                    ..Default::default()
                },
                repeat: false,
            });
        }
        a.input(Input::Mouse {
            kind: MouseKind::Left,
            x: x as f32 + 0.5,
            y: y as f32 + 0.5,
            steps: 1,
            mods: Default::default(),
        });
        let text = a.grid.text();
        assert!(
            text.contains("selection changed") && !text.contains("Enter sends"),
            "{text}"
        );
        assert!(core.app_mut().threads_for_test().is_empty());
    }
}

#[test]
fn the_state_selection_bar_quotes_the_exact_ends_of_a_pixel_drag() {
    use cellix_components::document::Documents;
    let text = "| Score | Count |\n|---|---|\n| 123456789 | 456 |\n";
    let (_dir, mut core) = core_with(&[("README.md", text)]);
    let mut a = StateClient::attach(&mut core, (150, 44));
    a.measure = std::rc::Rc::new(cellix_render::FontMeasure::new(19, 56));
    settle(&mut core, &mut [&mut a]);
    let area = a.state.window.layout().panes[0];
    // Find two points on this row where using just the column would
    // change the quote. The editor measures the type on this machine.
    let mut page = crate::held_page::HeldPages
        .open("README.md", a.measure.clone())
        .unwrap();
    page.set(text, 0, 0);
    let at = text.find("123456789").unwrap() as u64;
    let (y, ends) = (area.y..area.bottom())
        .find_map(|y| {
            let ends: Vec<_> = (area.x..area.right())
                .filter_map(|x| {
                    let x = f32::from(x);
                    let before = page.place_at(area, (x, y));
                    let after = page.place_at(area, (x + 0.95, y));
                    (before < after && (at + 1..at + 9).contains(&after))
                        .then_some((x + 0.95, after))
                })
                .collect();
            (ends.len() >= 3).then_some((y, ends))
        })
        .expect("a row of measured numbers");
    let (left, from) = ends[0];
    let (right, to) = *ends.last().unwrap();
    for (kind, x) in [
        (MouseKind::Move, left.floor()),
        (MouseKind::Left, left),
        (MouseKind::Drag, right),
        (MouseKind::Up, right),
    ] {
        a.input(Input::Mouse {
            kind,
            x,
            y: f32::from(y) + 0.5,
            steps: 1,
            mods: Mods::default(),
        });
    }
    let quote = &text[from as usize..to as usize];
    assert_eq!(
        a.state.window.selected_text(&a.state.replica).as_deref(),
        Some(quote)
    );
    press_word(&mut a, "Comment (Alt+C)");
    a.typed("Which digits?");
    a.key(Key::Enter, false);
    settle(&mut core, &mut [&mut a]);
    assert_eq!(core.app_mut().threads_for_test()[0].quote, quote);
}

#[test]
fn the_state_selection_bar_fills_the_whole_comment_button_in_light_cells() {
    let (_dir, _core, mut a) = opened("About alpha here.", (130, 42));
    let light = crate::theme::Theme::named(Some("light"));
    a.state.window.theme = light;
    select_for_bar(&mut a, "alpha");
    let label = "Comment (Alt+C)";
    let (x, y) = (0..a.grid.height())
        .find_map(|y| {
            let row = a.grid.row_text(y);
            row.find(label)
                .map(|i| (row[..i].chars().count() as u16, y))
        })
        .expect("Comment over the selected words");
    let fill = light.popup_ground(true);
    assert_ne!(fill, light.text.bg);
    for column in x - 1..=x + label.len() as u16 {
        assert_eq!(a.grid.cell(column, y).style.bg, fill, "column {column}");
    }
}

/// Whether the page's word at `text` has the spell check's mark under it.
fn marked(a: &StateClient, text: &str) -> bool {
    drawn(a, text).is_some_and(|(x, y)| a.grid.cell(x, y).style.underline)
}

fn drawn(a: &StateClient, text: &str) -> Option<(u16, u16)> {
    (0..a.grid.height()).find_map(|y| {
        let row = a.grid.row_text(y);
        row.find(text).map(|i| (row[..i].chars().count() as u16, y))
    })
}

const MISSPELT: &str = "This sentence has a mispelled word in it.\n\nIt is mispelled twice.\n";

/// Opens a page whose words have been checked for real.
fn checked() -> (tempfile::TempDir, Core, StateClient) {
    let (dir, mut core, mut a) = opened(MISSPELT, (120, 45));
    assert!(!marked(&a, "mispelled"));
    core.app_mut().check_spelling();
    settle_until(&mut core, &mut [&mut a], |c| marked(c[0], "mispelled"));
    (dir, core, a)
}

#[test]
fn a_state_page_marks_a_misspelled_word_and_its_menu_fixes_it() {
    let (_dir, mut core, mut a) = checked();
    assert!(!marked(&a, "sentence"));
    page_mouse(&mut a, "pelled", MouseKind::Right, Default::default());
    let menu = a.grid.text();
    assert!(menu.contains("Add to Dictionary"), "{menu}");
    press_word(&mut a, "misspelled");
    settle(&mut core, &mut [&mut a]);
    let fixed = MISSPELT.replacen("mispelled", "misspelled", 1);
    assert_eq!(buffer_text(&core, "README.md"), fixed);
    // The caret is after the word, as on frames.
    assert_eq!(caret(&a), (0, "This sentence has a misspelled".len()));
    // The other is marked again once the page has been checked as it is now.
    settle_until(&mut core, &mut [&mut a], |c| marked(c[0], "mispelled"));
    assert!(!marked(&a, "misspelled"));
}

#[test]
fn a_word_added_to_the_dictionary_loses_its_marks_in_every_state_window() {
    let (_dir, mut core, mut a) = checked();
    let mut b = StateClient::attach(&mut core, (120, 45));
    settle_until(&mut core, &mut [&mut a, &mut b], |c| {
        marked(c[1], "mispelled")
    });
    page_mouse(&mut a, "pelled", MouseKind::Right, Default::default());
    press_word(&mut a, "Add to Dictionary");
    settle(&mut core, &mut [&mut a, &mut b]);
    assert!(drawn(&a, "mispelled").is_some() && drawn(&b, "mispelled").is_some());
    assert!(!marked(&a, "mispelled"));
    assert!(!marked(&b, "mispelled"));
    assert_eq!(buffer_text(&core, "README.md"), MISSPELT);
}

/// What the spell check found is of a text that's gone once anyone types, so its marks go at
/// once, before the server answers, and never stand under other words.
#[test]
fn a_letter_typed_on_a_state_page_takes_the_spell_checks_marks_until_its_checked_again() {
    let (_dir, mut core, mut a) = checked();
    page_mouse(&mut a, "This", MouseKind::Left, Default::default());
    a.typed("x");
    a.draw();
    assert!(drawn(&a, "mispelled").is_some());
    assert!(!marked(&a, "mispelled"));
    settle_until(&mut core, &mut [&mut a], |c| marked(c[0], "mispelled"));
}

#[test]
fn spell_check_is_turned_off_from_a_state_windows_palette_and_says_so() {
    let (_dir, mut core, mut a) = checked();
    a.key(Key::Char('p'), true);
    a.typed(">toggle spell");
    a.key(Key::Enter, false);
    settle(&mut core, &mut [&mut a]);
    assert!(
        a.grid.text().contains("Spell check is off"),
        "{}",
        a.grid.text()
    );
    assert!(drawn(&a, "mispelled").is_some());
    assert!(!marked(&a, "mispelled"));
}

/// A paper's Cite lists the keys of the project's bibliography, read on the workspace's
/// machine, and puts the one picked in where the caret is.
#[test]
fn cite_on_a_state_page_lists_the_bibliography_and_puts_the_key_in() {
    let bib = "@book{knuth84, author={Donald E. Knuth}, title={The TeXbook}, year={1984}}\n\
               @article{lamport94, author={Leslie Lamport}, title={LaTeX}, year={1994}}\n";
    let (_dir, mut core) = core_with(&[("main.tex", "See\n"), ("references/refs.bib", bib)]);
    let mut a = StateClient::attach(&mut core, (150, 45));
    settle(&mut core, &mut [&mut a]);
    a.key(Key::End, false);
    press_on(&mut a, Bar::Latex, "Cite");
    settle(&mut core, &mut [&mut a]);
    let shown = a.grid.text();
    for words in ["knuth84", "lamport94", "The TeXbook"] {
        assert!(shown.contains(words), "{words}\n{shown}");
    }
    a.typed("lamp");
    a.key(Key::Enter, false);
    settle(&mut core, &mut [&mut a]);
    assert_eq!(buffer_text(&core, "main.tex"), "See\\cite{lamport94}\n");
}

#[test]
fn cite_says_when_the_project_has_no_bibliography() {
    let (_dir, mut core) = core_with(&[("main.tex", "See\n")]);
    let mut a = StateClient::attach(&mut core, (150, 45));
    settle(&mut core, &mut [&mut a]);
    press_on(&mut a, Bar::Latex, "Cite");
    settle(&mut core, &mut [&mut a]);
    assert!(
        a.grid.text().contains("No .bib file in this project yet"),
        "{}",
        a.grid.text()
    );
    // The list it opened is gone, so a letter goes to the page.
    a.typed("x");
    settle(&mut core, &mut [&mut a]);
    assert_eq!(buffer_text(&core, "main.tex"), "xSee\n");
}

/// Track Changes keeps the page in front. What's typed, pasted and taken out there is written
/// in as suggestions, as on frames, and another window gets the same text.
#[test]
fn a_state_page_writes_its_changes_in_as_suggestions() {
    use cellix_input::Command;
    let (_dir, mut core, mut a) = opened("# Title\n\none two three\n", (120, 40));
    let mut b = StateClient::attach(&mut core, (120, 40));
    settle(&mut core, &mut [&mut a, &mut b]);
    let now = |core: &Core| buffer_text(core, "README.md");
    press_word(&mut a, "two");
    command(&mut a, Command::ToggleTracking);
    settle(&mut core, &mut [&mut a, &mut b]);
    assert!(a.state.window.page_top().is_some(), "still its page");
    command(
        &mut a,
        Command::Move(cellix_input::Direction::LineEnd, false),
    );
    a.typed("!");
    assert!(
        a.state.window.page_top().is_some() && drawn(&a, "three!").is_some(),
        "before the server answers: {}",
        a.grid.text()
    );
    a.typed("?");
    settle(&mut core, &mut [&mut a, &mut b]);
    assert_eq!(now(&core), "# Title\n\none two three{++!?++}\n");
    // A letter a suggestion added simply goes; one of the page's own is crossed out.
    a.key(Key::Backspace, false);
    a.key(Key::Backspace, false);
    settle(&mut core, &mut [&mut a, &mut b]);
    assert_eq!(now(&core), "# Title\n\none two three\n");
    a.key(Key::Backspace, false);
    settle(&mut core, &mut [&mut a, &mut b]);
    assert_eq!(now(&core), "# Title\n\none two thre{--e--}\n");
    command(&mut a, Command::Undo);
    settle(&mut core, &mut [&mut a, &mut b]);
    assert_eq!(now(&core), "# Title\n\none two three\n");
    press_word(&mut a, "two");
    command(&mut a, Command::DeleteWordLeft);
    settle(&mut core, &mut [&mut a, &mut b]);
    assert!(now(&core).contains("{--"), "{}", now(&core));
    assert!(
        now(&core)
            .replace("{--", "")
            .replace("--}", "")
            .contains("one two three")
    );
    // Neither window goes to the source for it.
    assert!(b.state.window.page_top().is_some());
    command(&mut a, Command::RejectAllChanges);
    settle(&mut core, &mut [&mut a, &mut b]);
    assert_eq!(now(&core), "# Title\n\none two three\n");
}

/// Typing at the top of a page just opened goes after the mark it hides, as on frames.
#[test]
fn typing_on_a_state_page_starts_after_a_hidden_mark() {
    let (_dir, mut core, mut a) = opened("# Title\n", (120, 40));
    a.typed("My ");
    settle(&mut core, &mut [&mut a]);
    assert_eq!(buffer_text(&core, "README.md"), "# My Title\n");
    // The word is one step to undo, as typing is anywhere.
    command(&mut a, cellix_input::Command::Undo);
    command(&mut a, cellix_input::Command::Undo);
    settle(&mut core, &mut [&mut a]);
    assert_eq!(buffer_text(&core, "README.md"), "# Title\n");
}

/// Tab goes to a formula's next empty place, as on frames, and doesn't indent in it.
#[test]
fn tab_on_a_state_page_walks_a_formulas_empty_places() {
    let (_dir, mut core, mut a) = opened("x $\\frac{}{}$\n", (120, 40));
    a.key(Key::End, false);
    for _ in 0..3 {
        a.key(Key::Left, false);
        a.draw();
    }
    a.typed("a");
    a.draw();
    a.key(Key::Tab, false);
    a.typed("b");
    settle(&mut core, &mut [&mut a]);
    assert_eq!(buffer_text(&core, "README.md"), "x $\\frac{a}{b}$\n");
}

/// A numbered item deleted on a page leaves the rest counting on, and one undo brings it back
/// with its number and theirs.
#[test]
fn a_numbered_item_deleted_on_a_state_page_renumbers_the_rest() {
    use cellix_input::Command;
    let (_dir, mut core, mut a) = opened("1. one\n2. two\n3. three\n", (120, 40));
    press_word(&mut a, "two");
    command(&mut a, Command::DeleteLine);
    settle(&mut core, &mut [&mut a]);
    assert_eq!(buffer_text(&core, "README.md"), "1. one\n2. three\n");
    a.draw();
    assert!(a.grid.text().contains("2. three"));
    command(&mut a, Command::Undo);
    settle(&mut core, &mut [&mut a]);
    assert_eq!(
        buffer_text(&core, "README.md"),
        "1. one\n2. two\n3. three\n"
    );
}

/// An icon says what it's called under the pointer in a state window, as on frames: a view, a
/// page's tool, a button of the Find bar and an item at the foot; a file's tab says its key.
#[test]
fn a_state_windows_icons_say_their_names_under_the_pointer() {
    for pixels in [false, true] {
        let (_dir, mut core) = core_with(&[("README.md", "# One\n\nwords here\n")]);
        let mut a = match pixels {
            true => StateClient::attach_with_cell(
                &mut core,
                (150, 40),
                cellix_wire::MINOR,
                Some((10, 20)),
            ),
            false => StateClient::attach(&mut core, (150, 40)),
        };
        settle(&mut core, &mut [&mut a]);
        command(&mut a, cellix_input::Command::FindInFile);
        settle(&mut core, &mut [&mut a]);
        a.draw();
        let quiet = a.grid.text();
        let mut said = String::new();
        for y in (0u16..13).chain([39]) {
            for x in 0..150u16 {
                a.input(Input::Mouse {
                    kind: MouseKind::Move,
                    x: f32::from(x) + 0.5,
                    y: f32::from(y) + 0.5,
                    steps: 1,
                    mods: Mods::default(),
                });
                a.draw();
                said.push_str(&a.grid.text());
                for paint in &a.grid.paint {
                    if let cellix_render::Paint::Text { text, .. } = paint {
                        said.push_str(text);
                        said.push('\n');
                    }
                }
            }
        }
        let mut names = vec![
            "Source Control",
            "To-dos",
            "Ctrl+1",
            "Bold",
            "Next Match (Enter)",
        ];
        if a.state.window.foot_spots().settings.is_some() {
            names.push("Settings");
        }
        for name in names {
            assert!(!quiet.contains(name), "{name} without a pointer");
            assert!(said.contains(name), "{name}, pixels {pixels}");
        }
    }
}

/// Settings' Font size opens its list under its control, as on frames, the size in use picked,
/// and a pick is the machine's from then on.
#[test]
fn a_state_windows_settings_offer_the_font_sizes() {
    let (_dir, mut core) = core_with(&[("a.rs", "fn main() {}\n")]);
    let mut a =
        StateClient::attach_with_cell(&mut core, (150, 40), cellix_wire::MINOR, Some((16, 36)));
    a.measure = std::rc::Rc::new(cellix_render::FontMeasure::new(16, 36));
    settle(&mut core, &mut [&mut a]);
    command(&mut a, cellix_input::Command::OpenSettings);
    settle(&mut core, &mut [&mut a]);
    a.draw();
    press_word(&mut a, "14 pt");
    settle(&mut core, &mut [&mut a]);
    a.draw();
    let text = a.grid.text();
    assert!(text.contains("Font size in points"), "{text}");
    assert!(text.contains("15 pt"), "{text}");
    a.typed("18");
    a.key(Key::Enter, false);
    settle(&mut core, &mut [&mut a]);
    a.draw();
    let text = a.grid.text();
    assert!(!text.contains("Font size in points"), "{text}");
    assert!(text.contains("18 pt"), "{text}");
}

/// Home goes to the indent first and then the line's start, Cmd+Left to the start at once, and
/// Ctrl+E to the line's end, as on frames.
#[test]
fn home_stops_at_the_indent_in_a_state_window() {
    let (_dir, mut core) = core_with(&[("a.rs", "    let x = 1;\n")]);
    let mut a = StateClient::attach(&mut core, (120, 30));
    settle(&mut core, &mut [&mut a]);
    a.press_tab("a.rs");
    settle(&mut core, &mut [&mut a]);
    let column = |a: &StateClient| a.state.window.panes[0].view().caret.1;
    a.key(Key::Char('e'), true);
    assert_eq!(column(&a), 14);
    a.key(Key::Home, false);
    assert_eq!(column(&a), 4);
    a.key(Key::Home, false);
    assert_eq!(column(&a), 0);
    a.key(Key::Home, false);
    assert_eq!(column(&a), 4);
    a.input(Input::Key {
        key: Key::Left,
        mods: Mods {
            cmd: true,
            ..Mods::default()
        },
        repeat: false,
    });
    assert_eq!(column(&a), 0);
}

/// Page Down takes the caret with it and with Shift selects, and Down keeps its column past a
/// shorter line, as on frames.
#[test]
fn page_keys_move_the_caret_and_down_keeps_its_column_in_a_state_window() {
    let mut text = String::from("a long first line\nab\nanother long line\n");
    (0..200).for_each(|n| text.push_str(&format!("row number {n}\n")));
    let (_dir, mut core) = core_with(&[("a.txt", &text)]);
    let mut a = StateClient::attach(&mut core, (120, 30));
    settle(&mut core, &mut [&mut a]);
    a.press_tab("a.txt");
    settle(&mut core, &mut [&mut a]);
    let caret = |a: &StateClient| a.state.window.panes[0].view().caret;
    a.key(Key::End, false);
    a.key(Key::Down, false);
    assert_eq!(caret(&a), (1, 2));
    a.key(Key::Down, false);
    assert_eq!(caret(&a), (2, 17));
    a.key(Key::Home, false);
    a.key(Key::Down, false);
    a.key(Key::Up, false);
    assert_eq!(
        caret(&a),
        (2, 0),
        "a column of its own is forgotten elsewhere"
    );

    let page = a.state.window.panes[0].rows() - 1;
    a.key(Key::PageDown, false);
    settle(&mut core, &mut [&mut a]);
    assert_eq!(caret(&a), (2 + page, 0));
    let shown = format!("row number {}", page - 1);
    assert!(a.grid.text().contains(&shown), "{}", a.grid.text());
    a.input(Input::Key {
        key: Key::PageUp,
        mods: Mods {
            shift: true,
            ..Mods::default()
        },
        repeat: false,
    });
    settle(&mut core, &mut [&mut a]);
    let chosen = a.state.window.panes[0].selection();
    assert_eq!(chosen, Some(((2, 0), (2 + page, 0))));
}

/// With Settings' Reading width off a page runs across its pane, as on frames, and with it on
/// it stands in the middle.
#[test]
fn a_state_page_runs_across_its_pane_with_the_reading_width_off() {
    let text = "word ".repeat(200);
    let (_dir, mut core, mut a) = opened(&text, (170, 30));
    let ends = |a: &StateClient| {
        let area = a.state.window.layout().panes[0];
        let rows = page_of(&a.grid, area);
        let row = rows
            .iter()
            .find(|row| row.contains("word"))
            .expect("its text");
        let start = row.chars().take_while(|c| *c == ' ').count() as u16;
        (start, area.w - row.chars().count() as u16)
    };
    let (left, right) = ends(&a);
    assert!(left > 8 && right > 8, "in the middle: {left} {right}");
    core.app_mut().settings.reading_width = Some(false);
    core.stale_all();
    settle(&mut core, &mut [&mut a]);
    let (left, right) = ends(&a);
    assert!(left <= 4 && right < 12, "across the pane: {left} {right}");
}

/// Resting on commented words with the Comments pane shut shows their comment, and a press on
/// its card opens the pane on it, as on frames.
#[test]
fn a_state_page_shows_a_comments_card_where_the_pointer_rests_on_its_words() {
    let (dir, _) = core_with(&[(
        "note.md",
        "# Plan\n\nThe cache goes first, then the queue.\n\nNothing else.\n",
    )]);
    std::fs::create_dir_all(dir.path().join(".cellix")).unwrap();
    std::fs::write(
        dir.path().join(".cellix/threads.json"),
        r#"[{"id": 1, "file": "note.md", "line": 3, "quote": "goes first, then the queue.",
            "text": "Why first? **Measure** it.", "kind": "Clarity", "resolved": false,
            "replies": [{"author": "You", "text": "Or say why."},
                        {"author": "Claude", "text": "Agree (Clarity): the order needs a reason."}]}]"#,
    )
    .unwrap();
    for cell in [None, Some((10, 28))] {
        let mut app = crate::App::new(dir.path().into(), (140, 40));
        app.open(&dir.path().join("note.md")).unwrap();
        let mut core = Core::new(app, None);
        let mut a = StateClient::attach_with_cell(&mut core, (140, 40), cellix_wire::MINOR, cell);
        settle_until(&mut core, &mut [&mut a], |c| {
            c[0].state
                .replica
                .comments
                .as_ref()
                .is_some_and(|c| !c.threads.is_empty())
                && c[0].grid.text().contains("Nothing else.")
        });
        let row = |a: &StateClient, words: &str| {
            let rows: Vec<String> = a.grid.text().lines().map(Into::into).collect();
            rows.iter().position(|l| l.contains(words)).unwrap() as f32
        };
        let y = row(&a, "first");
        let left = a.state.window.layout().panes[0].x;
        let shown = |a: &StateClient| a.grid.text().contains("Open in Comments");
        let rest = |a: &mut StateClient, kind, x: f32, y: f32| {
            a.input(Input::Mouse {
                kind,
                x,
                y,
                steps: 1,
                mods: Mods::default(),
            });
            a.draw();
        };
        // Past the words on their own row there's none.
        rest(&mut a, MouseKind::Move, 120.5, y + 0.5);
        assert!(!shown(&a), "{}", a.grid.text());
        let x = (u32::from(left)..120)
            .map(|x| x as f32 + 0.5)
            .find(|&x| {
                rest(&mut a, MouseKind::Move, x, y + 0.5);
                shown(&a)
            })
            .expect("the words under the pointer");
        rest(&mut a, MouseKind::Move, x + 2.0, y + 0.5);
        let text = a.grid.text();
        for words in ["You · Clarity · #1", "Measure it.", "1 more reply"] {
            assert!(text.contains(words), "{words}: {text}");
        }
        assert!(!text.contains("**"), "{text}");
        assert!(a.state.window.layout().side.is_none());

        // On the card it stays; a press opens the pane, with the words selected.
        rest(&mut a, MouseKind::Move, x + 2.0, y + 2.5);
        assert!(shown(&a), "{}", a.grid.text());
        rest(&mut a, MouseKind::Left, x + 2.0, y + 2.5);
        settle(&mut core, &mut [&mut a]);
        assert!(a.state.window.layout().side.is_some() && !a.state.window.side.focused);
        assert!(a.grid.text().contains("Or say why."), "{}", a.grid.text());
        assert!(!shown(&a), "{}", a.grid.text());
        let view = a.state.window.panes[a.state.window.focus].view();
        assert_eq!((view.anchor, view.caret), (Some((2, 10)), (2, 37)));
    }
}

/// A page tints the words its open comments are about, and a press on them lights that
/// comment in an open side pane, bringing the Comments forward from what else it showed. A
/// press elsewhere puts the light out, and a pane that's shut stays shut, as on frames.
#[test]
fn a_state_page_tints_commented_words_and_a_press_on_them_lights_their_card() {
    let (dir, _) = core_with(&[(
        "note.md",
        "# Plan\n\nThe cache goes first, then the queue.\n\nNothing else.\n",
    )]);
    std::fs::create_dir_all(dir.path().join(".cellix")).unwrap();
    std::fs::write(
        dir.path().join(".cellix/threads.json"),
        r#"[{"id": 1, "file": "note.md", "line": 3, "quote": "goes first, then the queue.",
             "text": "Why first?", "resolved": false},
            {"id": 2, "file": "note.md", "line": 3, "quote": "queue",
             "text": "Which queue?", "resolved": false},
            {"id": 3, "file": "note.md", "line": 5, "quote": "Nothing",
             "text": "Settled.", "resolved": true}]"#,
    )
    .unwrap();
    let mut app = crate::App::new(dir.path().into(), (160, 40));
    app.open(&dir.path().join("note.md")).unwrap();
    let mut core = Core::new(app, None);
    let mut a = StateClient::attach(&mut core, (160, 40));
    settle_until(&mut core, &mut [&mut a], |c| {
        let shown = c[0].state.replica.comments.as_ref();
        shown.is_some_and(|c| c.threads.len() == 3) && c[0].grid.text().contains("Nothing else")
    });
    let place = |a: &StateClient, words: &str| {
        let text = a.grid.text();
        let found =
            (text.lines().enumerate()).find_map(|(y, row)| Some((row.find(words)?, y, row)));
        let (at, y, row) = found.unwrap_or_else(|| panic!("no {words:?} in {text}"));
        (row[..at].chars().count() as u16, y as u16)
    };
    let tint = a.state.window.theme.tint;
    let ground = |a: &StateClient, words: &str| {
        let (x, y) = place(a, words);
        a.grid.cell(x, y).style.bg
    };
    assert_eq!(ground(&a, "goes first"), tint);
    assert_ne!(ground(&a, "The cache"), tint, "words before the quote");
    assert_ne!(ground(&a, "Nothing else"), tint, "a resolved comment's");

    let press = |core: &mut Core, a: &mut StateClient, words: &str| {
        let (x, y) = place(a, words);
        for kind in [MouseKind::Left, MouseKind::Up] {
            let (x, y) = (f32::from(x) + 2.5, f32::from(y) + 0.5);
            let mods = Mods::default();
            a.input(Input::Mouse {
                kind,
                x,
                y,
                steps: 1,
                mods,
            });
        }
        settle(core, &mut [a]);
        a.draw();
    };
    // Shut, the pane stays so.
    press(&mut core, &mut a, "goes first");
    assert!(a.state.window.layout().side.is_none());
    assert_eq!(a.state.window.lit_comment(), Some(1));

    let ports = cellix_input::Command::ShowPorts;
    let window = &mut a.state.window;
    let out = window.command(&mut a.state.replica, ports, &*a.measure);
    a.out(out.unwrap());
    settle(&mut core, &mut [&mut a]);
    assert!(a.state.window.layout().side.is_some());
    assert!(!a.grid.text().contains("Which queue?"), "{}", a.grid.text());
    // The shortest, where one comment's words are inside another's.
    press(&mut core, &mut a, "queue.");
    assert_eq!(a.state.window.lit_comment(), Some(2));
    assert!(a.grid.text().contains("Which queue?"), "{}", a.grid.text());
    assert!(!a.state.window.side.focused, "the keys stay in the file");
    press(&mut core, &mut a, "Nothing else");
    assert_eq!(a.state.window.lit_comment(), None);
}

/// A picture pasted on a page is kept beside the document and goes in as a picture, pasted
/// with the keys or from the toolbar; on a page's source its path in the pasted folder is
/// typed, as on frames.
#[test]
fn a_picture_pasted_on_a_state_page_is_kept_beside_it_and_shown() {
    let (dir, mut core) = core_with(&[("README.md", README)]);
    let mut a = StateClient::attach(&mut core, (120, 40));
    settle(&mut core, &mut [&mut a]);
    let mut bytes = Vec::new();
    let png = image::ImageFormat::Png;
    image::RgbImage::new(4, 3)
        .write_to(&mut std::io::Cursor::new(&mut bytes), png)
        .unwrap();
    let picture = || cellix_wire::Picture {
        mime: "image/png".into(),
        bytes: bytes.clone(),
    };
    let images = || {
        let names = std::fs::read_dir(dir.path().join("images")).unwrap();
        names.count()
    };
    press_word(&mut a, "Last");
    let client = &mut a.state;
    let paste = cellix_wire::Paste::Picture(picture());
    let out = (client.window).paste_data(&mut client.replica, paste, &*a.measure);
    a.out(out);
    settle(&mut core, &mut [&mut a]);
    let text = buffer_text(&core, "README.md");
    assert!(text.contains("\n![](images/pasted-"), "{text}");
    assert!(!text.contains(".cellix"), "{text}");
    assert_eq!(images(), 1);
    assert!(!dir.path().join("images/.gitignore").exists(), "git has it");

    press(&mut a, "Image");
    press_word(&mut a, "Paste from Clipboard");
    let number = a.picture_reads.pop().expect("the clipboard asked for");
    let client = &mut a.state;
    let out = (client.window).comment_clipboard(&client.replica, number, Some(picture()));
    a.out(out);
    settle(&mut core, &mut [&mut a]);
    let text = buffer_text(&core, "README.md");
    assert_eq!(text.matches("![](images/pasted-").count(), 2, "{text}");
    assert_eq!(images(), 2);

    press(&mut a, "Export");
    assert!(text_of(&a.grid).contains("Open in Browser"));
}
