//! The box that saves the side pane's layout under a name, as both routes draw and press it: the
//! name, whether it starts the same agents, and whether new workspaces open in it.
use cellix_render::{Grid, Measure, Rect, Style};

use crate::palette::{self, Input};
use crate::theme::Theme;

/// Its two switches.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Form {
    pub start: bool,
    pub default: bool,
}

/// What a press on it is on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Press {
    Start,
    Default,
    Save,
    Cancel,
}

const ROOMY: u16 = 11;

/// The box and its name's line in a window `height` rows high, from a one-line prompt's.
pub fn place((mut area, mut line): (Rect, Rect), height: u16) -> (Rect, Rect) {
    let roomy = height >= 15;
    area.h = if roomy { ROOMY } else { 7 };
    area.y = area.y.min(height.saturating_sub(area.h));
    line.y = area.y + if roomy { 4 } else { 1 };
    (area, line)
}

fn rows(area: Rect) -> [u16; 3] {
    let rows = if area.h == ROOMY {
        [6, 8, 10]
    } else {
        [3, 4, 6]
    };
    rows.map(|row| area.y + row)
}

/// What a press at `(x, y)` is on, in the box at `area`.
pub fn press(area: Rect, (x, y): (u16, u16)) -> Option<Press> {
    if x < area.x || x >= area.right() {
        return None;
    }
    let [start, default, buttons] = rows(area);
    let from_right = area.right() - x;
    if y == start {
        Some(Press::Start)
    } else if y == default {
        Some(Press::Default)
    } else if y != buttons || area.w < 20 {
        None
    } else if (3..=9).contains(&from_right) {
        Some(Press::Save)
    } else if (12..=19).contains(&from_right) {
        Some(Press::Cancel)
    } else {
        None
    }
}

/// Draws it. `sessions` names what it would start again.
pub fn draw(
    grid: &mut Grid,
    (area, line): (Rect, Rect),
    form: Form,
    sessions: &[&str],
    field: &Input<'_>,
    (measure, theme): (&dyn Measure, &Theme),
) {
    let parts = palette::prompt_bar(grid, area, theme);
    let base = Style {
        fg: theme.text.fg,
        bg: theme.popup,
        ..theme.bar
    };
    let dim = Style {
        fg: theme.popup_dim,
        ..base
    };
    let [first, second, buttons] = rows(area);
    let roomy = area.h == ROOMY;
    let (x, right) = (line.x, line.right());
    let title = Style { bold: true, ..base };
    grid.label_at(f32::from(x), x, area.y, "Save layout", title, right, 110);
    grid.label_at(
        f32::from(x),
        x,
        area.y + if roomy { 1 } else { 2 },
        "The splits, their sizes, and the file’s share of the window.",
        dim,
        right,
        90,
    );
    if roomy {
        grid.label_at(f32::from(x), x, line.y - 1, "Name", dim, right, 90);
        let note = if sessions.is_empty() {
            "No agents or terminals to restart".to_owned()
        } else {
            format!("{} · in their saved splits", sessions.join(", "))
        };
        grid.label_at(f32::from(x + 5), x + 5, first + 1, &note, dim, right, 90);
    }
    for (row, on, label) in [
        (first, form.start, "Start the same agents in it"),
        (second, form.default, "Use for new workspaces"),
    ] {
        crate::settings_page::switch_knob(grid, row, x + 3, on, (theme, measure));
        grid.label(x + 5, row, label, base, right);
    }
    if area.w >= 20 {
        let cancel = area.right() - 19;
        grid.button(
            cancel,
            buttons,
            " Cancel ",
            "Cancel",
            theme.popup_hover,
            base,
        );
        let save = Style {
            fg: theme.button_text,
            ..base
        };
        let at = area.right() - 9;
        grid.button(at, buttons, " Save  ", "Save", theme.accent, save);
    } else {
        grid.label(x, buttons, "Enter to save", dim, right);
    }
    palette::prompt_field(grid, line, field, parts, (measure, theme));
}
