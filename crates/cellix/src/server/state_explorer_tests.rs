//! The Explorer's tree on both routes (#115 step 4): a frame window and a state window each
//! draw it with `cellix_components::tree`, and the same presses leave the same rows, the same
//! regions and the same workspace.

use super::state_harness::*;
use super::*;
use cellix_render::{Rect, RegionKind, UNIT};

const FILES: [(&str, &str); 5] = [
    ("src/main.rs", "fn main() {}\n"),
    ("src/lib.rs", "\n"),
    ("docs/guide.md", "# Guide\n"),
    ("notes.txt", "one\n"),
    ("readme.md", "# Project\n"),
];

/// A workspace named `project` with `FILES`, `notes.txt` open.
fn workspace() -> (tempfile::TempDir, Core) {
    let dir = tempfile::tempdir().unwrap();
    let root = dunce::canonicalize(dir.path()).unwrap().join("project");
    for (name, text) in FILES {
        let path = root.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    let mut app = App::new(root.clone(), (100, 30));
    app.open(&root.join("notes.txt")).unwrap();
    (dir, Core::new(app, None))
}

/// The cells of `area`'s row `row`, as text.
fn row(grid: &Grid, area: Rect, row: u16) -> String {
    (area.x..area.right())
        .map(|c| grid.cell(c, area.y + row).symbol.as_str().to_string())
        .collect()
}

/// Each row's region in `area`: its label, state, and where it stands from the area's corner,
/// in the grid's units.
fn rows_in(grid: &Grid, area: Rect) -> Vec<(String, u8, i32, i32, i32, i32)> {
    let (x, y) = (i32::from(area.x) * UNIT, i32::from(area.y) * UNIT);
    let inside = |r: &&cellix_render::Region| {
        r.bounds.x >= x
            && r.bounds.y >= y
            && r.bounds.x < x + i32::from(area.w) * UNIT
            && r.bounds.y < y + i32::from(area.h) * UNIT
    };
    (grid.regions().iter())
        .filter(|r| r.kind == RegionKind::ListRow)
        .filter(inside)
        .map(|r| {
            let label = r.label.clone().unwrap_or_default();
            let b = r.bounds;
            (label, r.state, b.x - x, b.y - y, b.w, b.h)
        })
        .collect()
}

struct Both {
    _frame_dir: tempfile::TempDir,
    _state_dir: tempfile::TempDir,
    frame_core: Core,
    state_core: Core,
    frame: FrameClient,
    state: StateClient,
    /// Where each window's tree stands.
    frame_area: Rect,
    state_area: Rect,
}

impl Both {
    fn new() -> Self {
        let (frame_dir, mut frame_core) = workspace();
        let (state_dir, mut state_core) = workspace();
        let mut frame = FrameClient::attach(&mut frame_core, (100, 30));
        frame.settle(&mut frame_core);
        let frame_area = (frame_core.app_mut().tree_area()).expect("the frame window's tree");
        let mut state = StateClient::attach(&mut state_core, (100, 30));
        settle(&mut state_core, &mut [&mut state]);
        let state_area = (state.state.window.layout().tree).expect("the state window's tree");
        assert_eq!(frame_area.w, state_area.w, "the trees' widths");
        Self {
            _frame_dir: frame_dir,
            _state_dir: state_dir,
            frame_core,
            state_core,
            frame,
            state,
            frame_area,
            state_area,
        }
    }

    /// The row of the frame window's tree that shows `name`.
    fn row_of(&self, name: &str) -> u16 {
        let grid = self.frame.mirror.grid();
        (0..self.frame_area.h)
            .find(|r| row(grid, self.frame_area, *r).contains(name))
            .unwrap_or_else(|| panic!("no row shows {name}"))
    }

    /// The same pointer action on row `r` of both trees, four columns in.
    fn mouse(&mut self, kind: MouseKind, r: u16) {
        self.mouse_with(kind, r, Mods::default());
    }

    fn mouse_with(&mut self, kind: MouseKind, r: u16, mods: Mods) {
        let input = |area: Rect| Input::Mouse {
            kind,
            steps: 1,
            x: f32::from(area.x + 4) + 0.5,
            y: f32::from(area.y + r) + 0.5,
            mods,
        };
        self.frame
            .send(&mut self.frame_core, input(self.frame_area));
        if kind == MouseKind::Move {
            // A frame window is drawn a pointer's move at the frame pace, not at once.
            self.frame_core.step(Instant::now() + FRAME_GAP);
            self.frame.take();
        }
        self.state.input(input(self.state_area));
        settle(&mut self.state_core, &mut [&mut self.state]);
    }

    fn press(&mut self, name: &str) {
        self.press_with(name, Mods::default());
    }

    fn press_with(&mut self, name: &str, mods: Mods) {
        let r = self.row_of(name);
        self.mouse_with(MouseKind::Left, r, mods);
        self.mouse_with(MouseKind::Up, r, mods);
    }

    /// Asserts both trees show the same rows and regions, and both workspaces have the same
    /// files open with the same one in front, saying after what.
    fn same(&self, after: &str) {
        let frame = self.frame.mirror.grid();
        let state = &self.state.grid;
        // The tree's rows: down to the Timeline at the foot of a frame window's Explorer,
        // which a state window doesn't have yet.
        let tree = (0..self.frame_area.h)
            .find(|r| row(frame, self.frame_area, *r).contains("TIMELINE"))
            .unwrap_or(self.frame_area.h)
            .min(self.state_area.h);
        for r in 0..tree {
            assert_eq!(
                row(frame, self.frame_area, r),
                row(state, self.state_area, r),
                "the tree's row {r}, after {after}"
            );
        }
        let shown = |area: Rect| Rect { h: tree, ..area };
        assert_eq!(
            rows_in(frame, shown(self.frame_area)),
            rows_in(state, shown(self.state_area)),
            "the rows' regions, after {after}"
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
        let front = (self.frame_core.app().state_shell().active)
            .and_then(|id| {
                let shell = self.frame_core.app().state_shell();
                shell.tabs.into_iter().find(|t| t.id == id)
            })
            .map(|t| t.label);
        assert_eq!(
            front,
            self.state.label_of_active(),
            "the file in front, after {after}"
        );
        assert_eq!(self.state_core.grid_draws(), 0, "after {after}");
        assert!(
            self.state.state.problems.is_empty(),
            "{:?}",
            self.state.state.problems
        );
    }
}

/// The workspace's folders and files: both windows show the same header and rows, with the
/// same regions; pressing a folder opens it with what it holds under it, pointing at a row
/// lights it, pressing a file in it opens that file in front, and Ctrl and Shift choose rows
/// together without opening any, the same on both; the state route draws no grid on the
/// server.
#[test]
fn the_explorer_tree_is_the_same_on_frames_and_on_state() {
    let mut both = Both::new();
    both.same("opening");
    let head = row(both.frame.mirror.grid(), both.frame_area, 0);
    assert!(head.contains("PROJECT"), "the header: {head}");

    both.press("src");
    both.same("opening a folder");
    let main = both.row_of("main.rs");
    assert!(main > both.row_of("src"), "src's files under it");

    both.mouse(MouseKind::Move, main);
    both.same("pointing at a row");

    both.press("main.rs");
    both.same("opening a file");
    assert_eq!(both.state.label_of_active().as_deref(), Some("main.rs"));

    let ctrl = Mods {
        ctrl: true,
        ..Mods::default()
    };
    both.press_with("notes.txt", ctrl);
    both.same("choosing another row with Ctrl");
    let shift = Mods {
        shift: true,
        ..Mods::default()
    };
    both.press_with("docs", shift);
    both.same("choosing a range with Shift");
    let chosen = |grid: &Grid, area: Rect| -> Vec<String> {
        (rows_in(grid, area).into_iter())
            .filter(|r| r.1 & cellix_render::region::SELECTED != 0)
            .map(|r| r.0)
            .collect()
    };
    assert_eq!(
        chosen(&both.state.grid, both.state_area),
        ["docs", "src", "lib.rs", "main.rs", "notes.txt"],
        "from notes.txt, Ctrl's row, up to docs"
    );
}
