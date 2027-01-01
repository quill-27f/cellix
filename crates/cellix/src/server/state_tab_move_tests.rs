//! A file's tab dragged along its strip, onto a pane and beside one in a state window.
use super::state_harness::*;
use super::*;
use cellix_components::state::window::Hit;
use cellix_wire::{Input, Key, MouseKind};

const FILES: [&str; 3] = ["alpha.txt", "beta.rs", "gamma.txt"];

fn three() -> (tempfile::TempDir, Core) {
    let (dir, mut core) =
        core_with(&["gamma.txt", "beta.rs", "alpha.txt"].map(|name| (name, "one line\n")));
    let root = dunce::canonicalize(dir.path()).unwrap();
    for name in FILES {
        core.app_mut().open(&root.join(name)).unwrap();
    }
    (dir, core)
}

/// The first and last columns of the strip's tab of `name`.
fn tab(a: &StateClient, name: &str) -> (f32, f32) {
    let id = (a.state.replica.shell.tabs.iter().find(|t| t.path == name)).unwrap();
    let on = |x: &u16| matches!(a.state.window.hit(*x, 0), Some(Hit::Tab(i) | Hit::Close(i)) if i == id.id);
    let columns: Vec<u16> = (0..a.grid.width()).filter(on).collect();
    (f32::from(columns[0]), f32::from(*columns.last().unwrap()))
}

/// The files' tabs as they stand, from the left.
fn strip(a: &StateClient) -> Vec<String> {
    let mut at: Vec<(f32, String)> = (a.state.replica.shell.tabs.iter())
        .map(|t| (tab(a, &t.path).0, t.path.clone()))
        .collect();
    at.sort_by(|a, b| a.0.total_cmp(&b.0));
    at.into_iter().map(|(_, path)| path).collect()
}

fn mouse(a: &mut StateClient, kind: MouseKind, (x, y): (f32, f32)) {
    a.input(Input::Mouse {
        kind,
        x,
        y,
        steps: 1,
        mods: Default::default(),
    });
    a.draw();
}

#[test]
fn a_files_tab_is_dragged_to_another_place_in_a_state_window() {
    for pixels in [false, true] {
        let (_dir, mut core) = three();
        let mut a = StateClient::attach(&mut core, (140, 40));
        let mut b = StateClient::attach(&mut core, (140, 40));
        if pixels {
            a.measure = std::rc::Rc::new(cellix_render::FontMeasure::new(10, 20));
        }
        settle(&mut core, &mut [&mut a, &mut b]);
        a.draw();
        b.draw();
        assert_eq!(strip(&a), FILES);
        let (gamma, alpha) = (tab(&a, "gamma.txt").0 + 3.5, tab(&a, "alpha.txt").0 + 0.5);
        // A click is a click, and Esc leaves the tab where it was.
        mouse(&mut a, MouseKind::Left, (gamma, 0.5));
        mouse(&mut a, MouseKind::Up, (gamma, 0.5));
        assert_eq!(strip(&a), FILES);
        // Each press two columns on, as two within one are a double click, which maximizes.
        mouse(&mut a, MouseKind::Left, (gamma + 2.0, 0.5));
        mouse(&mut a, MouseKind::Drag, (alpha, 0.5));
        assert!(a.grid.text().contains("Drop to move the tab here"));
        a.key(Key::Esc, false);
        mouse(&mut a, MouseKind::Up, (alpha, 0.5));
        assert_eq!(strip(&a), FILES);
        // Let go, it stands there, in front.
        mouse(&mut a, MouseKind::Left, (gamma + 4.0, 0.5));
        mouse(&mut a, MouseKind::Drag, (alpha, 0.5));
        mouse(&mut a, MouseKind::Up, (alpha, 0.5));
        settle(&mut core, &mut [&mut a, &mut b]);
        a.draw();
        b.draw();
        assert_eq!(strip(&a), ["gamma.txt", "alpha.txt", "beta.rs"]);
        assert_eq!(a.label_of_active().as_deref(), Some("gamma.txt"));
        assert!(!a.grid.text().contains("Drop"), "{}", a.grid.text());
        // The other window keeps its own order, and a new one has the last.
        assert_eq!(strip(&b), FILES);
        let mut c = StateClient::attach(&mut core, (140, 40));
        settle(&mut core, &mut [&mut c]);
        c.draw();
        assert_eq!(strip(&c), ["gamma.txt", "alpha.txt", "beta.rs"]);
    }
}

#[test]
fn a_files_tab_dropped_on_a_pane_shows_there_or_beside_it_in_a_state_window() {
    let (_dir, mut core) = three();
    let mut a = StateClient::attach(&mut core, (160, 40));
    settle(&mut core, &mut [&mut a]);
    a.press_tab("gamma.txt");
    a.draw();
    let area = a.state.window.layout().panes[0];
    let row = f32::from(area.y + 10);
    let drop = |a: &mut StateClient, name: &str, x: u16, says: &str| {
        let from = tab(a, name).0 + 3.5;
        mouse(a, MouseKind::Left, (from, 0.5));
        mouse(a, MouseKind::Drag, (f32::from(x), row));
        assert!(a.grid.text().contains(says), "{says}: {}", a.grid.text());
        mouse(a, MouseKind::Up, (f32::from(x), row));
    };
    // On its right side it has a pane of its own there, and what showed it shows its neighbour.
    drop(&mut a, "gamma.txt", area.right() - 4, "Drop to split right");
    settle(&mut core, &mut [&mut a]);
    a.draw();
    let shown = |a: &StateClient| -> Vec<String> {
        let tabs = &a.state.replica.shell.tabs;
        let name = |id| tabs.iter().find(|t| Some(t.id) == id).unwrap().path.clone();
        (a.state.window.panes.iter()).map(|p| name(p.doc)).collect()
    };
    assert_eq!(shown(&a), ["beta.rs", "gamma.txt"]);
    assert_eq!(a.state.window.focus, 1);
    // In the middle of the other, it's shown there.
    let left = a.state.window.layout().panes[0];
    drop(
        &mut a,
        "alpha.txt",
        left.x + left.w / 2,
        "Drop to show it in this pane",
    );
    settle(&mut core, &mut [&mut a]);
    a.draw();
    assert_eq!(shown(&a)[0], "alpha.txt");
    assert_eq!(a.state.window.focus, 0);
}
