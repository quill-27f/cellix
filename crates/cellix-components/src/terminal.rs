//! A program's rows drawn into the grid (#115): the one painter for a terminal pane, whether the
//! rows came from the emulator in this process (the frame route) or from the workspace's
//! server as data (the state route), so both look the same cell for cell.

use std::collections::HashMap;

use cellix_render::{CursorShape, Grid, Rect, Rgb, Style, TermCursor};
use cellix_wire::state::program::{CellStyle, Colour, Row, flags};
use unicode_width::UnicodeWidthStr;

use crate::theme::{Theme, readable};

/// A path as a shell reads it pasted, as Ghostty pastes a copied file's: each character a
/// shell treats specially has a backslash before it.
pub fn shell_escaped(path: &str) -> String {
    const SPECIAL: &str = "\\ ()[]{}<>\"'`!#$&;|*?\t";
    let mut out = String::with_capacity(path.len());
    for c in path.chars() {
        if SPECIAL.contains(c) {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// The sixteen a program names, as the pane draws them on dark: graphite's, herdr's default
/// dark terminal colours, chosen to read on the sheet.
pub const DARK: [Rgb; 16] = [
    Rgb(0x45, 0x48, 0x4f),
    Rgb(0xdc, 0x8c, 0x95),
    Rgb(0xa6, 0xbd, 0x91),
    Rgb(0xd8, 0xbe, 0x87),
    Rgb(0x96, 0xb2, 0xd7),
    Rgb(0xb5, 0xa2, 0xce),
    Rgb(0x8c, 0xbd, 0xc3),
    Rgb(0xd2, 0xd4, 0xd9),
    Rgb(0x81, 0x87, 0x93),
    Rgb(0xf0, 0xa5, 0xad),
    Rgb(0xba, 0xd5, 0xa2),
    Rgb(0xea, 0xd2, 0xa1),
    Rgb(0xb0, 0xcb, 0xef),
    Rgb(0xcb, 0xb7, 0xe6),
    Rgb(0xa4, 0xd5, 0xdb),
    Rgb(0xf0, 0xf0, 0xf2),
];

/// The same on light.
pub const LIGHT: [Rgb; 16] = [
    Rgb(0x4c, 0x4f, 0x69),
    Rgb(0xd2, 0x0f, 0x39),
    Rgb(0x2f, 0x8a, 0x2b),
    Rgb(0xa8, 0x6a, 0x0a),
    Rgb(0x1e, 0x66, 0xf5),
    Rgb(0x88, 0x39, 0xef),
    Rgb(0x13, 0x87, 0x8f),
    Rgb(0x9c, 0xa0, 0xb0),
    Rgb(0x6c, 0x6f, 0x85),
    Rgb(0xd2, 0x0f, 0x39),
    Rgb(0x2f, 0x8a, 0x2b),
    Rgb(0xa8, 0x6a, 0x0a),
    Rgb(0x1e, 0x66, 0xf5),
    Rgb(0x88, 0x39, 0xef),
    Rgb(0x13, 0x87, 0x8f),
    Rgb(0xbc, 0xc0, 0xcc),
];

pub fn palette_of(theme: &Theme) -> &'static [Rgb; 16] {
    if theme.is_light() { &LIGHT } else { &DARK }
}

/// The 256 colour table: the sixteen, a cube, and a run of greys.
pub fn indexed(index: u8, palette: &[Rgb; 16]) -> Rgb {
    match index {
        0..=15 => palette[index as usize],
        16..=231 => {
            let level = |n: u8| if n == 0 { 0 } else { 55 + n * 40 };
            let n = index - 16;
            Rgb(level(n / 36), level(n / 6 % 6), level(n % 6))
        }
        _ => {
            let grey = 8 + (index - 232) * 10;
            Rgb(grey, grey, grey)
        }
    }
}

/// What a session is drawn on: the pane's own colour, with the text's.
pub fn pane_of(theme: &Theme) -> Style {
    Style {
        fg: theme.text.fg,
        ..theme.sidebar
    }
}

/// A colour as the pane draws it, `default` standing for the terminal's own there.
pub fn colour(colour: Colour, theme: &Theme, default: Rgb) -> Rgb {
    match colour {
        Colour::Default => default,
        Colour::Dim => theme.gutter.fg,
        Colour::Indexed(index) => indexed(index, palette_of(theme)),
        Colour::Rgb(r, g, b) => Rgb(r, g, b),
    }
}

// Chat surfaces are nearly neutral, including the slightly blue tinted
// backgrounds of Claude Code. Never transform a colored diff or badge here.
fn stale_panel(Rgb(r, g, b): Rgb, light: bool) -> bool {
    let low = r.min(g).min(b);
    let high = r.max(g).max(b);
    high - low <= 32 && if light { high <= 100 } else { low >= 175 }
}

/// What a pane's rows are drawn with.
pub struct Look<'a> {
    pub theme: &'a Theme,
    /// What the program's own background stands on.
    pub ground: Rgb,
    /// An agent's chat: neutral panels it painted in its own launch colours are drawn in
    /// this theme's.
    pub agent: bool,
}

/// The program's cursor, in the area's columns and rows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cursor {
    pub at: (u16, u16),
    pub shape: CursorShape,
    pub blinks: bool,
}

/// One cell of a row, as `cells` walks it.
struct Cell<'a> {
    column: usize,
    text: String,
    style: &'a CellStyle,
    /// Two columns wide: its right half is a cell of its own background.
    wide: bool,
}

static BLANK: CellStyle = CellStyle {
    fg: Colour::Default,
    bg: Colour::Default,
    flags: 0,
    underline: None,
    link: None,
};

/// A row's cells left to right, each wide one once, then blank cells to `width`.
fn cells(row: Option<&Row>, width: usize) -> Vec<Cell<'_>> {
    let mut out = Vec::with_capacity(width);
    let mut column = 0;
    for span in row.into_iter().flat_map(|r| &r.spans) {
        let step = if span.wide { 2 } else { 1 };
        for (i, c) in span.text.chars().enumerate() {
            let mut text = if c == '\0' {
                " ".to_string()
            } else {
                c.to_string()
            };
            for (_, mark) in span.marks.iter().filter(|(at, _)| usize::from(*at) == i) {
                text.push_str(mark);
            }
            out.push(Cell {
                column,
                text,
                style: &span.style,
                wide: span.wide,
            });
            column += step;
        }
    }
    while column < width {
        out.push(Cell {
            column,
            text: " ".to_string(),
            style: &BLANK,
            wide: false,
        });
        column += 1;
    }
    out
}

/// Draws `rows`, the first at the area's top, over what's already in `area`, as cells of a
/// program `columns` wide: the area's columns past those are left as they are. `mark` gives
/// the background the window marks a cell with (a selection, a match), by its column and row
/// in the area.
pub fn draw_rows(
    grid: &mut Grid,
    area: Rect,
    columns: u16,
    rows: &[Row],
    look: &Look,
    mark: impl Fn(u16, u16) -> Option<Rgb>,
    cursor: Option<Cursor>,
) {
    let theme = look.theme;
    let mut shades = HashMap::new();
    for y in 0..area.h {
        let row = rows.get(usize::from(y));
        let cells = cells(row, usize::from(area.w.min(columns)));
        for (i, cell) in cells.iter().enumerate() {
            let Ok(x) = u16::try_from(cell.column) else {
                break;
            };
            if x >= area.w {
                break;
            }
            let style = cell.style;
            let mut fg = colour(style.fg, theme, theme.text.fg);
            let mut bg = colour(style.bg, theme, look.ground);
            // On restore an agent may repaint a whole prompt in its launch
            // palette. Reinterpret neutral panel runs at draw time, including
            // their padding. Keep single-cell swatches and saturated fills. A
            // wide char is a run of two columns of its background by itself.
            let adapt = look.agent && !style.has(flags::HIDDEN | flags::INVERSE);
            let default_bg = style.bg == Colour::Default;
            let panel = adapt
                && matches!(style.bg, Colour::Rgb(..) | Colour::Indexed(16..))
                && stale_panel(bg, theme.is_light())
                && (cell.wide
                    || (i > 0 && cells[i - 1].style.bg == style.bg)
                    || cells.get(i + 1).is_some_and(|c| c.style.bg == style.bg)
                    || style.fg == Colour::Default);
            if panel {
                bg = theme.row_hover;
            }
            if style.has(flags::INVERSE) {
                std::mem::swap(&mut fg, &mut bg);
            }
            if style.has(flags::DIM) {
                fg = theme.gutter.fg;
            }
            if adapt && cell.text != " " && (default_bg || panel) && fg != theme.text.fg {
                fg = *shades
                    .entry((fg, bg))
                    .or_insert_with(|| readable(fg, bg, 4.5));
            }
            if let Some(marked) = mark(x, y) {
                bg = marked;
            }
            let drawn = Style {
                fg,
                bg,
                bold: style.has(flags::BOLD),
                italic: style.has(flags::ITALIC),
                underline: style.has(flags::ALL_UNDERLINES),
                painted: false,
            };
            if UnicodeWidthStr::width(cell.text.as_str()) == 0 {
                continue;
            }
            let (column, line) = (area.x + x, area.y + y);
            grid.put_str(column, line, &cell.text, drawn, area.right());
            let Some(cursor) = cursor.filter(|c| c.at == (x, y)) else {
                continue;
            };
            // The cursor is its cell inverted, and what draws the grid knows both looks: the
            // half of a blink it's away shows the cell's own, and the cell tier puts the
            // terminal's own cursor there instead, blinking as its program asked.
            let off = grid.cell(column, line).clone();
            let inverted = Style {
                fg: theme.sidebar.bg,
                bg: theme.text.fg,
                ..drawn
            };
            grid.put_str(column, line, &cell.text, inverted, area.right());
            grid.term_cursors.push(TermCursor {
                at: (column, line),
                on: grid.cell(column, line).clone(),
                off,
                shape: cursor.shape,
                blinks: cursor.blinks,
            });
        }
    }
}

/// After everything is drawn: the programs' cursors placed as the tier shows them, blinking
/// where the caret does (`on`) and the program asked for it. On cells the terminal's own
/// cursor stands for a program's where no caret is shown, in its program's shape, so the
/// terminal blinks it; on the pixel tiers its cell shows its own look in the half the cursor is
/// away. A cursor something was drawn over since, as a tip or a menu, is left as that drew it.
/// Gives what the caret and the cursors stand at, which starts the blink over as it changes.
pub fn place_cursors(grid: &mut Grid, on: bool, in_cells: bool) -> u64 {
    use std::hash::{Hash, Hasher};
    let drawn = |c: &TermCursor, grid: &Grid| {
        c.at.0 < grid.width() && c.at.1 < grid.height() && *grid.cell(c.at.0, c.at.1) == c.on
    };
    let cursors: Vec<TermCursor> = std::mem::take(&mut grid.term_cursors)
        .into_iter()
        .filter(|c| drawn(c, grid))
        .collect();
    let caret = grid.cursor.is_some() || grid.caret.is_some();
    grid.cursor_blinks = on;
    if in_cells {
        if let Some(cursor) = cursors.last().filter(|_| !caret) {
            let (x, y) = cursor.at;
            grid.put_str(x, y, &cursor.off.symbol, cursor.off.style, x + 1);
            grid.cursor = Some(cursor.at);
            grid.cursor_shape = cursor.shape;
            grid.cursor_blinks = on && cursor.blinks;
        }
    } else {
        for cursor in cursors.iter().filter(|c| c.blinks) {
            grid.blink_cell(cursor.at.0, cursor.at.1, cursor.off.clone());
        }
    }
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    (grid.cursor, grid.caret.map(|b| (b.x, b.y, b.h))).hash(&mut hasher);
    for cursor in &cursors {
        cursor.at.hash(&mut hasher);
    }
    hasher.finish()
}

/// Rings the match Find is on, `columns` wide from `column` of the area's `row`, where there are
/// pixels, as in a file. Nothing for one out of view.
pub fn ring_match(
    grid: &mut Grid,
    area: Rect,
    (row, column, columns): (i32, u16, u16),
    theme: &Theme,
) {
    if !(0..i32::from(area.h)).contains(&row) || column >= area.w {
        return;
    }
    let wide = columns.min(area.w - column);
    // On the last row the pane's border is drawn over the row's last pixel, and took the ring's
    // foot with it (ui-expert, 108-terminal-find-first-short).
    let last = row == i32::from(area.h) - 1;
    let shape = cellix_render::Bounds::cells(
        f32::from(area.x + column),
        f32::from(area.y) + row as f32,
        f32::from(wide),
        if last { 15.0 / 16.0 } else { 1.0 },
    );
    grid.panel(shape, 4, None, Some(theme.focus));
}
