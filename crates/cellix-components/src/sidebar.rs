//! What every sidebar shares: its title, the same in the Explorer, Search, Source Control
//! and every other view, on a frame window and a state window alike (#115).

use cellix_render::{Font, Grid, Rect, Style};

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
