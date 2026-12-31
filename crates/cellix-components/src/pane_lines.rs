//! The lines the side pane puts over a program: at its top what its agent is asking, and at
//! its foot that it has ended. Every window draws them by this.
use cellix_render::{Bounds, Font, Grid, Measure, Rect, Style};

use crate::program_tabs::{TabMark, draw_mark_in};
use crate::theme::Theme;

/// The line at the top of an asking agent's pane, over the program's first row as the
/// Find bar is: its dot and what it asks, on the attention colour's wash, so the pane says
/// the agent waits and on what, not only a dot on its tab (to-do 64). `sheet` is the column
/// the pane's sheet starts in and where in it, where the program keeps its air from the
/// sheet's line: the wash runs from that line, as it does to the pane's end on the right.
pub fn asking(
    grid: &mut Grid,
    (screen, sheet): (Rect, Option<(u16, f32)>),
    (line, asks): (&str, TabMark),
    (theme, measure): (&Theme, &dyn Measure),
) {
    if screen.h < 3 || screen.w < 12 {
        return;
    }
    let ground = crate::theme::mix(theme.sidebar.bg, theme.attention, 0.22);
    let (from, left) = sheet.unwrap_or((screen.x, f32::from(screen.x)));
    let row = Rect::new(from, screen.y, screen.right() - from, 1);
    let style = Style {
        fg: theme.text.fg,
        bg: ground,
        bold: false,
        ..theme.text
    };
    grid.fill(row, style);
    let mut drop = 0.0;
    if !measure.in_cells() {
        let right = f32::from(screen.right());
        // The wash starts as far under the tab row's line as the program's own first row
        // does (`inset_program`), so it isn't flush with the line: 8 px of air, as every
        // other thing under a line has.
        let air = crate::measures::program_inset(measure);
        drop = air / 2.0;
        let band = Bounds::cells(left, f32::from(screen.y) + air, right - left, 1.0 - air);
        grid.panel(band, 0, Some(ground), None);
        // The cells of the row are the wash's colour to the row's top, where the band
        // starts under the line: that strip is the pane's ground, or its first cell, which
        // the program's own inset doesn't reach beside a sheet, stood as a 19 by 8 px notch
        // of the wash (the ui-expert's review of 0.39, m1-agent-tab-asking).
        if air > 0.0 {
            let strip = Bounds::cells(
                f32::from(from),
                f32::from(screen.y),
                right - f32::from(from),
                air,
            );
            grid.exact_fill(strip, theme.sidebar.bg);
        }
    }
    // Its words and their dot stand in the middle of the wash, not of the row: 7 px under
    // its top and 18 over its foot, they read as hung from it.
    let words = grid.painted_so_far();
    let x = screen.x + 1;
    let mark = (f32::from(x), x);
    draw_mark_in(grid, (mark, screen.y), asks, style, theme);
    let at = x + 2;
    grid.label_at(
        f32::from(at),
        at,
        screen.y,
        line,
        style,
        screen.right().saturating_sub(1),
        100,
    );
    grid.lift_since(words, -drop);
}

/// The line at the foot of a program that has ended, and what starts `another`.
pub fn ended(
    grid: &mut Grid,
    area: Rect,
    (name, another): (&str, &str),
    (theme, measure): (&Theme, &dyn Measure),
) {
    let row = Rect::new(area.x, area.bottom().saturating_sub(1), area.w, 1);
    let note = Style {
        fg: theme.gutter.fg,
        ..theme.tab
    };
    grid.fill(row, theme.tab);
    let whole = format!("{name} has ended. Close this tab, or {another}.");
    // In a pane too narrow for all of it, what to do next is the part that stays.
    let room = f32::from(row.w.saturating_sub(2));
    let text = if measure.width(&whole, Font::default()) <= room {
        whole
    } else {
        let (first, rest) = another.split_at(1);
        format!("{name} ended. {}{rest}.", first.to_uppercase())
    };
    grid.label(row.x + 1, row.y, &text, note, row.right());
}
