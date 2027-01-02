//! Settings on the state route (1.37) through the real codec: a window opens the page as
//! the frame route's does, from the palette or at a scope Desktop's gear names, draws it where
//! the files stand, and a press there changes the setting on the server, which sends the page
//! back as it now stands. A window from before is never sent it.

use super::state_harness::*;
use super::*;
use cellix_components::settings_page::Control;
use cellix_wire::settings::Shown;
use cellix_wire::{Input, Key, Mods, MouseKind, SettingsScope};

fn held(client: &StateClient) -> Option<&Shown> {
    client.state.replica.settings.as_ref()
}

/// Presses the control on the window's page, where the window drew it.
pub(super) fn press(client: &mut StateClient, control: Control) {
    let window = &client.state.window;
    let page = &window.settings.as_ref().expect("Settings open").page;
    let area = window.settings_area().expect("its area");
    let (spot, _) = (page.controls(area).into_iter())
        .find(|(_, c)| *c == control)
        .unwrap_or_else(|| panic!("{control:?} not on the page"));
    client.input(Input::Mouse {
        kind: MouseKind::Left,
        steps: 1,
        x: f32::from(spot.x) + 0.5,
        y: f32::from(spot.y) + 0.5,
        mods: Mods::default(),
    });
}

/// The palette's Open Settings opens the page in the window, alone on its tab row and where
/// the file stood. Pressing the minimap's switch there turns it off on the server, and the page
/// comes back saying so. Desktop's gear opens it at a scope, whose name the page then shows;
/// Esc puts it away here and on the server, and the file comes back.
#[test]
fn settings_opens_in_a_state_window_and_its_presses_change_the_setting() {
    let (_dir, mut core) = core_with(&[("main.rs", "fn main() {}\n")]);
    let mut client = StateClient::attach(&mut core, (140, 60));
    settle(&mut core, &mut [&mut client]);
    assert!(
        client.state.replica.kinds.iter().any(|k| k == "Settings"),
        "{:?}",
        client.state.replica.kinds
    );
    assert!(held(&client).is_none(), "nothing open yet");

    client.input(Input::Key {
        key: Key::Char('p'),
        mods: Mods {
            ctrl: true,
            shift: true,
            ..Default::default()
        },
        repeat: false,
    });
    client.typed("Open Settings");
    client.key(Key::Enter, false);
    settle_until(&mut core, &mut [&mut client], |c| held(c[0]).is_some());
    let shown = text_of(&client.grid);
    assert!(shown.contains("Settings"), "{shown}");
    assert!(shown.contains("Appearance"), "{shown}");
    assert!(
        !shown.contains("fn main"),
        "the page stands where the file did: {shown}"
    );
    let minimap = held(&client).unwrap().values.minimap;

    press(&mut client, Control::Minimap);
    settle_until(&mut core, &mut [&mut client], |c| {
        held(c[0]).is_some_and(|s| s.values.minimap != minimap)
    });

    client.send(&ClientMsg::Command(WireCommand::OpenSettings(
        SettingsScope::Window,
    )));
    settle_until(&mut core, &mut [&mut client], |c| {
        text_of(&c[0].grid).contains("This window")
    });

    client.key(Key::Esc, false);
    client.key(Key::Esc, false);
    settle_until(&mut core, &mut [&mut client], |c| held(c[0]).is_none());
    assert!(text_of(&client.grid).contains("fn main"));
}

/// A measure with pictures that lays words out as cells do.
struct Pictures;

impl cellix_render::Measure for Pictures {
    fn advances(&self, text: &str, font: cellix_render::Font) -> std::rc::Rc<Vec<f32>> {
        cellix_render::CellMeasure.advances(text, font)
    }

    fn in_cells(&self) -> bool {
        false
    }
}

/// Where there are pictures, Settings' tab in a window is the frame route's page tab
/// (`tabs::draw_page`): its mark in the tab's own colour, not the accent the side pane's
/// programs have, and the row's line under it across the window, between the row and the page.
#[test]
fn settings_tab_in_a_window_is_the_frame_route_page_tab() {
    use cellix_render::{Icon, Paint};
    let (_dir, mut core) = core_with(&[("main.rs", "fn main() {}\n")]);
    let mut client = StateClient::attach(&mut core, (140, 60));
    settle(&mut core, &mut [&mut client]);
    client.send(&ClientMsg::Command(WireCommand::OpenSettings(
        SettingsScope::Window,
    )));
    settle_until(&mut core, &mut [&mut client], |c| held(c[0]).is_some());
    let mut grid = Grid::new(140, 60, cellix_render::Style::default());
    let state = &mut client.state;
    state.window.draw(&state.replica, &mut grid, &Pictures);
    let theme = state.window.theme;
    let tabs = state.window.layout().tabs;
    let marks: Vec<_> = (grid.paint.iter())
        .filter_map(|p| match p {
            Paint::Icon {
                icon: Icon::Settings,
                color,
                ..
            } => Some(*color),
            _ => None,
        })
        .collect();
    assert_eq!(
        marks,
        vec![theme.tab.fg],
        "the tab's mark, once, in its own colour"
    );
    let under = (grid.paint.iter()).any(|p| match p {
        Paint::Hairline { bounds, color } => {
            let row = cellix_render::Bounds::cells(
                f32::from(tabs.x),
                f32::from(tabs.y) + 1.0,
                f32::from(tabs.w),
                0.0,
            );
            *color == theme.border
                && bounds.y == row.y
                && bounds.x <= row.x
                && bounds.x + bounds.w >= row.x + row.w
        }
        _ => false,
    });
    assert!(under, "the line under the tab row, across it");
}

/// A window from before 1.37 is never sent the page, and its palette doesn't offer it.
#[test]
fn a_window_before_settings_is_never_sent_the_page() {
    let (_dir, mut core) = core_with(&[("main.rs", "fn main() {}\n")]);
    let mut client = StateClient::attach_at(&mut core, (140, 60), 36);
    settle(&mut core, &mut [&mut client]);
    assert!(!client.state.replica.kinds.iter().any(|k| k == "Settings"));
    client.send(&ClientMsg::Command(WireCommand::OpenSettings(
        SettingsScope::Window,
    )));
    settle(&mut core, &mut [&mut client]);
    assert!(held(&client).is_none());
}

fn press_key(client: &mut StateClient, key: Key, mods: Mods) {
    client.input(Input::Key {
        key,
        mods,
        repeat: false,
    });
}

/// A state window's keys are its view's bindings, as the frame App's are (1.38): the
/// defaults through cellix-input's keymap (Ctrl+, opens Settings, Ctrl and a digit shows
/// that tab), and what the person set or imported in their place. Desktop's import sends the
/// keyboard to the server; Command and Shift and 8, read as Ctrl+Shift+8 on a Mac, is then
/// Open Settings, whatever the window held before.
#[test]
fn a_state_window_reads_its_views_key_bindings() {
    let (_dir, mut core) = core_with(&[
        ("main.rs", "fn main() {}\n"),
        ("lib.rs", "pub fn lib() {}\n"),
    ]);
    let mut client = StateClient::attach(&mut core, (140, 60));
    settle(&mut core, &mut [&mut client]);
    for name in ["main.rs", "lib.rs"] {
        client.send(&ClientMsg::Command(WireCommand::OpenFile(name.into())));
        settle(&mut core, &mut [&mut client]);
    }
    settle_until(&mut core, &mut [&mut client], |c| {
        text_of(&c[0].grid).contains("pub fn lib")
    });

    // Ctrl and a reported digit: the second tab, main.rs, then the first, lib.rs (#139).
    let ctrl = Mods {
        ctrl: true,
        ..Default::default()
    };
    let labels: Vec<String> = (client.state.replica.shell.tabs.iter())
        .map(|t| t.label.clone())
        .collect();
    assert_eq!(labels, ["lib.rs", "main.rs"]);
    press_key(&mut client, Key::Number(2), ctrl);
    settle_until(&mut core, &mut [&mut client], |c| {
        text_of(&c[0].grid).contains("fn main")
    });
    press_key(&mut client, Key::Number(1), ctrl);
    settle_until(&mut core, &mut [&mut client], |c| {
        text_of(&c[0].grid).contains("pub fn lib")
    });

    // Ctrl+, opens Settings by default.
    press_key(&mut client, Key::Char(','), ctrl);
    settle_until(&mut core, &mut [&mut client], |c| held(c[0]).is_some());
    client.key(Key::Esc, false);
    settle_until(&mut core, &mut [&mut client], |c| held(c[0]).is_none());

    // Imported from VS Code on a Mac: Cmd+Shift+8, kept as Ctrl+Shift+8, opens Settings.
    let mut keyboard = cellix_wire::Keyboard {
        keybindings: Default::default(),
        keymap: None,
        vscode_imported: Some(true),
        vscode_found: true,
        mac: true,
    };
    keyboard.keybindings.insert(
        "Preferences: Open Settings".into(),
        vec!["Ctrl+Shift+8".into()],
    );
    client.send(&ClientMsg::Command(WireCommand::Keyboard(keyboard)));
    settle(&mut core, &mut [&mut client]);
    let cmd_shift = Mods {
        cmd: true,
        shift: true,
        ..Default::default()
    };
    press_key(&mut client, Key::Char('8'), cmd_shift);
    settle_until(&mut core, &mut [&mut client], |c| held(c[0]).is_some());
    client.key(Key::Esc, false);
    settle_until(&mut core, &mut [&mut client], |c| held(c[0]).is_none());
    // Replaced, the default no longer opens it.
    press_key(&mut client, Key::Char(','), ctrl);
    settle(&mut core, &mut [&mut client]);
    assert!(held(&client).is_none(), "Ctrl+, was replaced");
}

/// A window from before 1.38 is sent no bindings in its shell: it keeps the defaults.
#[test]
fn a_window_before_bindings_is_sent_none() {
    let (_dir, mut core) = core_with(&[("main.rs", "fn main() {}\n")]);
    let mut old = StateClient::attach_at(&mut core, (140, 60), 37);
    let mut new = StateClient::attach(&mut core, (140, 60));
    settle(&mut core, &mut [&mut old, &mut new]);
    let keyboard = |name: &str| cellix_wire::Keyboard {
        keybindings: [(name.to_string(), vec!["Ctrl+Shift+8".to_string()])].into(),
        keymap: None,
        vscode_imported: Some(true),
        vscode_found: true,
        mac: true,
    };
    for client in [&mut old, &mut new] {
        client.send(&ClientMsg::Command(WireCommand::Keyboard(keyboard(
            "Preferences: Open Settings",
        ))));
    }
    settle_until(&mut core, &mut [&mut old, &mut new], |c| {
        !c[1].state.replica.shell.keybindings.is_empty()
    });
    assert!(old.state.replica.shell.keybindings.is_empty());
}

/// Presses the middle of `words` where the window shows them.
fn click_words(client: &mut StateClient, words: &str) {
    let text = text_of(&client.grid);
    let (y, line) = (text.lines().enumerate())
        .find(|(_, line)| line.contains(words))
        .unwrap_or_else(|| panic!("no {words} on the screen: {text}"));
    let at = line.find(words).unwrap();
    let x = line[..at].chars().count() + words.chars().count() / 2;
    for kind in [MouseKind::Left, MouseKind::Up] {
        client.input(Input::Mouse {
            kind,
            steps: 1,
            x: x as f32 + 0.5,
            y: y as f32 + 0.5,
            mods: Mods::default(),
        });
    }
}

/// Opens Settings in `client` from its palette, as a person does.
fn open_settings(core: &mut Core, client: &mut StateClient) {
    client.input(Input::Key {
        key: Key::Char('p'),
        mods: Mods {
            ctrl: true,
            shift: true,
            ..Default::default()
        },
        repeat: false,
    });
    client.typed("Open Settings");
    client.key(Key::Enter, false);
    settle_until(core, &mut [client], |c| held(c[0]).is_some());
}

/// The layouts saved, as the library on disk has them.
fn saved_layouts(core: &Core) -> String {
    let root = core.app().workspace.root().to_path_buf();
    std::fs::read_to_string(root.join("layouts.json")).unwrap_or_default()
}

/// A layout's Delete in a state window acts on the layout the window painted there (1.43):
/// another window deleting the one before it moved the rest up a place, and the press, which
/// named a place, deleted the one after it. The server checks the list as the window painted
/// it against the library as it is, refuses, and sends the page as it now stands; the window
/// says why (#134).
#[test]
fn a_layouts_delete_in_a_state_window_acts_on_the_layout_it_painted() {
    let (_dir, mut core) = core_with(&[("main.rs", "fn main() {}\n")]);
    core.app_mut().save_layout("One", false, false);
    core.app_mut().save_layout("Two", false, false);
    let mut a = StateClient::attach(&mut core, (140, 60));
    let mut b = StateClient::attach(&mut core, (140, 60));
    settle(&mut core, &mut [&mut a, &mut b]);
    open_settings(&mut core, &mut b);
    let shown = text_of(&b.grid);
    assert!(shown.contains("One") && shown.contains("Two"), "{shown}");
    open_settings(&mut core, &mut a);
    // Window A deletes One, saying Delete to the question naming it; what that changed
    // reaches A alone before B presses.
    press(&mut a, Control::LayoutDelete(3));
    settle_until(&mut core, &mut [&mut a], |c| {
        text_of(&c[0].grid).contains("Delete the layout One?")
    });
    // Its Delete in the error colour, as the frame route's: what it does can't be had back.
    // As dark or light as reads at 4.5 to 1 on its own ground (#197), and not a plain
    // button's words.
    let text = text_of(&a.grid);
    let (y, line) = (text.lines().enumerate())
        .find(|(_, line)| line.contains("[Delete]"))
        .expect("the question's Delete");
    let x = line[..line.find("[Delete]").unwrap()].chars().count() as u16 + 1;
    let cell = a.grid.cell(x, y as u16);
    let theme = a.state.window.theme;
    assert_eq!(
        cell.style.fg,
        crate::theme::readable(theme.error, cell.style.bg, 4.5),
        "the error's red, readable on its ground"
    );
    assert_ne!(cell.style.fg, theme.text.fg, "not a plain button's words");
    click_words(&mut a, "[Delete]");
    settle(&mut core, &mut [&mut a]);
    let library = saved_layouts(&core);
    assert!(
        !library.contains("\"One\"") && library.contains("\"Two\""),
        "{library}"
    );
    // B's Delete where it painted One.
    press(&mut b, Control::LayoutDelete(3));
    settle(&mut core, &mut [&mut a, &mut b]);
    let library = saved_layouts(&core);
    assert!(
        library.contains("\"Two\""),
        "Two was deleted for One: {library}"
    );
    settle_until(&mut core, &mut [&mut b], |c| {
        text_of(&c[0].grid).contains(
            "The layouts changed since they were drawn, so nothing was done. Choose again.",
        )
    });
    let shown = text_of(&b.grid);
    assert!(!shown.contains("One"), "the page as it now stands: {shown}");
}

/// A window from before 1.43 can't say which row it painted: a press that names one by place
/// is refused, and nothing else is (#134).
#[test]
fn a_window_before_checked_rows_has_its_row_presses_refused() {
    let (_dir, mut core) = core_with(&[("main.rs", "fn main() {}\n")]);
    core.app_mut().save_layout("One", false, false);
    let minor = cellix_wire::settings::ROWS_CHECKED_MINOR - 1;
    let mut old = StateClient::attach_at(&mut core, (140, 60), minor);
    settle(&mut core, &mut [&mut old]);
    old.send(&ClientMsg::Command(WireCommand::OpenSettings(
        SettingsScope::Window,
    )));
    settle_until(&mut core, &mut [&mut old], |c| held(c[0]).is_some());
    // What it sends: a press at no revision.
    let send = |old: &mut StateClient, serial, press| {
        old.send(&ClientMsg::Act(cellix_wire::state::Act {
            epoch: old.state.replica.epoch,
            serial,
            target: cellix_wire::state::SETTINGS,
            revision: 0,
            action: cellix_wire::state::Action::Settings(press),
        }));
    };
    send(&mut old, 900, cellix_wire::settings::Press::LayoutDelete(3));
    settle(&mut core, &mut [&mut old]);
    assert!(
        saved_layouts(&core).contains("\"One\""),
        "deleted unchecked"
    );
    // Told in words what to do, not left with a dead button.
    settle_until(&mut core, &mut [&mut old], |c| {
        text_of(&c[0].grid).contains("update Cellix where this window runs")
    });
    let minimap = held(&old).unwrap().values.minimap;
    send(&mut old, 901, cellix_wire::settings::Press::Minimap);
    settle_until(&mut core, &mut [&mut old], |c| {
        held(c[0]).is_some_and(|s| s.values.minimap != minimap)
    });
}

/// A window of 1.43 on a workspace from before it sends no press that names a row by place,
/// which that server couldn't check, and says what to do instead (#134).
#[test]
fn a_window_on_an_older_workspace_sends_no_row_press_and_says_what_to_do() {
    let (_dir, mut core) = core_with(&[("main.rs", "fn main() {}\n")]);
    core.app_mut().save_layout("One", false, false);
    let mut window = StateClient::attach(&mut core, (140, 60));
    settle(&mut core, &mut [&mut window]);
    open_settings(&mut core, &mut window);
    // As though its server spoke 1.42.
    window.state.replica.minor = cellix_wire::settings::ROWS_CHECKED_MINOR - 1;
    press(&mut window, Control::LayoutDelete(3));
    settle(&mut core, &mut [&mut window]);
    assert!(
        !text_of(&window.grid).contains("Delete the layout One?"),
        "the press went to the server"
    );
    assert!(saved_layouts(&core).contains("\"One\""));
    assert!(
        text_of(&window.grid).contains("restart the workspace to change it from here"),
        "{}",
        text_of(&window.grid)
    );
}

fn your_agents(core: &mut Core, client: &mut StateClient) {
    settle(core, &mut [client]);
    open_settings(core, client);
    press(
        client,
        Control::Section(cellix_components::settings_page::Section::Integrations),
    );
    settle(core, &mut [client]);
    let area = client.state.window.settings_area().unwrap();
    for _ in 0..50 {
        client.input(Input::Mouse {
            kind: MouseKind::ScrollDown,
            steps: 1,
            x: area.x as f32 + 3.5,
            y: area.y as f32 + 3.5,
            mods: Default::default(),
        });
    }
    settle(core, &mut [client]);
    assert!(
        text_of(&client.grid).contains("Your agents"),
        "{}",
        client.grid.text()
    );
}

/// A paste stays in the field. Another window sees the new runner only
/// after Save and an old edit can never put a removed runner back.
#[test]
fn state_runner_edits_are_private_and_cannot_restore_a_removed_runner() {
    let (_dir, mut core) = two_files();
    let mut a = StateClient::attach(&mut core, (150, 50));
    let mut b = StateClient::attach(&mut core, (150, 50));
    your_agents(&mut core, &mut a);
    your_agents(&mut core, &mut b);
    press(&mut a, Control::AddAgent);
    a.key(Key::Enter, false);
    settle(&mut core, &mut [&mut a, &mut b]);
    assert_eq!(
        a.grid.text().matches("Enter an agent name").count(),
        1,
        "show the error in the form only: {}",
        a.grid.text()
    );
    a.input(Input::Text("Quick review\rnot a command".into()));
    a.key(Key::Tab, false);
    a.typed("codex-quick");
    settle(&mut core, &mut [&mut a, &mut b]);
    assert!(a.grid.text().contains("Quick review"));
    assert!(!b.grid.text().contains("Quick review"));
    assert!(held(&b).unwrap().agents.is_empty());
    a.key(Key::Enter, false);
    settle(&mut core, &mut [&mut a, &mut b]);
    assert!(!a.grid.text().contains("Works like"), "{}", a.grid.text());
    assert_eq!(held(&b).unwrap().agents[0].name, "Quick review");
    assert_eq!(held(&b).unwrap().agents[0].command, "codex-quick");
    press(&mut a, Control::EditAgent(0));
    a.key(Key::Char('a'), true);
    a.typed("My draft");
    settle(&mut core, &mut [&mut a, &mut b]);
    assert!(!b.grid.text().contains("My draft"));
    press(&mut b, Control::RemoveAgent(0));
    settle(&mut core, &mut [&mut a, &mut b]);
    assert!(
        b.grid.text().contains("Remove Quick review?"),
        "{}",
        b.grid.text()
    );
    std::thread::sleep(crate::app::DIALOG_ARM);
    press_word(&mut b, "[Remove]");
    settle(&mut core, &mut [&mut a, &mut b]);
    assert!(held(&a).unwrap().agents.is_empty());
    a.key(Key::Enter, false);
    settle(&mut core, &mut [&mut a, &mut b]);
    assert!(held(&a).unwrap().agents.is_empty());
    assert!(
        a.grid.text().contains("Agents changed"),
        "{}",
        a.grid.text()
    );
    a.key(Key::Char('a'), true);
    a.key(Key::Char('c'), true);
    assert_eq!(a.copied.last().map(String::as_str), Some("My draft"));
    a.key(Key::Esc, false);
    settle(&mut core, &mut [&mut a, &mut b]);
    assert!(!a.grid.text().contains("My draft"));
    assert_eq!(buffer_text(&core, "notes.txt"), "one\ntwo\nthree\n");
}

/// Two windows turning the same agent off before either sees the
/// updated switch must not turn it back on.
#[test]
fn overlapping_agent_switch_presses_keep_the_choice_both_windows_made() {
    let (_dir, mut core) = two_files();
    let mut a = StateClient::attach(&mut core, (150, 50));
    let mut b = StateClient::attach(&mut core, (150, 50));
    your_agents(&mut core, &mut a);
    your_agents(&mut core, &mut b);
    for client in [&mut a, &mut b] {
        press(client, Control::ToggleAgent("codex".into()));
    }
    settle(&mut core, &mut [&mut a, &mut b]);
    for client in [&a, &b] {
        assert_eq!(held(client).unwrap().disabled, ["codex"]);
    }
    press(&mut a, Control::ToggleAgent("codex".into()));
    settle(&mut core, &mut [&mut a, &mut b]);
    assert!(held(&b).unwrap().disabled.is_empty());
}

#[test]
fn reconnecting_keeps_the_runner_draft_for_copy_and_never_resubmits_it() {
    let (_dir, mut core) = two_files();
    let mut first = StateClient::attach(&mut core, (150, 50));
    your_agents(&mut core, &mut first);
    press(&mut first, Control::AddAgent);
    first.typed("One runner");
    first.key(Key::Tab, false);
    first.typed("claude-ds");
    first.key(Key::Enter, false);
    let kept = first.state.kept();
    let mut back = StateClient::attach(&mut core, (150, 50));
    back.state = cellix_components::state::Client::resuming((150, 50), kept);
    settle(&mut core, &mut [&mut first, &mut back]);
    assert!(
        back.grid.text().contains("Connection lost"),
        "{}",
        back.grid.text()
    );
    back.key(Key::Enter, false);
    back.key(Key::Char('a'), true);
    back.key(Key::Char('c'), true);
    settle(&mut core, &mut [&mut first, &mut back]);
    assert_eq!(back.copied.last().map(String::as_str), Some("claude-ds"));
    assert_eq!(held(&first).unwrap().agents.len(), 1);
    assert_eq!(buffer_text(&core, "notes.txt"), "one\ntwo\nthree\n");
}

/// A command's keys are recorded in the window: pressed on its row, every key goes to Settings,
/// those of the window's own too, from the press itself and before the server has answered. Esc
/// gives up and the next keys are the window's again; Enter keeps them, and they work at once.
#[test]
fn a_state_window_records_a_commands_new_keys() {
    let (_dir, mut core) = two_files();
    let mut a = StateClient::attach(&mut core, (150, 50));
    settle(&mut core, &mut [&mut a]);
    let out = a.state.window.command(
        &mut a.state.replica,
        cellix_input::Command::OpenSettings,
        &*a.measure,
    );
    a.out(out.unwrap());
    settle_until(&mut core, &mut [&mut a], |c| held(c[0]).is_some());
    let rerun = (held(&a).unwrap().shortcuts.iter())
        .position(|s| s.name == "Tasks: Rerun Last Task")
        .expect("the command");
    a.typed("rerun");
    settle(&mut core, &mut [&mut a]);

    // Quick Open's key, sent before the server has answered the press on the row.
    press(&mut a, Control::Shortcut(rerun));
    assert!(a.state.recording_keys(), "from the press itself");
    a.key(Key::Char('p'), true);
    settle(&mut core, &mut [&mut a]);
    let recorded = |a: &StateClient| held(a).unwrap().recording.clone();
    assert_eq!(recorded(&a), Some((rerun, Some("Ctrl+P".into()))));
    assert!(a.grid.text().contains("Ctrl+P"), "{}", a.grid.text());
    a.key(Key::Esc, false);
    assert!(!a.state.recording_keys(), "given up here at once");
    settle(&mut core, &mut [&mut a]);
    assert_eq!(recorded(&a), None);
    assert!(held(&a).is_some(), "Settings stays open");
    assert!(!held(&a).unwrap().shortcuts[rerun].user, "nothing kept");

    press(&mut a, Control::Shortcut(rerun));
    a.input(Input::Key {
        key: Key::Char('y'),
        mods: Mods {
            ctrl: true,
            alt: true,
            ..Default::default()
        },
        repeat: false,
    });
    a.key(Key::Enter, false);
    settle(&mut core, &mut [&mut a]);
    let kept = &held(&a).unwrap().shortcuts[rerun];
    assert!(kept.user, "{kept:?}");
    assert_eq!(kept.keys, ["Ctrl+Alt+Y"]);
    assert_eq!(recorded(&a), None);
    let pressed = cellix_wire::key_event(
        Key::Char('y'),
        Mods {
            ctrl: true,
            alt: true,
            ..Default::default()
        },
    );
    assert_eq!(
        a.state.window.bindings.command(pressed),
        Some(cellix_input::Command::RerunLastTask),
        "the window's keys follow"
    );
}
