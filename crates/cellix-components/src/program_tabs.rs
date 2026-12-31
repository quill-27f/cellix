//! The parts of a program's tab in the side pane: its mark, its name cut to the room it has,
//! what its agent is doing, and the edge of the sheet it stands on. Both routes draw them so.
use cellix_render::{ALL_CORNERS, Bounds, Font, Grid, Measure, Paint, Rect, Rgb, Style};
use cellix_wire::state::Mark;

use crate::icons::{ProgramMark, paint_program_mark};
use crate::theme::Theme;

/// How tall that mark is, in the terminal's lines: a spinner of 12 pt, and a dot half that.
pub const MARK_SIZE: f32 = 0.65;

pub const ICON_SIZE: f32 = cellix_render::SMALL_GLYPH;

/// Toolbar actions share Desktop's 16pt box. Small inline marks stay at text size.
pub const ACTION_ICON: f32 = cellix_render::GLYPH;

/// The chip behind one of them that's showing or hovered, in columns and rows: as tall as a
/// button, with the icon's box 8 px inside it at the sides.
pub const ACTION_PILL: (f32, f32) = (2.75, 0.89);

/// How tall the accent's line on the tab in front is, in rows: the file tabs' own.
const FRONT_LINE: f32 = 0.06;

/// The mark at the end of a tab's name, and before its ×: what the agent in it is doing, as
/// far as it wants anyone to know.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TabMark {
    /// Turning, in the accent.
    Working,
    /// It's asking: for leave, a ring round a dot in amber, or a question to answer, a
    /// question mark in the accent (#127).
    NeedsYou { question: bool },
    /// A tick in green: it finished while its tab wasn't in front.
    Done,
    /// A cross in red: its last turn was cut short, until it goes on.
    Failed,
}

impl TabMark {
    /// What the mark says the agent wants of the person, as every notification says it (#127).
    pub fn want(self) -> Option<crate::want::Want> {
        use crate::want::Want;
        match self {
            TabMark::Working => None,
            TabMark::NeedsYou { question: false } => Some(Want::Approval),
            TabMark::NeedsYou { question: true } => Some(Want::Question),
            TabMark::Done => Some(Want::Done),
            TabMark::Failed => Some(Want::Failed),
        }
    }
}

/// The colour of a tab's mark: the accent while it works, the attention colour when it asks,
/// and green when it's done.
pub fn mark_colour(mark: TabMark, theme: &Theme) -> Rgb {
    mark.want().map_or(theme.accent, |want| want.colour(theme))
}

/// The pane's tab in front, in the shape a file's has: the colour of the pane under it, the
/// accent's line along its top, and its top corners rounded into the strip. In cells the
/// colour alone says it.
pub fn front_tab(grid: &mut Grid, tab: Rect, theme: &Theme, in_cells: bool) {
    let style = Style {
        bg: theme.sidebar.bg,
        underline: false,
        ..theme.tab
    };
    grid.fill(tab, style);
    if in_cells {
        return;
    }
    let (x, y, w) = (f32::from(tab.x), f32::from(tab.y), f32::from(tab.w));
    grid.panel(
        Bounds::cells(x, y + 1.0 - FRONT_LINE, w, FRONT_LINE),
        0,
        Some(theme.accent),
        None,
    );
}

/// A program's mark on its tab: a shape whose middle is at `middle` where there are pictures,
/// and its letter in `cell` on cells. Any other program's square has its initial cut out of
/// it, and on cells is that letter.
pub fn tab_icon(
    grid: &mut Grid,
    (icon, color, letter): ProgramMark,
    (middle, cell): (f32, u16),
    y: u16,
    style: Style,
) {
    let across = ICON_SIZE * 2.0;
    let top = y as f32 + (1.0 - ICON_SIZE) / 2.0;
    let bounds = Bounds::cells(middle - across / 2.0, top, across, ICON_SIZE);
    paint_program_mark(grid, bounds, (icon, color, letter), style.bg);
    let shown = Style {
        fg: color,
        painted: true,
        ..style
    };
    let mut buffer = [0; 4];
    let fallback = match letter {
        Some(letter) => &*letter.encode_utf8(&mut buffer),
        None => crate::icons::fallback(icon),
    };
    grid.put_str(cell, y, fallback, shown, cell + 1);
}

/// A name a number tells apart from another that reads alike: what's before its " (2)", and
/// the number.
pub fn numbered_name(text: &str) -> Option<(&str, &str)> {
    let (head, number) = text.strip_suffix(')')?.rsplit_once(" (")?;
    let digits = !number.is_empty() && number.chars().all(|c| c.is_ascii_digit());
    (digits && !head.is_empty()).then_some((head, number))
}

/// `letters` of a tab's name and the "…", with its number after them where it has one.
pub fn cut_to(text: &str, letters: usize) -> String {
    let (head, number) = numbered_name(text).map_or((text, None), |(h, n)| (h, Some(n)));
    let kept: String = head.chars().take(letters).collect();
    match number {
        Some(number) => format!("{}… ({number})", kept.trim_end()),
        None => format!("{}…", kept.trim_end()),
    }
}

/// A tab's name cut with "…" until it fits `room`. One told apart by a number keeps its
/// " (2)" after the "…": cut at its end, two tabs read alike again ("Claude Co…").
pub fn elide_name(text: &str, room: f32, measure: &dyn Measure) -> String {
    let cut = crate::measures::elide(text, room, measure);
    let Some((head, _)) = numbered_name(text).filter(|_| cut != text) else {
        return cut;
    };
    let font = Font::default();
    for letters in (1..head.chars().count()).rev() {
        let tried = cut_to(text, letters);
        if measure.width(&tried, font) <= room {
            return tried;
        }
    }
    cut
}

/// What an agent is doing, at `x`: turning while it works, a dot when it asks or is done. Its
/// letter on the cell tier is in a column of its own.
pub fn draw_mark_in(
    grid: &mut Grid,
    (at, y): ((f32, u16), u16),
    mark: TabMark,
    style: Style,
    theme: &Theme,
) {
    let color = mark_colour(mark, theme);
    match mark.want() {
        None => grid.spinner_in(at, y, MARK_SIZE, color, style),
        // The shape of what it wants, where the dot was: a ring round a dot, a question mark,
        // a tick, a cross (#127).
        Some(want) => {
            let (x, cell) = at;
            let style = Style {
                fg: color,
                painted: true,
                ..style
            };
            grid.glyph_in((x, cell), y, (want.mark_icon(), color), want.mark(), style);
            if let Some(Paint::Icon { bounds, .. }) = grid.paint.last_mut() {
                let size = MARK_SIZE;
                // The dot's own square: the mark is no wider than the dot it stands in for.
                *bounds = Bounds::cells(x, y as f32 + (1.0 - size) / 2.0, 2.0, size);
            }
        }
    }
}

/// How wide a lead's bar is, of a column, and how much of its row it stands in. Counted in
/// pixels it was half as wide on a dense screen, and read as a tick, not as a colour.
const BAR_WIDTH: f32 = 0.28;
const BAR_TALL: f32 = 0.6;

/// The upright bar in a lead's colour at column `x` of row `y`: before the lead's own row, and
/// at the start of each of its helpers' tabs. "▎" in `cell` on cells.
pub fn lead_bar(
    grid: &mut Grid,
    (x, cell): (f32, u16),
    y: u16,
    slot: u8,
    (measure, theme): (&dyn Measure, &Theme),
    ground: Style,
) {
    let fg = theme.lead(slot);
    if measure.in_cells() {
        grid.put_str(cell, y, "▎", Style { fg, ..ground }, cell + 1);
        return;
    }
    // What's shorter than a row keeps the height it has on the terminal's own line, so a
    // taller row is asked for by as much more.
    let tall = BAR_TALL * measure.row_air();
    grid.paint.push(Paint::Panel {
        bounds: Bounds::cells(x, f32::from(y) + (1.0 - tall) / 2.0, BAR_WIDTH, tall),
        radius: 4,
        fill: Some(fg),
        border: None,
        shadow: false,
        dashed: false,
        inset: true,
    });
}

/// How round a sheet's corners are, and the columns of the frame between two sheets.
const SHEET_RADIUS: u8 = 28;

/// A sheet's edge where there are pictures: its corners cut round in the frame's colour, and
/// a line round it. Over what the sheet holds, so that can't break it.
pub fn sheet_edge(grid: &mut Grid, bounds: Bounds, frame: Rgb, line: Rgb) {
    let least = cellix_render::UNIT * 2;
    if bounds.w < least || bounds.h < least {
        return;
    }
    grid.corners(bounds, SHEET_RADIUS, frame, ALL_CORNERS);
    grid.panel(bounds, SHEET_RADIUS, None, Some(line));
}

impl TabMark {
    /// What the server says of a program, where this client knows it.
    pub fn of(mark: Mark) -> Option<Self> {
        Some(match mark {
            Mark::Working => TabMark::Working,
            Mark::NeedsYou => TabMark::NeedsYou { question: false },
            Mark::Question => TabMark::NeedsYou { question: true },
            Mark::Done => TabMark::Done,
            Mark::Failed => TabMark::Failed,
            Mark::Unknown => return None,
        })
    }
}
