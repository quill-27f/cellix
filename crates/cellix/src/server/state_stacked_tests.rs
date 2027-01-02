//! The side pane under the file in a state window with no room for the two side by side, as on
//! frames.
use super::state_harness::*;
use super::*;

fn mouse(kind: MouseKind, (x, y): (u16, u16)) -> Input {
    Input::Mouse {
        kind,
        x: f32::from(x) + 0.5,
        y: f32::from(y) + 0.5,
        steps: 1,
        mods: Default::default(),
    }
}

/// Everything over the status row, a row a line, right of the views' own columns: those are
/// drawn otherwise in cells on frames (#514).
fn above(grid: &Grid) -> Vec<String> {
    let views = if grid.width() < 70 { 0 } else { 4 };
    let row = |row: &str| row.chars().skip(views).collect::<String>();
    let rows: Vec<String> = (grid.text().lines())
        .map(|r| row(r).trim_end().into())
        .collect();
    rows[..usize::from(grid.height()) - 1].to_vec()
}

/// The row that names the program, and the column its name starts at.
fn strip(grid: &Grid) -> (u16, u16) {
    let text = grid.text();
    (text.lines().enumerate())
        .find_map(|(y, row)| {
            let at = row.find("Claude Code")?;
            Some((row[..at].chars().count() as u16, y as u16))
        })
        .unwrap_or_else(|| panic!("no pane:\n{text}"))
}

/// The pane, its row of tabs, the icons and the files' row stand where the frame's do.
#[test]
fn the_side_pane_stands_under_the_file_as_it_does_on_frames() {
    for size in [
        (64u16, 40u16),
        (72, 24),
        (79, 30),
        (83, 30),
        (87, 17),
        (100, 30),
    ] {
        let (_dir, mut core) = two_files();
        core.app_mut().start_stand_in("Claude Code", "cat");
        let mut state = StateClient::attach(&mut core, size);
        settle(&mut core, &mut [&mut state]);
        // The sidebar's button is at the start of the files' row where there are no views.
        state.state.window.foot.framed = size.0 < 70;
        state.draw();
        let mut frame = FrameClient::attach(&mut core, size);
        frame.settle(&mut core);
        let frames = frame.mirror.grid();
        assert_eq!(above(&state.grid), above(frames), "{size:?}");
        let under = strip(&state.grid).1 > 0;
        assert_eq!(under, size.0 < 88, "{size:?}\n{}", state.grid.text());
    }
}

/// Its line drags as the frame's does, and each side keeps its least.
#[test]
fn dragging_the_line_over_a_stacked_pane_gives_it_the_frames_rows() {
    let size = (72u16, 40u16);
    for to in [30u16, 12, 1, 38] {
        let (_dir, mut core) = two_files();
        core.app_mut().start_stand_in("Claude Code", "cat");
        let mut state = StateClient::attach(&mut core, size);
        settle(&mut core, &mut [&mut state]);
        state.draw();
        let (_, top) = strip(&state.grid);
        let steps = [
            (MouseKind::Left, top - 1),
            (MouseKind::Drag, to),
            (MouseKind::Up, to),
        ];
        for (kind, y) in steps {
            state.input(mouse(kind, (40, y)));
        }
        settle(&mut core, &mut [&mut state]);
        state.draw();
        let mut frame = FrameClient::attach(&mut core, size);
        frame.settle(&mut core);
        for (kind, y) in steps {
            frame.send(&mut core, mouse(kind, (40, y)));
        }
        frame.settle(&mut core);
        assert_ne!(strip(&state.grid).1, top, "to {to}");
        assert_eq!(strip(&state.grid), strip(frame.mirror.grid()), "to {to}");
    }
}

/// The button at the top right puts the pane away and brings it back.
#[test]
fn the_panel_button_of_a_narrow_window_shows_and_hides_the_pane() {
    let (_dir, mut core) = two_files();
    core.app_mut().start_stand_in("Claude Code", "cat");
    let mut a = StateClient::attach(&mut core, (72, 40));
    settle(&mut core, &mut [&mut a]);
    a.draw();
    let shown = above(&a.grid);
    let toggle = (72 - 3, 0);
    for want in [false, true, false] {
        a.input(mouse(MouseKind::Left, toggle));
        a.input(mouse(MouseKind::Up, toggle));
        settle(&mut core, &mut [&mut a]);
        a.draw();
        let now = above(&a.grid);
        assert_eq!(now.iter().any(|row| row.contains("Claude Code")), want);
        assert_eq!(now == shown, want, "{}", a.grid.text());
    }
}

/// A tab of the pane dragged over the file's lower half puts the pane under the file, and to the
/// window's edge back beside it, as on frames. The next window opens with it there.
#[test]
fn a_state_windows_pane_is_dragged_under_its_file_and_back() {
    use super::state_harness::{Input, Mods, MouseKind};
    let (_dir, mut core) = core_with(&[("a.txt", "one\ntwo\n")]);
    let mut a = StateClient::attach(&mut core, (150, 44));
    settle(&mut core, &mut [&mut a]);
    let window = &mut a.state.window;
    let show = cellix_input::Command::ShowComments;
    let out = window.command(&mut a.state.replica, show, &*a.measure);
    a.out(out.unwrap());
    settle(&mut core, &mut [&mut a]);
    let mouse = |a: &mut StateClient, kind, (x, y): (u16, u16)| {
        a.input(Input::Mouse {
            kind,
            x: f32::from(x),
            y: f32::from(y),
            mods: Mods::default(),
            steps: 1,
        });
        a.draw();
    };
    let side = |a: &StateClient| a.state.window.layout().side.unwrap();
    assert!(!side(&a).under);
    let tab = |a: &StateClient| (side(a).tabs.x + 5, side(a).tabs.y);
    let low = (60, 34);

    // Escape leaves it where it was.
    let from = tab(&a);
    mouse(&mut a, MouseKind::Left, from);
    mouse(&mut a, MouseKind::Drag, low);
    assert!(
        a.grid
            .text()
            .contains("Drop to put the pane under the file"),
        "{}",
        a.grid.text()
    );
    a.key(Key::Esc, false);
    mouse(&mut a, MouseKind::Up, low);
    assert!(!side(&a).under);

    mouse(&mut a, MouseKind::Left, from);
    mouse(&mut a, MouseKind::Drag, low);
    mouse(&mut a, MouseKind::Up, low);
    settle(&mut core, &mut [&mut a]);
    assert!(side(&a).under && side(&a).tabs.y > 10);
    let layout = a.state.window.layout();
    assert_eq!(
        layout.tree.unwrap().bottom(),
        43,
        "the sidebar runs to the foot"
    );
    assert!(!a.grid.text().contains("Drop"), "{}", a.grid.text());

    // The next window finds it there.
    let mut b = StateClient::attach(&mut core, (150, 44));
    settle(&mut core, &mut [&mut a, &mut b]);
    let window = &mut b.state.window;
    let out = window.command(&mut b.state.replica, show, &*b.measure);
    b.out(out.unwrap());
    settle(&mut core, &mut [&mut a, &mut b]);
    assert!(side(&b).under);

    let from = tab(&a);
    mouse(&mut a, MouseKind::Left, from);
    mouse(&mut a, MouseKind::Drag, (148, 12));
    assert!(
        a.grid
            .text()
            .contains("Drop to put the pane back on the right"),
        "{}",
        a.grid.text()
    );
    mouse(&mut a, MouseKind::Up, (148, 12));
    assert!(!side(&a).under);
}
