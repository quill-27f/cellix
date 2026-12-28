//! A diagnostic points to a character on a logical line. Both editors mark
//! the same word and use the same colours, with each mapping the span to its own rows.

use crate::theme::Theme;
use cellix_render::{Bounds, Grid, Rect, Rgb, Style};

/// A problem's colour: an error's, a warning's, and the accent for what only informs.
pub fn colour(severity: u64, theme: &Theme) -> Rgb {
    match severity {
        0 | 1 => theme.error,
        2 => theme.warning(),
        _ => theme.accent,
    }
}

/// What of a line a problem at `column` marks, from and to, in chars: the word it starts in,
/// or the mark there, or where nothing is there, the line's letters from first to last.
pub fn span(chars: &[char], column: usize) -> Option<(usize, usize)> {
    let word = |c: char| c.is_alphanumeric() || c == '_';
    let at = column.min(chars.len());
    match chars.get(at) {
        Some(c) if word(*c) => {
            let from = (0..at)
                .rev()
                .take_while(|i| word(chars[*i]))
                .last()
                .unwrap_or(at);
            let to = (at..chars.len())
                .find(|i| !word(chars[*i]))
                .unwrap_or(chars.len());
            Some((from, to))
        }
        Some(c) if !c.is_whitespace() => Some((at, at + 1)),
        _ => {
            let first = chars.iter().position(|c| !c.is_whitespace())?;
            let last = chars.iter().rposition(|c| !c.is_whitespace())?;
            Some((first, last + 1))
        }
    }
}

/// Underline an already clipped piece in one visual row. Preserve syntax,
/// selection and search colours on terminals with only a cell underline.
pub fn underline(grid: &mut Grid, cells: Rect, colour: Rgb, in_cells: bool) {
    if in_cells {
        grid.set_style(cells, |style| Style {
            underline: true,
            ..style
        });
        return;
    }
    const DOT: f32 = 0.18;
    const STEP: f32 = 0.4;
    const UNDER: f32 = 0.9;
    for dot in 0..(f32::from(cells.w) / STEP).ceil() as usize {
        let left = f32::from(cells.x) + dot as f32 * STEP;
        let spot = Bounds::cells(left, f32::from(cells.y) + UNDER, DOT, 0.07);
        grid.panel(spot, 0, Some(colour), None);
    }
}
