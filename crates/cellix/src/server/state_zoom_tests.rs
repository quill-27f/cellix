//! A file zoomed in a state window (#522): its code and its page, by keys, the wheel and the
//! bar's menu; and the sizes and numbers that are the machine's.
use super::state_harness::*;
use super::*;
use cellix_render::{FontMeasure, Paint};
use std::rc::Rc;

const CODE: &str = "fn first() {\n\tlet near = 1;\n}\nfn second() {}\nfn third() {}\n";

/// A window on rows of Cellix's own, tall enough for larger words.
fn window(core: &mut Core) -> StateClient {
    let mut client =
        StateClient::attach_with_cell(core, (120, 30), cellix_wire::MINOR, Some((10, 28)));
    client.measure = Rc::new(FontMeasure::new(10, 28).with_type_row(20));
    settle(core, &mut [&mut client]);
    client
}

/// Where `words` are painted, in cells, and at what size.
fn painted(client: &StateClient, words: &str) -> Option<(f32, f32, u8)> {
    let unit = cellix_render::UNIT as f32;
    client.grid.paint.iter().find_map(|p| match p {
        Paint::Text {
            x,
            y,
            text,
            font,
            align_right,
            ..
        } => {
            let before = &text[..text.find(words)?];
            let mut along = client.measure.width(before, *font);
            if *align_right {
                along -= client.measure.width(text, *font);
            }
            Some((*x as f32 / unit + along, *y as f32 / unit, font.size))
        }
        _ => None,
    })
}

fn at(client: &StateClient, words: &str) -> (f32, f32, u8) {
    painted(client, words).unwrap_or_else(|| panic!("no {words}:\n{}", text_of(&client.grid)))
}

fn mouse(client: &mut StateClient, kind: MouseKind, (x, y): (f32, f32), ctrl: bool) {
    client.input(Input::Mouse {
        kind,
        steps: 1,
        x,
        y: y + 0.5,
        mods: Mods {
            ctrl,
            ..Mods::default()
        },
    });
}

fn by_name(core: &mut Core, client: &mut StateClient, title: &str) {
    client.input(Input::Key {
        key: Key::Char('p'),
        mods: Mods {
            ctrl: true,
            shift: true,
            ..Mods::default()
        },
        repeat: false,
    });
    client.typed(title);
    client.draw();
    client.key(Key::Enter, false);
    settle(core, &mut [client]);
}

#[test]
fn a_state_windows_code_zooms_and_a_press_lands_on_its_letter() {
    let (_dir, mut core) = core_with(&[("a.rs", CODE)]);
    let mut a = window(&mut core);
    assert!(painted(&a, "second").is_none(), "its own cells");
    for (key, size) in [('=', 110u16), ('-', 100), ('-', 90), ('-', 80)] {
        a.key(Key::Char(key), true);
        a.draw();
        if size == 100 {
            assert!(painted(&a, "second").is_none(), "its own size again");
            continue;
        }
        let expected = crate::zoom::code_size(size, &*a.measure);
        let (x, y, drawn) = at(&a, "second");
        assert_eq!(drawn, expected, "{size}");
        at(&a, &format!("Zoom {size}%"));
        // A letter in the middle of the word: what's typed stands before it.
        let scale = crate::zoom::code_scale(size, &*a.measure);
        // A press elsewhere first, or two on one spot would choose the word.
        mouse(&mut a, MouseKind::Left, (x, y + 1.0), false);
        mouse(&mut a, MouseKind::Up, (x, y + 1.0), false);
        mouse(&mut a, MouseKind::Left, (x + scale * 3.2, y), false);
        mouse(&mut a, MouseKind::Up, (x + scale * 3.2, y), false);
        a.draw();
        let (caret, row) = a.grid.cursor.expect("the caret");
        assert_eq!(row, y as u16);
        assert!(
            (f32::from(caret) - (x + scale * 3.0)).abs() <= 1.0,
            "{size}"
        );
        a.typed("X");
        settle(&mut core, &mut [&mut a]);
        assert!(
            buffer_text(&core, "a.rs").contains("fn secXond()"),
            "{size}: {}",
            buffer_text(&core, "a.rs")
        );
        a.key(Key::Backspace, false);
        settle(&mut core, &mut [&mut a]);
    }
    assert_eq!(buffer_text(&core, "a.rs"), CODE);
    // Past what the rows hold it says so, and stays.
    for _ in 0..6 {
        a.key(Key::Char('='), true);
    }
    a.draw();
    at(&a, "is as large as these rows hold");
}

#[test]
fn a_state_windows_page_zooms_with_the_wheel_and_from_the_bar() {
    let (_dir, mut core) = core_with(&[("a.md", "# Title\n\nWords in a page.\n")]);
    let mut a = window(&mut core);
    let (x, y, own) = at(&a, "Words");
    mouse(&mut a, MouseKind::ScrollUp, (x, y), true);
    a.draw();
    let (_, _, larger) = at(&a, "Words");
    assert!(larger > own, "{own} to {larger}");
    let bar = at(&a, "Zoom 110%");
    mouse(&mut a, MouseKind::Left, (bar.0 + 1.0, bar.1), false);
    a.draw();
    for row in ["Reset to 100%", "50%", "200%", "needs taller rows"] {
        at(&a, row);
    }
    let pick = at(&a, "80%");
    mouse(&mut a, MouseKind::Move, (pick.0, pick.1), false);
    mouse(&mut a, MouseKind::Left, (pick.0, pick.1), false);
    a.draw();
    at(&a, "Zoom 80%");
    assert!(at(&a, "Words").2 < own);
    by_name(&mut core, &mut a, "View: Reset Zoom");
    assert_eq!(at(&a, "Words").2, own);
    assert!(painted(&a, "Zoom ").is_none());
}

/// Reject and Accept stand by the suggestion at the caret or under the pointer, and settle that
/// one in every window.
#[test]
fn a_state_windows_page_settles_a_suggestion_by_its_chips() {
    let text = "# Notes\n\nKeep {++added++} and {--gone--} end.\n";
    let (_dir, mut core) = core_with(&[("a.md", text)]);
    let mut a = window(&mut core);
    let mut b = window(&mut core);
    settle(&mut core, &mut [&mut a, &mut b]);
    assert!(painted(&a, "Accept").is_none());
    let (x, y, _) = at(&a, "added");
    mouse(&mut a, MouseKind::Move, (x + 2.0, y), false);
    a.draw();
    assert!(
        painted(&b, "Accept").is_none(),
        "the pointer is in the other"
    );
    let (x, y, _) = at(&a, "Accept");
    mouse(&mut a, MouseKind::Move, (x + 1.0, y), false);
    a.draw();
    let (x, y, _) = at(&a, "Accept");
    mouse(&mut a, MouseKind::Left, (x + 1.0, y), false);
    mouse(&mut a, MouseKind::Up, (x + 1.0, y), false);
    settle(&mut core, &mut [&mut a, &mut b]);
    let now = |core: &mut Core| core.app_mut().active_text().unwrap();
    assert_eq!(
        now(&mut core),
        "# Notes\n\nKeep added and {--gone--} end.\n"
    );
    let said = a.state.window.said.clone();
    assert_eq!(said.as_deref(), Some("Accepted. 1 suggestion left"));
    let (x, y, _) = at(&a, "gone");
    mouse(&mut a, MouseKind::Left, (x + 1.0, y), false);
    mouse(&mut a, MouseKind::Up, (x + 1.0, y), false);
    mouse(&mut a, MouseKind::Move, (1.0, 1.0), false);
    a.draw();
    let (x, y, _) = at(&a, "Reject");
    mouse(&mut a, MouseKind::Left, (x + 1.0, y), false);
    mouse(&mut a, MouseKind::Up, (x + 1.0, y), false);
    settle(&mut core, &mut [&mut a, &mut b]);
    assert_eq!(now(&mut core), "# Notes\n\nKeep added and gone end.\n");
    assert!(painted(&b, "Accept").is_none() && painted(&a, "Accept").is_none());
}

#[test]
fn a_state_window_sets_the_interfaces_size_and_shows_a_pages_numbers() {
    let (_dir, mut core) = core_with(&[("a.md", "# Title\n\nWords in a page.\n")]);
    let mut a = window(&mut core);
    by_name(&mut core, &mut a, "View: Larger Interface");
    let sizes: Vec<_> = (a.said.iter())
        .filter_map(|m| match m {
            ServerMsg::Display(change) => change.interface_size,
            _ => None,
        })
        .collect();
    assert!(sizes.last().is_some_and(|size| *size > 100), "{sizes:?}");
    at(&a, "Interface size");
    let (before, ..) = at(&a, "Words");
    by_name(&mut core, &mut a, "View: Toggle Line Numbers on Pages");
    assert!(a.state.replica.shell.page_numbers);
    assert!(at(&a, "Words").0 > before, "room for its numbers");
    by_name(&mut core, &mut a, "View: Toggle Line Numbers on Pages");
    assert_eq!(at(&a, "Words").0, before);
}

/// The link at the caret opens; elsewhere in a page, the page itself as a web page; and in a file
/// that's neither, it says what to do.
#[test]
fn a_state_window_opens_the_link_at_its_caret_in_the_browser() {
    let out = tempfile::tempdir().unwrap();
    let log = out.path().join("opened.txt");
    let script = format!("printf '%s\\n' \"$1\" >> '{}'", log.display());
    let settings = serde_json::json!({"browser": ["sh", "-c", script, "browser"]}).to_string();
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    std::fs::create_dir(root.join(".cellix")).unwrap();
    for (name, text) in [
        ("b.rs", "fn b() {}\n"),
        (
            "a.md",
            "Title\n\n[site](https://example.com/one) then words\n",
        ),
        (".cellix/settings.json", &settings),
    ] {
        std::fs::write(root.join(name), text).unwrap();
    }
    let mut app = crate::app::App::new(root.clone(), (120, 30));
    for name in ["b.rs", "a.md"] {
        app.open(&root.join(name)).unwrap();
    }
    let mut core = Core::new(app, None);
    let mut a = window(&mut core);
    let opened = || std::fs::read_to_string(&log).unwrap_or_default();
    let title = "Open in Browser";
    by_name(&mut core, &mut a, title);
    settle_until(&mut core, &mut [&mut a], |_| opened().ends_with("a.html\n"));
    let id = a.state.window.file().unwrap();
    let doc = a.state.replica.doc(id).unwrap();
    let place = doc.position_of(10).unwrap();
    a.state.window.panes[0].place(place, false);
    by_name(&mut core, &mut a, title);
    settle_until(&mut core, &mut [&mut a], |_| {
        opened().ends_with("https://example.com/one\n")
    });
    a.key(Key::Tab, true);
    settle_until(&mut core, &mut [&mut a], |c| {
        c[0].label_of_active().as_deref() == Some("b.rs") && text_of(&c[0].grid).contains("fn b()")
    });
    by_name(&mut core, &mut a, title);
    settle_until(&mut core, &mut [&mut a], |c| {
        painted(c[0], "Nothing to open").is_some()
    });
}

/// A document's notes open beside it, in the window that asked, and are the document's own.
#[test]
fn a_state_window_opens_the_notes_of_the_document_in_front() {
    let (dir, mut core) = core_with(&[("a.md", "# Title\n"), ("b.md", "# Other\n")]);
    let mut a = window(&mut core);
    let root = dir.path().canonicalize().unwrap();
    by_name(&mut core, &mut a, "Notes: Document Notes");
    let notes = crate::notes::file(&root, &root.join("a.md"));
    let name = notes.file_name().unwrap().to_str().unwrap().to_string();
    settle_until(&mut core, &mut [&mut a], |c| {
        c[0].label_of_active().as_deref() == Some(name.as_str())
    });
    a.typed("mine");
    a.key(Key::Char('s'), true);
    settle_until(&mut core, &mut [&mut a], |_| {
        std::fs::read_to_string(&notes).is_ok_and(|text| text.contains("mine"))
    });
}

/// A program in the side pane is set at the size of the file in front, as on frames: it has as
/// many columns as fit, and a press lands on the letter drawn there.
#[test]
fn a_state_windows_program_zooms_with_the_file_in_front() {
    let (_dir, mut core) = two_files();
    let script = "printf 'first line\\nFIND this word\\n'; exec cat";
    core.app_mut().start_stand_in("Build", script);
    let mut a = window(&mut core);
    settle_until(&mut core, &mut [&mut a], |c| {
        text_of(&c[0].grid).contains("FIND")
    });
    let id = a.state.replica.shell.programs[0].id;
    let columns = |core: &Core| core.app().state_session(id).unwrap().program_head().columns;
    // A window sizes the programs once it's used one.
    a.press_tab("Build");
    a.typed("x");
    settle(&mut core, &mut [&mut a]);
    let was = columns(&core);
    a.press_tab("notes.txt");
    // 110%, the most the code's rows hold here.
    by_name(&mut core, &mut a, "View: Zoom In");
    settle_until(&mut core, &mut [&mut a], |_| true);
    a.draw();
    // The bar has no room for the size beside the pane, so the program's columns tell it.
    let said = a.state.window.said.clone();
    assert_eq!(
        columns(&core),
        was * 100 / 110,
        "{was} columns before; {said:?}"
    );
    let (x, y, size) = at(&a, "FIND");
    assert!(size > 100, "{size}");
    // From its first letter to its last, at the size they're drawn.
    let wide = 1.1;
    mouse(&mut a, MouseKind::Left, (x + 0.2, y), false);
    mouse(&mut a, MouseKind::Drag, (x + wide * 3.5, y), false);
    mouse(&mut a, MouseKind::Up, (x + wide * 3.5, y), false);
    a.draw();
    assert!(painted(&a, "Comment").is_some(), "{}", text_of(&a.grid));
    a.input(Input::Key {
        key: Key::Char('c'),
        mods: Mods {
            ctrl: true,
            shift: true,
            ..Mods::default()
        },
        repeat: false,
    });
    assert_eq!(a.copied.last().map(String::as_str), Some("FIND"));
    by_name(&mut core, &mut a, "View: Reset Zoom");
    settle(&mut core, &mut [&mut a]);
    assert_eq!(columns(&core), was);
}
