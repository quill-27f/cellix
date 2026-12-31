//! The bar beside a line that differs from the last commit, in the margin of a file's code.

use cellix_render::{Bounds, Grid, Measure, Rgb, Style};

use crate::theme::Theme;

/// How far before the code the bar starts, in columns.
pub const BEFORE_CODE: f32 = 0.7;

/// How a line differs from the last commit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edited {
    Added,
    Modified,
    /// Lines were removed just above this one.
    DeletedAbove,
}

/// Draws the bar at column `x` of row `y`, on cells over the ground of `cell`.
pub fn draw(
    grid: &mut Grid,
    measure: &dyn Measure,
    (x, y): (f32, u16),
    edited: Edited,
    (cell, theme): (Style, &Theme),
) {
    let color: Rgb = match edited {
        Edited::Added => theme.git_added,
        Edited::Modified => theme.git_modified,
        Edited::DeletedAbove => theme.error,
    };
    let bounds = match edited {
        Edited::DeletedAbove => Bounds::cells(x, f32::from(y) - 0.06, 0.55, 0.12),
        _ => Bounds::cells(x, f32::from(y), 0.28, 1.0),
    };
    grid.panel(bounds, 0, Some(color), None);
    if measure.in_cells() {
        let style = Style { fg: color, ..cell };
        grid.put_str(x as u16, y, "▎", style, x as u16 + 1);
    }
}
