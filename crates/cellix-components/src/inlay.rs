//! How a language server's inlay hint sits in its line, as both routes draw it: a chip before
//! the letter at its place, never part of the text.

use cellix_render::{Bounds, Font, Grid, Measure, Rect, Rgb, Style};

use crate::theme::Theme;

const FONT: Font = Font {
    mono: true,
    bold: false,
    italic: false,
    size: 85,
};

/// Where a hint's chip starts, how wide the chip is, and the cells it takes in all. On cells
/// a letter or a space of padding is a cell. With pixels the chip is as wide as its smaller
/// text needs, so the letters keep their own spacing, and padding is a sliver beside it rather
/// than a whole cell.
pub fn cells(label: &str, measure: &dyn Measure) -> (f32, f32, usize) {
    const PADDING: f32 = 0.3;
    let lead = label.chars().take_while(|c| *c == ' ').count();
    let body = label.trim();
    let trail = label.chars().count() - lead - body.chars().count();
    if measure.in_cells() || body.is_empty() {
        let letters = body.chars().count();
        return (lead as f32, letters as f32, lead + letters + trail);
    }
    let before = PADDING * lead.min(1) as f32;
    let after = PADDING * trail.min(1) as f32;
    let chip = measure.width(body, FONT) + 0.8;
    let total = (before + chip + after).ceil();
    // What rounding up leaves goes to the chip, so the code after it stays close.
    (before, total - before - after, total as usize)
}

/// Its letters on cells; with pixels the chip is drawn over blank cells.
pub fn letters(label: &str, cells: usize, measure: &dyn Measure) -> String {
    let shown = label.chars().filter(|_| measure.in_cells());
    shown.chain(std::iter::repeat(' ')).take(cells).collect()
}

/// Paints the chip of a hint whose cells start at `x`, over the row's own ground `bg`.
pub fn draw(
    grid: &mut Grid,
    (x, y): (u16, u16),
    right: u16,
    label: &str,
    bg: Rgb,
    (measure, theme): (&dyn Measure, &Theme),
) {
    let (fg, chip) = theme.hint(bg);
    let (lead, wide, total) = cells(label, measure);
    let body = label.trim();
    if body.is_empty() {
        return;
    }
    if measure.in_cells() {
        let x = x + lead as u16;
        if x < right {
            let width = (wide as u16).min(right - x);
            grid.set_style(Rect::new(x, y, width, 1), |style| Style {
                fg,
                bg: chip,
                ..style
            });
        }
        return;
    }
    if x >= right {
        return;
    }
    let width = (total as u16).min(right - x);
    grid.set_style(Rect::new(x, y, width, 1), |style| Style {
        fg,
        bg,
        painted: true,
        ..style
    });
    let start = f32::from(x) + lead;
    let bounds = Bounds::cells(start, f32::from(y) + 0.14, wide, 0.72);
    grid.panel(bounds, 8, Some(chip), None);
    // The text in the middle of its chip, smaller than the code.
    let room = measure.width(body, FONT);
    let at = start + (wide - room).max(0.0) / 2.0;
    grid.text_run(
        (at, f32::from(y)),
        f32::from(right),
        body,
        (fg, false),
        FONT,
    );
}
