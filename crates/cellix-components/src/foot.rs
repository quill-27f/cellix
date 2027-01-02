//! The window's foot as both routes draw it (#153): the items at the status bar's right end,
//! placed where there are pixels, from the power mark leftward, Settings, the bell, Compass's
//! item and the Workspaces button, each chip fitted to its ink with `LINE_AIR` round it and all
//! one height, and one gap between each one's ink and the next's (`STATUS_ITEM_GAP`). By their
//! cells they stood 38 to 58 px apart, and the bell's and Workspaces' chips were 39 px tall with
//! 13 or 14 px of air where Compass's was 42 with 8 (the ui-expert's review of the bar). On the
//! cell tier they keep their cells.
//!
//! The frame route fills what each item shows from its App, a state window from its replica
//! and what its client is told of the workspace; both draw with these.

use cellix_render::{Bounds, Font, Grid, Icon, Measure, Paint, Rect, Rgb, Style};

use crate::measures::{FOOT_CHIP, LINE_AIR, STATUS_ITEM_GAP, columns, status_chip, status_icon};
use crate::theme::Theme;

/// The button that quits Cellix: the power mark at the far end of the bar at the window's
/// foot, after the bell. It's on the frame, away from every tab and pane, so it reads as the
/// way out of Cellix and not as closing what's beside it. These are the columns it takes,
/// those left clear after it, and those before it, which a line stands in the middle of.
pub const QUIT_WIDTH: u16 = 4;
pub const QUIT_EDGE: u16 = 1;
pub const QUIT_LEAD: u16 = 2;
/// A window narrower than this goes without it. The key still quits.
pub const QUIT_FROM: u16 = 40;
/// What it says where there are no pictures, and what it's called under the pointer.
pub const QUIT_WORD: &str = "Quit";
/// Columns the bell has in the bar before its count, which its chip fills.
pub const BELL_WIDTH: u16 = 3;
/// How tall the dot on the bell is, in rows, while something needs the person: under a third
/// of the bell, at its top right corner.
pub const BELL_DOT: f32 = 0.2;
/// Columns of air a status chip keeps either side of what it holds.
pub const STATUS_PAD: f32 = 0.6;
/// The size the status bar's words are set at.
pub const STATUS_FONT: Font = Font {
    mono: false,
    bold: false,
    italic: false,
    size: 90,
};
/// Columns an icon's ink starts in from its box, as the power mark's, the bell's and the
/// marks of Compass, Settings and Workspaces are drawn: 1.5 px at 16 px a column.
pub const ICON_BEARING: f32 = 0.09;
/// Columns words' ink ends short of their advance, which a chip's air allows for: between
/// the 2.25 px the tests' font leaves at 16 px a column and the under 1 px the tour's leaves
/// at 19.
pub const WORDS_END_BEARING: f32 = 0.07;
/// Where the item chips stand in their row, as fractions of it, on a row with room.
const ITEM_CHIP: (f32, f32) = FOOT_CHIP;

/// The items' chips, each as (from, to) in columns, the line before the power mark, and
/// where the words before them end.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct EndItems {
    pub workspaces: Option<(f32, f32)>,
    pub compass: Option<(f32, f32)>,
    /// The words that say memory is short, the first of the items (#381).
    pub sign: Option<(f32, f32)>,
    pub bell: Option<(f32, f32)>,
    pub settings: Option<(f32, f32)>,
    pub quit: Option<(f32, f32)>,
    pub line: Option<f32>,
    pub words_end: f32,
}

/// What the items at the end are placed from.
#[derive(Clone, Copy, Debug)]
pub struct Ends<'a> {
    /// The window's width, in columns.
    pub width: u16,
    /// Where the items may go to: before the button that quits, with its line between, or a
    /// column short of the window's edge where it has none (`last`).
    pub last: u16,
    /// Whether the button that quits stands at the end, and with it Settings.
    pub quit: bool,
    /// Whether the window is framed: not Desktop's and not inside an agent's pane, so it has
    /// the bell, Compass's item and Workspaces.
    pub framed: bool,
    /// The bell's count as drawn, and whether it wears the dot of what needs the person.
    pub bell: (Option<&'a str>, bool),
    /// Compass's chip's width, in columns, where it has one: after the bell, before
    /// Workspaces.
    pub compass: Option<f32>,
    /// The memory sign's width, in columns, while memory is short (`sign_width`).
    pub sign: Option<f32>,
}

/// What each item in the foot is drawn with: the theme, the measure, and whether the foot is
/// one row, the window's last, with no bar of workspaces under it (`foot_chip`).
pub type ItemLook<'a> = (&'a Theme, &'a dyn Measure, bool);

/// The rows an item's chip spans, on every tier: one height for them all, and the foot's
/// one-row height where the status bar's row is the window's last (`foot_chip`).
pub fn item_chip(measure: &dyn Measure, one_row: bool) -> (f32, f32) {
    if crate::measures::roomy(measure) && !one_row {
        ITEM_CHIP
    } else if crate::measures::roomy(measure) {
        crate::measures::ONE_ROW_CHIP
    } else {
        status_chip(measure)
    }
}

/// A chip's columns as the cells a press on it finds, ending short of the next one's.
pub fn cells_of((from, to): (f32, f32)) -> (u16, u16) {
    let at = from.max(0.0).floor() as u16;
    (at, (to.ceil() as u16).max(at + 1))
}

/// Where the items may go to on a window `width` wide: before the button that quits, with
/// its line between, or a column short of the window's edge where it has none.
pub fn last(width: u16, quit: Option<Rect>) -> u16 {
    let edge = width.saturating_sub(1);
    quit.map_or(edge, |cell| cell.x.saturating_sub(QUIT_LEAD))
}

/// The button that quits' cell on a window of `size`, None where it's too narrow for one.
pub fn quit_cell(size: (u16, u16)) -> Option<Rect> {
    let x = size.0.checked_sub(QUIT_WIDTH + QUIT_EDGE)?;
    let y = size.1.checked_sub(1)?;
    (size.0 >= QUIT_FROM).then(|| Rect::new(x, y, QUIT_WIDTH, 1))
}

/// The columns at the end of the last row that button has, with the air round it.
pub fn quit_room(size: (u16, u16)) -> u16 {
    quit_cell(size).map_or(0, |_| QUIT_LEAD + QUIT_WIDTH + QUIT_EDGE)
}

/// Columns an icon's ink reaches either side of its middle.
pub fn icon_half(measure: &dyn Measure) -> f32 {
    status_icon(measure) - ICON_BEARING
}

/// Where the bell's count starts, from the bell's `middle`: 8 px clear of the bell's ink,
/// and with the dot, of the dot's.
pub fn bell_count_at(measure: &dyn Measure, middle: f32, dotted: bool) -> f32 {
    let icon = status_icon(measure);
    let across = measure.cell_pixels().map_or(2.0, |(wide, tall)| {
        tall as f32 / measure.row_air().max(1.0) / wide.max(1) as f32
    });
    let px = measure
        .cell_pixels()
        .map_or(0.0, |(wide, _)| 1.0 / wide.max(1) as f32);
    let dot_x = middle + icon * 0.6 + 3.0 * px;
    let air = if px > 0.0 {
        (LINE_AIR + 1.0) * px
    } else {
        0.35
    };
    let mut count_at = middle + icon * 0.85 + air;
    if dotted && px > 0.0 {
        count_at = count_at.max(dot_x + BELL_DOT * across / 2.0 + air);
    }
    count_at
}

/// Where the bell's dot's ink ends, from the bell's `middle`, as `draw_bell` places it on the
/// bell's top right corner.
pub fn bell_dot_end(measure: &dyn Measure, middle: f32) -> f32 {
    let icon = status_icon(measure);
    let (across, px) = measure.cell_pixels().map_or((2.0, 0.0), |(wide, tall)| {
        let wide = wide.max(1) as f32;
        (tall as f32 / measure.row_air().max(1.0) / wide, 1.0 / wide)
    });
    middle + icon * 0.6 + 3.0 * px + BELL_DOT * across / 2.0
}

/// What the bar says while memory is short.
pub const SIGN: &str = "Memory short";

/// The room at each side of the memory sign, in columns: a whole cell, as its ground shows.
const SIGN_SIDE: f32 = 1.0;

/// The columns the memory sign's chip has: its mark and words with a cell at each side, or on
/// the cell tier the mark, a space, the words and a column either side.
pub fn sign_width(measure: &dyn Measure) -> f32 {
    match columns(LINE_AIR, measure) {
        Some(air) => {
            2.0 * SIGN_SIDE + air + 2.0 * icon_half(measure) + measure.width(SIGN, STATUS_FONT)
        }
        None => SIGN.len() as f32 + 4.0,
    }
}

/// Draws the memory sign, in the attention colour on its wash: the Machine page's mark and
/// what's the matter. Gives its chip.
pub fn draw_sign(
    grid: &mut Grid,
    (at, end): (u16, u16),
    y: u16,
    (placed, hovered): (Option<(f32, f32)>, bool),
    (theme, measure, one_row): ItemLook,
) -> Bounds {
    let (left, right) = placed.unwrap_or((f32::from(at), f32::from(end)));
    let (top, bottom) = item_chip(measure, one_row);
    let chip = Bounds::cells(left, y as f32 + top, right - left, bottom - top);
    let fill = if hovered {
        crate::theme::mix(theme.found, theme.attention, 0.12)
    } else {
        theme.found
    };
    let style = Style {
        fg: crate::theme::readable(theme.attention, fill, 4.5),
        ..theme.status
    };
    let Some(air) = columns(LINE_AIR, measure) else {
        let words = format!("◔ {SIGN}");
        let style = Style { bg: fill, ..style };
        grid.fill(Rect::new(at, y, end.saturating_sub(at), 1), style);
        grid.put_str(at + 1, y, &words, style, end);
        return chip;
    };
    grid.panel(chip, 22, Some(fill), None);
    let icon = status_icon(measure);
    let middle = left + SIGN_SIDE + icon_half(measure);
    let level = y as f32 + (top + bottom) / 2.0;
    grid.glyph(middle - icon, y, Icon::Gauge, style.fg, "◔", style);
    if let Some(Paint::Icon { bounds, .. }) = grid.paint.last_mut() {
        *bounds = Bounds::cells(middle - icon, level - icon / 2.0, icon * 2.0, icon);
    }
    let words = middle + icon_half(measure) + air;
    grid.label_at(words, words.ceil() as u16, y, SIGN, style, end, 90);
    chip
}

/// The items placed, where there are pixels; None on the cell tier.
pub fn place(measure: &dyn Measure, ends: &Ends) -> Option<EndItems> {
    let air = columns(LINE_AIR, measure)?;
    let gap = columns(STATUS_ITEM_GAP, measure)?;
    let half = icon_half(measure);
    let icon_chip = 2.0 * (half + air);
    let mut end = EndItems::default();
    let mut right = f32::from(ends.last);
    // Each item from a whole pixel: what the words before it measure moved the next one by
    // fractions of one, and its icon's ink by a pixel against its chip, so the same item had
    // 8.75 px of air before its ink and 5.75 after (#154, when Compass's count lost its dot).
    // To the nearest, so no gap between two items is off by more than half a pixel: rounded
    // down, a place a hair under a whole pixel moved a whole one and the bell stood 44 px off.
    let whole = |at: f32| {
        measure.cell_pixels().map_or(at, |(wide, _)| {
            let wide = wide.max(1) as f32;
            (at * wide).round() / wide
        })
    };
    if ends.quit {
        // The last ink ends where the bar's words do at its end, a column in: in the
        // middle of its cell the power mark ended 42 px in, where words end 19 (the
        // ui-expert's review of 0.39). Its cell, which a press finds, is as it was.
        let middle = f32::from(ends.width) - 1.0 - half;
        end.quit = Some((middle - half - air, middle + half + air));
        // The line is drawn from its place rightward, as thick as the rasterizer makes a
        // hairline (a 24th of the type's row, in whole pixels): it stood 38 px from the
        // power mark and 40 from the sliders (the ui-expert's review).
        let thick = measure.cell_pixels().map_or(0.0, |(wide, tall)| {
            let row = tall as f32 / measure.row_air().max(1.0);
            (row / 24.0).ceil().max(1.0) / wide.max(1) as f32
        });
        let line = middle - half - gap - thick;
        end.line = Some(line);
        right = line - gap + air;
        end.settings = Some((right - icon_chip, right));
        right -= icon_chip + gap - 2.0 * air;
    }
    if ends.framed {
        let (digits, dotted) = ends.bell;
        let ink = match digits {
            Some(d) => {
                let count_at = bell_count_at(measure, half, dotted);
                count_at + measure.width(d, STATUS_FONT) - WORDS_END_BEARING
            }
            // With no count, the dot on the bell's corner is the ink's end where it shows:
            // the chip's air is kept from it.
            None if dotted => bell_dot_end(measure, half).max(2.0 * half),
            None => 2.0 * half,
        };
        let wide = ink + 2.0 * air;
        right = whole(right);
        end.bell = Some((right - wide, right));
        right -= wide + gap - 2.0 * air;
    }
    if let Some(chip) = ends.compass {
        right = whole(right);
        end.compass = Some((right - chip, right));
        right -= chip + gap - 2.0 * air;
    }
    if ends.framed {
        right = whole(right);
        end.workspaces = Some((right - icon_chip, right));
        right -= icon_chip + gap - 2.0 * air;
    }
    if let Some(chip) = ends.sign {
        // Its inset is its own, and what follows stands as far from its ink as from any.
        right = whole(right - (SIGN_SIDE - air));
        end.sign = Some((right - chip, right));
        right -= chip + gap - air - SIGN_SIDE;
    }
    let placed = [
        end.sign,
        end.workspaces,
        end.compass,
        end.bell,
        end.settings,
    ]
    .into_iter()
    .flatten()
    .next();
    let inset = if end.sign.is_some() { SIGN_SIDE } else { air };
    end.words_end = placed.map_or(right, |(from, _)| from + inset - gap);
    Some(end)
}

/// Draws the button that quits in its `cell` of the status bar: the power mark, or the word
/// where there are no pictures, quiet until the pointer is on it, its chip filled when
/// `hovered`, and a line before it that sets it apart from what the bar says. Gives the chip.
pub fn draw_quit(
    grid: &mut Grid,
    cell: Rect,
    hovered: bool,
    (theme, measure, one_row): ItemLook,
    placed: Option<((f32, f32), f32)>,
) -> Bounds {
    let bar = theme.status;
    let (left, top) = (f32::from(cell.x), f32::from(cell.y));
    // Where the bar's items are placed by pixels, in the middle of its chip.
    let middle = placed.map_or(left + f32::from(cell.w) / 2.0, |((start, end), _)| {
        (start + end) / 2.0
    });
    let (from, to) = item_chip(measure, one_row);
    let icon = status_icon(measure);
    // The bell's chip, round it, as Settings' is: the mark's square and `STATUS_PAD` either
    // side. A fixed 1.3 columns left the power mark's ink 5 px from its chip's edge (#126,
    // 13-quit-hover).
    let side = icon + STATUS_PAD;
    let chip = match placed {
        Some(((start, end), _)) => Bounds::cells(start, top + from, end - start, to - from),
        None => Bounds::cells(middle - side, top + from, side * 2.0, to - from),
    };
    if hovered {
        grid.panel(chip, 22, Some(theme.row_hover), None);
    }
    // Half way between the chip of what's before it, which ends `QUIT_LEAD` short of its
    // cell, and its own: in the middle of its lead it stood 18 px from Settings' chip and
    // 28 from its own (the review of Settings on the foot).
    let own = f32::from(cell.w) / 2.0 - side;
    let lead = (f32::from(QUIT_LEAD) - own) / 2.0;
    // Where the bar's items are placed by pixels, the one gap from the ink either side.
    let at = placed.map_or(left - lead, |(_, line)| line);
    let line = Bounds::cells(at, top + from + 0.08, 0.0, to - from - 0.16);
    grid.hairline(line, theme.border);
    let color = if hovered { theme.text.fg } else { bar.fg };
    let style = Style { fg: color, ..bar };
    grid.glyph(left, cell.y, Icon::Power, color, QUIT_WORD, style);
    // The bell's size, and level with it.
    let level = top + (from + to) / 2.0;
    if let Some(Paint::Icon { bounds, .. }) = grid.paint.last_mut() {
        *bounds = Bounds::cells(middle - icon, level - icon / 2.0, icon * 2.0, icon);
    }
    chip
}

/// An item that's a mark in a chip at the bar's end, as Settings and Workspaces are.
pub struct IconItem<'a> {
    pub icon: Icon,
    /// What stands for it where there are no pictures.
    pub fallback: &'a str,
    /// Where the mark's cell is, from the item's first column.
    pub cell_x: f32,
    /// Its columns where the items aren't placed by pixels, which the chip ends in.
    pub width: u16,
    /// Its chip where they are.
    pub placed: Option<(f32, f32)>,
    /// What fills its chip: lit while what it opens shows, or under the pointer.
    pub fill: Option<Rgb>,
    /// The mark's colour.
    pub color: Rgb,
    /// Whether the mark's cell takes the mark's colour, as Settings' does; Workspaces' keeps
    /// the bar's.
    pub cell_colored: bool,
}

/// Draws an `item` at (`at`, `end`) on row `y`, and gives its chip.
pub fn draw_icon_item(
    grid: &mut Grid,
    (at, _end): (u16, u16),
    y: u16,
    item: &IconItem,
    (theme, measure, one_row): ItemLook,
) -> Bounds {
    let bar = theme.status;
    let icon = status_icon(measure);
    let side = icon + STATUS_PAD;
    let (left, right) = item.placed.unwrap_or_else(|| {
        let middle = at as f32 + f32::from(item.width) - side;
        (middle - side, middle + side)
    });
    let middle = (left + right) / 2.0;
    let (top, bottom) = item_chip(measure, one_row);
    let level = y as f32 + (top + bottom) / 2.0;
    let chip = Bounds::cells(left, y as f32 + top, right - left, bottom - top);
    if let Some(fill) = item.fill {
        grid.panel(chip, 22, Some(fill), None);
    }
    let style = if item.cell_colored {
        Style {
            fg: item.color,
            ..bar
        }
    } else {
        bar
    };
    grid.glyph(
        at as f32 + item.cell_x,
        y,
        item.icon,
        item.color,
        item.fallback,
        style,
    );
    if let Some(Paint::Icon { bounds, .. }) = grid.paint.last_mut() {
        *bounds = Bounds::cells(middle - icon, level - icon / 2.0, icon * 2.0, icon);
    }
    chip
}

/// What the bell shows: how much waits, in what colour, and whether it wears the dot of what
/// needs the person.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Bell {
    /// The count as drawn, None at none.
    pub digits: Option<String>,
    /// Its colour while something waits and the inbox isn't showing: the attention colour
    /// for what needs the person, else the accent for news.
    pub lit: Option<Rgb>,
    /// Whether the inbox shows.
    pub showing: bool,
}

impl Bell {
    /// Whether it wears the dot: something needs the person, and the inbox isn't showing.
    pub fn dotted(&self, theme: &Theme) -> bool {
        !self.showing && self.lit == Some(theme.attention)
    }
}

/// The bell at the right end of the status bar, as VS Code has it, with how much waits in
/// every workspace, at (`at`, `end`) on row `y`, or at its `placed` chip where there are
/// pixels. It lights while something waits and the inbox isn't showing. Gives its chip.
pub fn draw_bell(
    grid: &mut Grid,
    (at, end): (u16, u16),
    y: u16,
    (bell, placed, hovered, fill): (&Bell, Option<(f32, f32)>, bool, Option<Rgb>),
    (theme, measure, one_row): ItemLook,
) -> Bounds {
    let bar = theme.status;
    // The bell about as tall as the status text's capitals, centred in its chip, which
    // keeps 8 px clear of the edge above the status bar.
    // Columns its chip reaches either side of the bell's middle.
    let icon = status_icon(measure);
    let side = icon + STATUS_PAD;
    let air = columns(LINE_AIR, measure);
    let middle = match (placed, air) {
        (Some((from, _)), Some(air)) => from + air + icon_half(measure),
        _ => at as f32 + f32::from(BELL_WIDTH) - side,
    };
    let (top, bottom) = item_chip(measure, one_row);
    let level = y as f32 + (top + bottom) / 2.0;
    let font = Font {
        size: 90,
        ..Font::default()
    };
    // Red as soon as anything needs the person, yellow while all that waits is news.
    let lit = bell.lit.filter(|_| !bell.showing);
    let dotted = lit == Some(theme.attention);
    // A pixel across, in columns; nothing on the cell tier.
    let px = measure
        .cell_pixels()
        .map_or(0.0, |(wide, _)| 1.0 / wide.max(1) as f32);
    // On the bell's top right corner: 3 px further in and lower, its ring cut the bell's
    // right shoulder away and left its wall standing under the dot as an "i" (#126's
    // review, 146-bell-needs-you).
    let dot_x = middle + icon * 0.6 + 3.0 * px;
    // 8 px clear of the bell's ink, which ends most of the way to the edge of its square
    // (it stood 7 px off, 145-bell-news), and with the dot, of the dot's ink, which it
    // stood 7 px from (#131's review). A pixel over each, so placing it on the grid's
    // units can't take it under; on cells, a third of a column.
    let count_at = bell_count_at(measure, middle, dotted);
    // Round the bell and its count, with air on every side of them.
    let right = bell.digits.as_ref().map_or(middle + side, |d| {
        count_at + measure.width(d, font) + STATUS_PAD
    });
    let left = middle - side;
    let (left, right) = placed.unwrap_or((left, right));
    let chip = Bounds::cells(left, y as f32 + top, right - left, bottom - top);
    if let Some(fill) = fill {
        grid.panel(chip, 22, Some(fill), None);
    }
    let color = if let Some(lit) = lit {
        lit
    } else if hovered || bell.showing {
        theme.text.fg
    } else {
        bar.fg
    };
    let style = Style { fg: color, ..bar };
    // On cells the bell takes the colour as its count does.
    grid.glyph(at as f32, y, Icon::Bell, color, "◬", style);
    if let Some(Paint::Icon { bounds, .. }) = grid.paint.last_mut() {
        *bounds = Bounds::cells(middle - icon, level - icon / 2.0, icon * 2.0, icon);
    }
    // What needs the person has a dot on the bell, as VS Code's bell-dot has, so the two
    // states differ in shape and not only in colour: in the light theme the amber and the
    // peach were near each other's lightness (0.25.0's review). It's cut out of the bell
    // by a ring of the bar's own colour.
    // The ring is the chip's own ground where the chip is filled.
    if dotted {
        need_dot(
            grid,
            (theme, measure),
            (dot_x, level),
            fill.unwrap_or(bar.bg),
        );
    }
    if let Some(digits) = &bell.digits {
        let painted = grid.paint.len();
        grid.label_at(count_at, at + 2, y, digits, style, end, 90);
        // Level with the bell, in the chip.
        if grid.paint.len() > painted {
            grid.drop_last(level - (y as f32 + 0.5));
        }
    }
    chip
}

/// The dot that says something needs the person, on the top right corner of a status item's
/// icon, at column `dot_x` and `level` rows down the bar's middle, cut out of the icon by a
/// ring of `ground`: the bell's, and Compass's (#154).
pub fn need_dot(
    grid: &mut Grid,
    (theme, measure): (&Theme, &dyn Measure),
    (dot_x, level): (f32, f32),
    ground: Rgb,
) {
    let icon = status_icon(measure);
    // Columns to a row's height in the words' lines, as an icon's square is sized.
    let across = measure.cell_pixels().map_or(2.0, |(wide, tall)| {
        tall as f32 / measure.row_air().max(1.0) / wide.max(1) as f32
    });
    // A pixel down, in rows; nothing on the cell tier.
    let py = measure
        .cell_pixels()
        .map_or(0.0, |(_, tall)| 1.0 / tall.max(1) as f32);
    // The ring 1.5 px wide, so the shoulder's curve stays; a twentieth of a row on cells.
    let ring = if py > 0.0 { 3.0 * py } else { 0.1 };
    for (size, fill) in [(BELL_DOT + ring, ground), (BELL_DOT, theme.attention)] {
        let x = dot_x - size * across / 2.0;
        let y = level - icon * 0.28 - 3.0 * py - size / 2.0;
        let dot = Bounds::cells(x, y, size * across, size);
        grid.panel(dot, (size * 50.0) as u8, Some(fill), None);
    }
}

/// The size the mark before the count of problems is set at, of the interface font's: about
/// the height of the branch's mark. At the words' size it was a quarter taller than that.
pub const PROBLEM_MARK: u8 = 74;
/// Columns the branch's mark's ink starts in from its place: the chip keeps as much more air
/// after the name, or it had 16 px before the mark and 12 after the name.
pub const BRANCH_MARK_BEARING: f32 = 0.25;

/// The branch at the bar's start, at (`at`, `end`) on row `y`: its mark and its name, in a
/// chip `fill`ed under the pointer, lit while `hovered`. Gives the chip.
pub fn draw_branch(
    grid: &mut Grid,
    (at, end): (u16, u16),
    y: u16,
    (name, hovered, fill): (&str, bool, Option<Rgb>),
    (theme, measure, one_row): ItemLook,
) -> Bounds {
    let bar = theme.status;
    // Round the mark and the name as they're drawn, with the same air after the name as
    // before the mark: by the cells, a short name left three times as much at its end, and
    // with half the pad before the mark it had 5 px there against 12 after the name.
    let room = f32::from(end.saturating_sub(at + 2));
    let wide = measure.width(name, STATUS_FONT).min(room);
    let (from, to) = crate::measures::foot_chip(measure, one_row);
    let left = at as f32 - STATUS_PAD;
    // The mark's ink starts a little in from its place: as much air after the name.
    let right = at as f32 + 1.95 + wide + STATUS_PAD + BRANCH_MARK_BEARING;
    let chip = Bounds::cells(left, y as f32 + from, right - left, to - from);
    if let Some(fill) = fill {
        grid.panel(chip, 22, Some(fill), None);
    }
    let color = if hovered { theme.text.fg } else { bar.fg };
    let shown = Style { fg: color, ..bar };
    grid.glyph(at as f32, y, Icon::Git, color, "⎇", bar);
    // The bar's icons' size, in the middle of its chip, as the bell's: at a glyph's own size
    // it stood 4 px from the chip's top in Desktop.
    let icon = status_icon(measure);
    let level = y as f32 + (from + to) / 2.0;
    if let Some(Paint::Icon { bounds, .. }) = grid.paint.last_mut() {
        let unit = cellix_render::UNIT as f32;
        let middle = (bounds.x as f32 + bounds.w as f32 / 2.0) / unit;
        *bounds = Bounds::cells(middle - icon, level - icon / 2.0, icon * 2.0, icon);
    }
    grid.label_at(at as f32 + 1.95, at + 2, y, name, shown, end, 90);
    chip
}

/// Columns what Cellix waits on takes besides its words: the spinner, the gap after it and the
/// gap after the words.
pub const WAIT_ROOM: u16 = 4;

/// What the status bar says while a proposed change waits out of view.
pub const CHANGE_WAITS: &str = "A proposed change waits";
/// The same, where the bar has no room for it.
pub const CHANGE_WAITS_SHORT: &str = "Change waits";
/// What's said as a change comes, and not once it's out of view.
pub const PROPOSING: &str = "Claude Code is proposing a change";

/// What Cellix itself is waiting on, with a spinner, from column `x`: a band of the bar to
/// itself, so a step of the spinner sends that and not the bar. Says where what's after it starts.
pub fn draw_waits(
    grid: &mut Grid,
    (x, y, limit): (u16, u16, u16),
    words: &str,
    theme: &Theme,
) -> u16 {
    let bar = theme.status;
    let spin = crate::measures::WAIT_SPIN;
    grid.spinner(f32::from(x) + 0.2, y, spin, theme.accent, bar);
    let at = f32::from(x) + 1.8;
    let end = grid.label_at(at, x + 2, y, words, bar, limit, STATUS_FONT.size) + 2;
    grid.row_bands = Some((y, vec![x, end.saturating_sub(1)]));
    end
}

/// A status's own action, as the browser's Cancel or Take over, on a quiet chip after the
/// status's `words`, from `from` to `edge` on row `y`: only where both fit whole. The chip is
/// what presses, a step further off under the pointer (#190). Gives it with its left and right,
/// or None.
pub fn draw_action(
    grid: &mut Grid,
    (from, edge, y): (f32, f32, u16),
    (words, action): (&str, &str),
    hover: Option<(u16, u16)>,
    (theme, measure, one_row): ItemLook,
) -> Option<(Bounds, (f32, f32))> {
    let (said, wide) = (
        measure.width(words, STATUS_FONT),
        measure.width(action, STATUS_FONT),
    );
    if said + wide + STATUS_PAD * 3.0 > edge - from {
        return None;
    }
    let right = edge.min(from + said + STATUS_PAD * 3.0 + wide);
    let left = right - wide - STATUS_PAD * 2.0;
    // The foot's own chip height, one row or two, as the chips beside it have: the two rows'
    // stood 3 px over them on a foot of one (ui-expert, #190).
    let (top, bottom) = crate::measures::foot_chip(measure, one_row);
    let chip = Bounds::cells(left, f32::from(y) + top, right - left, bottom - top);
    let (start, end) = action_cells(left, right);
    let hovered = hover.is_some_and(|(x, at)| at == y && (start..end).contains(&x));
    let fill = theme.secondary(theme.status.bg, hovered);
    grid.panel(chip, 22, Some(fill), None);
    let ink = (theme.text.fg, false);
    grid.text_run(
        (left + STATUS_PAD, f32::from(y)),
        right,
        action,
        ink,
        STATUS_FONT,
    );
    Some((chip, (left, right)))
}

/// The offer to restart a workspace's server for a newer Cellix installed (#116), as #95's
/// Desktop offers for its own: what's installed, and what a press restarts, since a bare Restart
/// could be the window's or the machine's. Shorter in a narrow window.
pub fn update_words(version: &str, compact: bool) -> (String, &'static str) {
    let said = if compact {
        format!("{version} · ")
    } else {
        format!("Cellix {version} installed · ")
    };
    (said, "Restart Server")
}

/// Where that offer sits, as (start, end) columns, ending at `end`: first of the items at the
/// bar's right end, which the file's details and a message stop short of. Measured as one, as
/// it's painted: by its parts, each rounded up, it kept up to two columns more than it needs.
pub fn update_spot(measure: &dyn Measure, end: u16, words: &(String, &str)) -> (u16, u16) {
    let words = format!("{}{}", words.0, words.1);
    let wide = if measure.in_cells() {
        words.chars().count() as u16
    } else {
        measure.width(&words, STATUS_FONT).ceil() as u16
    };
    (end.saturating_sub(wide + 2), end)
}

/// Where the bar's words end before the offer at column `at`: the gap the file's details have
/// between them, before its first letter.
pub fn before_update(measure: &dyn Measure, at: u16) -> f32 {
    f32::from(at) + 1.0 - measure.width("   ", STATUS_FONT)
}

/// The offer: what's installed in the bar's words, and Restart Server in the accent, as a
/// button. Gives its chip.
pub fn draw_update(
    grid: &mut Grid,
    ((at, end), y): ((u16, u16), u16),
    (said, press): &(String, &str),
    (hovered, fill): (bool, Option<Rgb>),
    (theme, measure, one_row): ItemLook,
) -> Bounds {
    let bar = theme.status;
    // Fitted to its words, with as much air after Restart as before Cellix: by the
    // columns kept for it, the chip ran on past the word.
    let words = measure.width(said, STATUS_FONT) + measure.width(press, STATUS_FONT);
    let (top, bottom) = crate::measures::foot_chip(measure, one_row);
    let left = f32::from(at) + 0.4;
    let right = (f32::from(at) + 1.0 + words + 0.7).min(f32::from(end) - 0.4);
    let chip = Bounds::cells(left, f32::from(y) + top, right - left, bottom - top);
    if let Some(fill) = fill {
        grid.panel(chip, 22, Some(fill), None);
    }
    let style = Style {
        fg: if hovered { theme.text.fg } else { bar.fg },
        ..bar
    };
    let cell = grid.label_at(f32::from(at + 1), at + 1, y, said, style, end, 90);
    let x = f32::from(at + 1) + measure.width(said, STATUS_FONT);
    let accent = Style {
        fg: theme.accent,
        ..bar
    };
    grid.label_at(x, cell, y, press, accent, end, 90);
    chip
}

/// The columns that press an action's chip, from `left` to `right`.
pub fn action_cells(left: f32, right: f32) -> (u16, u16) {
    (left.floor().max(0.0) as u16, right.ceil() as u16)
}

/// The count of problems from column `x` on row `y`: errors' own mark, or warnings' where
/// there are no errors, then `count`, ending short of `limit`. Its chip, where `spot` gives one
/// at (`at`, `end`) with what fills it under the pointer. Gives where the words after it start,
/// and the chip.
pub fn draw_problems(
    grid: &mut Grid,
    (x, y, limit): (u16, u16, u16),
    (count, errors): (&str, bool),
    spot: Option<((u16, u16), Option<Rgb>)>,
    (theme, measure, one_row): ItemLook,
) -> (u16, Option<Bounds>) {
    let bar = theme.status;
    // Errors' own shape, or warnings' when there are no errors: the count was a circle
    // with an × even for a project with only warnings.
    let count_mark = if errors { "⊗" } else { "⚠" };
    let problem_font = Font {
        size: PROBLEM_MARK,
        ..Font::default()
    };
    // Round the mark and the count as they're drawn. By the cells the chip began on the
    // mark's own edge and ran well past the count.
    let chip = spot.map(|((at, _), fill)| {
        let wide =
            measure.width(count_mark, problem_font) + 0.4 + measure.width(count, STATUS_FONT);
        let (from, to) = crate::measures::foot_chip(measure, one_row);
        let left = at as f32 - STATUS_PAD;
        let chip = Bounds::cells(left, y as f32 + from, wide + STATUS_PAD * 2.0, to - from);
        if let Some(fill) = fill {
            grid.panel(chip, 22, Some(fill), None);
        }
        chip
    });
    // The mark at the size of the bar's other marks, and the count at its words'. Both were
    // at full size, the one thing in the bar that was.
    let mark_colour = if errors {
        theme.deleted()
    } else {
        theme.warning()
    };
    let mark_style = Style {
        fg: mark_colour,
        ..bar
    };
    let mark = measure.width(count_mark, problem_font);
    grid.label_at(x as f32, x, y, count_mark, mark_style, limit, PROBLEM_MARK);
    let after = format!("{count}  ");
    let x = grid.label_at(x as f32 + mark + 0.4, x + 2, y, &after, bar, limit, 90);
    (x, chip)
}

/// What Compass's item says: its name, where there's room, and what needs the person.
pub type CompassSaid<'a> = (Option<&'a str>, Option<&'a str>);

/// The width from which Compass's item says its name beside its mark.
pub const COMPASS_WORDS_FROM: u16 = 100;

/// What Compass's item says on a window `width` wide: its name, where there's room for it,
/// and how many things need the person, if any do.
pub fn compass_words(width: u16, needs: usize) -> (Option<&'static str>, Option<String>) {
    let wide = width >= COMPASS_WORDS_FROM;
    let needs = (needs > 0).then(|| {
        if !wide {
            needs.to_string()
        } else if needs == 1 {
            "1 needs you".to_string()
        } else {
            format!("{needs} need you")
        }
    });
    (wide.then_some("Compass"), needs)
}

/// The columns Compass's item's cells take, saying `words`, with `span` the columns words
/// take as the bar draws them: its place on the cell tier, and what the bar counts it as
/// needing on every tier.
pub fn compass_cells((name, needs): CompassSaid, span: &dyn Fn(&str) -> u16) -> u16 {
    let mut width = 2 + 1;
    if let Some(name) = name {
        width += span(name) + 1;
    }
    if let Some(needs) = needs {
        width += span(needs) + 1;
    }
    width
}

/// Where the count of what needs the person starts in Compass's item where it has no name,
/// from the item's place: as far from the dot as the bell's from its own.
fn compass_count_at(measure: &dyn Measure) -> f32 {
    match measure.cell_pixels() {
        Some((wide, _)) => {
            bell_count_at(measure, 1.0 + STATUS_PAD, true) + 1.0 / wide.max(1) as f32
        }
        None => 3.0,
    }
}

/// Compass's item's chip from its place `at`, saying `words`, as where it starts and ends, in
/// columns: the air rule's 8 px before the mark's ink and after the words'. Sized by its cells,
/// it had 10 before the mark and 54 after the words (the ui-expert's review). None without
/// pixels, where the item keeps the cells it was always given.
pub fn compass_chip(
    measure: &dyn Measure,
    at: f32,
    (name, needs): CompassSaid,
) -> Option<(f32, f32)> {
    let air = columns(LINE_AIR, measure)?;
    let icon = status_icon(measure);
    // Placed as `draw_compass` places them.
    let mark = 1.0 + STATUS_PAD;
    let (mut end, mut x) = (mark + icon, 3.0);
    if let Some(name) = name {
        x += measure.width(name, STATUS_FONT);
        end = x;
        x += 0.7;
    } else if needs.is_some() {
        x = compass_count_at(measure);
    }
    if let Some(needs) = needs {
        end = x + measure.width(needs, STATUS_FONT);
    }
    let (before, after) = (air - ICON_BEARING, air - WORDS_END_BEARING);
    Some((at + (mark - icon - before).max(0.0), at + end + after))
}

/// Compass's item at (`at`, `end`) on row `y`, or at its `placed` chip where there are
/// pixels: its mark and name, and what needs the person in the colour that says so, with the
/// needs-you dot the bar's other word of it has, lit while `hovered` or what it opens is
/// `showing`, its chip filled with `fill`. Quiet when nothing needs the person. Gives its chip.
pub fn draw_compass(
    grid: &mut Grid,
    (at, end): (u16, u16),
    y: u16,
    ((name, needs), placed): (CompassSaid, Option<(f32, f32)>),
    (hovered, showing, fill): (bool, bool, Option<Rgb>),
    (theme, measure, one_row): ItemLook,
) -> Bounds {
    let bar = theme.status;
    // The height of every item's chip: a count ending in “you” needs it to clear the chip's
    // foot on a roomy graphical row.
    let (top, bottom) = item_chip(measure, one_row);
    // Where the bar's items are placed, its mark and words from the chip's start.
    let words = (name, needs);
    let from = match (placed, compass_chip(measure, 0.0, words)) {
        (Some((left, _)), Some((offset, _))) => left - offset,
        _ => f32::from(at),
    };
    let (left, right) =
        compass_chip(measure, from, words).unwrap_or((at as f32 + 0.4, end as f32 - 0.4));
    let chip = Bounds::cells(left, y as f32 + top, right - left, bottom - top);
    if let Some(fill) = fill {
        grid.panel(chip, 22, Some(fill), None);
    }
    let color = if hovered || showing {
        theme.text.fg
    } else {
        bar.fg
    };
    let style = Style { fg: color, ..bar };
    let icon = status_icon(measure);
    let middle = from + 1.0 + STATUS_PAD;
    let level = y as f32 + (top + bottom) / 2.0;
    // What needs the person is said in the bell's form: the mark in the amber with the dot on
    // its corner, and the count in the amber after it (#154). A separate dot before the count
    // was a third form.
    // While what it opens shows, it's plain with no dot, as the bell's is.
    let wants = needs.is_some() && !showing;
    let mark = if wants { theme.attention } else { color };
    grid.glyph(
        from + 1.0,
        y,
        Icon::Compass,
        mark,
        "◈",
        Style { fg: mark, ..bar },
    );
    if let Some(Paint::Icon { bounds, .. }) = grid.paint.last_mut() {
        *bounds = Bounds::cells(middle - icon, level - icon / 2.0, icon * 2.0, icon);
    }
    // Placed by what the words measure, so the count stands as near its name as the name
    // does its mark; the cells follow on.
    let (mut x, mut cell) = (from + 3.0, at + 3);
    if let Some(name) = name {
        cell = grid.label_at(x, cell, y, name, style, end, 90) + 1;
        x += measure.width(name, STATUS_FONT) + 0.7;
    } else if needs.is_some() {
        x = from + compass_count_at(measure);
    }
    if let Some(needs) = needs {
        if wants {
            // A pixel further out and up than the bell's: the compass's ring is rounder than
            // the bell's shoulder and touched the dot (ui-expert, 206-compass-bar-narrow).
            let (px, py) = measure.cell_pixels().map_or((0.0, 0.0), |(wide, tall)| {
                (1.0 / wide.max(1) as f32, 1.0 / tall.max(1) as f32)
            });
            let dot_x = middle + icon * 0.6 + 4.0 * px;
            need_dot(
                grid,
                (theme, measure),
                (dot_x, level - py),
                fill.unwrap_or(bar.bg),
            );
        }
        let said = Style { fg: mark, ..bar };
        grid.label_at(x, cell, y, needs, said, end, 90);
    }
    chip
}

/// Columns the status bar gives a branch's name, so a long one can't crowd the message.
pub const STATUS_BRANCH_WIDTH: u16 = 28;

/// Where the branch `name` sits from column `at`, as (start, end) columns: to its chip's end
/// as measured, so what follows starts the same way after any name. By its letters, the hints
/// stood 85 px after "mainline" and 28 after a long branch (the ui-expert's review of to-do
/// 121).
pub fn branch_spot(at: u16, name: &str, measure: &dyn Measure) -> (u16, u16) {
    if measure.in_cells() {
        // A column a letter, as drawn: the mark, a space, the name and a space.
        let name = name.chars().count() as u16;
        return (at, at + 2 + name.min(STATUS_BRANCH_WIDTH) + 1);
    }
    let name = measure.width(name, STATUS_FONT);
    let room = f32::from(STATUS_BRANCH_WIDTH);
    let chip = 1.95 + name.min(room) + STATUS_PAD + BRANCH_MARK_BEARING;
    (at, at + chip.ceil() as u16 + 1)
}

/// Where the count of problems sits from column `at`, as (start, end) columns, with `errors`
/// among them or not.
pub fn problems_spot(at: u16, (count, errors): (usize, bool)) -> (u16, u16) {
    let mark = if errors { "⊗" } else { "⚠" };
    (at, at + format!("{mark} {count}  ").chars().count() as u16)
}

/// Prose counts share one label across frame and state windows.
pub fn word_label(total: u64, selected: Option<u64>, paper: bool, tracking: bool) -> String {
    let noun = if total == 1 { "word" } else { "words" };
    let whole = if paper { " in the paper" } else { "" };
    let prefix = if tracking { "Tracking changes  " } else { "" };
    let selection = selected.map_or_else(String::new, |n| format!("{n} of "));
    format!("{prefix}{selection}{total} {noun}{whole}")
}
