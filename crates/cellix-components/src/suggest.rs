//! The words that complete the one being typed, in a list at the caret, drawn here so every
//! route draws the same list (wire 1.33).

use cellix_render::{Bounds, Grid, Rect, Style};

use crate::palette::raised;
use crate::theme::Theme;

/// Columns of the list.
pub const WIDTH: u16 = 42;

/// Where a list of `rows` goes for a caret at `caret` on a screen of `size`: on the row after
/// next below it, clear of the line being typed, or above it where there's no room below.
pub fn area(caret: (u16, u16), rows: u16, size: (u16, u16)) -> Rect {
    let (x, y) = caret;
    let bottom = size.1.saturating_sub(1);
    let y = if y + 2 + rows <= bottom {
        y + 2
    } else {
        y.saturating_sub(rows + 1)
    };
    let x = x.min(size.0.saturating_sub(WIDTH + 1));
    Rect::new(x, y, WIDTH.min(size.0), rows)
}

/// The row of the list at `(x, y)`.
pub fn row_at(area: Rect, (x, y): (u16, u16)) -> Option<usize> {
    area.contains(x, y).then(|| usize::from(y - area.y))
}

/// Draws the list in `area`: each word, and at the right where it came from, with the
/// selected row picked and the pointed one washed as a menu's are.
pub fn draw(
    grid: &mut Grid,
    area: Rect,
    (items, selected): (&[(&str, &str)], usize),
    hover: Option<(u16, u16)>,
    theme: &Theme,
) {
    raised(grid, area, theme);
    for (i, (label, source)) in items.iter().enumerate() {
        let y = area.y + i as u16;
        let row = Rect::new(area.x, y, area.w, 1);
        let base = Style {
            fg: theme.text.fg,
            bg: theme.popup,
            ..theme.bar
        };
        let hovered = hover.is_some_and(|h| row.contains(h.0, h.1));
        if hovered && i != selected {
            // A menu's hover, as every pointed row is: the quiet button's fill was
            // lighter than the picked row beside it.
            let wash = Bounds::inset(row, 0.5, 0.055);
            grid.panel(wash, 18, Some(theme.popup_hover), None);
        }
        if i == selected {
            grid.fill(
                Rect::new(area.x + 1, y, area.w.saturating_sub(2), 1),
                Style {
                    bg: theme.pick,
                    ..base
                },
            );
            grid.panel(Bounds::inset(row, 0.5, 0.03), 14, Some(theme.pick), None);
        }
        let style = Style {
            bg: if i == selected {
                theme.pick
            } else {
                theme.popup
            },
            ..base
        };
        let kind = Style {
            fg: theme.gutter.fg,
            ..style
        };
        grid.label(area.x + 2, y, label, style, area.right().saturating_sub(9));
        grid.label_right(area.right().saturating_sub(2), y, source, kind, 80);
    }
}
