//! A file's map beside its code: a bar for each word, the part in view, and the lines that
//! changed down its edge. Pixels alone can draw it.

use cellix_render::{Bounds, Grid, Paint, Rect, Rgb, Strip};

use crate::margin::Edited;
use crate::theme::Theme;

pub const WIDTH: u16 = 13;
/// A column of air between code and the minimap: code cut off at the pane's minimap ran to its
/// edge with none (#126, 02-code-other-terminal).
pub const AIR: u16 = 1;
/// Lines of code a minimap fits in one row of the grid.
pub const LINES_PER_ROW: usize = 6;
/// Columns of code a minimap shows, past which lines are cut off.
pub const COLUMNS: usize = 96;
/// Narrower panes spend every column on the code, as beside an agent.
pub const LEAST_PANE: u16 = 90;
/// Columns left of its bars.
pub const MARGIN: f32 = 0.6;

/// A colour pulled towards the background, as text is at a minimap's size.
pub fn dimmed(color: Rgb, bg: Rgb) -> Rgb {
    let mix = |a: u8, b: u8| ((a as u16 * 3 + b as u16 * 2) / 5) as u8;
    Rgb(mix(color.0, bg.0), mix(color.1, bg.1), mix(color.2, bg.2))
}

/// The columns its bars take.
pub fn width(track: Rect) -> f32 {
    f32::from(track.w) - MARGIN * 1.5
}

/// The rows the bars of a file of `total` lines fill.
pub fn filled(track: Rect, total: usize) -> f32 {
    (total as f32 / LINES_PER_ROW as f32).min(f32::from(track.h))
}

/// The row of a press on it, as the line it stands for.
pub fn line_at(track: Rect, total: usize, row: usize) -> usize {
    let filled = (total.div_ceil(LINES_PER_ROW)).clamp(1, usize::from(track.h).max(1));
    (row * total / filled).min(total.saturating_sub(1))
}

/// Where each bar stands for a map `rows` tall of `lines` lines, whose words `words` gives by
/// column, length and colour. The whole file always fits, so how far it fills the map shows
/// how long it is.
pub fn bars<C, B>(
    rows: u16,
    lines: usize,
    words: impl Fn(usize) -> Vec<(usize, usize, C)>,
    bar: impl Fn(u8, u8, u8, C) -> B,
) -> Vec<Vec<B>> {
    let shown = lines.min(usize::from(rows) * LINES_PER_ROW);
    let mut out: Vec<Vec<B>> = (0..rows).map(|_| Vec::new()).collect();
    for slot in 0..shown {
        let line = slot * lines / shown.max(1);
        let y = ((slot % LINES_PER_ROW) * 256 / LINES_PER_ROW) as u8;
        for (column, size, color) in words(line) {
            if column < COLUMNS {
                let x = (column * 256 / COLUMNS) as u8;
                let w = (size.min(COLUMNS - column) * 256 / COLUMNS) as u8;
                out[slot / LINES_PER_ROW].push(bar(x, y, w, color));
            }
        }
    }
    out
}

/// Marks the part in view: `height` rows from line `first` of `total`.
pub fn draw_view(
    grid: &mut Grid,
    track: Rect,
    (total, first, height): (usize, usize, usize),
    theme: &Theme,
) {
    // Only where there's somewhere to scroll to: over a file that's all in view the marker
    // was a slab a row tall over three lines of map.
    if total <= height {
        return;
    }
    let rows = f32::from(track.h);
    let filled = filled(track, total);
    let span = (height as f32 * filled / total as f32).clamp(1.0, rows);
    // Past the fold the marker's top stops short, so the end of the file meets the end
    // of the map rather than sliding off it.
    let range = total.saturating_sub(height).max(1) as f32;
    let travel = (filled - span).max(0.0);
    let top = f32::from(track.y) + (first as f32 / range).min(1.0) * travel;
    let view = Bounds::cells(
        f32::from(track.x) + MARGIN - 0.3,
        top,
        width(track) + 0.6,
        span,
    );
    grid.panel(view, 12, Some(theme.minimap_view), Some(theme.popup_border));
}

pub fn draw_bars(grid: &mut Grid, track: Rect, row: usize, strips: Vec<Strip>) {
    if strips.is_empty() || row >= usize::from(track.h) {
        return;
    }
    let bounds = Bounds::cells(
        f32::from(track.x) + MARGIN,
        f32::from(track.y) + row as f32,
        width(track),
        1.0,
    );
    grid.paint.push(Paint::Strips { bounds, strips });
}

/// Marks `count` changed lines from `first` down its edge, so they're findable in a long file.
pub fn draw_edited(
    grid: &mut Grid,
    track: Rect,
    (first, count, lines): (usize, usize, usize),
    edited: Edited,
    (filled, theme): (f32, &Theme),
) {
    let color = match edited {
        Edited::Added => theme.git_added,
        Edited::Modified => theme.git_modified,
        Edited::DeletedAbove => theme.error,
    };
    let line = filled / lines.max(1) as f32;
    // A mark to a line, however many changed together.
    for at in first..first + count {
        let y = f32::from(track.y) + at as f32 * line;
        let mark = Bounds::cells(f32::from(track.right()) - 0.45, y, 0.3, line.max(0.1));
        grid.panel(mark, 0, Some(color), None);
    }
}
