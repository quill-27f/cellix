//! Word wrap changes the pane's rows. File positions still name the source.
use super::state_harness::*;
use super::state_tests::code_cells;
use cellix_components::settings_page::Control;
use cellix_wire::{Input, Mods};

pub(super) fn toggle(client: &mut StateClient) {
    client.input(Input::Key {
        key: Key::Char('z'),
        mods: Mods {
            alt: true,
            ..Default::default()
        },
        repeat: false,
    });
}

fn wraps(client: &StateClient) -> bool {
    client.state.replica.shell.tabs[0]
        .facts
        .as_ref()
        .unwrap()
        .wrap
}

#[test]
fn word_wrap_changes_an_open_file_at_each_panes_width_and_old_windows_stay_as_before() {
    let line = "// Always release the lock before waiting for a worker to drain the queue.";
    let (_dir, mut core) = core_with(&[("src.rs", line)]);
    let mut settings = StateClient::attach(&mut core, (140, 60));
    let mut small = StateClient::attach(&mut core, (48, 20));
    let mut old = StateClient::attach_at(&mut core, (48, 20), cellix_wire::state::WRAP_SINCE - 1);
    settle(&mut core, &mut [&mut settings, &mut small, &mut old]);
    assert!(!small.grid.text().contains("queue"));
    settings.key(Key::Char(','), true);
    settle(&mut core, &mut [&mut settings]);
    super::state_settings_tests::press(&mut settings, Control::WordWrap);
    settle(&mut core, &mut [&mut settings, &mut small, &mut old]);
    settings.key(Key::Esc, false);
    settle(&mut core, &mut [&mut settings, &mut small, &mut old]);
    assert!(wraps(&small) && wraps(&settings));
    assert!(
        settings.grid.text().contains(line),
        "{}",
        settings.grid.text()
    );
    assert!(small.grid.text().contains("queue"), "{}", small.grid.text());
    assert!(!wraps(&old) && !old.grid.text().contains("queue"));
    toggle(&mut small);
    settle(&mut core, &mut [&mut settings, &mut small]);
    assert!(!wraps(&small));
    assert!(!small.grid.text().contains("queue"));
    assert_eq!(buffer_text(&core, "src.rs"), line);
}

#[test]
fn a_wrapped_code_row_keeps_its_press_selection_find_and_problem_on_the_source() {
    let line = "let pending = the_queue.iter().filter(|item| item.ready()).map(process_item);";
    let (_dir, mut core) = core_with(&[("src.rs", line)]);
    let mut a = StateClient::attach(&mut core, (52, 20));
    settle(&mut core, &mut [&mut a]);
    toggle(&mut a);
    let col = line.find("process_item").unwrap();
    let file = core.app().workspace.root().join("src.rs");
    core.app_mut().put_diagnostics(
        file,
        vec![cellix_lang::lsp::Diagnostic {
            line: 0,
            column: col as _,
            severity: 1,
            message: "missing function".into(),
        }],
    );
    settle(&mut core, &mut [&mut a]);
    let (x, y) = code_cells(&a.grid, "process_item");
    let first = code_cells(&a.grid, "let pending").1;
    assert!(y > first);
    assert!((x..x + 12).all(|c| a.grid.cell(c, y).style.underline));
    assert!(!a.grid.cell(x - 1, y).style.underline);
    press_word(&mut a, "process_item");
    assert_eq!(a.state.window.panes[0].view().caret, (0, col));
    for _ in 0..7 {
        a.input(Input::Key {
            key: Key::Right,
            mods: Mods {
                shift: true,
                ..Default::default()
            },
            repeat: false,
        });
    }
    a.key(Key::Char('c'), true);
    assert_eq!(a.copied.last().unwrap(), "process");
    assert_ne!(a.grid.cell(x, y).style.bg, a.grid.cell(x + 7, y).style.bg);
    press_word(&mut a, "let pending");
    a.key(Key::Char('f'), true);
    a.typed("process_item");
    settle(&mut core, &mut [&mut a]);
    assert_eq!(
        a.state.window.panes[0].selection(),
        Some(((0, col), (0, col + 12)))
    );
    let (x, y) = code_cells(&a.grid, "let pending");
    assert!(
        (y + 1..a.grid.height()).any(|row| (x..a.grid.width()).any(|c| {
            let cell = a.grid.cell(c, row);
            cell.symbol == "p"
                && cell.style.bg == a.state.window.theme.current_match()
                && cell.style.underline
        })),
        "{}",
        a.grid.text()
    );
    // Find stays at its original place. The file, including the gutter and
    // press targets, makes room for it while the match is under its columns.
    let (_, bar) = code_cells(&a.grid, "1 of 1");
    assert_eq!(bar, first + 1);
    assert!(y > bar);
    let at = (x..a.grid.width())
        .find(|&c| a.grid.cell(c, y + 1).style.bg == a.state.window.theme.current_match())
        .unwrap();
    for kind in [MouseKind::Left, MouseKind::Up] {
        a.input(Input::Mouse {
            kind,
            x: f32::from(at) + 0.5,
            y: f32::from(y + 1) + 0.5,
            mods: Mods::default(),
            steps: 1,
        });
    }
    assert_eq!(a.state.window.panes[0].view().caret, (0, col));
    assert_eq!(a.grid.cursor, Some((at, y + 1)));
    a.key(Key::Esc, false);
    assert_eq!(code_cells(&a.grid, "let pending").1, first);
    assert_eq!(a.grid.cursor, Some((at, first + 1)));
}

#[test]
fn word_wrap_scrolls_past_a_line_taller_than_the_pane_and_find_brings_it_back() {
    let text = format!(
        "// earlyword {}lastword\nfn after() {{}}\n",
        "many words ".repeat(130)
    );
    let (_dir, mut core) = core_with(&[("src.rs", &text)]);
    let mut a = StateClient::attach(&mut core, (48, 14));
    settle(&mut core, &mut [&mut a]);
    toggle(&mut a);
    settle(&mut core, &mut [&mut a]);
    assert!(a.grid.text().contains("earlyword"));
    assert!(!a.grid.text().contains("fn after"));
    // The caret goes to the last row in view, and the next page brings more.
    a.key(Key::PageDown, false);
    a.key(Key::PageDown, false);
    assert!(a.state.window.panes[0].view().top_column > 0);
    for _ in 0..5 {
        a.key(Key::PageDown, false);
        settle(&mut core, &mut [&mut a]);
    }
    assert!(
        a.grid.text().contains("lastword") && a.grid.text().contains("fn after"),
        "{}",
        a.grid.text()
    );
    press_word(&mut a, "lastword");
    assert_eq!(
        a.state.window.panes[0].view().caret,
        (0, text.find("lastword").unwrap())
    );
    a.key(Key::Char('f'), true);
    a.typed("earlyword");
    settle(&mut core, &mut [&mut a]);
    assert_eq!(a.state.window.panes[0].selection(), Some(((0, 3), (0, 12))));
    assert_eq!(a.state.window.panes[0].view().top_column, 0);
}

#[test]
fn a_markdown_source_line_wraps_even_with_code_wrap_off() {
    let line = "# Source title\n\nThis paragraph keeps its original source positions and wraps to show the final word.";
    let (_dir, mut core) = core_with(&[("notes.md", line)]);
    let mut a = StateClient::attach(&mut core, (48, 20));
    settle(&mut core, &mut [&mut a]);
    assert!(wraps(&a));
    press_word(&mut a, "final");
    assert_eq!(
        a.state.window.panes[0].view().caret,
        (2, line.lines().last().unwrap().find("final").unwrap())
    );
}

/// The frame App test reads Editor.selections. Here the window owns that caret.
#[test]
fn state_alt_z_wraps_long_lines_and_the_caret_moves_by_row() {
    let long = format!("let s = \"{}\";", "alpha beta gamma delta ".repeat(10));
    let text = format!("{long}\nnext();\n");
    let (_dir, mut core) = core_with(&[("code.rs", &text)]);
    let mut a = StateClient::attach(&mut core, (100, 30));
    settle(&mut core, &mut [&mut a]);
    let (x, y) = code_cells(&a.grid, "let s");
    assert_eq!(code_cells(&a.grid, "next();").1, y + 1);
    toggle(&mut a);
    settle(&mut core, &mut [&mut a]);
    assert_eq!(code_cells(&a.grid, "let s"), (x, y));
    let second = a.grid.row_text(y + 1);
    assert!(second.contains("alpha"));
    assert!(!second.chars().take(x as usize).any(|c| c.is_ascii_digit()));
    let next = code_cells(&a.grid, "next();").1;
    assert!(next > y + 2);
    assert!((a.grid.width() - 2..a.grid.width()).all(|c| a.grid.cell(c, y).symbol == " "));
    let caret = |client: &StateClient| client.state.window.panes[0].view().caret;
    a.key(Key::Down, false);
    assert_eq!(caret(&a).0, 0);
    assert_eq!(a.grid.cursor, Some((x, y + 1)));
    a.key(Key::End, false);
    assert_eq!(caret(&a).0, 0);
    assert_eq!(a.grid.cursor.unwrap().1, y + 1);
    a.key(Key::End, false);
    assert_eq!(caret(&a), (0, long.len()));
    assert_eq!(a.grid.cursor.unwrap().1, next - 1);
    a.key(Key::Down, false);
    assert_eq!(caret(&a).0, 1);
    assert_eq!(a.grid.cursor.unwrap().1, next);
    for kind in [MouseKind::Left, MouseKind::Up] {
        a.input(Input::Mouse {
            kind,
            x: f32::from(x + 3) + 0.5,
            y: f32::from(y + 1) + 0.5,
            mods: Mods::default(),
            steps: 1,
        });
    }
    assert_eq!(caret(&a).0, 0);
    assert_eq!(a.grid.cursor, Some((x + 3, y + 1)));
    a.key(Key::End, true);
    toggle(&mut a);
    settle(&mut core, &mut [&mut a]);
    assert_eq!(code_cells(&a.grid, "next();").1, y + 1);
    assert_eq!(buffer_text(&core, "code.rs"), text);
}

#[test]
fn find_only_makes_room_under_its_columns_and_scrolls_before_lowering_the_file() {
    let source = format!("firstline\nneedle here\n{}", "more\n".repeat(13));
    let text = format!("{source}another\nlastneedle here\n{}", "after\n".repeat(30));
    let (_dir, mut core) = core_with(&[("src.rs", &text)]);
    let mut narrow = StateClient::attach(&mut core, (52, 16));
    let mut wide = StateClient::attach(&mut core, (160, 30));
    settle(&mut core, &mut [&mut narrow, &mut wide]);
    let first = code_cells(&narrow.grid, "firstline").1;
    let wide_first = code_cells(&wide.grid, "firstline").1;
    for client in [&mut narrow, &mut wide] {
        client.key(Key::Char('f'), true);
        client.typed("needle");
    }
    settle(&mut core, &mut [&mut narrow, &mut wide]);
    assert_eq!(code_cells(&wide.grid, "firstline").1, wide_first);
    assert_eq!(code_cells(&wide.grid, "needle here").1, wide_first + 1);
    assert_eq!(code_cells(&narrow.grid, "firstline").1, first + 3);
    assert_eq!(code_cells(&narrow.grid, "needle here").1, first + 4);
    let wheel = |client: &mut StateClient, steps| {
        client.input(Input::Mouse {
            kind: MouseKind::ScrollDown,
            x: 10.0,
            y: 8.0,
            mods: Mods::default(),
            steps,
        })
    };
    // The first three rows take away the space left above the file.
    wheel(&mut narrow, 1);
    assert_eq!(narrow.state.window.panes[0].area().y, first);
    assert_eq!(narrow.state.window.panes[0].view().top, 0);
    wheel(&mut narrow, 1);
    assert_eq!(narrow.state.window.panes[0].view().top, 3);
    assert_eq!(narrow.state.window.panes[0].area().y, first);
    // Line 15 is one row before the next match. Find can scroll
    // two preceding rows back into view without leaving a blank margin.
    narrow.key(Key::Esc, false);
    wheel(&mut narrow, 4);
    assert_eq!(narrow.state.window.panes[0].view().top, 15);
    press_word(&mut narrow, "another");
    narrow.key(Key::Char('f'), true);
    narrow.typed("lastneedle");
    settle(&mut core, &mut [&mut narrow]);
    assert_eq!(narrow.state.window.panes[0].area().y, first);
    assert_eq!(narrow.state.window.panes[0].view().top, 13);
    assert_eq!(code_cells(&narrow.grid, "lastneedle here").1, first + 3);
}

#[test]
fn find_lets_the_wheel_and_thumb_pass_the_match_until_f3() {
    // A file of definitions uses the page wheel's one-row trackpad events
    // and opens as code, so Alt+Z can exercise both layouts.
    for wrap in [false, true] {
        let text = (0..40)
            .map(|i| match i {
                1 | 6 => format!("needle on row {i}\n"),
                20 => format!("\\def {}\n", "long ".repeat(20)),
                _ => format!("\\def row {i}\n"),
            })
            .collect::<String>();
        let (_dir, mut core) = core_with(&[("defs.tex", &text)]);
        // On a machine without texlab its offer would cover the rows read here.
        core.app_mut().no_offer_for_test("LaTeX");
        let mut a = StateClient::attach(&mut core, (52, 16));
        settle(&mut core, &mut [&mut a]);
        if wrap {
            toggle(&mut a);
            settle(&mut core, &mut [&mut a]);
        }
        assert_eq!(wraps(&a), wrap);
        let first = code_cells(&a.grid, "row 0").1;
        a.key(Key::Char('f'), true);
        a.typed("needle");
        settle(&mut core, &mut [&mut a]);
        assert_eq!(code_cells(&a.grid, "row 0").1, first + 3);
        let now = std::time::Instant::now();
        let wheel = |client: &mut StateClient, kind| {
            let input = Input::Mouse {
                kind,
                x: 10.0,
                y: 8.0,
                steps: 1,
                mods: Mods::default(),
            };
            let out = client.state.window.input_at(
                &mut client.state.replica,
                &input,
                &cellix_render::CellMeasure,
                now,
            );
            client.out(out);
            client.take();
        };
        for left in (0..3).rev() {
            wheel(&mut a, MouseKind::ScrollDown);
            assert_eq!(code_cells(&a.grid, "row 3").1, first + 3 + left);
        }
        a.key(Key::F(3), false);
        assert_eq!(a.state.window.panes[0].view().caret.0, 6);
        for top in 1..=8 {
            wheel(&mut a, MouseKind::ScrollDown);
            assert_eq!(a.state.window.panes[0].view().top, top);
        }
        for top in (0..8).rev() {
            wheel(&mut a, MouseKind::ScrollUp);
            assert_eq!(a.state.window.panes[0].view().top, top);
        }
        assert_eq!(a.state.window.panes[0].area().y, first);
        a.key(Key::F(3), false);
        assert_eq!(a.state.window.panes[0].area().y, first + 3);
        for _ in 0..8 {
            wheel(&mut a, MouseKind::ScrollDown);
        }
        a.key(Key::F(3), false);
        assert_eq!(a.state.window.panes[0].view().top, 3);
        assert_eq!(code_cells(&a.grid, "needle on row 6").1, first + 3);
        let pane = &a.state.window.panes[0];
        let track = pane.track().unwrap();
        let lines = a.state.replica.doc(pane.doc.unwrap()).unwrap().head.lines;
        let total = pane.visual_total(lines);
        assert_eq!(total > lines, wrap);
        let height = u32::from(track.h);
        let pointer = |client: &mut StateClient, kind, y| {
            client.input(Input::Mouse {
                kind,
                x: f32::from(track.x) + 0.5,
                y: f32::from(y) + 0.5,
                steps: 1,
                mods: Mods::default(),
            })
        };
        // Choose a match exactly one row below the top the thumb will
        // ask for. The drag must land there even though Find covers it.
        let row = height / 2;
        let target = row * total / height - height / 2;
        a.key(Key::Esc, false);
        a.key(Key::Char('f'), true);
        a.typed(&format!("row {}", target + 1));
        settle(&mut core, &mut [&mut a]);
        assert_eq!(a.state.window.panes[0].view().caret.0, target + 1);
        pointer(&mut a, MouseKind::Left, track.y);
        pointer(&mut a, MouseKind::Drag, track.y + row as u16);
        assert_eq!(a.state.window.panes[0].view().top, target);
        pointer(&mut a, MouseKind::Drag, track.bottom() - 1);
        assert!(a.state.window.panes[0].view().top > target + 1);
        pointer(&mut a, MouseKind::Up, track.bottom() - 1);
    }
}
