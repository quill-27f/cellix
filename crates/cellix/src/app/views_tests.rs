//! Two windows onto one workspace: each view has its own size, pointer and overlay, and
//! shares the files, carets and questions (docs/plans/server-client.md §3). Driven through
//! `with_view` and `draw_view`, as the server drives a client's view, and read off each
//! view's grid.

use std::fs;

use cellix_input::{Command, Event, Key, KeyEvent, Mods, MouseEvent, MouseKind};
use cellix_render::Grid;
use tempfile::TempDir;

use super::view::ViewId;
use super::{App, Overlay};

fn project(lines: usize) -> (TempDir, App) {
    let dir = tempfile::tempdir().unwrap();
    let text: String = (1..=lines).map(|n| format!("line {n}\n")).collect();
    fs::write(dir.path().join("notes.txt"), text).unwrap();
    let app = App::new(dir.path().to_path_buf(), (100, 30));
    (dir, app)
}

/// A second window attached at `size`, a terminal on the cell tier.
fn attach(app: &mut App, (cols, rows): (u16, u16)) -> ViewId {
    app.add_view(&cellix_wire::Display {
        cols,
        rows,
        ..cellix_wire::Display::default()
    })
}

fn draw(app: &mut App, view: ViewId) -> Grid {
    let mut grid = Grid::new(1, 1, cellix_render::Style::default());
    app.draw_view(view, &mut grid);
    grid
}

fn key(app: &mut App, view: ViewId, key: Key) {
    let event = Event::Key(KeyEvent {
        key,
        mods: Mods::default(),
    });
    app.with_view(view, |app| app.handle(event));
}

fn typed(app: &mut App, view: ViewId, text: &str) {
    for c in text.chars() {
        key(app, view, Key::Char(c));
    }
}

fn press(app: &mut App, view: ViewId, kind: MouseKind, (x, y): (u16, u16)) {
    let event = Event::Mouse(MouseEvent {
        kind,
        x,
        y,
        fine_x: f32::from(x) + 0.5,
        fine_y: f32::from(y) + 0.5,
        mods: Mods::default(),
    });
    app.with_view(view, |app| app.handle(event));
}

/// Where `text` starts on the grid.
fn find(grid: &Grid, text: &str) -> Option<(u16, u16)> {
    (0..grid.height()).find_map(|y| {
        let row = grid.row_text(y);
        let at = row.find(text)?;
        Some((row[..at].chars().count() as u16, y))
    })
}

/// One file, two windows of different sizes: each frame is laid out at its own window's
/// size, and both show the same text with the caret on the same line, whichever window typed.
#[test]
fn two_views_draw_the_same_file_at_their_own_sizes() {
    let (dir, mut app) = project(60);
    app.open(&dir.path().join("notes.txt")).unwrap();
    let wide = attach(&mut app, (140, 45));
    typed(&mut app, 0, "Z");
    // The caret the narrow window left after the Z goes down three lines from the wide one.
    for _ in 0..3 {
        key(&mut app, wide, Key::Down);
    }
    typed(&mut app, wide, "Q");

    let narrow = draw(&mut app, 0);
    let large = draw(&mut app, wide);
    assert_eq!((narrow.width(), narrow.height()), (100, 30));
    assert_eq!((large.width(), large.height()), (140, 45));
    for grid in [&narrow, &large] {
        let typed_here = find(grid, "Zline 1");
        let typed_there = find(grid, "lQine 4");
        assert!(typed_here.is_some(), "{}", grid.text());
        let (_, row) = typed_there.unwrap_or_else(|| panic!("{}", grid.text()));
        assert_eq!(grid.cursor.map(|(_, y)| y), Some(row), "{}", grid.text());
    }
    // The wide window shows more of the file, and the narrow one keeps its own size.
    assert!(find(&large, "line 40").is_some(), "{}", large.text());
    assert!(find(&narrow, "line 40").is_none(), "{}", narrow.text());
    assert_eq!(app.size(), (100, 30));
    assert_eq!(app.with_view(wide, |app| app.size()), (140, 45));
}

/// A menu one window opened is that window's: the other doesn't draw it, and its keys
/// don't reach it.
#[test]
fn a_menu_opened_in_one_view_is_not_in_the_other() {
    let (_dir, mut app) = project(5);
    let other = attach(&mut app, (120, 40));
    let at = find(&draw(&mut app, other), "notes.txt").expect("the file in the Explorer");
    press(&mut app, other, MouseKind::Right, at);

    let there = draw(&mut app, other);
    let here = draw(&mut app, 0);
    assert!(
        find(&there, "Copy Relative Path").is_some(),
        "{}",
        there.text()
    );
    assert!(
        find(&here, "Copy Relative Path").is_none(),
        "{}",
        here.text()
    );
    assert!(matches!(app.view.overlay, Overlay::None));

    // Esc in this window leaves the other's menu open; in the other it closes it.
    key(&mut app, 0, Key::Esc);
    assert!(find(&draw(&mut app, other), "Copy Relative Path").is_some());
    key(&mut app, other, Key::Esc);
    assert!(find(&draw(&mut app, other), "Copy Relative Path").is_none());
}

/// A question about the workspace is every window's: both draw it, the other window's
/// answer is the answer, and it's gone from both.
#[test]
fn a_save_question_shows_in_every_view_and_one_answer_closes_it() {
    let (dir, mut app) = project(5);
    let path = dir.path().join("notes.txt");
    app.open(&path).unwrap();
    let other = attach(&mut app, (120, 40));
    typed(&mut app, 0, "x");
    app.run(Command::CloseTab);

    for view in [0, other] {
        let grid = draw(&mut app, view);
        assert!(
            find(&grid, "Save changes to notes.txt").is_some(),
            "{}",
            grid.text()
        );
        assert!(find(&grid, "[Don't Save]").is_some(), "{}", grid.text());
    }
    assert!(app.asking());

    // Don't Save, from the window that didn't ask.
    key(&mut app, other, Key::Right);
    // Enter answers with the pick drawn.
    draw(&mut app, other);
    key(&mut app, other, Key::Enter);
    assert!(!app.asking());
    for view in [0, other] {
        let grid = draw(&mut app, view);
        assert!(find(&grid, "Save changes to").is_none(), "{}", grid.text());
        assert!(
            find(&grid, "xline 1").is_none(),
            "the tab closed:\n{}",
            grid.text()
        );
    }
    let on_disk = fs::read_to_string(&path).unwrap();
    assert!(on_disk.starts_with("line 1"), "{on_disk}");
}

/// A terminal has one size: the side pane's program takes the size of the window that
/// typed or pressed last, as tmux's `window-size latest`, and the other window draws it as
/// it is without resizing it.
#[test]
#[cfg(unix)]
fn the_side_pane_takes_the_size_of_the_view_that_typed_last() {
    let (_dir, mut app) = project(5);
    let sh = ["sh".to_string()];
    let root = app.workspace.root().to_path_buf();
    app.start_session(crate::agents::SHELL.0, &sh, &[], &root);
    app.dock.focused = false;
    let large = attach(&mut app, (180, 50));
    assert!(app.dock.open);

    draw(&mut app, 0);
    let small = app.dock.sessions[0].size();
    // Drawn for the large window, which hasn't typed: the program keeps its size.
    let grid = draw(&mut app, large);
    assert_eq!((grid.width(), grid.height()), (180, 50));
    assert_eq!(app.dock.sessions[0].size(), small);
    assert_eq!(app.sizing_view(), 0);

    // The large window presses a key: its next frame sizes the program.
    key(&mut app, large, Key::Esc);
    assert_eq!(app.sizing_view(), large);
    draw(&mut app, large);
    let big = app.dock.sessions[0].size();
    assert!(big.0 > small.0 && big.1 > small.1, "{small:?} then {big:?}");
    // The small window draws the larger program clipped, and doesn't take it back.
    let grid = draw(&mut app, 0);
    assert_eq!((grid.width(), grid.height()), (100, 30));
    assert_eq!(app.dock.sessions[0].size(), big);

    // Until it types again.
    key(&mut app, 0, Key::Esc);
    draw(&mut app, 0);
    assert_eq!(app.dock.sessions[0].size(), small);
}

#[test]
fn a_shared_question_keeps_input_out_of_another_windows_palette() {
    let (dir, mut app) = project(5);
    app.open(&dir.path().join("notes.txt")).unwrap();
    typed(&mut app, 0, "x");
    let other = attach(&mut app, (120, 40));
    app.with_view(other, |app| app.run(Command::CommandPalette));
    typed(&mut app, other, "Save");
    let before = draw(&mut app, other);
    assert!(find(&before, "Save").is_some());
    app.run(Command::CloseTab);
    app.with_view(other, |app| app.handle(Event::Paste("hidden input".into())));
    assert!(find(&draw(&mut app, other), "Save changes to notes.txt").is_some());
    key(&mut app, other, Key::Esc);
    assert!(!app.asking());
    assert_eq!(draw(&mut app, other).text(), before.text());
    key(&mut app, other, Key::Esc);
    assert!(find(&draw(&mut app, 0), "xline 1").is_some());
}

/// Two windows of different widths show the Comments pane and take turns drawing, as a
/// server draws one frame for each: the list is laid out once for each width, not again at
/// every frame for the other's.
#[test]
fn two_widths_of_the_comments_are_laid_out_once_each() {
    let (dir, mut app) = project(5);
    app.open(&dir.path().join("notes.txt")).unwrap();
    let thread = |id: u32| -> cellix_review::Thread {
        let fields =
            format!(r#""id":{id},"file":"notes.txt","line":1,"text":"remark {id} of many""#);
        serde_json::from_str(&format!("{{{fields},\"quote\":\"\"}}")).unwrap()
    };
    app.threads = (1..=30).map(thread).collect();
    app.run(Command::ShowComments);
    let wide = attach(&mut app, (160, 40));
    let width = |app: &App| app.dock_area().map(|area| area.w);
    let other = app.with_view(wide, |app| width(app));
    assert_ne!(width(&app), other, "the pane is of another width in each");

    let narrow = draw(&mut app, 0);
    let large = draw(&mut app, wide);
    assert!(
        find(&narrow, "remark 1 of many").is_some(),
        "{}",
        narrow.text()
    );
    assert!(
        find(&large, "remark 1 of many").is_some(),
        "{}",
        large.text()
    );
    let laid = app.comment_rows.times();
    for _ in 0..10 {
        draw(&mut app, 0);
        draw(&mut app, wide);
    }
    assert_eq!(
        app.comment_rows.times(),
        laid,
        "each width's rows were kept"
    );
}

/// Alternate two pixel views of a long Markdown file. Both the text and the
/// minimap depend on the width. Editing must invalidate both copies.
#[test]
fn two_windows_reuse_their_pages_and_minimaps_until_an_edit() {
    use cellix_render::Paint;
    use cellix_wire::{Display, Tier};
    use std::rc::Rc;

    let (dir, mut app) = project(5);
    let path = dir.path().join("page.md");
    fs::write(&path, "A long paragraph with ordinary text. ".repeat(600)).unwrap();
    app.settings.reading_width = Some(false);
    let display = Display {
        cols: 140,
        rows: 30,
        cell: Some((10, 20)),
        tier: Tier::Direct,
        ..Display::default()
    };
    app.set_display(0, &display);
    app.open(&path).unwrap();
    let wide = app.add_view(&Display {
        cols: 180,
        rows: 40,
        ..display
    });
    let render = |app: &mut App, view| {
        let grid = draw(app, view);
        assert!(grid.paint.iter().any(|p| matches!(p, Paint::Strips { .. })));
        app.with_view(view, |app| app.editors[0].page_rows(app.focused_area()))
    };
    let small = render(&mut app, 0);
    let large = render(&mut app, wide);
    assert!(small.len() > large.len());
    let builds = app.editors[0].minimap_builds.get();
    assert!(builds >= 2);
    for _ in 0..3 {
        assert!(Rc::ptr_eq(&small, &render(&mut app, 0)));
        assert!(Rc::ptr_eq(&large, &render(&mut app, wide)));
    }
    assert_eq!(app.editors[0].minimap_builds.get(), builds);
    typed(&mut app, wide, "Z");
    assert!(!Rc::ptr_eq(&small, &render(&mut app, 0)));
    assert!(!Rc::ptr_eq(&large, &render(&mut app, wide)));
    assert!(app.editors[0].minimap_builds.get() >= builds + 2);
}

#[test]
fn the_menu_and_its_rows_follow_the_pointer_in_just_the_window_that_opened_it() {
    use cellix_render::{RegionKind, region};
    let (dir, mut app) = project(75);
    app.open(&dir.path().join("notes.txt")).unwrap();
    let view = attach(&mut app, (130, 42));
    let before = draw(&mut app, view);
    let at = find(&before, "notes.txt").unwrap();
    assert!(
        before
            .regions()
            .iter()
            .any(|r| matches!(r.kind, RegionKind::Tab { .. }) && r.state & region::SELECTED != 0)
    );
    assert!(
        before
            .regions()
            .iter()
            .any(|r| matches!(r.kind, RegionKind::ListRow)
                && r.label.as_deref() == Some("notes.txt"))
    );
    press(&mut app, view, MouseKind::Right, at);
    let menu = draw(&mut app, view);
    let item = |grid: &Grid| {
        grid.regions()
            .iter()
            .find(|r| {
                matches!(r.kind, RegionKind::MenuItem { .. })
                    && r.label.as_deref() == Some("Copy Relative Path")
            })
            .cloned()
            .unwrap()
    };
    let first = item(&menu);
    let panel = menu
        .regions()
        .iter()
        .find(|r| matches!(r.kind, RegionKind::Menu))
        .unwrap();
    assert!(panel.paint.0 <= first.paint.0 && first.paint.1 <= panel.paint.1);
    assert!(
        menu.regions()
            .iter()
            .all(|r| r.paint.0 <= r.paint.1 && r.paint.1 as usize <= menu.paint.len())
    );
    press(
        &mut app,
        view,
        MouseKind::Move,
        find(&menu, "Copy Relative Path").unwrap(),
    );
    let pointed = item(&draw(&mut app, view));
    assert_eq!(pointed.id, first.id);
    assert_ne!(pointed.state & region::HOVER, 0);
    assert!(
        !draw(&mut app, 0)
            .regions()
            .iter()
            .any(|r| matches!(r.kind, RegionKind::Menu))
    );
    key(&mut app, view, Key::Esc);
    assert!(
        !draw(&mut app, view)
            .regions()
            .iter()
            .any(|r| matches!(r.kind, RegionKind::Menu))
    );
}

#[test]
fn a_shared_save_question_marks_its_dialog_and_buttons_on_both_grids() {
    use cellix_render::RegionKind;
    let (dir, mut app) = project(5);
    app.open(&dir.path().join("notes.txt")).unwrap();
    let other = attach(&mut app, (120, 40));
    typed(&mut app, 0, "z");
    app.run(Command::CloseTab);
    for v in [0, other] {
        let grid = draw(&mut app, v);
        let dialog = grid
            .regions()
            .iter()
            .find(|r| matches!(r.kind, RegionKind::Dialog))
            .expect("save question");
        assert!(
            grid.regions()
                .iter()
                .any(|r| matches!(r.kind, RegionKind::Button(_))
                    && r.label.as_deref() == Some("Save")
                    && r.paint.0 >= dialog.paint.0
                    && r.paint.1 <= dialog.paint.1)
        );
    }
}

#[test]
fn desktop_keeps_the_sheet_colours_under_a_palettes_round_corners() {
    let (dir, mut app) = project(30);
    app.open(&dir.path().join("notes.txt")).unwrap();
    let view = attach(&mut app, (130, 42));
    app.with_view(view, |a| a.view.direct_desktop = true);
    let before = draw(&mut app, view);
    app.with_view(view, |a| a.run(Command::CommandPalette));
    let after = draw(&mut app, view);
    let panel = after
        .regions()
        .iter()
        .find(|r| matches!(r.kind, cellix_render::RegionKind::Menu))
        .expect("palette");
    let left = (panel.bounds.x / cellix_render::UNIT) as u16;
    let top = (panel.bounds.y / cellix_render::UNIT) as u16;
    let right = ((panel.bounds.x + panel.bounds.w) / cellix_render::UNIT) as u16;
    let bottom = ((panel.bounds.y + panel.bounds.h) / cellix_render::UNIT) as u16;
    for x in [left, right - 1] {
        for y in [top, bottom - 1] {
            assert_eq!(
                before.cell(x, y).style.bg,
                after.cell(x, y).style.bg,
                "backdrop at {x},{y}"
            );
        }
    }
}

/// The window whose keys set the terminal size can have another workspace
/// in front. A terminal visible in the second window still needs to wake it.
#[test]
fn output_visible_in_only_the_other_window_is_foreground_output() {
    use std::time::{Duration, Instant};
    let (_dir, mut app) = project(5);
    let root = app.workspace.root().to_path_buf();
    let script = [
        "sh".to_string(),
        "-c".to_string(),
        "read go; printf 'second window\\n'; sleep 10".to_string(),
    ];
    app.start_session(crate::agents::SHELL.0, &script, &[], &root);
    app.view.in_front = true;
    let other = attach(&mut app, (130, 40));
    app.view.in_front = false;
    assert_eq!(app.sizing_view(), 0);
    app.poll();
    app.take_printed();
    app.dock.sessions[0].write(b"go\n");
    let started = Instant::now();
    loop {
        app.poll();
        let (shown, behind) = app.take_printed();
        assert!(!behind, "the second window shows this session");
        if shown && draw(&mut app, other).text().contains("second window") {
            break;
        }
        assert!(started.elapsed() < Duration::from_secs(10));
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn shortcuts_and_editing_mode_follow_the_client_across_a_shared_workspace() {
    let (_dir, mut app) = project(6);
    let first = attach(&mut app, (130, 45));
    let second = attach(&mut app, (130, 45));
    let bind = "Preferences: Open Settings";
    let chord = |n| KeyEvent::plain(Key::F(n));
    for (id, number) in [(first, 7), (second, 8)] {
        app.with_view(id, |app| {
            assert_eq!(app.set_keys(bind, Some(format!("F{number}"))), "");
        });
    }
    for (id, number) in [(first, 7), (second, 8)] {
        key(&mut app, id, Key::F(number));
        let text = draw(&mut app, id).text();
        assert!(
            text.contains("This window"),
            "F{number} should open Settings here\n{text}"
        );
        app.with_view(id, |app| {
            assert_ne!(
                app.command_for(chord(15 - number)),
                Some(Command::OpenSettings)
            );
            assert_eq!(app.command_for(chord(number)), Some(Command::OpenSettings));
            if id == first {
                app.use_control(crate::settings_page::Control::Keymap("vim"));
            } else {
                assert!(app.vim.is_none());
            }
        });
    }
    app.with_view(first, |app| assert!(app.vim.is_some()));
}

#[test]
fn vscode_import_and_recorded_bindings_return_to_the_requesting_window_only() {
    let (dir, mut app) = project(6);
    let server = dir.path().join("server.json");
    app.settings_file = Some(server.clone());
    let attach = |app: &mut App, mac| {
        app.add_view(&cellix_wire::Display {
            cols: 130,
            rows: 45,
            keyboard: Some(cellix_wire::Keyboard {
                mac,
                ..Default::default()
            }),
            ..Default::default()
        })
    };
    let mac = attach(&mut app, true);
    let term = attach(&mut app, false);
    app.with_view(mac, |app| app.import_vscode());
    assert_eq!(app.take_outgoing(mac).display.import_vscode, Some(true));
    assert_eq!(app.take_outgoing(term).display.import_vscode, None);
    let name = "Preferences: Open Settings";
    let import = serde_json::json!({
        "keybindings": { (name): ["Ctrl+K"] },
        "settings": { "agents": {"unsafe":"test"}, "cursor_blink":false },
        "left": 0
    });
    app.with_view(mac, |app| {
        app.client_import(Some(import.to_string()));
        assert_eq!(
            app.shortcuts()
                .iter()
                .find(|row| row.name == name)
                .unwrap()
                .keys,
            ["Cmd+K"]
        );
        app.shortcut(name);
    });
    assert!(draw(&mut app, mac).text().contains("This window"));
    let keys = app.take_outgoing(mac).display.keyboard.unwrap();
    assert_eq!(keys.keybindings[name], ["Ctrl+K"]);
    assert_eq!(keys.vscode_imported, Some(true));
    app.with_view(term, |app| {
        assert_ne!(
            app.command_for(KeyEvent::ctrl('k')),
            Some(Command::OpenSettings)
        );
        assert_eq!(app.settings.vscode_imported, None);
        assert!(app.set_keys(name, Some("F7".into())).is_empty());
    });
    assert_eq!(
        app.take_outgoing(term)
            .display
            .keyboard
            .unwrap()
            .keybindings[name],
        ["F7"]
    );
    assert!(app.take_outgoing(mac).display.keyboard.is_none());
    assert!(!server.exists());
    assert!(!dir.path().join(".cellix/settings.json").exists());
}

/// Two frame windows (#130): one splits, shows a.txt in its second pane and closes it, so
/// the workspace asks about a.txt; the other, whose pane shows b.txt, answers Don't Save
/// with its key. a.txt closes, and b.txt keeps its unsaved edit.
#[test]
fn don_t_save_in_another_window_closes_the_file_asked_about() {
    let dir = tempfile::tempdir().unwrap();
    for name in ["a.txt", "b.txt"] {
        fs::write(dir.path().join(name), "one\n").unwrap();
    }
    let mut app = App::new(dir.path().to_path_buf(), (100, 30));
    let main = app.views.current;
    let other = attach(&mut app, (100, 30));
    app.with_view(main, |app| {
        app.open(&dir.path().join("a.txt")).unwrap();
    });
    typed(&mut app, main, "x");
    app.with_view(main, |app| {
        app.open(&dir.path().join("b.txt")).unwrap();
    });
    typed(&mut app, main, "y");
    app.with_view(main, |app| {
        app.run(Command::SplitPane);
        app.open(&dir.path().join("a.txt")).unwrap();
        app.run(Command::CloseTab);
    });
    let asked = app.with_view(other, |app| app.state_question().map(|q| q.title));
    assert_eq!(asked.as_deref(), Some("Save changes to a.txt?"));
    let front = app.with_view(other, |app| app.editors[app.active()].title());
    assert_eq!(front, "b.txt", "the answering window shows b.txt");
    draw(&mut app, other);
    key(&mut app, other, Key::Char('n'));
    let titles: Vec<String> = app.editors.iter().map(|e| e.title()).collect();
    assert_eq!(titles, ["b.txt"], "a.txt closed, b.txt kept");
    assert!(app.editors[0].buffer.is_dirty(), "b.txt's edit kept");
    assert_eq!(app.editors[0].buffer.text().to_string(), "yone\n");
}

/// A window split into b.txt and c.txt, with the first in focus, and files behind them
/// closed from another window: a clean d.txt by command, then an unsaved a.txt by Don't
/// Save. Each closes alone, and the split keeps both its panes and what each showed (Codex's
/// batch 3 review, 7).
#[test]
fn closing_a_file_behind_a_split_keeps_the_split() {
    let dir = tempfile::tempdir().unwrap();
    for name in ["a.txt", "b.txt", "c.txt", "d.txt"] {
        fs::write(dir.path().join(name), "one\n").unwrap();
    }
    let mut app = App::new(dir.path().to_path_buf(), (100, 30));
    let main = app.views.current;
    let other = attach(&mut app, (100, 30));
    for name in ["d.txt", "a.txt"] {
        app.with_view(main, |app| app.open(&dir.path().join(name)).unwrap());
    }
    typed(&mut app, main, "x");
    app.with_view(main, |app| {
        app.open(&dir.path().join("b.txt")).unwrap();
        app.run(Command::SplitPane);
        app.open(&dir.path().join("c.txt")).unwrap();
        app.view.focus = 0;
    });
    let panes = |app: &mut App| {
        app.with_view(main, |app| {
            (app.panes.iter())
                .map(|i| app.editors[*i].title())
                .collect::<Vec<_>>()
        })
    };
    assert_eq!(panes(&mut app), ["b.txt", "c.txt"]);
    let object = |app: &App, name: &str| {
        let at = app.editors.iter().position(|e| e.title() == name);
        let editor = &app.editors[at.expect(name)];
        (editor.object, editor.buffer.revision())
    };
    let (d, at) = object(&app, "d.txt");
    app.with_view(main, |app| app.state_command(d, "close_tab", at))
        .unwrap();
    assert_eq!(panes(&mut app), ["b.txt", "c.txt"], "d.txt closed alone");
    let (a, at) = object(&app, "a.txt");
    app.with_view(main, |app| app.state_command(a, "close_tab", at))
        .unwrap();
    let asked = app.with_view(other, |app| app.state_question().map(|q| q.title));
    assert_eq!(asked.as_deref(), Some("Save changes to a.txt?"));
    draw(&mut app, other);
    key(&mut app, other, Key::Char('n'));
    let titles: Vec<String> = app.editors.iter().map(|e| e.title()).collect();
    assert_eq!(titles, ["b.txt", "c.txt"], "a.txt closed");
    assert_eq!(panes(&mut app), ["b.txt", "c.txt"], "the split kept");
}
