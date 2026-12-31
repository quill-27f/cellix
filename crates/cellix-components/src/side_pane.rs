//! The width of the side pane, including the divider at its left, and
//! the room a program keeps clear of that line on both routes.

/// Below this width the sidebar gives way to the pane.
pub const CROWDED_WIDTH: u16 = 120;

/// Columns kept for the file and pane at the width the pane opens.
pub const MIN_MAIN: u16 = 44;
pub const MIN_WIDTH: u16 = 40;
/// Once dragged, each side need only keep enough room to read.
pub const DRAGGED_LEAST: u16 = 24;
/// The share of the room right of the sidebar that the pane opens with.
const SHARE: u32 = 46;
pub const PROGRAM_AIR: u16 = 16;
pub const SHEET_EDGE: f32 = 0.5;

/// None where the file and the pane don't fit side by side.
pub fn width(room: u16, dragged: Option<u16>) -> Option<u16> {
    if room < MIN_MAIN + MIN_WIDTH {
        return None;
    }
    Some(match dragged {
        Some(asked) => asked.clamp(DRAGGED_LEAST, room - DRAGGED_LEAST),
        None => ((u32::from(room) * SHARE / 100) as u16).clamp(MIN_WIDTH, room - MIN_MAIN),
    })
}

/// The program starts after the divider on cells. With pictures, leave
/// PROGRAM_AIR pixels after the rule half way across the first column.
pub fn sheet_air(width: u16, col: u32, line: f32) -> u16 {
    if col == 0 {
        return 1;
    }
    let air = ((f32::from(PROGRAM_AIR) + line) / col as f32 + SHEET_EDGE).ceil() as u16;
    if width > air.saturating_mul(2).saturating_add(2) {
        air.max(1)
    } else {
        1
    }
}
