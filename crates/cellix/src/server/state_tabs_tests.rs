//! The tab strip on both routes (#115 step 4): a frame window and a state window each draw
//! the strip with `cellix_components::tabs`, and the same pointer actions leave the same row,
//! the same regions and the same workspace.

use super::state_harness::*;
use super::*;
use cellix_render::{Rect, RegionKind, UNIT};

/// What the tab row shows from column `x`, `w` columns of it.
fn row(grid: &Grid, x: u16, w: u16) -> String {
    (x..x + w)
        .map(|c| grid.cell(c, 0).symbol.as_str().to_string())
        .collect()
}

/// Each tab's region, from column `x` of the row: its id, label, state, and where it stands
/// from there, in the grid's units.
fn tabs_from(grid: &Grid, x: u16) -> Vec<(u64, String, u8, i32, i32)> {
    let shift = i32::from(x) * UNIT;
    (grid.regions().iter())
        .filter(|r| matches!(r.kind, RegionKind::Tab { .. }))
        .map(|r| {
            let label = r.label.clone().unwrap_or_default();
            (r.id, label, r.state, r.bounds.x - shift, r.bounds.w)
        })
        .collect()
}

/// The column a tab's region starts at and how many it takes, from column `x` of the row.
fn columns_of(grid: &Grid, x: u16, label: &str) -> (u16, u16) {
    let (.., at, w) = (tabs_from(grid, x).into_iter())
        .find(|t| t.1 == label)
        .unwrap_or_else(|| panic!("no tab {label}: {:?}", tabs_from(grid, x)));
    let unit = UNIT;
    ((at / unit) as u16, (w / unit) as u16)
}

struct Both {
    frame_dir: tempfile::TempDir,
    state_dir: tempfile::TempDir,
    frame_core: Core,
    state_core: Core,
    frame: FrameClient,
    state: StateClient,
    /// The frame window's tab row: where its strip starts and how wide it is. The state
    /// window's strip is as wide, after its tree.
    area: Rect,
    /// Where the state window's strip starts.
    at: u16,
}

impl Both {
    fn new(names: &[String]) -> Self {
        let files: Vec<(&str, &str)> = names.iter().map(|n| (n.as_str(), "text\n")).collect();
        let (frame_dir, mut frame_core) = core_with(&files);
        let (state_dir, mut state_core) = core_with(&files);
        let mut frame = FrameClient::attach(&mut frame_core, (100, 30));
        frame.settle(&mut frame_core);
        let area = frame_core.app_mut().tab_row();
        // A state window whose strip, after its tree, is as wide as the frame window's.
        use cellix_components::tree::{COMPACT_WIDTH, LEAST_WIDTH, WIDTH};
        let tree = |w: u16| match w {
            w if w < COMPACT_WIDTH => 0,
            w => (w / 4).clamp(LEAST_WIDTH, WIDTH),
        };
        // Its row has what stands at the window's top right after the strip, as the frame's
        // row has, which `tab_row` leaves out.
        const CORNER: u16 = 12;
        let width = (area.w..area.w + CORNER + 2 * WIDTH)
            .find(|w| w - tree(*w) == area.w + CORNER)
            .expect("a width for the strip");
        let mut state = StateClient::attach(&mut state_core, (width, 30));
        settle(&mut state_core, &mut [&mut state]);
        let replica = &state.state.replica;
        let tabs = (state.state.window).file_strip(replica, &cellix_render::CellMeasure);
        assert_eq!(tabs.w, area.w, "the state window's strip");
        Self {
            frame_dir,
            state_dir,
            frame_core,
            state_core,
            frame,
            state,
            area,
            at: tabs.x,
        }
    }

    /// The same pointer action at column `x` of the strip, on both.
    fn mouse(&mut self, kind: MouseKind, x: u16) {
        let input = |x: u16| Input::Mouse {
            kind,
            steps: 1,
            x: f32::from(x) + 0.5,
            y: 0.5,
            mods: Mods::default(),
        };
        self.frame
            .send(&mut self.frame_core, input(self.area.x + x));
        if kind == MouseKind::Move {
            // A frame window is drawn a pointer's move at the frame pace, not at once.
            self.frame_core.step(Instant::now() + FRAME_GAP);
            self.frame.take();
        }
        self.state.input(input(self.at + x));
        settle(&mut self.state_core, &mut [&mut self.state]);
    }

    fn press(&mut self, x: u16) {
        self.mouse(MouseKind::Left, x);
        self.mouse(MouseKind::Up, x);
    }

    /// Asserts both rows, regions and workspaces are the same, saying after what.
    fn same(&self, after: &str) {
        let frame = self.frame.mirror.grid();
        let state = &self.state.grid;
        assert_eq!(
            row(frame, self.area.x, self.area.w),
            row(state, self.at, self.area.w),
            "the row, after {after}"
        );
        assert_eq!(
            tabs_from(frame, self.area.x),
            tabs_from(state, self.at),
            "the tabs' regions, after {after}"
        );
        let open = |core: &Core| -> Vec<String> {
            let shell = core.app().state_shell();
            shell.tabs.iter().map(|t| t.label.clone()).collect()
        };
        assert_eq!(
            open(&self.frame_core),
            open(&self.state_core),
            "the files open, after {after}"
        );
        assert_eq!(self.state_core.grid_draws(), 0, "after {after}");
        assert!(
            self.state.state.problems.is_empty(),
            "{:?}",
            self.state.state.problems
        );
    }
}

/// More files open than the row holds: both windows show the same tabs, the same chips for
/// those out of view and the same regions; pointing at a tab, pressing one behind, turning the
/// strip with the wheel and pressing a tab's × do the same on both; the state route draws no
/// grid on the server.
#[test]
fn the_tab_strip_is_the_same_on_frames_and_on_state() {
    let names: Vec<String> = (0..12).map(|i| format!("file-{i:02}.txt")).collect();
    let mut both = Both::new(&names);
    both.same("opening");
    let strip = row(both.frame.mirror.grid(), both.area.x, both.area.w);
    assert!(strip.contains("more"), "too many to fit: {strip}");

    // The pointer over a tab behind the one in front.
    let tabs = tabs_from(both.frame.mirror.grid(), both.area.x);
    let behind = (tabs.iter())
        .find(|t| t.2 & cellix_render::region::SELECTED == 0)
        .map(|t| t.1.clone())
        .expect("a tab behind");
    let (at, _) = columns_of(both.frame.mirror.grid(), both.area.x, &behind);
    both.mouse(MouseKind::Move, at + 2);
    both.same("pointing at a tab");

    // A press there brings it to the front.
    both.press(at + 2);
    both.same("pressing a tab");

    // The wheel over the row turns the strip on.
    both.mouse(MouseKind::ScrollDown, 4);
    both.same("turning the strip");

    // A press on a tab's × closes that file.
    let (at, w) = columns_of(both.frame.mirror.grid(), both.area.x, &behind);
    both.press(at + w - 2);
    both.same("closing a tab");
    let gone = |dir: &tempfile::TempDir| dir.path().join(&behind).exists();
    assert!(
        gone(&both.frame_dir) && gone(&both.state_dir),
        "closed, not deleted"
    );
    let open: Vec<String> = (both.state_core.app().state_shell().tabs.iter())
        .map(|t| t.label.clone())
        .collect();
    assert!(!open.contains(&behind), "{behind} closed: {open:?}");
}
