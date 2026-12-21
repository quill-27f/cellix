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
fn press(client: &mut StateClient, control: Control) {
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
