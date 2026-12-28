//! The workspace's question on both routes (#115 step 4): a frame window and a state window
//! each draw it with `cellix_components::dialog`, and the same keys and presses pick and
//! answer it the same.

use super::state_harness::*;
use super::*;
use cellix_render::{Rect, RegionKind, Rgb, UNIT};

/// A workspace with `notes.txt` open and edited, unsaved.
fn workspace() -> (tempfile::TempDir, Core) {
    let (dir, mut core) = core_with(&[("notes.txt", "one\n")]);
    let notes = core.app().state_shell().active.unwrap();
    core.app_mut().state_edit(notes, 0, 0, "x").unwrap();
    (dir, core)
}

/// The dialog's area on `grid`, from its region.
fn dialog_area(grid: &Grid) -> Option<Rect> {
    let region = (grid.regions().iter()).find(|r| r.kind == RegionKind::Dialog)?;
    let b = region.bounds;
    Some(Rect::new(
        (b.x / UNIT) as u16,
        (b.y / UNIT) as u16,
        (b.w / UNIT) as u16,
        (b.h / UNIT) as u16,
    ))
}

/// What `area` shows: each cell's symbol and colours, but for the corners, which keep what's
/// behind the dialog.
fn cells(grid: &Grid, area: Rect) -> Vec<(u16, u16, String, Rgb, Rgb)> {
    let mut cells = Vec::new();
    for y in area.y..area.bottom() {
        for x in area.x..area.right() {
            let edge_x = x == area.x || x + 1 == area.right();
            let edge_y = y == area.y || y + 1 == area.bottom();
            if edge_x && edge_y {
                continue;
            }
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

/// A region: its kind, label and state, and where it stands from a corner.
type Placed = (RegionKind, Option<String>, u8, i32, i32, i32, i32);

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
    panic!("no {words} on the screen");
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
        Self::sized((100, 30))
    }

    /// Both windows `size` cells.
    fn sized(size: (u16, u16)) -> Self {
        let (frame_dir, mut frame_core) = workspace();
        let (state_dir, mut state_core) = workspace();
        let mut frame = FrameClient::attach(&mut frame_core, size);
        frame.settle(&mut frame_core);
        let mut state = StateClient::attach(&mut state_core, size);
        settle(&mut state_core, &mut [&mut state]);
        Self {
            _frame_dir: frame_dir,
            _state_dir: state_dir,
            frame_core,
            state_core,
            frame,
            state,
        }
    }

    /// Closes the edited file in each workspace, which asks whether to save it, and waits
    /// for each window to show the question.
    fn ask(&mut self) {
        self.frame_core
            .app_mut()
            .run(cellix_input::Command::CloseTab);
        self.state.key(Key::Char('w'), true);
        let deadline = Instant::now() + Duration::from_secs(60);
        while dialog_area(self.frame.mirror.grid()).is_none() {
            assert!(Instant::now() < deadline, "the frame window never asked");
            self.frame.settle(&mut self.frame_core);
        }
        settle_until(&mut self.state_core, &mut [&mut self.state], |c| {
            dialog_area(&c[0].grid).is_some()
        });
    }

    fn mouse(&mut self, kind: MouseKind, (x, y): (f32, f32)) {
        let input = Input::Mouse {
            kind,
            steps: 1,
            x,
            y,
            mods: Mods::default(),
        };
        self.frame.send(&mut self.frame_core, input.clone());
        if kind == MouseKind::Move {
            // A frame window is drawn a pointer's move at the frame pace, not at once.
            self.frame_core.step(Instant::now() + FRAME_GAP);
            self.frame.take();
        }
        self.state.input(input);
        settle(&mut self.state_core, &mut [&mut self.state]);
    }

    /// Presses the button that says `words` in each window, where each shows it.
    fn press(&mut self, words: &str) {
        let at = middle_of(self.frame.mirror.grid(), words);
        assert_eq!(
            at,
            middle_of(&self.state.grid, words),
            "where {words} stands"
        );
        self.mouse(MouseKind::Left, at);
        self.mouse(MouseKind::Up, at);
    }

    fn key(&mut self, key: Key) {
        self.frame.key(&mut self.frame_core, key, false);
        self.state.key(key, false);
        settle(&mut self.state_core, &mut [&mut self.state]);
    }

    /// Asserts both windows show the same dialog, cell for cell and region for region, in
    /// the same place, saying after what.
    fn same(&self, after: &str) {
        let frame = self.frame.mirror.grid();
        let state = &self.state.grid;
        let area = dialog_area(frame).unwrap_or_else(|| panic!("the frame's dialog, {after}"));
        assert_eq!(
            Some(area),
            dialog_area(state),
            "where the dialog stands, after {after}"
        );
        assert_eq!(
            cells(frame, area),
            cells(state, area),
            "the dialog's cells, after {after}"
        );
        assert_eq!(
            regions_in(frame, area),
            regions_in(state, area),
            "the dialog's regions, after {after}"
        );
        assert_eq!(
            state.caret, None,
            "no caret under the dialog, after {after}"
        );
        assert_eq!(self.state_core.grid_draws(), 0, "after {after}");
        assert!(
            self.state.state.problems.is_empty(),
            "{:?}",
            self.state.state.problems
        );
    }
}

/// Closing a file with unsaved changes asks the same question in both windows, in the same
/// dialog: pointing at a button lights it, Right moves the pick, and pressing Don't Save
/// answers it, closing the file without saving it, the same on both; the state route draws
/// no grid on the server.
#[test]
fn the_question_is_the_same_on_frames_and_on_state() {
    let mut both = Both::new();
    both.ask();
    both.same("asking");
    let text = text_of(&both.state.grid);
    assert!(text.contains("Save changes to notes.txt?"), "{text}");

    let dont = middle_of(both.frame.mirror.grid(), "[Don't Save]");
    both.mouse(MouseKind::Move, dont);
    both.same("pointing at Don't Save");

    both.key(Key::Right);
    both.same("moving the pick with Right");

    both.press("[Don't Save]");
    settle_until(&mut both.state_core, &mut [&mut both.state], |c| {
        dialog_area(&c[0].grid).is_none()
    });
    both.frame.settle(&mut both.frame_core);
    assert_eq!(
        dialog_area(both.frame.mirror.grid()),
        None,
        "answered on frames"
    );
    for core in [&both.frame_core, &both.state_core] {
        assert!(core.app().state_shell().tabs.is_empty(), "notes.txt closed");
        let root = core.app().workspace.root().to_path_buf();
        let kept = std::fs::read_to_string(root.join("notes.txt")).unwrap();
        assert_eq!(kept, "one\n", "not saved");
    }
}

/// At 20 columns the Save question's three buttons don't fit its row: each window shows the
/// same dialog with Cancel alone, kept as the safe answer, so a press on its C cancels and
/// n, which would be the Don't Save left out, answers nothing. Before, the buttons were laid
/// over each other from column 0 and a press on the C drawn there landed on Don't Save,
/// which threw the edit away (Codex's batch 8 review, 2).
#[test]
fn at_twenty_columns_a_press_lands_on_the_button_drawn_there() {
    let mut both = Both::sized((20, 30));
    both.ask();
    both.same("asking at 20 columns");
    let dirty = |core: &Core| {
        let shell = core.app().state_shell();
        (shell.tabs.iter()).any(|t| t.label == "notes.txt" && t.dirty)
    };
    let area = dialog_area(&both.state.grid).unwrap();
    let row = |grid: &Grid, y: u16| -> String {
        (area.x..area.right())
            .map(|x| grid.cell(x, y).symbol.to_string())
            .collect()
    };
    let (_, y) = middle_of(&both.state.grid, "[Cancel]");
    let buttons = row(&both.state.grid, y as u16);
    assert!(!buttons.contains("Save"), "only Cancel shown: {buttons:?}");

    both.key(Key::Char('n'));
    both.same("n, for a Don't Save not shown");
    for core in [&both.frame_core, &both.state_core] {
        assert!(dirty(core), "notes.txt still open with its edit");
    }

    let (x, y) = middle_of(&both.state.grid, "[Cancel]");
    let c = (x.floor() - 3.0 + 0.5, y);
    assert_eq!(
        both.state.grid.cell(c.0 as u16, y as u16).symbol,
        "C",
        "pressing the C of Cancel"
    );
    both.mouse(MouseKind::Left, c);
    both.mouse(MouseKind::Up, c);
    settle_until(&mut both.state_core, &mut [&mut both.state], |c| {
        dialog_area(&c[0].grid).is_none()
    });
    both.frame.settle(&mut both.frame_core);
    assert_eq!(
        dialog_area(both.frame.mirror.grid()),
        None,
        "cancelled on frames"
    );
    for core in [&both.frame_core, &both.state_core] {
        assert!(dirty(core), "Cancel kept notes.txt open with its edit");
    }
}

/// A mouse close on a dirty tab behind the one being read asks about
/// that tab, even if a different window answers the question.
#[test]
fn closing_a_dirty_background_tab_asks_about_that_file_in_both_windows() {
    let (dir, mut core) = two_files();
    let mut a = StateClient::attach(&mut core, (100, 30));
    let mut b = StateClient::attach(&mut core, (100, 30));
    settle(&mut core, &mut [&mut a, &mut b]);
    a.press_tab("notes.txt");
    settle(&mut core, &mut [&mut a, &mut b]);
    a.typed("x");
    settle(&mut core, &mut [&mut a, &mut b]);
    assert_eq!(buffer_text(&core, "notes.txt"), "xone\ntwo\nthree\n");
    a.press_tab("other.txt");
    b.press_tab("other.txt");
    settle(&mut core, &mut [&mut a, &mut b]);
    assert_eq!(a.label_of_active().as_deref(), Some("other.txt"));
    press_word(&mut a, "●");
    settle(&mut core, &mut [&mut a, &mut b]);
    for client in [&a, &b] {
        let words = text_of(&client.grid);
        assert!(words.contains("Save changes to notes.txt?"), "{words}");
    }
    std::thread::sleep(crate::app::DIALOG_ARM);
    press_word(&mut b, "[Don't Save]");
    settle(&mut core, &mut [&mut a, &mut b]);
    for client in [&a, &b] {
        assert_eq!(tabs_of(&client.grid), [("other.txt".into(), true, false)]);
        assert!(dialog_area(&client.grid).is_none());
    }
    assert_eq!(buffer_text(&core, "other.txt"), "alpha\n");
    assert_eq!(
        std::fs::read_to_string(dir.path().join("notes.txt")).unwrap(),
        "one\ntwo\nthree\n"
    );
}
