//! The map beside the code of a state window.
use super::state_harness::*;
use super::*;
use cellix_components::minimap;
use cellix_render::{FontMeasure, Paint, Strip, units};
use cellix_wire::{Input, MouseKind};
use std::rc::Rc;

const LINES: usize = 400;

fn code() -> String {
    (0..LINES)
        .map(|n| format!("fn line_{n}() {{ let word = {n}; }}\n"))
        .collect()
}

fn window(core: &mut Core, size: (u16, u16)) -> StateClient {
    let mut client = StateClient::attach_with_cell(core, size, cellix_wire::MINOR, Some((10, 20)));
    client.measure = Rc::new(FontMeasure::new(10, 20));
    settle(core, &mut [&mut client]);
    client.draw();
    settle(core, &mut [&mut client]);
    client.draw();
    client
}

fn bars(client: &StateClient) -> Vec<(i32, Vec<Strip>)> {
    let paint = client.grid.paint.iter();
    paint
        .filter_map(|p| match p {
            Paint::Strips { bounds, strips } => Some((bounds.y, strips.clone())),
            _ => None,
        })
        .collect()
}

fn mouse(client: &mut StateClient, kind: MouseKind, x: u16, y: u16) {
    client.input(Input::Mouse {
        kind,
        x: f32::from(x) + 0.5,
        y: f32::from(y) + 0.5,
        steps: 1,
        mods: Default::default(),
    });
    client.draw();
}

#[test]
fn a_state_window_maps_its_code_and_sends_again_only_what_changed() {
    let (dir, mut core) = core_with(&[("long.rs", &code())]);
    let root = dir.path().canonicalize().unwrap();
    let mut a = window(&mut core, (150, 40));
    settle_until(&mut core, &mut [&mut a], |c| {
        c[0].state.replica.shell.tabs.len() == 1
    });
    a.draw();
    settle(&mut core, &mut [&mut a]);
    a.draw();
    let before = bars(&a);
    assert!(!before.is_empty(), "{}", a.grid.text());
    let drawn: usize = before.iter().map(|(_, strips)| strips.len()).sum();
    assert!(drawn > before.len(), "a bar for each word");
    // In the colours of its words, more than one of them.
    let colours: std::collections::HashSet<_> = (before.iter())
        .flat_map(|(_, strips)| strips.iter().map(|s| s.color))
        .collect();
    assert!(colours.len() > 2, "{colours:?}");

    // The code stops short of it.
    let area = a.state.window.layout().panes[0];
    let track = area.right() - minimap::WIDTH;
    let x = units(f32::from(track));
    for paint in &a.grid.paint {
        if let Paint::Strips { bounds, .. } = paint {
            assert!(bounds.x >= x, "{bounds:?}");
        }
    }

    // A letter typed sends the row its line is on, and no other.
    let sent = a.down[0];
    a.typed("x");
    settle_until(&mut core, &mut [&mut a], |c| {
        // Where it's drawn is a picture behind, so what's held is looked at by a draw here.
        c[0].state.replica.shell.tabs[0].dirty
    });
    std::thread::sleep(Duration::from_millis(260));
    settle(&mut core, &mut [&mut a]);
    a.draw();
    let after = bars(&a);
    assert_eq!(before.len(), after.len());
    let differ = before.iter().zip(&after).filter(|(a, b)| a != b).count();
    assert!((1..=1).contains(&differ), "{differ} rows");
    let cost = a.down[0] - sent;
    assert!(cost < 4096, "{cost} bytes for a letter");

    // A press on it brings what it stands for to the middle of the pane, and a drag follows.
    let y = area.y + area.h - 2;
    mouse(&mut a, MouseKind::Left, track + 4, y);
    settle(&mut core, &mut [&mut a]);
    a.draw();
    let text = a.grid.text();
    assert!(text.contains("fn line_370"), "{text}");
    mouse(&mut a, MouseKind::Drag, track + 4, area.y);
    mouse(&mut a, MouseKind::Up, track + 4, area.y);
    settle(&mut core, &mut [&mut a]);
    a.draw();
    assert!(a.grid.text().contains("fn line_1()"), "{}", a.grid.text());

    // None in a pane too narrow for one, on cells, or where the settings say none.
    let narrow = window(&mut core, (100, 40));
    assert!(bars(&narrow).is_empty());
    let mut cells = StateClient::attach(&mut core, (150, 40));
    settle(&mut core, &mut [&mut cells]);
    cells.draw();
    assert!(bars(&cells).is_empty());
    drop(root);
}
