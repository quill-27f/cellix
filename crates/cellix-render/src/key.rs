//! What a row, or a band of one, looks like, as a key: the unit tiles are cached by, in the
//! terminal's pixel backend and in Desktop alike.

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

use crate::grid::Grid;
use crate::paint::{Paint, UNIT};

/// What a row looks like, as a key: rows with the same key draw the same pixels.
pub fn row_key(grid: &Grid, y: u16) -> u64 {
    band_key(grid, y, (0, grid.width()))
}

/// What one band of a row looks like, as a key. It says nothing of where the row stands, so
/// a row keeps its tile as it scrolls.
pub fn band_key(grid: &Grid, y: u16, (from, to): (u16, u16)) -> u64 {
    band_key_before(grid, y, (from, to), None)
}

/// Key for a band under a native control. A cut leaves the caret for the
/// final transparent layer. The full row retains the terminal's tile keys.
pub fn band_key_before(grid: &Grid, y: u16, (from, to): (u16, u16), cut: Option<usize>) -> u64 {
    let mut hasher = DefaultHasher::new();
    (from, to).hash(&mut hasher);
    grid.row(y)[from as usize..to as usize].hash(&mut hasher);
    // The band at the row's end runs on past it in this colour.
    if to == grid.width() {
        grid.edge.hash(&mut hasher);
    }
    let top = y as i32 * UNIT;
    let (left, right) = (from as i32 * UNIT, to as i32 * UNIT);
    if cut.is_none() {
        let inside = |x: u16| x >= from && x < to;
        let cursor = grid.cursor.filter(|c| c.1 == y && inside(c.0));
        cursor.map(|c| c.0).hash(&mut hasher);
        // Only on its own row: hashed everywhere, moving the caret resent the whole screen.
        let bottom = top + UNIT;
        let caret = grid
            .caret
            .filter(|c| c.y < bottom && c.y + c.h > top && c.x >= left && c.x < right);
        caret.map(|c| (c.x, c.y - top, c.w, c.h)).hash(&mut hasher);
    } else {
        "under".hash(&mut hasher);
    }
    let meets = |paint: &&Paint| {
        let (start, end) = paint.reach();
        start < right && end > left
    };
    // Paint can stand in several rows, and each shows its own slice, which `on_row` keeps
    // apart: the rows above and below a tall heading aren't the same tile.
    for paint in grid
        .indexed_paint_on_row(y)
        .take_while(|(i, _)| cut.is_none_or(|end| *i < end))
        .map(|(_, p)| p)
        .filter(meets)
    {
        paint.on_row(top).hash(&mut hasher);
    }
    hasher.finish()
}
