//! The command palette on both routes (#115 step 4): a frame window and a state window each
//! draw it with `cellix_components::palette`, and the same keys and presses filter it, move
//! its pick and run the command picked, the same on both.

use super::state_harness::*;
use super::*;
use cellix_render::{Rect, RegionKind, Rgb, UNIT};

/// A workspace with `main.rs` open, whose comments are `//`.
fn workspace() -> (tempfile::TempDir, Core) {
    core_with(&[("main.rs", "let a = 1;\nlet b = 2;\n")])
}

/// The palette's area on `grid`, from its region.
fn palette_area(grid: &Grid) -> Option<Rect> {
    use cellix_render::region::key;
    let key = key((std::mem::discriminant(&RegionKind::Menu), key("palette")));
    let region = (grid.regions().iter()).find(|r| r.kind == RegionKind::Menu && r.id == key)?;
    let b = region.bounds;
    Some(Rect::new(
        (b.x / UNIT) as u16,
        (b.y / UNIT) as u16,
        (b.w / UNIT) as u16,
        (b.h / UNIT) as u16,
    ))
}

/// What `area` shows: each cell's symbol and colours.
fn cells(grid: &Grid, area: Rect) -> Vec<(u16, u16, String, Rgb, Rgb)> {
    let mut cells = Vec::new();
    for y in area.y..area.bottom() {
        for x in area.x..area.right() {
            let c = grid.cell(x, y);
            cells.push((
                x - area.x,
                y - area.y,
                c.symbol.to_string(),
                c.style.fg,
                c.style.bg,
            ));
        }
    }
    cells
}

/// A region: its kind, key, label and state, and where it stands from a corner.
type Placed = (RegionKind, u64, Option<String>, u8, i32, i32, i32, i32);

/// Every region inside `area`, where it stands from the area's corner.
fn regions_in(grid: &Grid, area: Rect) -> Vec<Placed> {
    let (x, y) = (i32::from(area.x) * UNIT, i32::from(area.y) * UNIT);
    let (right, bottom) = (x + i32::from(area.w) * UNIT, y + i32::from(area.h) * UNIT);
    (grid.regions().iter())
        .filter(|r| r.bounds.x >= x && r.bounds.y >= y && r.bounds.x < right && r.bounds.y < bottom)
        .map(|r| {
            let b = r.bounds;
            (
                r.kind.clone(),
                // A row is known by its place in its own list, and a frame window's list
                // holds commands a state window's doesn't: rows are compared by where they
                // stand and what they show.
                if r.kind == RegionKind::ListRow {
                    0
                } else {
                    r.id
                },
                r.label.clone(),
                r.state,
                b.x - x,
                b.y - y,
                b.w,
                b.h,
            )
        })
        .collect()
}

/// The middle of the first place `words` stand on `grid`, in columns and rows.
fn middle_of(grid: &Grid, words: &str) -> (f32, f32) {
    for y in 0..grid.height() {
        let row: String = (0..grid.width())
            .map(|x| grid.cell(x, y).symbol.to_string())
            .collect();
        if let Some(at) = row.find(words) {
            let column = row[..at].chars().count() + words.chars().count() / 2;
            return (column as f32 + 0.5, f32::from(y) + 0.5);
        }
    }
    panic!("no {words} on the screen:\n{}", text_of(grid));
}

struct Both {
    _frame_dir: tempfile::TempDir,
    _state_dir: tempfile::TempDir,
    frame_core: Core,
    state_core: Core,
    frame: FrameClient,
    state: StateClient,
}

impl Both {
    fn new() -> Self {
        let size = (100, 30);
        let (frame_dir, mut frame_core) = workspace();
        let (state_dir, mut state_core) = workspace();
        let mut frame = FrameClient::attach(&mut frame_core, size);
        frame.settle(&mut frame_core);
        let mut state = StateClient::attach(&mut state_core, size);
        settle_until(&mut state_core, &mut [&mut state], |c| {
            text_of(&c[0].grid).contains("let b = 2;")
        });
        Self {
            _frame_dir: frame_dir,
            _state_dir: state_dir,
            frame_core,
            state_core,
            frame,
            state,
        }
    }

    fn input(&mut self, input: Input) {
        self.frame.send(&mut self.frame_core, input.clone());
        if matches!(
            input,
            Input::Mouse {
                kind: MouseKind::Move,
                ..
            }
        ) {
            // A frame window is drawn a pointer's move at the frame pace, not at once.
            self.frame_core.step(Instant::now() + FRAME_GAP);
            self.frame.take();
        }
        self.state.input(input);
        settle(&mut self.state_core, &mut [&mut self.state]);
    }

    fn key(&mut self, key: Key, mods: Mods) {
        self.input(Input::Key {
            key,
            mods,
            repeat: false,
        });
    }

    /// Ctrl+Shift+P in both.
    fn open(&mut self) {
        let mods = Mods {
            ctrl: true,
            shift: true,
            ..Mods::default()
        };
        self.key(Key::Char('p'), mods);
    }

    fn typed(&mut self, text: &str) {
        for c in text.chars() {
            self.key(Key::Char(c), Mods::default());
        }
    }

    fn mouse(&mut self, kind: MouseKind, (x, y): (f32, f32)) {
        self.input(Input::Mouse {
            kind,
            steps: 1,
            x,
            y,
            mods: Mods::default(),
        });
    }

    /// Asserts both windows show the same palette, cell for cell and region for region, in
    /// the same place, with the caret in its field, saying after what.
    fn same(&self, after: &str) {
        let frame = self.frame.mirror.grid();
        let state = &self.state.grid;
        let area = palette_area(frame)
            .unwrap_or_else(|| panic!("the frame's palette, after {after}:\n{}", text_of(frame)));
        assert_eq!(
            Some(area),
            palette_area(state),
            "where the palette stands, after {after}:\n{}",
            text_of(state)
        );
        assert_eq!(
            cells(frame, area),
            cells(state, area),
            "the palette's cells, after {after}:\nframe\n{}\nstate\n{}",
            text_of(frame),
            text_of(state)
        );
        assert_eq!(
            regions_in(frame, area),
            regions_in(state, area),
            "the palette's regions, after {after}"
        );
        assert_eq!(frame.cursor, state.cursor, "the caret, after {after}");
        assert_eq!(self.state_core.grid_draws(), 0, "after {after}");
        assert!(
            self.state.state.problems.is_empty(),
            "{:?}",
            self.state.state.problems
        );
    }

    fn closed(&self, after: &str) {
        assert_eq!(
            palette_area(self.frame.mirror.grid()),
            None,
            "frame, {after}"
        );
        assert_eq!(palette_area(&self.state.grid), None, "state, {after}");
    }
}

/// Ctrl+Shift+P opens the same palette in both windows; what's typed filters it the same,
/// with the same letters picked out, the field's caret where the person put it and Down
/// moving the pick the same; pointing at a row lights it, Esc and a press outside close it,
/// and a press on a row runs its command on the file in front in both, which comes back
/// first, under RECENTLY USED, when the palette opens again.
#[test]
fn the_palette_is_the_same_on_frames_and_on_state() {
    let mut both = Both::new();
    both.open();
    let shown = text_of(&both.state.grid);
    assert!(shown.contains("Type to search"), "{shown}");

    both.typed("toggle comment");
    both.same("typing toggle comment");
    assert!(text_of(&both.state.grid).contains("Edit: Toggle Comment"));

    both.key(Key::Left, Mods::default());
    both.key(Key::Left, Mods::default());
    both.same("moving the field's caret");

    // With nothing typed the lists differ: a frame window lists what its server can run now,
    // which a state window doesn't know. What's typed here fits the same commands on both.
    both.key(Key::End, Mods::default());
    for _ in 0.."toggle comment".len() {
        both.key(Key::Backspace, Mods::default());
    }
    both.typed("duplicate line");
    both.same("typing duplicate line");
    both.key(Key::Down, Mods::default());
    both.same("Down");

    let row = middle_of(both.frame.mirror.grid(), "Edit: Duplicate Line");
    both.mouse(MouseKind::Move, row);
    both.same("pointing at Edit: Duplicate Line");

    both.key(Key::Esc, Mods::default());
    both.closed("after Esc");

    both.open();
    both.mouse(MouseKind::Left, (1.5, 28.5));
    both.closed("after a press outside");

    both.open();
    both.typed("toggle comment");
    let row = middle_of(both.frame.mirror.grid(), "Edit: Toggle Comment");
    both.mouse(MouseKind::Left, row);
    both.mouse(MouseKind::Up, row);
    both.closed("after a press on Toggle Comment");
    settle_until(&mut both.state_core, &mut [&mut both.state], |c| {
        text_of(&c[0].grid).contains("// let a = 1;")
    });
    for core in [&both.frame_core, &both.state_core] {
        assert_eq!(buffer_text(core, "main.rs"), "// let a = 1;\nlet b = 2;\n");
    }

    both.open();
    let (frame, state) = (text_of(both.frame.mirror.grid()), text_of(&both.state.grid));
    for (route, shown) in [("frame", &frame), ("state", &state)] {
        let lines: Vec<&str> = shown.lines().collect();
        let at = (lines.iter())
            .position(|l| l.contains("RECENTLY USED"))
            .unwrap_or_else(|| panic!("{route}: no RECENTLY USED\n{shown}"));
        assert!(
            lines[at + 1].contains("Edit: Toggle Comment"),
            "{route}\n{shown}"
        );
        assert!(lines[at + 2].contains("OTHER COMMANDS"), "{route}\n{shown}");
    }
}
