//! What every sidebar shares: its title, the same in the Explorer, Search, Source Control
//! and every other view, on a frame window and a state window alike (#115).

use cellix_render::{Font, Grid, Icon, Rect, Rgb, Style};

use crate::theme::Theme;

/// The size of a sidebar's title, a little under the text's.
pub const TITLE_SIZE: u8 = 85;

/// The font of a sidebar's title, for measuring what follows it.
pub fn title_font() -> Font {
    Font {
        bold: true,
        size: TITLE_SIZE,
        ..Font::default()
    }
}

/// A sidebar's title on the row `row`: its name in capitals, small, quiet and two columns
/// in, the same in every sidebar. Returns the cell after it.
pub fn title(grid: &mut Grid, row: Rect, title: &str, theme: &Theme) -> u16 {
    let style = Style {
        fg: theme.tab.fg,
        bold: true,
        ..theme.sidebar
    };
    let x = row.x + 2;
    let shown = title.to_uppercase();
    grid.label_at(
        f32::from(x),
        x,
        row.y,
        &shown,
        style,
        row.right(),
        TITLE_SIZE,
    )
}

/// The size of a section's heading, smaller than a sidebar's title.
pub const SECTION_SIZE: u8 = 80;

/// A section's heading in a sidebar or on a page: its name in capitals, small, bold and
/// quiet, one column in from the panel's title, a chevron before it when it folds, and a
/// count at the right. Source Control, the Timeline and Agent Context share it, as the Task page's
/// headings look, so a section reads the same wherever it is, as VS Code's do.
pub fn section_heading(
    grid: &mut Grid,
    (left, right, y): (u16, u16, u16),
    (name, count): (&str, Option<(&str, Rgb)>),
    folded: Option<bool>,
    theme: &Theme,
) {
    let quiet = Style {
        fg: theme.gutter.fg,
        bold: true,
        ..theme.sidebar
    };
    if let Some(folded) = folded {
        let (icon, cells) = if folded {
            (Icon::ChevronRight, "›")
        } else {
            (Icon::ChevronDown, "⌄")
        };
        let plain = Style {
            bold: false,
            ..quiet
        };
        // A column and three quarters before the name, as Agent Context has it: more than
        // 8 px clear of the sidebar's edge line, its cell never past it.
        let x = f32::from(left) - 1.75;
        grid.glyph(x, y, icon, quiet.fg, cells, plain);
    }
    grid.label_at(f32::from(left), left, y, name, quiet, right, SECTION_SIZE);
    if let Some((count, fg)) = count {
        let number = Style {
            fg,
            bold: false,
            ..quiet
        };
        grid.label_right(right, y, count, number, 85);
    }
}
