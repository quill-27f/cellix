//! A file in a state window with the built-in Vim keymap, through the real connection.

use super::state_harness::*;
use super::*;
use cellix_wire::state::VIM_SINCE;

fn vim(client: &mut StateClient, on: bool) {
    client.send(&ClientMsg::Command(WireCommand::Keyboard(
        cellix_wire::Keyboard {
            keybindings: Default::default(),
            keymap: on.then(|| "vim".into()),
            vscode_imported: None,
            vscode_found: false,
            mac: false,
        },
    )));
}

#[test]
fn the_vim_setting_follows_its_view_while_the_file_is_open() {
    let (_dir, mut core) = two_files();
    let mut a = StateClient::attach(&mut core, (100, 30));
    let mut b = StateClient::attach(&mut core, (100, 30));
    let mut old = StateClient::attach_at(&mut core, (100, 30), VIM_SINCE - 1);
    settle(&mut core, &mut [&mut a, &mut b, &mut old]);
    assert!(!a.state.replica.shell.vim);
    vim(&mut a, true);
    vim(&mut old, true);
    settle(&mut core, &mut [&mut a, &mut b, &mut old]);
    assert!(a.state.replica.shell.vim);
    assert!(!b.state.replica.shell.vim && !old.state.replica.shell.vim);
    vim(&mut a, false);
    vim(&mut b, true);
    settle(&mut core, &mut [&mut a, &mut b, &mut old]);
    assert!(!a.state.replica.shell.vim && b.state.replica.shell.vim);
    assert!(!old.state.replica.shell.vim);
}

fn opened(text: &str) -> (tempfile::TempDir, Core, StateClient) {
    let (dir, mut core) = core_with(&[("notes.txt", text)]);
    let mut a = StateClient::attach(&mut core, (100, 30));
    vim(&mut a, true);
    settle(&mut core, &mut [&mut a]);
    assert!(text_of(&a.grid).contains("NORMAL"), "{}", text_of(&a.grid));
    (dir, core, a)
}

fn caret(a: &StateClient) -> (u32, usize) {
    let window = &a.state.window;
    window.panes[window.focus].view().caret
}

#[test]
fn vim_and_a_neovim_frame_keep_their_modes_and_each_others_text() {
    if !crate::integrations::on_path("nvim", |name| std::env::var(name).ok()) {
        return;
    }
    let (_dir, mut core, mut a) = opened("one\ntwo\n");
    let mut frame = FrameClient::attach(&mut core, (100, 30));
    // Tests normally force "vim" to use the built-in parser. Ask the frame
    // for Neovim explicitly to exercise a host with both engines running.
    frame
        .conn
        .send(&ClientMsg::Command(WireCommand::Keyboard(
            cellix_wire::Keyboard {
                keybindings: Default::default(),
                keymap: Some("neovim".into()),
                vscode_imported: None,
                vscode_found: false,
                mac: false,
            },
        )))
        .unwrap();
    frame.settle(&mut core);
    frame.typed(&mut core, "A!");
    settle(&mut core, &mut [&mut a]);
    assert!(frame.mirror.grid().text().contains("INSERT"));
    assert!(a.grid.text().contains("NORMAL"));
    assert!(a.grid.text().contains("one!"));
    a.typed("jA?");
    settle(&mut core, &mut [&mut a]);
    assert_eq!(buffer_text(&core, "notes.txt"), "one!\ntwo?\n");
    frame.key(&mut core, Key::Esc, false);
    frame.typed(&mut core, "A+");
    frame.key(&mut core, Key::Esc, false);
    settle(&mut core, &mut [&mut a]);
    assert!(frame.mirror.grid().text().contains("NORMAL"));
    assert!(a.grid.text().contains("INSERT"));
    assert_eq!(buffer_text(&core, "notes.txt"), "one!+\ntwo?\n");
    assert!(a.grid.text().contains("one!+"));
    assert!(frame.mirror.grid().text().contains("two?"));
}

#[test]
fn vim_motions_and_typing_draw_before_the_link_answers() {
    let original = "one two three\nsecond\nthird\n";
    let (_dir, mut core, mut a) = opened(original);
    // No server turn between any of these presses. Even the second operator
    // sees the text of the first, and typing sees the change.
    a.typed("wdwjccHello");
    assert_eq!(buffer_text(&core, "notes.txt"), original);
    let screen = text_of(&a.grid);
    assert!(
        screen.contains("one three") && screen.contains("Hellothird") && screen.contains("INSERT"),
        "{screen}"
    );
    assert_eq!(caret(&a), (1, 5));
    assert_eq!(a.grid.cursor_shape, cellix_render::CursorShape::Bar);
    a.key(Key::Esc, false);
    assert_eq!(caret(&a), (1, 4));
    assert_eq!(a.grid.cursor_shape, cellix_render::CursorShape::Bar);
    assert!(text_of(&a.grid).contains("NORMAL"));
    a.typed("ggvll");
    assert!(text_of(&a.grid).contains("VISUAL"));
    a.typed("y");
    assert_eq!(a.copied.last().unwrap(), "one");
    settle(&mut core, &mut [&mut a]);
    assert_eq!(buffer_text(&core, "notes.txt"), "one three\nHellothird\n");
    assert_eq!(a.state.window.pending(), 0);
}

#[test]
fn vim_changes_and_insert_groups_use_shared_undo_and_redo() {
    let original = "one two\nthree\n";
    let (_dir, mut core, mut a) = opened(original);
    let mut b = StateClient::attach(&mut core, (100, 30));
    vim(&mut b, true);
    settle(&mut core, &mut [&mut a, &mut b]);
    a.typed("cwfour");
    a.key(Key::Esc, false);
    a.typed("u");
    settle(&mut core, &mut [&mut a, &mut b]);
    assert_eq!(buffer_text(&core, "notes.txt"), " two\nthree\n");
    b.typed("u");
    settle(&mut core, &mut [&mut a, &mut b]);
    assert_eq!(buffer_text(&core, "notes.txt"), original);
    a.key(Key::Char('r'), true);
    a.key(Key::Char('r'), true);
    settle(&mut core, &mut [&mut a, &mut b]);
    assert_eq!(buffer_text(&core, "notes.txt"), "four two\nthree\n");
    a.typed("gg3x");
    settle(&mut core, &mut [&mut a, &mut b]);
    assert_eq!(buffer_text(&core, "notes.txt"), "r two\nthree\n");
    a.typed("u");
    settle(&mut core, &mut [&mut a, &mut b]);
    assert_eq!(buffer_text(&core, "notes.txt"), "four two\nthree\n");
}

#[test]
fn vim_windows_have_private_modes_carets_and_registers_across_files() {
    let (_dir, mut core) = two_files();
    let mut a = StateClient::attach(&mut core, (100, 30));
    let mut b = StateClient::attach(&mut core, (100, 30));
    vim(&mut a, true);
    vim(&mut b, true);
    settle(&mut core, &mut [&mut a, &mut b]);
    a.press_tab("notes.txt");
    b.press_tab("notes.txt");
    settle(&mut core, &mut [&mut a, &mut b]);
    a.typed("yyi");
    b.typed("jyy");
    assert_eq!(a.copied.last().unwrap(), "one\n");
    assert_eq!(b.copied.last().unwrap(), "two\n");
    assert_eq!(caret(&a), (1, 0));
    assert_eq!(caret(&b), (2, 0));
    assert!(text_of(&a.grid).contains("INSERT"));
    assert!(text_of(&b.grid).contains("NORMAL"));
    a.press_tab("other.txt");
    settle(&mut core, &mut [&mut a, &mut b]);
    assert!(text_of(&a.grid).contains("INSERT"));
    a.key(Key::Esc, false);
    a.typed("p");
    b.typed("p");
    settle(&mut core, &mut [&mut a, &mut b]);
    assert_eq!(buffer_text(&core, "other.txt"), "alpha\none\n");
    assert_eq!(buffer_text(&core, "notes.txt"), "one\ntwo\nthree\ntwo\n");
}

#[test]
fn vim_an_operator_waits_whole_then_takes_the_following_keys_in_order() {
    let original = "abc\n".repeat(900);
    let (_dir, mut core, mut a) = opened(&original);
    a.typed("600cc");
    assert!(
        text_of(&a.grid).contains("Esc to cancel"),
        "{}",
        text_of(&a.grid)
    );
    assert_eq!(caret(&a), (0, 0));
    assert_eq!(a.state.window.pending(), 0);
    assert!(a.copied.is_empty());
    a.typed("xyz");
    settle(&mut core, &mut [&mut a]);
    assert_eq!(
        buffer_text(&core, "notes.txt"),
        format!("xyz{}", "abc\n".repeat(300))
    );
    assert_eq!(a.copied.last().unwrap(), &"abc\n".repeat(600));
    assert!(text_of(&a.grid).contains("INSERT"));
    assert_eq!(caret(&a), (0, 3));
}

#[test]
fn vim_escape_cancels_the_wait_even_if_the_lines_arrive_later() {
    let original = "abc\n".repeat(900);
    let (_dir, mut core, mut a) = opened(&original);
    a.typed("600dd");
    assert!(text_of(&a.grid).contains("Esc to cancel"));
    a.key(Key::Esc, false);
    a.typed("j");
    settle(&mut core, &mut [&mut a]);
    assert_eq!(buffer_text(&core, "notes.txt"), original);
    assert!(a.copied.is_empty());
    assert_eq!(caret(&a), (1, 0));
    assert!(!text_of(&a.grid).contains("Waiting"));
}

#[test]
fn vim_words_finds_replacements_and_joins_act_on_whole_characters() {
    let (_dir, mut core, mut a) = opened("   café βeta\r\nnext\r\n");
    a.typed("wdiw");
    settle(&mut core, &mut [&mut a]);
    assert_eq!(buffer_text(&core, "notes.txt"), "    βeta\r\nnext\r\n");
    a.typed("fβrBJ");
    settle(&mut core, &mut [&mut a]);
    assert_eq!(buffer_text(&core, "notes.txt"), "    Beta next\r\n");
    a.typed("0dfB");
    settle(&mut core, &mut [&mut a]);
    assert_eq!(buffer_text(&core, "notes.txt"), "eta next\r\n");
    a.typed("o!");
    settle(&mut core, &mut [&mut a]);
    assert_eq!(buffer_text(&core, "notes.txt"), "eta next\r\n!\r\n");
}

#[test]
fn vim_colon_saves_the_predicted_file_and_questions_still_own_their_keys() {
    let (dir, mut core, mut a) = opened("first\nsecond\n");
    a.typed(":2");
    assert!(text_of(&a.grid).contains(":2"));
    a.key(Key::Enter, false);
    assert_eq!(caret(&a), (1, 0));
    a.typed("A!");
    a.key(Key::Esc, false);
    a.typed(":w");
    a.key(Key::Enter, false);
    settle(&mut core, &mut [&mut a]);
    assert_eq!(
        std::fs::read_to_string(dir.path().join("notes.txt")).unwrap(),
        "first\nsecond!\n"
    );
    a.typed("ggx:q");
    a.key(Key::Enter, false);
    settle(&mut core, &mut [&mut a]);
    assert!(
        text_of(&a.grid).contains("Save changes"),
        "{}",
        text_of(&a.grid)
    );
    a.key(Key::Esc, false);
    settle(&mut core, &mut [&mut a]);
    assert_eq!(buffer_text(&core, "notes.txt"), "irst\nsecond!\n");
}

#[test]
fn vim_a_refused_change_never_types_its_replacement_into_another_windows_word() {
    let (_dir, mut core, mut a) = opened("one two\n");
    let mut b = StateClient::attach(&mut core, (100, 30));
    vim(&mut b, true);
    settle(&mut core, &mut [&mut a, &mut b]);
    b.typed("wcwother");
    // Only b hears the result. a still sees "two".
    settle(&mut core, &mut [&mut b]);
    a.typed("wcwmine");
    assert!(text_of(&a.grid).contains("one mine"));
    settle(&mut core, &mut [&mut a, &mut b]);
    assert_eq!(buffer_text(&core, "notes.txt"), "one other\n");
    assert_eq!(caret(&a), (0, 4));
    assert!(text_of(&a.grid).contains("NORMAL"));
    assert!(!a.replies.is_empty());
    assert_eq!(a.state.window.pending(), 0);
    a.typed("cwours");
    settle(&mut core, &mut [&mut a, &mut b]);
    assert_eq!(buffer_text(&core, "notes.txt"), "one ours\n");
}

#[test]
fn vim_an_edit_rebased_past_another_windows_line_keeps_typing_at_its_caret() {
    let (_dir, mut core, mut a) = opened("one two\n");
    let mut b = StateClient::attach(&mut core, (100, 30));
    settle(&mut core, &mut [&mut a, &mut b]);
    b.input(Input::Text("before\n".into()));
    settle(&mut core, &mut [&mut b]);
    a.typed("wcwthree");
    settle(&mut core, &mut [&mut a, &mut b]);
    assert_eq!(buffer_text(&core, "notes.txt"), "before\none three\n");
    assert_eq!(caret(&a), (1, 9));
    assert!(text_of(&a.grid).contains("INSERT"));
    a.typed("!");
    settle(&mut core, &mut [&mut a, &mut b]);
    assert_eq!(buffer_text(&core, "notes.txt"), "before\none three!\n");
}

#[test]
fn vim_a_waiting_operator_does_not_change_a_new_revision() {
    let original = "abc\n".repeat(900);
    let (_dir, mut core, mut a) = opened(&original);
    let id = a.state.window.active().unwrap();
    core.app_mut().state_edit(id, 0, 0, "new\n").unwrap();
    a.typed("600ccxyz");
    settle(&mut core, &mut [&mut a]);
    assert_eq!(buffer_text(&core, "notes.txt"), format!("new\n{original}"));
    assert!(text_of(&a.grid).contains("NORMAL"));
    assert!(text_of(&a.grid).contains("changed"));
    assert!(a.copied.is_empty());
}

#[test]
fn vim_suggestions_find_and_palette_take_keys_before_the_file() {
    let (_dir, mut core, mut a) = opened("counterweight\n");
    a.typed("Gicou");
    settle(&mut core, &mut [&mut a]);
    assert!(
        a.state
            .window
            .suggesting
            .as_ref()
            .is_some_and(|s| !s.items.is_empty())
    );
    a.key(Key::Esc, false);
    assert!(text_of(&a.grid).contains("INSERT"));
    a.key(Key::Esc, false);
    a.typed("/count");
    settle(&mut core, &mut [&mut a]);
    assert!(text_of(&a.grid).contains("1 of 1"), "{}", text_of(&a.grid));
    a.key(Key::Esc, false);
    a.typed("v");
    a.input(Input::Key {
        key: Key::Char('p'),
        mods: Mods {
            cmd: true,
            shift: true,
            ..Default::default()
        },
        repeat: false,
    });
    a.typed("Open Settings");
    assert!(a.state.window.palette.is_open());
    a.key(Key::Esc, false);
    assert!(text_of(&a.grid).contains("VISUAL"));
    settle(&mut core, &mut [&mut a]);
    assert_eq!(buffer_text(&core, "notes.txt"), "counterweight\ncou");
}

#[test]
fn vim_fast_escape_after_waiting_insert_text_runs_after_the_letters() {
    let original = "one\n".repeat(900);
    let (_dir, mut core, mut a) = opened(&original);
    a.typed("600ccabc");
    a.key(Key::Esc, false);
    a.typed("0x");
    settle(&mut core, &mut [&mut a]);
    assert_eq!(
        buffer_text(&core, "notes.txt"),
        format!("bc{}", "one\n".repeat(300))
    );
    assert!(text_of(&a.grid).contains("NORMAL"));
}

#[test]
fn vim_switching_while_open_cancels_the_old_parser_on_each_connection() {
    let (_dir, mut core, mut a) = opened("one two\n");
    let mut b = StateClient::attach(&mut core, (100, 30));
    vim(&mut b, true);
    settle(&mut core, &mut [&mut a, &mut b]);
    a.typed("d");
    b.typed("i");
    for client in [&mut a, &mut b] {
        vim(client, false);
    }
    settle(&mut core, &mut [&mut a, &mut b]);
    a.typed("dd");
    settle(&mut core, &mut [&mut a, &mut b]);
    assert_eq!(buffer_text(&core, "notes.txt"), "ddone two\n");
    for client in [&mut a, &mut b] {
        vim(client, true);
    }
    settle(&mut core, &mut [&mut a, &mut b]);
    for client in [&mut a, &mut b] {
        assert!(text_of(&client.grid).contains("NORMAL"));
        client.typed("d");
    }
    settle(&mut core, &mut [&mut a, &mut b]);
    assert_eq!(buffer_text(&core, "notes.txt"), "ddone two\n");
}

#[test]
fn vim_settings_presses_switch_the_open_file_without_restarting_it() {
    let (_dir, mut core) = two_files();
    let mut a = StateClient::attach(&mut core, (140, 60));
    settle(&mut core, &mut [&mut a]);
    a.press_tab("notes.txt");
    let id = a.state.window.active().unwrap();
    for choice in ["Vim", "Standard"] {
        a.key(Key::Char(','), true);
        settle(&mut core, &mut [&mut a]);
        press_word(&mut a, "Keyboard");
        settle(&mut core, &mut [&mut a]);
        press_word(&mut a, choice);
        settle(&mut core, &mut [&mut a]);
        a.key(Key::Esc, false);
        settle(&mut core, &mut [&mut a]);
        assert_eq!(a.state.window.active(), Some(id));
        assert_eq!(
            text_of(&a.grid).contains("NORMAL"),
            choice == "Vim",
            "{}",
            text_of(&a.grid)
        );
        a.typed("j");
        settle(&mut core, &mut [&mut a]);
    }
    assert_eq!(buffer_text(&core, "notes.txt"), "one\njtwo\nthree\n");
}

#[test]
fn vim_control_and_command_shortcuts_keep_the_mode_behind_find_and_the_palette() {
    let (_dir, mut core, mut a) = opened("one two\n");
    for (keys, mode) in [("", "NORMAL"), ("v", "VISUAL"), ("vi", "INSERT")] {
        a.typed(keys);
        for cmd in [false, true] {
            for (key, shift) in [('f', false), ('p', true)] {
                a.input(Input::Key {
                    key: Key::Char(key),
                    mods: Mods {
                        cmd,
                        ctrl: !cmd,
                        shift,
                        ..Default::default()
                    },
                    repeat: false,
                });
                a.typed("two");
                settle(&mut core, &mut [&mut a]);
                if shift {
                    assert!(a.state.window.palette.is_open());
                } else {
                    assert!(a.state.window.finding.is_some());
                }
                a.key(Key::Esc, false);
                settle(&mut core, &mut [&mut a]);
                assert!(
                    text_of(&a.grid).contains(mode),
                    "{mode} after {key}: {}",
                    text_of(&a.grid)
                );
            }
        }
    }
    assert_eq!(buffer_text(&core, "notes.txt"), "one two\n");
}

#[test]
fn vim_large_counts_and_refused_lines_never_shorten_a_change() {
    let original = format!(
        "{}{}\n",
        "short\n".repeat(300),
        "x".repeat(super::state::BATCH_TEXT_MOST + 1)
    );
    let (_dir, mut core, mut a) = opened(&original);
    settle_until(&mut core, &mut [&mut a], |c| {
        let r = &c[0].state.replica;
        let tab = &r.shell.tabs[0];
        !tab.incomplete
            && r.doc(tab.id)
                .is_some_and(|d| d.head.bytes == original.len() as u64)
    });
    a.typed("9999999999999999999999x");
    assert!(text_of(&a.grid).contains("too large"));
    a.typed("301cc");
    assert!(text_of(&a.grid).contains("Esc to cancel"));
    settle(&mut core, &mut [&mut a]);
    assert!(text_of(&a.grid).contains("NORMAL"));
    assert!(!text_of(&a.grid).contains("Waiting"));
    assert_eq!(a.state.window.pending(), 0);
    assert!(a.copied.is_empty());
    assert_eq!(buffer_text(&core, "notes.txt").len(), original.len());
    a.typed("x");
    settle(&mut core, &mut [&mut a]);
    assert_eq!(buffer_text(&core, "notes.txt").len(), original.len() - 1);
}

#[test]
fn vim_deletes_in_a_tracked_document_are_suggestions() {
    let (_dir, mut core) = core_with(&[("notes.md", "one two\n")]);
    let mut a = StateClient::attach(&mut core, (130, 25));
    vim(&mut a, true);
    settle(&mut core, &mut [&mut a]);
    let state = &mut a.state;
    let out = state
        .window
        .command(
            &mut state.replica,
            cellix_input::Command::ToggleTracking,
            &cellix_render::CellMeasure,
        )
        .unwrap();
    a.out(out);
    settle(&mut core, &mut [&mut a]);
    // Turning it on says so, as on frames. The delete says nothing.
    let said: Vec<_> = a.replies.drain(..).filter_map(|r| r.correction).collect();
    assert!(
        matches!(&said[..], [one] if one.starts_with("Track changes is on")),
        "{said:?}"
    );
    a.typed("wdiw");
    settle(&mut core, &mut [&mut a]);
    assert_eq!(a.copied.last().unwrap(), "two");
    assert_eq!(buffer_text(&core, "notes.md"), "one {--two--}\n");
    assert!(a.replies.is_empty(), "{:?}", a.replies);
}

#[test]
fn vim_replace_honours_the_files_pairs_in_one_step() {
    let (_dir, mut core, mut a) = opened("x y\n");
    a.typed("r(");
    settle(&mut core, &mut [&mut a]);
    assert_eq!(buffer_text(&core, "notes.txt"), "() y\n");
    assert_eq!(caret(&a), (0, 0));
    a.typed("u");
    settle(&mut core, &mut [&mut a]);
    assert_eq!(buffer_text(&core, "notes.txt"), "x y\n");
}

#[test]
fn vim_counted_vertical_motion_needs_only_the_landing_line() {
    let original = format!("head\n{}x\ntail\n", "gap\n".repeat(900));
    let (_dir, mut core, mut a) = opened(&original);
    a.typed("3l901j");
    assert_eq!(caret(&a).0, 901);
    settle(&mut core, &mut [&mut a]);
    assert_eq!(caret(&a), (901, 1));
    let id = a.state.window.active().unwrap();
    assert!(a.state.replica.doc(id).unwrap().line(450).is_none());
    a.typed("j");
    assert_eq!(caret(&a), (902, 3));
    a.typed("901k");
    settle(&mut core, &mut [&mut a]);
    assert_eq!(caret(&a), (1, 3));
}

#[test]
fn vim_a_long_change_stays_visible_until_the_link_confirms_it() {
    let original = format!("{}tail\n", "abc\n".repeat(600));
    let (_dir, mut core, mut a) = opened(&original);
    a.typed("600ccX");
    // Deliver the missing lines. The change the window sends when it
    // receives them won't reach the workspace until the next turn.
    core.step(Instant::now());
    a.take();
    assert_eq!(buffer_text(&core, "notes.txt"), original);
    assert!(text_of(&a.grid).contains("Xtail"), "{}", text_of(&a.grid));
    a.typed("Y");
    assert!(text_of(&a.grid).contains("XYtail"));
    settle(&mut core, &mut [&mut a]);
    assert_eq!(buffer_text(&core, "notes.txt"), "XYtail\n");
    assert_eq!(caret(&a), (0, 2));
}

#[test]
fn vim_an_oversized_operator_says_to_select_less_and_leaves_every_line() {
    let text = "x\n".repeat(65_537);
    let (_dir, mut core, mut a) = opened(&text);
    let id = a.state.window.active().unwrap();
    settle_until(&mut core, &mut [&mut a], |c| {
        c[0].state
            .replica
            .doc(id)
            .is_some_and(|d| d.head.bytes == text.len() as u64)
    });
    for command in ["dG", "yG", "VGy"] {
        a.typed(command);
        settle(&mut core, &mut [&mut a]);
        let screen = text_of(&a.grid);
        assert!(
            screen.contains("Too much text for one Vim command. Select less"),
            "{command}: {screen}"
        );
        assert!(a.copied.is_empty());
        assert_eq!(buffer_text(&core, "notes.txt").len(), text.len());
        assert!(a.state.replica.doc(id).unwrap().line(30_000).is_none());
    }
}

#[test]
fn vim_j_k_and_operators_use_the_rows_the_pane_painted() {
    let line = "aa bb cc dd ee ff gg hh ii jj kk ll mm nn oo pp qq rr ss tt uu vv ww xx yy zz";
    let text = format!("{line}\nnext\n");
    let (_dir, mut core) = core_with(&[("src.rs", &text)]);
    let mut a = StateClient::attach(&mut core, (42, 20));
    settle(&mut core, &mut [&mut a]);
    super::state_wrap_tests::toggle(&mut a);
    vim(&mut a, true);
    settle(&mut core, &mut [&mut a]);
    let (x, y) = super::state_tests::code_cells(&a.grid, "aa bb");
    let row_start = |dy: u16| {
        let name = format!(
            "{}{}",
            a.grid.cell(x, y + dy).symbol,
            a.grid.cell(x + 1, y + dy).symbol
        );
        line.find(&name)
            .unwrap_or_else(|| panic!("no {name} in {}", a.grid.text()))
    };
    let second = row_start(1);
    let third = row_start(2);
    a.typed("lj");
    assert_eq!(caret(&a), (0, second + 1));
    a.typed("k");
    assert_eq!(caret(&a), (0, 1));
    a.typed("gg2j");
    assert_eq!(caret(&a), (0, third));
    a.typed("yk");
    assert_eq!(a.copied.last().unwrap(), &line[second..third]);
    a.typed("ggvj");
    assert_eq!(
        a.state.window.panes[0].selection(),
        Some(((0, 0), (0, second)))
    );
    a.key(Key::Esc, false);
    a.typed(":2");
    a.key(Key::Enter, false);
    assert_eq!(caret(&a), (1, 0));
    a.typed("ggdj");
    assert_eq!(buffer_text(&core, "src.rs"), text);
    assert_eq!(a.copied.last().unwrap(), &line[..second]);
    assert_eq!(caret(&a), (0, 0));
    settle(&mut core, &mut [&mut a]);
    assert_eq!(buffer_text(&core, "src.rs"), &text[second..]);
    a.typed("u");
    settle(&mut core, &mut [&mut a]);
    assert_eq!(buffer_text(&core, "src.rs"), text);
}

#[test]
fn vim_a_wrapped_change_waits_for_intervening_breaks_before_running_insert_keys() {
    // At 100 columns the long line takes two rows. Neither it nor the
    // destination is in the first watch.
    let first = format!(
        "{}{}\n{}",
        "abc\n".repeat(300),
        "x".repeat(100),
        "abc\n".repeat(298)
    );
    let text = format!("{first}landing\n{}", "abc\n".repeat(300));
    let (_dir, mut core) = core_with(&[("src.rs", &text)]);
    let mut a = StateClient::attach(&mut core, (100, 30));
    settle(&mut core, &mut [&mut a]);
    super::state_wrap_tests::toggle(&mut a);
    vim(&mut a, true);
    settle(&mut core, &mut [&mut a]);
    let id = a.state.window.active().unwrap();
    assert!(a.state.replica.doc(id).unwrap().line(300).is_none());
    a.typed("600cj");
    assert!(text_of(&a.grid).contains("Esc to cancel"));
    assert_eq!(caret(&a), (0, 0));
    assert!(a.copied.is_empty());
    a.typed("ok");
    settle(&mut core, &mut [&mut a]);
    assert_eq!(a.copied.last(), Some(&first));
    assert_eq!(
        buffer_text(&core, "src.rs"),
        format!("oklanding\n{}", "abc\n".repeat(300))
    );
    assert_eq!(caret(&a), (0, 2));
}
