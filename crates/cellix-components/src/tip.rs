//! What a button does, said by it while the pointer is on it: one row of words in a box of
//! its own, the same wherever a window has one.

use cellix_render::{Bounds, Font, Grid, RegionKind, Style, UNIT, region, units};

use crate::look::Look;
use crate::measures;

/// What the views are called, in the order their icons stand.
pub const VIEWS: [&str; 7] = [
    "Files",
    "Search",
    "Outline",
    "Source Control",
    "Agent Context",
    "To-dos",
    "Compass",
];
/// What the icons of the bar at the foot are called.
pub const WORKSPACES: &str = "Workspaces";
pub const COMPASS: &str = "Compass: where every project stands";
pub const BELL: &str = "Notifications";
pub const SETTINGS: &str = "Settings";
pub const QUIT: &str = "Quit Cellix (Ctrl+Q)";

/// The words' size, in percent of the interface's.
const SIZE: u8 = 92;
/// How round its corners are, in percent of a line.
const RADIUS: u8 = 24;
/// Columns clear on each side of the words.
const PAD: f32 = 1.5;

/// Draws a tip on `row`, the one under what it's for, with its middle at column `middle` as
/// far as it stays between columns `from` and `to`. It's drawn over all that's there. Without
/// the room for it whole there is none.
pub fn draw(
    grid: &mut Grid,
    look: Look,
    words: &str,
    (middle, row): (f32, u16),
    (from, to): (u16, u16),
) {
    let font = Font {
        size: SIZE,
        ..Font::default()
    };
    if row + 1 >= grid.height() {
        return;
    }
    let said = look.measure.width(words, font);
    if look.measure.in_cells() {
        // No line or shadow parts it from what it's over: a ground of its own does.
        let wide = said.ceil() as u16 + 2;
        if from + wide > to {
            return;
        }
        let left = (middle - f32::from(wide) / 2.0).round().max(0.0) as u16;
        let area = cellix_render::Rect::new(left.clamp(from, to - wide), row, wide, 1);
        let style = Style {
            fg: look.theme.text.fg,
            bg: look.theme.tint,
            ..look.theme.bar
        };
        grid.clear_paint_in(area);
        grid.fill(area, style);
        grid.label(area.x + 1, row, words, style, area.right());
        return;
    }
    let (cell, tall) = look.measure.cell_pixels().unwrap_or((17, 37));
    let (cell, tall) = (cell.max(1) as f32, tall.max(1) as f32);
    // As far from the lines at its sides, and from the one over its row, as all else is.
    let air = measures::LINE_AIR + measures::line_pixels(look.measure);
    let wide = said + 2.0 * PAD;
    let (first, last) = (f32::from(from) + air / cell, f32::from(to) - air / cell);
    if first + wide > last {
        return;
    }
    let left = (middle - wide / 2.0).clamp(first, last - wide);
    let painted = grid.paint.len();
    let theme = look.theme;
    let (bounds, text_top) = match measures::tip_box(look.measure, SIZE) {
        // A row with room to lower it in: under the line by that air, as tall as its words
        // want.
        Some((_, high)) => {
            let unit = UNIT as f32;
            let top = ((air + 0.5) / tall * unit).ceil() as i32;
            let bounds = Bounds {
                x: units(left),
                y: units(f32::from(row)) + top,
                w: units(wide),
                h: (high / tall * unit).round() as i32,
            };
            grid.exact_popup(bounds, RADIUS, theme.popup, theme.popup_border);
            let middle = (bounds.y as f32 + bounds.h as f32 / 2.0) / unit;
            (bounds, middle - 0.5)
        }
        // A row the terminal's line tall: it covers the row whole.
        None => {
            let bounds = Bounds::cells(left, f32::from(row) + 0.01, wide, 0.98);
            grid.popup(bounds, RADIUS, theme.popup, theme.popup_border);
            (bounds, f32::from(row))
        }
    };
    // Its cells say it too, on the ground they had, which shows round the box: a letter under
    // it would stand at its corners, and what it covers mustn't count as seen.
    let mut letters = words.chars();
    let start = left as u16;
    for x in start..((left + wide).ceil() as u16).min(grid.width()) {
        let letter = if x > start { letters.next() } else { None };
        let style = Style {
            painted: true,
            ..grid.cell(x, row).style
        };
        let letter = letter.unwrap_or(' ').to_string();
        grid.put_str(x, row, &letter, style, x + 1);
    }
    let ink = (theme.text.fg, false);
    grid.text_run((left + PAD, text_top), left + wide, words, ink, font);
    let key = region::key(("tip", bounds));
    grid.tag_since(painted, RegionKind::Tooltip, bounds, key);
}

/// `text` whole, or in two lines parted at a ` · ` or a space, the second cut to `room`.
pub fn two_lines(text: &str, room: f32, width: impl Fn(&str) -> f32) -> String {
    if width(text) <= room {
        return text.to_string();
    }
    let breaks = |gap: &str| {
        let found = text.match_indices(gap).map(|(at, _)| (at, at + gap.len()));
        found.filter(|(at, _)| width(&text[..*at]) <= room).last()
    };
    let cut = |text: &str| crate::agent_task::fit(text, room, &width).into_owned();
    let dotted = breaks(" · ").map(|found| (found, true));
    match dotted.or_else(|| breaks(" ").map(|found| (found, false))) {
        Some(((at, next), true)) => {
            let rest = crate::tip::capitalized(&text[next..]);
            format!("{}\n{}", &text[..at], cut(&rest))
        }
        Some(((at, next), false)) => format!("{}\n{}", &text[..at], cut(&text[next..])),
        None => cut(text),
    }
}

/// Words with their first letter a capital, to stand as a sentence of their own.
pub fn capitalized(words: &str) -> String {
    let mut letters = words.chars();
    letters.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(letters).collect()
    })
}
