//! The palette's field and list, drawn the same by a frame window and a state window (#115):
//! where it stands, how a row is drawn from its `Parts`, how a press finds its row, how what's
//! typed is matched and picked out, and how the pick steps over rules and headings. What a
//! palette lists, and what picking a row does, stays with whoever keeps the list: Quick Open's
//! files and the folder finder in the app, the commands in a state window too.

use std::rc::Rc;

use cellix_render::{Bounds, Font, Grid, Icon, Measure, Rect, Rgb, Style};

use crate::field::TextBox;
use crate::measures::field_lift;
use crate::theme::Theme;
use cellix_wire::folders::{Row as FolderRow, THIS_FOLDER};

pub const WIDTH: u16 = 64;
/// Text in the search field, as a percentage of the interface font.
pub const INTERFACE_SIZE_PERCENT: u8 = 100;
/// Rows of the list in view at once.
pub const ROWS: u16 = 12;
/// A kind's icon, what the cell tier shows instead, and its colour: VS Code's purple for
/// what runs, orange for types, blue for fields and teal for the rest.
pub fn kind_icon(kind: u64, theme: &Theme) -> (Icon, &'static str, Rgb) {
    let light = theme.is_light();
    let pick = |dark: Rgb, lightened: Rgb| if light { lightened } else { dark };
    match kind {
        6 | 9 | 12 | 24 | 25 => (
            Icon::SymbolFunction,
            "ƒ",
            pick(Rgb(0xcb, 0xa6, 0xf7), Rgb(0x88, 0x39, 0xef)),
        ),
        5 | 10 | 11 | 19 | 23 | 26 => (
            Icon::SymbolType,
            "◆",
            pick(Rgb(0xfa, 0xb3, 0x87), Rgb(0xd2, 0x4f, 0x0b)),
        ),
        7 | 8 | 20 => (Icon::SymbolField, "▪", theme.accent),
        _ => (
            Icon::SymbolValue,
            "≡",
            pick(Rgb(0x94, 0xe2, 0xd5), Rgb(0x17, 0x92, 0x99)),
        ),
    }
}

pub const QUICK_HINT: &str = "Search files, :line, @ symbols, # all symbols, > commands";
/// The most rows a picker dropped from a control lists, so it stays near what opened it and
/// covers less of the page, above it as under it (ui-expert, 0.39).
pub const DROPPED_ROWS: u16 = 8;
/// Asked before a change is turned down: Enter turns it down, Esc keeps it.
pub const REJECT_ASK: &str = "Why reject it? Enter rejects, Esc keeps it";
/// Space from the panel's edge to the icon and the text of the list, which line up: two
/// columns, as text stands inside whatever holds it.
const TEXT_INSET: f32 = 2.0;
/// How far a floating panel reaches past its rows: not at all, so it ends on a row line and
/// never cuts through the text rows above and below it. A row's own air keeps its text off
/// the edge.
const PANEL_PADDING: f32 = 0.0;
/// Rows above the list: the field's, and one of air, shared out above the field, between it
/// and the list, and under the list.
pub const HEADER_ROWS: u16 = 2;
/// How far the field's box stands inside its row, above and below: the box is nine tenths of
/// its row, as the design draws a field. A box with another under it is a little shorter
/// (`FIELD_AIR`); this one has a row's air shared round it.
const BOX_AIR: f32 = 0.055;
/// The band behind the picked row, as a menu's is, and a column in from each side, where
/// the field's box stands too.
const BAND_HEIGHT: f32 = crate::measures::BAND_HEIGHT;
const BAND_INSET: f32 = 1.0;
const BAND_AIR: f32 = (1.0 - BAND_HEIGHT) / 2.0;
/// The air above the field's box, between the box and the first row's band, and under the
/// last row's band: the header's spare row and what the box and the bands leave of their
/// own rows, in three equal parts. The panel still starts and ends on a row line.
const AIR: f32 = (1.0 + 2.0 * BOX_AIR + 2.0 * BAND_AIR) / 3.0;
/// How far down its row the field is painted, and how far up theirs the rows of the list
/// are, to stand that far apart. Only paint can show it: in cells the field has the first
/// row, the list starts on the third, and the row between them is the air.
const FIELD_DROP: f32 = AIR - BOX_AIR;
const LIST_LIFT: f32 = AIR - BAND_AIR;
/// How tall the caret is, in rows: from a tall letter's head to a tail's foot, about the
/// box's middle, which is where the words stand once they're raised in it.
const CARET: f32 = 0.62;
/// How far a row's words stand after its icon, as the field's stand after its own.
const AFTER_ICON: f32 = 2.3;
/// Columns between a row's words and what's at its far end, at the least.
const FAR_GAP: f32 = 2.0;
/// The size of what's quieter on a row: what follows its words, and what's at its far end.
pub const QUIET_SIZE: u8 = 85;
/// The least the thumb at the list's edge is, in rows: less is a speck.
const THUMB: f32 = 1.2;
/// Rows the list moves for a notch of the wheel.
const NOTCH: isize = 2;
/// Air between what's typed and the status at the field's right end, in cells.
const STATUS_GAP: f32 = 1.5;
/// How far before the hint the caret stands in an empty field, and how far after the last
/// letter typed, so it touches neither.
const CARET_BEFORE: f32 = 0.15;
const CARET_AFTER: f32 = 0.05;
/// How far what's set smaller on a row is dropped, in rows, to stand on the words' own
/// baseline: centred in the row it stood a pixel high.
const QUIET_DROP: f32 = 0.035;
/// The thumb's width, in columns: 4 px, in the middle of the column it has.
const THUMB_WIDE: f32 = 0.25;

/// Where a palette stands on `screen`: centred, below the breadcrumbs, so its edge doesn't
/// run through them.
pub fn area(screen: Rect) -> Rect {
    let width = WIDTH.min(screen.w);
    Rect::new(
        screen.x + (screen.w - width) / 2,
        // Below the breadcrumbs, so its edge doesn't run through them, or where its screen
        // starts lower down, as a picker dropped from a control's does.
        screen.y.max(3),
        width,
        ROWS + HEADER_ROWS,
    )
}

/// The screen a palette is centred on: the window's, a column or two along where centred its
/// edges would stand on one of a sheet's upright `lines` (`measures::clear_of_lines`).
pub fn screen_clear_of(screen: Rect, lines: &[f32], measure: &dyn Measure) -> Rect {
    let area = area(screen);
    let edges = (f32::from(area.x), f32::from(area.right()));
    let by = crate::measures::clear_of_lines(lines, edges, measure);
    let along = by.unsigned_abs();
    if by > 0 {
        Rect {
            x: screen.x + along,
            ..screen
        }
    } else {
        // Its middle a column to the left for each two columns fewer.
        Rect {
            w: screen.w.saturating_sub(along * 2),
            ..screen
        }
    }
}

/// Where a picker of `rows` stands dropped from `control`: right-aligned with it, as wide as
/// its `widest` row and `hint` need, `DROPPED_ROWS` at most, its field on the row under the
/// control, or its last row over the control where there's no room down to `bottom`. Says
/// whether it's above.
pub fn dropped(
    (widest, hint): (u16, &str),
    rows: usize,
    control: Rect,
    bottom: u16,
) -> (Rect, bool) {
    // Two columns either side of a row's words, and three of the field's to its hint.
    let width = (widest + 4)
        .max(hint.chars().count() as u16 + 6)
        .max(control.w)
        .min(WIDTH)
        .min(control.right());
    let tall = rows.clamp(1, usize::from(DROPPED_ROWS)) as u16 + HEADER_ROWS;
    let below = control.bottom();
    let (y, above) = if below + tall <= bottom {
        (below, false)
    } else if control.y >= tall + 3 {
        (control.y - tall, true)
    } else if bottom.saturating_sub(below) >= control.y.saturating_sub(3) {
        (bottom.saturating_sub(tall).max(3), false)
    } else {
        (3, true)
    };
    (Rect::new(control.right() - width, y, width, tall), above)
}

/// One row of the list, as it's drawn.
pub enum Row {
    /// A blank row with a line through it, between groups.
    Gap,
    /// A quiet line under a row, as the whole path a new folder will be made at.
    Note(String),
    /// A group's name, over its rows, as RECENTLY USED.
    Header(String),
    /// Something to pick.
    Pick(Parts),
}

/// What a row to pick shows: an icon, its words with the typed letters picked out,
/// something quieter after them, and something at its far end.
#[derive(Default)]
pub struct Parts {
    /// The icon, what a terminal without pictures shows for it, and its colour.
    pub icon: Option<(Icon, &'static str, Rgb)>,
    pub words: String,
    /// Which letters of the words were typed.
    pub hits: Vec<usize>,
    /// Whether the words are a path, which loses the folders after its start when it's too
    /// long for the row.
    pub path: bool,
    /// After the words and quieter: a file's folder, what a symbol sits in, what a task runs.
    pub aside: String,
    pub aside_hits: Vec<usize>,
    pub aside_path: bool,
    /// At the row's far end: its keys, a note, its group, the line it opens at.
    pub far: Option<String>,
    /// The words' own colour, where it isn't the list's: why a folder can't be made.
    pub tone: Option<Rgb>,
    /// A tick box first, whose cell the cell tier marks as painted.
    pub tick: bool,
}

/// A palette as it stands, for drawing it and placing presses on it: its field and where its
/// list is. The rows themselves come from whoever keeps the list, as they're drawn.
pub struct Shown<'a> {
    pub query: &'a TextBox,
    /// What the empty field says.
    pub hint: &'a str,
    /// What the field says at its far end: what's still happening, or what the keys do.
    pub status: Option<&'a str>,
    /// Whether the rows have icons. Then the field has its own, the search icon over the
    /// rows' icons and what's typed over their words.
    pub icons: bool,
    /// The folder finder, which floats over several different surfaces and has small icons.
    pub floating: bool,
    /// What the list's one row says when there's nothing in it.
    pub nothing: &'a str,
    /// How many rows the list has, the first in view, and the picked one.
    pub count: usize,
    pub top: usize,
    pub selected: usize,
    /// The most rows of the list it shows: `ROWS`, or `DROPPED_ROWS` dropped from a control.
    pub most: u16,
    /// Whether it stands above the control it dropped from, where its list wouldn't fit
    /// under it: its shadow then stops at its own foot rather than fall on that control.
    pub above: bool,
}

impl Shown<'_> {
    /// How many rows of the list are drawn: at least one, which says so when there's
    /// nothing to list, so the field never moves as the list empties and fills.
    pub fn rows(&self) -> u16 {
        self.count.clamp(1, usize::from(self.most)) as u16
    }

    /// What it covers now, with the rows it has.
    pub fn shown(&self, screen: Rect) -> Rect {
        let area = area(screen);
        Rect::new(area.x, area.y, area.w, self.rows() + HEADER_ROWS)
    }

    /// The row of the list at `(x, y)`, `y` with its fraction of a row. The rows are painted
    /// a little above the cells that hold their words, and a press lands on what's painted.
    pub fn row_at(&self, screen: Rect, (x, y): (u16, f32), measure: &dyn Measure) -> Option<usize> {
        let area = area(screen);
        if x < area.x || x >= area.right() {
            return None;
        }
        let lift = if measure.in_cells() { 0.0 } else { LIST_LIFT };
        let row = (y - (f32::from(area.y + HEADER_ROWS) - lift)).floor();
        let shown = self
            .count
            .saturating_sub(self.top)
            .min(usize::from(self.most));
        (row >= 0.0 && (row as usize) < shown).then(|| self.top + row as usize)
    }

    /// Where what's typed starts in the field, how wide each of its letters is, and how
    /// many of them are out of sight before the field's start: a query longer than the
    /// field shows the part the caret is in.
    fn typed_window(&self, area: Rect, measure: &dyn Measure) -> (f32, Rc<Vec<f32>>, usize) {
        let font = Font {
            size: INTERFACE_SIZE_PERCENT,
            ..Font::default()
        };
        // Where a row's words start: after its icon, in a list whose rows have icons.
        let after_icon = if self.icons { AFTER_ICON } else { 0.0 };
        let x = area.x as f32 + TEXT_INSET + after_icon;
        let room = f32::from(area.right().saturating_sub(2)) - x - 0.5;
        let advances = measure.advances(self.query, font);
        let before = self.query[..self.query.caret()].chars().count();
        let hidden = hidden_before(&advances, before, room);
        (x, advances, hidden)
    }

    /// The cell what's typed starts in.
    fn first_cell(&self, area: Rect) -> u16 {
        area.x + if self.icons { 4 } else { 2 }
    }

    /// The byte of what's typed a press or a drag at `x` stands at: the nearer edge of the
    /// letter there, and past the words, their end.
    pub fn field_place(&self, screen: Rect, x: f32, measure: &dyn Measure) -> usize {
        let area = area(screen);
        let (painted, advances, hidden) = self.typed_window(area, measure);
        // In cells the words start on a cell, a little before where they're painted.
        let start = if measure.in_cells() {
            f32::from(self.first_cell(area))
        } else {
            painted
        };
        let mut edge = start;
        let mut letters = hidden;
        for advance in advances.iter().skip(hidden) {
            if x < edge + advance / 2.0 {
                break;
            }
            edge += advance;
            letters += 1;
        }
        let at = self.query.char_indices().nth(letters);
        at.map_or(self.query.len(), |(at, _)| at)
    }

    /// Draws it centred on `screen`, which may be the window's moved along a column to keep
    /// the palette's edges off a sheet's line. `hover` is where the pointer is, its row with
    /// the fraction; `row` gives each row in view, by its place in the list and whether it's
    /// picked, with the key its region is known by.
    pub fn draw(
        &self,
        grid: &mut Grid,
        screen: Rect,
        hover: Option<(u16, f32)>,
        row: &dyn Fn(usize, bool) -> (usize, Row),
        (measure, theme): (&dyn Measure, &Theme),
    ) {
        use cellix_render::{RegionKind, region};
        let start = grid.painted_so_far();
        let area = self.shown(screen);
        let fine = !measure.in_cells();
        let overlay;
        let theme = if !self.floating && !self.above && screen.y == 0 {
            clear_shadow(grid, area);
            overlay = overlay_theme(theme, measure);
            &overlay
        } else {
            theme
        };
        if self.floating && fine {
            // The folder picker can float over several different surfaces.
            // Let the rounded panel supply its own background at the corners.
            grid.over_background(|grid| raised(grid, area, theme));
        } else if self.above && fine {
            raised_over(grid, area, theme);
        } else {
            raised(grid, area, theme);
        }
        let from = grid.painted_so_far();
        let caret = self.draw_field(grid, area, measure, theme);
        let drop = if fine { FIELD_DROP } else { 0.0 };
        grid.lift_since(from, -drop);
        // The caret in the middle of the box, wherever that's painted.
        grid.cursor = Some((caret as u16, area.y));
        let top = f32::from(area.y) + drop + (1.0 - CARET) / 2.0;
        grid.caret = Some(Bounds::cells(caret, top, 0.0, CARET));
        let from = grid.painted_so_far();
        let pointed = hover.and_then(|at| self.row_at(screen, at, measure));
        if self.count == 0 {
            let quiet = Style {
                fg: theme.popup_dim,
                bg: theme.popup,
                ..theme.bar
            };
            let inset = area.x as f32 + TEXT_INSET;
            let end = area.right().saturating_sub(2);
            let y = area.y + HEADER_ROWS;
            grid.label_at(inset, area.x + 2, y, self.nothing, quiet, end, 100);
        }
        let last = self.count.min(self.top + usize::from(self.most));
        for at in self.top..last {
            let y = area.y + HEADER_ROWS + (at - self.top) as u16;
            let lit = (at == self.selected, pointed == Some(at));
            let (key, shown) = row(at, lit.0);
            let first = grid.painted_so_far();
            draw_row(grid, (area, y), shown, lit, self.floating, (measure, theme));
            let mut state = 0;
            if lit.0 {
                state |= region::SELECTED;
            }
            if lit.1 {
                state |= region::HOVER;
            }
            grid.tag(
                first,
                RegionKind::ListRow,
                Bounds::cells(
                    area.x as f32 + 1.,
                    y as f32,
                    area.w.saturating_sub(2) as f32,
                    1.,
                ),
                region::key(("palette", key)),
                state,
                None,
            );
        }
        self.draw_thumb(grid, area, theme);
        if fine {
            grid.lift_since(from, LIST_LIFT);
        }
        grid.tag_since(
            start,
            RegionKind::Menu,
            Bounds::inset(area, 0., 0.),
            region::key("palette"),
        );
    }

    /// A thumb at the list's edge when there's more than is in view, in the gutter between
    /// the picked row's band and the panel's edge: as much of the list's height as the rows
    /// in view are of all the rows, and as far down it as they are.
    fn draw_thumb(&self, grid: &mut Grid, area: Rect, theme: &Theme) {
        let (all, shown) = (self.count as f32, f32::from(self.most));
        if all <= shown {
            return;
        }
        let tall = (shown * shown / all).max(THUMB);
        let down = (shown - tall) * self.top as f32 / (all - shown);
        let top = f32::from(area.y + HEADER_ROWS) + down;
        // In cells it's half blocks down the panel's last column, which a row's band leaves
        // clear.
        let style = Style {
            fg: theme.popup_thumb(),
            bg: theme.popup,
            painted: true,
            ..theme.bar
        };
        let x = area.right().saturating_sub(1);
        let cells = top.round() as u16..(top + tall).round().max(top.round() + 1.0) as u16;
        for y in cells {
            grid.put_str(x, y, "▐", style, area.right());
        }
        // In the middle of the column between the band's end and the panel's edge, and
        // lighter than the panel's edge line, which it read as a second one of.
        let left = f32::from(area.right()) - 0.5 - THUMB_WIDE / 2.0;
        let thumb = Bounds::cells(left, top + 0.1, THUMB_WIDE, tall - 0.2);
        grid.panel(thumb, 12, Some(theme.popup_thumb()), None);
        grid.tag_since(
            grid.painted_so_far() - 1,
            cellix_render::RegionKind::ScrollArea {
                content_rows: self.count.min(u32::MAX as usize) as u32,
                top: self.top.min(u32::MAX as usize) as u32,
            },
            Bounds::cells(f32::from(x), f32::from(area.y + HEADER_ROWS), 1., shown),
            cellix_render::region::key("palette scroll"),
        );
    }

    /// The field: its box a column in from the panel's edges, where the picked row's band
    /// stands too, the search icon and what's typed where a row's icon and words are, and
    /// what's still happening at its far end. Returns where the caret stands.
    fn draw_field(&self, grid: &mut Grid, area: Rect, measure: &dyn Measure, theme: &Theme) -> f32 {
        let query = self.query;
        let base = Style {
            fg: theme.text.fg,
            bg: theme.popup_input(),
            ..theme.bar
        };
        let dim = Style {
            fg: theme.popup_dim,
            ..base
        };
        let y = area.y;
        let inside = Rect::new(area.x + 1, y, area.w.saturating_sub(2), 1);
        // In cells the box is a band of the field's colour.
        grid.fill(inside, base);
        let boxed = Bounds::inset(inside, 0.0, palette_inset(measure, BOX_AIR));
        grid.panel(boxed, 22, Some(base.bg), Some(theme.focus));
        grid.tag_since(
            grid.painted_so_far() - 1,
            cellix_render::RegionKind::Field,
            boxed,
            cellix_render::region::key("palette query"),
        );
        if self.icons {
            grid.small_glyph(
                area.x as f32 + TEXT_INSET,
                y,
                Icon::Search,
                theme.popup_dim,
                "⌕",
                base,
            );
        }
        let words = grid.painted_so_far();
        let (x, advances, hidden) = self.typed_window(area, measure);
        let cell = self.first_cell(area);
        // A column inside the box's far edge, as the icon is inside its near one.
        let right = area.right().saturating_sub(2);
        let from = query.char_indices().nth(hidden);
        let shown = &query[from.map_or(query.len(), |(from, _)| from)..];
        let before = query[..query.caret()].chars().count().min(advances.len());
        let wide = |letters: &[f32]| letters.iter().sum::<f32>();
        // Just before the hint, which starts where what's typed will, so the first letter
        // doesn't move anything; and just after the letter it follows.
        let edge = x + wide(&advances[hidden..before]);
        let selected = query.selection().is_some();
        let caret = match caret_nudge_in(query, &advances, before, selected) {
            None => x - CARET_BEFORE,
            // Clear of the letters either side of it, where there are pictures.
            Some(nudge) if !measure.in_cells() => (edge + nudge).max(x - CARET_BEFORE),
            Some(_) => edge + CARET_AFTER,
        };
        let end_of_words = x + wide(&advances[hidden..]);
        // The status keeps clear of what's typed, and gives way to it when both don't fit:
        // the query is what the person is working on.
        let status = self.status.map(|text| {
            let width = measure.width(
                text,
                Font {
                    size: 85,
                    ..Font::default()
                },
            );
            (text, right as f32 - width)
        });
        let status = status.filter(|(_, left)| end_of_words + STATUS_GAP <= *left);
        let end = status.map_or(right, |(_, left)| (left - STATUS_GAP / 2.0) as u16);
        if query.is_empty() {
            grid.label_at(x, cell, y, self.hint, dim, end, 100);
        } else {
            // What's selected of what shows, as the file shows its selection.
            let from = from.map_or(query.len(), |(from, _)| from);
            let selected = query
                .selection()
                .map(|(a, b)| (a.max(from) - from, b.max(from) - from));
            let mark = |grid: &mut Grid, drawn| {
                if let Some(range) = selected {
                    let pair = (measure, theme);
                    box_selection(
                        grid,
                        (x, cell, y),
                        shown,
                        range,
                        (100, end, BOX_SELECTION_INSET),
                        base.bg,
                        pair,
                        drawn,
                    );
                }
            };
            mark(grid, false);
            grid.label_at(x, cell, y, shown, base, end, 100);
            mark(grid, true);
        }
        if let Some((text, _)) = status {
            grid.label_right(right, y, text, dim, 85);
            grid.drop_last(QUIET_DROP);
        }
        grid.lift_since(words, field_lift(measure));
        caret.min(right as f32)
    }
}

/// One row of the list: a rule, a group's name, a note, or something to pick.
fn draw_row(
    grid: &mut Grid,
    (area, y): (Rect, u16),
    row: Row,
    (picked, pointed): (bool, bool),
    floating: bool,
    (measure, theme): (&dyn Measure, &Theme),
) {
    let base = Style {
        fg: theme.text.fg,
        bg: theme.popup,
        ..theme.bar
    };
    let parts = match row {
        Row::Gap => {
            let across = area.w as f32 - TEXT_INSET * 2.0;
            let rule = Bounds::cells(area.x as f32 + TEXT_INSET, y as f32 + 0.5, across, 0.0);
            grid.hairline(rule, theme.popup_border);
            return;
        }
        Row::Note(text) => {
            let small = Style {
                fg: theme.popup_dim,
                ..base
            };
            let room = (area.w as f32 - TEXT_INSET * 2.0 - 2.0).max(1.0);
            // A note that names a path after its words ("Makes /a/long/path") keeps the words
            // and cuts only the path, so what it says is never the part that goes.
            let shown = match text.find(" /").or_else(|| text.find(" ~")) {
                Some(at) => {
                    let (lead, path) = text.split_at(at + 1);
                    let font = Font {
                        size: QUIET_SIZE,
                        ..Font::default()
                    };
                    let left = (room - measure.width(lead, font)).max(1.0);
                    format!("{lead}{}", path_cut_at(path, left, QUIET_SIZE, measure))
                }
                None => path_cut_at(&text, room, QUIET_SIZE, measure),
            };
            grid.label_at(
                area.x as f32 + TEXT_INSET + AFTER_ICON,
                area.x + 2,
                y,
                &shown,
                small,
                area.right(),
                QUIET_SIZE,
            );
            return;
        }
        Row::Header(name) => {
            let small = Style {
                fg: theme.popup_dim,
                bold: true,
                ..base
            };
            let inset = area.x as f32 + TEXT_INSET;
            grid.label_at(inset, area.x + 2, y, &name, small, area.right(), 80);
            let font = Font {
                size: 80,
                ..Font::default()
            };
            let from = inset + measure.width(&name, font) + 1.0;
            let across = (area.x as f32 + area.w as f32 - TEXT_INSET - from).max(0.0);
            let rule = Bounds::cells(from, y as f32 + 0.5, across, 0.0);
            grid.hairline(rule, theme.popup_border);
            return;
        }
        Row::Pick(parts) => parts,
    };
    // The picked row's colour is in its cells too, which is all a terminal without
    // pictures has to show it by.
    let base = Style {
        bg: if picked { theme.pick } else { theme.popup },
        ..base
    };
    if picked || pointed {
        let fill = if picked {
            theme.pick
        } else {
            theme.popup_hover
        };
        if picked {
            let cells = Rect::new(area.x + 1, y, area.w.saturating_sub(2), 1);
            grid.fill(cells, base);
        }
        let inset = palette_inset(measure, BAND_AIR);
        let band = Bounds::cells(
            area.x as f32 + BAND_INSET,
            y as f32 + inset,
            area.w as f32 - BAND_INSET * 2.0,
            1.0 - 2.0 * inset,
        );
        grid.panel(band, 18, Some(fill), None);
    }
    let quiet = Style {
        // The picked row's band is lighter, so what's quiet on it needs to be lighter
        // too, and still quieter than the words.
        fg: if picked {
            theme.quiet_on_pick()
        } else {
            theme.popup_dim
        },
        ..base
    };
    let right = area.right().saturating_sub(2);
    let small = Font {
        size: QUIET_SIZE,
        ..Font::default()
    };
    // What's at the far end first: the words stop short of it.
    let mut end = f32::from(right);
    if let Some(far) = &parts.far {
        grid.label_right(right, y, far, quiet, QUIET_SIZE);
        grid.drop_last(QUIET_DROP);
        end -= measure.width(far, small) + FAR_GAP;
    }
    let (mut x, mut cell) = (area.x as f32 + TEXT_INSET, area.x + 2);
    if let Some((icon, fallback, colour)) = parts.icon {
        let style = Style { fg: colour, ..base };
        if floating {
            grid.small_glyph(x, y, icon, colour, fallback, style);
        } else {
            grid.glyph(x, y, icon, colour, fallback, style);
        }
        x += AFTER_ICON;
        cell += 2;
    }
    // Words are cut at a cell's edge, so that's what a path is fitted to: fitted to the
    // fraction of a cell past it, its last letter was cut through.
    let stop = end.max(0.0) as u16;
    let end = f32::from(stop);
    // A path too long for its row keeps its end, which names the file or the folder,
    // and loses the folders before it. What was picked out in it no longer stands where
    // it did.
    let (words, hits) = match parts.path {
        true => {
            let fitted = path_cut(&parts.words, end - x, measure);
            let whole = fitted == parts.words;
            (fitted, if whole { parts.hits.as_slice() } else { &[] })
        }
        false => (parts.words.clone(), parts.hits.as_slice()),
    };
    let lit = theme.accent;
    let said = Style {
        fg: parts.tone.unwrap_or(base.fg),
        ..base
    };
    let after = runs(
        grid,
        (x, cell, y),
        (&words, hits),
        (said, lit),
        (stop, 100),
        measure,
    );
    if measure.in_cells() && parts.tick {
        grid.set_style(Rect::new(cell, y, 1, 1), |s| Style { painted: true, ..s });
    }
    if parts.aside.is_empty() {
        return;
    }
    // A column after the words, and nothing at all when there's no room to say much.
    let (from, cell) = (after.0 + 1.0, after.1 + 1);
    let room = end - from;
    if room < 4.0 {
        return;
    }
    let (aside, hits) = match parts.aside_path {
        true => {
            let fitted = path_cut_at(&parts.aside, room, QUIET_SIZE, measure);
            let whole = fitted == parts.aside;
            (
                fitted,
                if whole {
                    parts.aside_hits.as_slice()
                } else {
                    &[]
                },
            )
        }
        false => (parts.aside.clone(), parts.aside_hits.as_slice()),
    };
    let size = (stop, QUIET_SIZE);
    let painted = grid.painted_so_far();
    runs(
        grid,
        (from, cell, y),
        (&aside, hits),
        (quiet, lit),
        size,
        measure,
    );
    grid.lift_since(painted, -QUIET_DROP);
}

/// A command's row: its title with what was typed picked out of its name by choice, as it's
/// scored, and its keys at the far end.
pub fn command_parts(label: &str, typed: &str, keys: Option<&str>) -> Parts {
    let name = crate::commands::bare(label);
    let before = label.chars().count() - name.chars().count();
    let in_name = picked_out(typed, name, false);
    let hits = match in_name.is_empty() {
        true => picked_out(typed, label, false),
        false => in_name.into_iter().map(|at| at + before).collect(),
    };
    Parts {
        words: label.to_string(),
        hits,
        far: keys.map(str::to_string),
        ..Parts::default()
    }
}

/// Paints `text` from `x`, the letters in `hits` picked out in `lit` and bold. Returns
/// where it ends, painted and in cells.
pub fn runs(
    grid: &mut Grid,
    (x, cell, y): (f32, u16, u16),
    (text, hits): (&str, &[usize]),
    (style, lit): (Style, Rgb),
    (end, size): (u16, u8),
    measure: &dyn Measure,
) -> (f32, u16) {
    let chars: Vec<char> = text.chars().collect();
    let font = Font {
        size,
        ..Font::default()
    };
    let (mut at_px, mut at_cell, mut i) = (x, cell, 0);
    while i < chars.len() {
        let hit = hits.contains(&i);
        let run_end = (i..chars.len())
            .find(|j| hits.contains(j) != hit)
            .unwrap_or(chars.len());
        let run: String = chars[i..run_end].iter().collect();
        let shown = match hit {
            true => Style {
                fg: lit,
                bold: true,
                ..style
            },
            false => style,
        };
        grid.label_at(at_px, at_cell, y, &run, shown, end, size);
        at_px += measure.width(&run, Font { bold: hit, ..font });
        at_cell += (run_end - i) as u16;
        i = run_end;
    }
    (at_px, at_cell)
}

/// The folder finder's empty field, and what the field's end says once something is typed:
/// the hint has Tab going into a folder, and it's gone with the first letter, which is when
/// someone sees the folder they meant and wants to carry on into it.
pub const FOLDERS_HINT: &str = "Folder or path to open or create · Tab goes into it";

/// The list of branches, and its row that makes one.
pub const BRANCHES_HINT: &str = "Switch branch";
pub const NEW_BRANCH: &str = "New branch…";

pub const GOES_IN: &str = "Tab goes into it · Enter opens it";

/// What a new folder may start with, and what each is for.
pub const START_GIT: (&str, &str) = ("Start a git repository", "to track changes");
pub const START_HARNESS: (&str, &str) = ("Set up a project harness", "agents and a reviewer");

/// What the keys do with this row of the folder finder.
pub fn folder_status(row: &FolderRow) -> Option<&'static str> {
    match row {
        FolderRow::Folder { note, .. } if note == THIS_FOLDER => Some("Enter opens it"),
        FolderRow::Folder { .. } => Some(GOES_IN),
        FolderRow::New { harness: true, .. } => Some("Enter creates it and asks"),
        FolderRow::New { .. } => Some("Enter creates and opens it"),
        FolderRow::Git(_) | FolderRow::Harness(_) => Some("Enter ticks or unticks it"),
        _ => None,
    }
}

/// What a row of the folder finder shows.
pub fn folder_parts(row: &FolderRow, typed: &str, theme: &Theme) -> Parts {
    let mut parts = Parts::default();
    let choice = |parts: &mut Parts, (icon, letter), on: &bool, (name, does): (&str, &str)| {
        parts.icon = Some((icon, letter, theme.accent));
        parts.words = format!("{} {name}", if *on { "☑" } else { "☐" });
        parts.tick = true;
        parts.aside = does.to_string();
    };
    match row {
        FolderRow::Folder {
            written,
            name,
            note,
        } => {
            parts.words = written.clone();
            parts.icon = Some((Icon::FolderFilled, "▸", crate::icons::folder_color(name)));
            parts.path = true;
            parts.hits = picked_out(typed, written, true);
            parts.far = (!note.is_empty()).then(|| note.clone());
        }
        FolderRow::New { written, harness } => {
            parts.icon = Some((Icon::Folder, "+", theme.accent));
            parts.words = match harness {
                true => format!("Create folder {written} and set up its harness"),
                false => format!("Create folder {written} and open it"),
            };
        }
        FolderRow::Cant { written, why } => {
            parts.icon = Some((Icon::CircleX, "!", theme.error));
            parts.words = format!("Can't create {written}: {why}");
            parts.tone = Some(theme.error);
        }
        FolderRow::Git(on) => {
            choice(&mut parts, (Icon::Git, "⎇"), on, START_GIT);
        }
        FolderRow::Harness(on) => {
            choice(&mut parts, (Icon::Folder, "▸"), on, START_HARNESS);
        }
        FolderRow::Gap | FolderRow::Note(_) => {}
    }
    parts
}

/// A path that fits `room` cells: whole, or cut at its left.
pub fn path_cut(text: &str, room: f32, measure: &dyn Measure) -> String {
    path_cut_at(text, room, INTERFACE_SIZE_PERCENT, measure)
}

/// The same for a path at `size` percent of the interface font's. Too long, it keeps where it
/// starts from, `~` or the root, and its end, which names it, and loses the folders between
/// behind a "…", the first of them first: `~/…/parent/name`. Past that its name loses its
/// start. Cut in the middle by letters, the "…" fell somewhere different in each row of a
/// list, and through a folder's name (0.11.0's final review: 103, 133, 138).
pub fn path_cut_at(text: &str, room: f32, size: u8, measure: &dyn Measure) -> String {
    let font = Font {
        size,
        ..Font::default()
    };
    let fits = |tried: &str| measure.width(tried, font) <= room;
    if fits(text) {
        return text.to_string();
    }
    let sep = if text.contains('\\') && !text.contains('/') {
        '\\'
    } else {
        '/'
    };
    let (root, rest) = match text.strip_prefix('~') {
        Some(rest) if rest.starts_with(sep) => (format!("~{sep}"), &rest[1..]),
        _ => match text.strip_prefix(sep) {
            Some(rest) => (sep.to_string(), rest),
            None => (String::new(), text),
        },
    };
    let parts: Vec<&str> = rest.split(sep).filter(|part| !part.is_empty()).collect();
    let joined = |from: usize| parts[from..].join(&sep.to_string());
    // The folders nearest the end, as many as fit after the root and the "…".
    for from in 1..parts.len() {
        let tried = format!("{root}…{sep}{}", joined(from));
        if fits(&tried) {
            return tried;
        }
    }
    let name = parts.last().copied().unwrap_or(rest);
    let tried = format!("…{sep}{name}");
    if fits(&tried) {
        return tried;
    }
    let letters: Vec<char> = name.chars().collect();
    for from in 1..letters.len() {
        let tried: String = std::iter::once('…')
            .chain(letters[from..].iter().copied())
            .collect();
        if fits(&tried) {
            return tried;
        }
    }
    "…".to_string()
}

/// Where rows have extra leading, use it for the icon and the tails of
/// letters. A fractional box on those rows is reduced to the type height
/// by the rasterizer. A full row keeps the extra space inside the box.
fn palette_inset(measure: &dyn Measure, inset: f32) -> f32 {
    if measure.row_air() > 1.0 { 0.0 } else { inset }
}

/// On a light sheet the raised surface has a tint of its own. Leave the
/// input white. Terminals without outlines already use a stronger tint.
pub fn overlay_theme(theme: &Theme, measure: &dyn Measure) -> Theme {
    let mut surface = *theme;
    if theme.is_light() {
        surface.popup = if measure.in_cells() {
            theme.popup_ground(true)
        } else {
            Rgb(0xf3, 0xf4, 0xf7)
        };
    }
    surface
}

/// A centred overlay can split a line of code on either edge. Leave a column
/// for the shadow over that line, including labels drawn in the UI font.
pub fn clear_shadow(grid: &mut Grid, area: Rect) {
    for x in [area.x.checked_sub(1), Some(area.right())]
        .into_iter()
        .flatten()
    {
        if x >= grid.width() {
            continue;
        }
        for y in area.y..area.bottom().min(grid.height()) {
            let style = grid.cell(x, y).style;
            let at = Rect::new(x, y, 1, 1);
            grid.fill(at, style);
            grid.panel(Bounds::inset(at, 0.0, 0.0), 0, Some(style.bg), None);
        }
    }
}

/// A floating panel with room above and below its rows. Paint reaches past the cells, so the
/// cell tier keeps its plain box.
pub fn raised(grid: &mut Grid, area: Rect, theme: &Theme) {
    let base = Style {
        fg: theme.text.fg,
        bg: theme.popup,
        ..theme.bar
    };
    grid.fill(area, base);
    let bounds = Bounds::inset(area, 0.0, -PANEL_PADDING);
    grid.popup(bounds, 28, theme.popup, theme.popup_border);
}

/// `raised`, standing on the row above what opened it: its shadow falls to the sides and
/// ends at its own foot, as a shadow under it would fall on what opened it. The shadow is a
/// bare panel's, as much shorter as a shadow falls (`raster`'s 0.35 of a row), under one
/// that casts none.
fn raised_over(grid: &mut Grid, area: Rect, theme: &Theme) {
    let base = Style {
        fg: theme.text.fg,
        bg: theme.popup,
        ..theme.bar
    };
    grid.fill(area, base);
    let bounds = Bounds::inset(area, 0.0, -PANEL_PADDING);
    let short = Bounds {
        h: bounds.h - cellix_render::UNIT * 35 / 100,
        ..bounds
    };
    grid.paint.push(cellix_render::Paint::Panel {
        bounds: short,
        radius: 28,
        fill: None,
        border: None,
        shadow: true,
        dashed: false,
        inset: false,
    });
    grid.paint.push(cellix_render::Paint::Panel {
        bounds,
        radius: 28,
        fill: Some(theme.popup),
        border: Some(theme.popup_border),
        shadow: false,
        dashed: false,
        inset: false,
    });
    let card = grid.paint.len() - 2;
    grid.tag_since(
        card,
        cellix_render::RegionKind::Card,
        bounds,
        cellix_render::region::key(bounds),
    );
}

/// How far inside its row a one-row box's selection stands, at its top and its foot, in rows:
/// it takes 0.69 of the terminal's line, round the words' ascenders and descenders and clear of
/// the box's line. Paint of 0.7 of the line or more is a control that grows with a taller row
/// (`cellix_render::raster::stood`), and at 0.78 and over it covered the box's focus ring;
/// at 0.64 a "q" hung out of it (the ui-expert's reviews of 08-open-file-select and
/// 11-find-select).
pub const BOX_SELECTION_INSET: (f32, f32) = (0.16, 0.15);
/// The same in a box of several rows, the comment's and the commit message's, where it has
/// the row to itself: from 2 px over the ascenders to 2 px under the descenders. At 0.18 a "y"
/// hung 2 px out of it (13-source-message-select).
pub const ROWS_SELECTION_INSET: (f32, f32) = (0.11, 0.11);

/// What's selected in a box's words, as the file shows its own: the selection's colour
/// behind bytes `a..b` of `text`, whose words start at `x` (`cell` in cells) on row `y`, and
/// the words on it kept readable. Paint goes under the words, so it's called before they're
/// drawn; cells are coloured after, so it's called again once they are (`drawn`).
#[allow(clippy::too_many_arguments)]
pub fn box_selection(
    grid: &mut Grid,
    (x, cell, y): (f32, u16, u16),
    text: &str,
    (a, b): (usize, usize),
    (size, right, (top, foot)): (u8, u16, (f32, f32)),
    ground: Rgb,
    (measure, theme): (&dyn Measure, &Theme),
    drawn: bool,
) {
    let (a, b) = (a.min(text.len()), b.min(text.len()));
    if a >= b || drawn != measure.in_cells() {
        return;
    }
    let font = Font {
        size,
        ..Font::default()
    };
    let advances = measure.advances(text, font);
    let letters = |bytes: usize| text[..bytes].chars().count().min(advances.len());
    let (first, last) = (letters(a), letters(b));
    let before: f32 = advances[..first].iter().sum();
    let wide: f32 = advances[first..last].iter().sum();
    // The file's own selection colour, as VS Code has one for every box: walked toward the
    // accent only where it wouldn't show on the box's ground.
    let band = if measure.in_cells() {
        theme.selection_on(ground)
    } else {
        theme.selection
    };
    if measure.in_cells() {
        let left = cell + before.round() as u16;
        let wide = (wide.round() as u16).min(right.saturating_sub(left));
        grid.set_style(Rect::new(left, y, wide, 1), |style| Style {
            fg: theme.on_selection(style.fg, band),
            bg: band,
            ..style
        });
        return;
    }
    let from = x + before;
    let wide = wide.min(f32::from(right) - from).max(0.0);
    let tall = 1.0 - top - foot;
    let shape = Bounds::cells(from, f32::from(y) + top, wide, tall);
    grid.panel(shape, 0, Some(band), None);
}

/// Half the caret's width, in columns: it's painted a ninth of a column wide, or 2 px.
const CARET_HALF: f32 = 0.05;
/// How far past the end of a letter a caret stands where a space or the text's end comes
/// next, in columns: 2 px, clear of an "r"'s arm, which reaches nearly to its letter's end.
const CARET_PAST: f32 = 0.12;

/// Where a caret stands from the edge between the letters either side of it, in columns,
/// where there are pictures: just past the ink of a letter it follows when a space or the
/// text's end comes next, a little further than the palette's caret stood after what's
/// typed, as an "r"'s arm reached it there; in the middle
/// of a space it follows; and centred on the edge between two letters, the only room there
/// is. At the edge less 0.1 of a column, it stood on the ink of a letter after it, a "p"'s
/// stem 1 px from it, and ran into an "r"'s arm before it at the end. `None` before the first
/// letter, which each box places by its placeholder. `before` counts the letters before the
/// caret, `advances` has one for each letter.
/// With something `selected`, the caret stands on the selection's edge, as in the file, where
/// it stood 2 or 3 px past the band (the ui-expert's review of 50-reply-double-click and
/// 11-find-drag).
pub fn caret_nudge_in(text: &str, advances: &[f32], before: usize, selected: bool) -> Option<f32> {
    if selected && before > 0 {
        return Some(0.0);
    }
    let index = before.checked_sub(1)?;
    let mut letters = text.chars().skip(index);
    let previous = letters.next()?;
    let next = letters.next();
    Some(if previous.is_whitespace() {
        -advances.get(index).copied().unwrap_or(0.0) / 2.0 - CARET_HALF
    } else if next.is_none_or(char::is_whitespace) {
        CARET_PAST
    } else {
        -CARET_HALF
    })
}

/// How many letters of a text are out of sight before the start of a box `room` columns
/// wide, `before` of them standing before its caret: none, unless the caret would be past
/// the box's end, and then as few as bring it inside. A text longer than its box shows the
/// part the caret is in.
pub fn hidden_before(advances: &[f32], before: usize, room: f32) -> usize {
    let before = before.min(advances.len());
    let mut hidden = 0;
    while hidden < before && advances[hidden..before].iter().sum::<f32>() > room {
        hidden += 1;
    }
    hidden
}

/// The pick moved by `delta` rows of `len`, over a rule or a group's name (`divider`) the
/// way it's going, and back off one at either end.
pub fn step(len: usize, selected: usize, delta: isize, divider: impl Fn(usize) -> bool) -> usize {
    let last = len.saturating_sub(1) as isize;
    let step = delta.signum();
    let divider = |at: isize| at >= 0 && (at as usize) < len && divider(at as usize);
    let mut at = (selected as isize + delta).clamp(0, last);
    while step != 0 && divider(at) && (0..=last).contains(&(at + step)) {
        at += step;
    }
    while step != 0 && divider(at) && (0..=last).contains(&(at - step)) {
        at -= step;
    }
    at as usize
}

/// Rows a page of the list moves the pick, less a row, so the last one seen is the first.
pub const PAGE: isize = ROWS as isize - 1;

/// The first row in view once the list of `len` is scrolled so the picked row is in it, with
/// the rule or the name over it when it's the first of its group.
pub fn in_view(len: usize, selected: usize, top: usize, divider: impl Fn(usize) -> bool) -> usize {
    in_view_of(len, ROWS, selected, top, divider)
}

/// `in_view`, for a list that shows `rows` at most.
pub fn in_view_of(
    len: usize,
    rows: u16,
    selected: usize,
    top: usize,
    divider: impl Fn(usize) -> bool,
) -> usize {
    let rows = usize::from(rows);
    let mut top = top;
    if selected < top {
        top = selected;
    } else if selected >= top + rows {
        top = selected + 1 - rows;
    }
    let over = top.checked_sub(1).filter(|over| *over < len);
    if top == selected && over.is_some_and(divider) {
        top -= 1;
    }
    top.min(len.saturating_sub(rows))
}

/// The first row in view after `notches` of the wheel: the pick stays on its row, in view or
/// not.
pub fn wheeled(len: usize, top: usize, notches: isize) -> usize {
    wheeled_of(len, ROWS, top, notches)
}

/// `wheeled`, for a list that shows `rows` at most.
pub fn wheeled_of(len: usize, rows: u16, top: usize, notches: isize) -> usize {
    let last = len.saturating_sub(usize::from(rows)) as isize;
    (top as isize + notches * NOTCH).clamp(0, last) as usize
}

/// Which letters of `text` to pick out for `query`, by their place among its letters: the
/// whole of it where it stands together, at the start of a word for choice, and otherwise
/// its letters in order. `from_end` is for a path, where the name is looked in before the
/// folders it's in.
pub fn picked_out(query: &str, text: &str, from_end: bool) -> Vec<usize> {
    let chars: Vec<char> = text.chars().collect();
    let wanted: Vec<char> = query.chars().flat_map(char::to_lowercase).collect();
    if wanted.is_empty() || wanted.len() > chars.len() {
        return Vec::new();
    }
    let whole = |at: &usize| {
        let letters = wanted.iter().zip(&chars[*at..]);
        letters.into_iter().all(|(q, c)| same_letter(*c, *q))
    };
    let begins_word = |at: &usize| {
        let before = at.checked_sub(1).map(|before| chars[before]);
        before.is_none_or(|b| !b.is_alphanumeric() || b.is_lowercase() && chars[*at].is_uppercase())
    };
    let places: Vec<usize> = (0..=chars.len() - wanted.len()).filter(whole).collect();
    let at_words: Vec<usize> = places.iter().copied().filter(begins_word).collect();
    let places = if at_words.is_empty() {
        places
    } else {
        at_words
    };
    let together = if from_end {
        places.last()
    } else {
        places.first()
    };
    if let Some(at) = together {
        return (*at..at + wanted.len()).collect();
    }
    // Its letters in order: from the end for a path, from the start for anything else.
    let mut found = Vec::new();
    if from_end {
        let mut rest = chars.iter().enumerate().rev();
        for q in wanted.iter().rev() {
            match rest.by_ref().find(|(_, c)| same_letter(**c, *q)) {
                Some((at, _)) => found.push(at),
                None => return Vec::new(),
            }
        }
        found.reverse();
    } else {
        let mut rest = chars.iter().enumerate();
        for q in &wanted {
            match rest.by_ref().find(|(_, c)| same_letter(**c, *q)) {
                Some((at, _)) => found.push(at),
                None => return Vec::new(),
            }
        }
    }
    found
}

/// Scores `text` against `query`, whose characters must appear in order. Runs of
/// consecutive matches, matches in the file name and matches that start a word score
/// higher, and most of all a word that begins with the whole query: "op" is Open Folder
/// before it's Pop Stash.
pub fn fuzzy_score(query: &str, text: &str) -> Option<i32> {
    fuzzy_score_from(query, text, text.rfind('/').map_or(0, |i| i + 1))
}

/// `fuzzy_score` with the name starting at byte `name_start` of `text`: after a path's last
/// folder, or after a command's category.
fn fuzzy_score_from(query: &str, text: &str, name_start: usize) -> Option<i32> {
    // A point off for every sixteen letters: of two files that match alike, the one with
    // less around the match is the nearer.
    matched(query, text, name_start).map(|score| score - text.len() as i32 / 16)
}

/// How well `text` holds `query`, whatever its length.
fn matched(query: &str, text: &str, name_start: usize) -> Option<i32> {
    let mut score = 0;
    // Where the last match ended, to see a run.
    let mut last = None;
    // Nothing is allocated: Quick Open scores every file in a big tree on each key.
    let mut rest = text.char_indices();
    for q in query.chars().flat_map(char::to_lowercase) {
        let (found, c) = rest.by_ref().find(|(_, c)| same_letter(*c, q))?;
        score += 1;
        if last == Some(found) {
            score += 4;
        }
        if found >= name_start {
            score += 2;
        }
        if word_start(text, found) {
            score += 2;
        }
        last = Some(found + c.len_utf8());
    }
    if let Some(at) = word_beginning_with(query, text) {
        score += 6;
        // The first word of a command, or of a file's name, is what people type. A word
        // before it may begin the same way, as a command's category can: Agent: Ask Agent.
        if at == name_start || begins_with(&text[name_start..], query) {
            score += 3;
        }
    }
    Some(score)
}

/// How well a command fits what's typed, if it does: in its name by choice, as the letters
/// of "op" are in Workspace too, and found there first they'd put Open Folder under every
/// other Open; then its category typed first, and last the letters anywhere in its title,
/// under its title or the name it used to go by. A long name loses nothing by its length,
/// as a long path does: commands that match alike stay in the list's order, which keeps a
/// category's together.
pub fn command_rank(typed: &str, label: &str, command: cellix_input::Command) -> Option<i32> {
    command_score(typed, label)
        .max(crate::commands::command_alias(command).and_then(|alias| command_score(typed, alias)))
}

pub fn command_score(typed: &str, label: &str) -> Option<i32> {
    let name = crate::commands::bare(label);
    let category = &label[..label.len() - name.len()];
    let score = matched(typed, name, 0)
        .max(matched(typed, label, category.len()))
        .max(in_category(typed, category, name))?;
    // A command named exactly what's typed comes first: "save" is File: Save, not the first
    // of everything whose name holds the letters too, as Explorer: Save to Local does.
    Some(
        score
            + if name.eq_ignore_ascii_case(typed.trim()) {
                8
            } else {
                0
            },
    )
}

/// A command's score for its category typed before a space: "git st" is Git's commands with
/// "st" in their names, the ones that start with it first, and "git " is every one of them
/// in the order they're listed. The category's letters count as a run at a word's start.
fn in_category(typed: &str, category: &str, name: &str) -> Option<i32> {
    let (head, rest) = typed.split_once(' ')?;
    let head = head.trim_end_matches(':');
    if head.is_empty() || !begins_with(category, head) {
        return None;
    }
    let rest = rest.trim_start();
    if rest.is_empty() {
        return Some(100);
    }
    let run = 5 * head.chars().count() as i32 + 6;
    matched(rest, name, 0).map(|score| score + run)
}

/// Whether a word starts at byte `at` of `text`: at its beginning, after anything that
/// isn't a letter or digit, or at a capital after a small letter.
fn word_start(text: &str, at: usize) -> bool {
    let Some(before) = text[..at].chars().next_back() else {
        return true;
    };
    let capital = || text[at..].chars().next().is_some_and(char::is_uppercase);
    !before.is_alphanumeric() || before.is_lowercase() && capital()
}

/// Where the first word of `text` that begins with all of `query` starts.
fn word_beginning_with(query: &str, text: &str) -> Option<usize> {
    if query.is_empty() {
        return None;
    }
    text.char_indices()
        .map(|(at, _)| at)
        .find(|at| word_start(text, *at) && begins_with(&text[*at..], query))
}

/// Whether `text` begins with all of `query`, whatever the case.
fn begins_with(text: &str, query: &str) -> bool {
    let mut letters = text.chars();
    let mut typed = query.chars().flat_map(char::to_lowercase);
    typed.all(|q| letters.next().is_some_and(|c| same_letter(c, q)))
}

/// Whether `c` is `lower`, whatever its case.
fn same_letter(c: char, lower: char) -> bool {
    c == lower || (!c.is_ascii() || c.is_ascii_uppercase()) && c.to_lowercase().eq([lower])
}

/// What a text box shows.
pub struct Input<'a> {
    pub text: &'a str,
    pub hint: &'a str,
    pub focused: bool,
    /// The colour behind the box's rounded corners.
    pub behind: Rgb,
    /// Where the caret stands in `text`, in bytes.
    pub caret: usize,
    /// Columns at the box's end that something inside it takes, as Find's switches do: the
    /// words and the caret stop short of them.
    pub kept: u16,
    /// What's selected in `text`, in bytes, when anything is.
    pub selection: Option<(usize, usize)>,
}

impl<'a> Input<'a> {
    /// A box showing what `field` holds, its caret and its selection.
    pub fn of(field: &'a TextBox, hint: &'a str, focused: bool, behind: Rgb) -> Self {
        Self {
            text: field.text(),
            hint,
            focused,
            behind,
            caret: field.caret(),
            kept: 0,
            selection: field.selection(),
        }
    }
}

/// Space between a text box's edge and its text: a column.
const INPUT_PADDING: f32 = 1.0;

/// The part of a text box's words that shows: where they start, each letter's width, how
/// many letters are out of sight before the box's start, and how many stand before the
/// caret. Without the keyboard a box shows its words from their start.
struct InputShown {
    x: f32,
    last: f32,
    advances: Rc<Vec<f32>>,
    hidden: usize,
    before: usize,
}

fn input_shown(line: Rect, field: &Input, measure: &dyn Measure) -> InputShown {
    let font = Font {
        size: 95,
        ..Font::default()
    };
    let x = line.x as f32 + INPUT_PADDING;
    let last = f32::from(line.right().saturating_sub(field.kept)) - INPUT_PADDING;
    let advances = measure.advances(field.text, font);
    let before = field
        .text
        .char_indices()
        .take_while(|(at, _)| *at < field.caret)
        .count()
        .min(advances.len());
    let hidden = if field.focused {
        hidden_before(&advances, before, last - x)
    } else {
        0
    };
    InputShown {
        x,
        last,
        advances,
        hidden,
        before,
    }
}

/// Where a press at `x`, in columns with their fraction, puts a text box's caret: at the
/// nearer edge of the letter there, in the part of its words that shows, as the palette's
/// field has it. Past the words is their end.
pub fn input_press(line: Rect, field: &Input, x: f32, measure: &dyn Measure) -> usize {
    let shown = input_shown(line, field, measure);
    let mut edge = shown.x;
    let mut letters = shown.hidden;
    for advance in shown.advances.iter().skip(shown.hidden) {
        if x < edge + advance / 2.0 {
            break;
        }
        edge += advance;
        letters += 1;
    }
    let at = field.text.char_indices().nth(letters);
    at.map_or(field.text.len(), |(at, _)| at)
}

/// A one-line text box. Text, placeholder and caret share one origin, and the caret comes
/// from measuring the text before it, so it can't drift out of the box or onto the words. A
/// text longer than the box shows the part the caret is in.
pub fn input(grid: &mut Grid, line: Rect, field: &Input, measure: &dyn Measure, theme: &Theme) {
    input_with_air(grid, line, field, measure, theme, cellix_render::FIELD_AIR);
}

pub fn input_with_air(
    grid: &mut Grid,
    line: Rect,
    field: &Input,
    measure: &dyn Measure,
    theme: &Theme,
    air: f32,
) {
    let style = Style {
        fg: theme.text.fg,
        bg: if measure.in_cells() && theme.input == field.behind {
            theme.quiet_button(field.behind)
        } else {
            theme.input
        },
        ..theme.sidebar
    };
    grid.fill(line, style);
    // A box without the keyboard keeps a line that shows on any ground (`field_line`).
    let border = if field.focused {
        theme.focus
    } else {
        theme.field_line()
    };
    grid.field_with_air(line, field.behind, theme.input, border, air);
    let shown = input_shown(line, field, measure);
    let (x, y) = (shown.x, line.y);
    let first = line.x + 1;
    // A column short of its far edge, or of what's inside it there, as it starts a column in.
    let end = line.right().saturating_sub(field.kept).saturating_sub(1);
    let words = grid.painted_so_far();
    if field.text.is_empty() {
        let dim = Style {
            fg: theme.gutter.fg,
            ..style
        };
        grid.label_at(x, first, y, field.hint, dim, end, 95);
    } else {
        // Only the letters that fit whole: one cut through at the edge read as another ("co"
        // as "cc").
        let room = f32::from(end) - x;
        let mut wide = 0.0;
        let fit = shown.advances[shown.hidden..]
            .iter()
            .take_while(|advance| {
                wide += **advance;
                wide <= room + 0.01
            })
            .count();
        let at = |letter: usize| field.text.char_indices().nth(letter).map(|(at, _)| at);
        let from = at(shown.hidden).unwrap_or(field.text.len());
        let to = at(shown.hidden + fit).unwrap_or(field.text.len());
        let shown_text = &field.text[from..to];
        // What's selected of the part that shows, as the file shows its selection.
        let selected = field.selection.filter(|_| field.focused).map(|(a, b)| {
            let clip = |at: usize| at.clamp(from, to) - from;
            (clip(a), clip(b))
        });
        let mark = |grid: &mut Grid, drawn| {
            if let Some(range) = selected {
                let place = (x, first, y);
                let ground = style.bg;
                let pair = (measure, theme);
                box_selection(
                    grid,
                    place,
                    shown_text,
                    range,
                    (95, end, BOX_SELECTION_INSET),
                    ground,
                    pair,
                    drawn,
                );
            }
        };
        mark(grid, false);
        grid.label_at(x, first, y, shown_text, style, end, 95);
        if measure.in_cells() && !field.focused && first < end {
            if from > 0 {
                grid.put_str(first, y, "…", style, end);
            }
            if to < field.text.len() {
                grid.put_str(end - 1, y, "…", style, end);
            }
        }
        mark(grid, true);
    }
    grid.lift_since(words, field_lift(measure));
    if field.focused {
        let edge = x + shown.advances[shown.hidden..shown.before]
            .iter()
            .sum::<f32>();
        // In cells it's the cell typing goes into. Painted, it keeps clear of the letters
        // either side of it (`caret_nudge_in`), and of the first letter or the placeholder's,
        // standing just before it.
        let first = x - 0.1;
        let selected = field.selection.is_some();
        let at = match caret_nudge_in(field.text, &shown.advances, shown.before, selected) {
            _ if measure.in_cells() => edge,
            Some(nudge) => (edge + nudge).max(first),
            None => first,
        };
        // In the box's middle: raised, the words stand from head to tail about it.
        grid.set_caret(at.min(shown.last), y, 0.62);
    }
}

/// How far a bar that holds a text box reaches past its rows, in rows: a tenth, which
/// doubles the air around its box and stays clear of the letters in the rows beside it. A
/// quarter covered the tops of the code under the Find bar.
const BAR_AIR: f32 = 0.1;

/// Where a prompt stands, at the palette's place over `screen`, as VS Code's quick input
/// asks: its two rows, and its field's line under its question.
pub fn prompt_area(screen: Rect) -> (Rect, Rect) {
    prompt_in(area(screen))
}

/// Use the width of the card asking a question, with the same field insets.
pub(crate) fn prompt_in(top: Rect) -> (Rect, Rect) {
    let area = Rect::new(top.x, top.y, top.w, 2);
    let line = Rect::new(area.x + 2, area.y + 1, area.w.saturating_sub(4), 1);
    (area, line)
}

/// A short question in the palette's place. End at the row boundaries
/// so the panel cannot cross into either neighbouring line of code.
pub fn quick_prompt(
    grid: &mut Grid,
    area: Rect,
    line: Rect,
    label: &str,
    mut field: Input<'_>,
    (measure, theme): (&dyn Measure, &Theme),
) {
    let surface = overlay_theme(theme, measure);
    clear_shadow(grid, area);
    raised(grid, area, &surface);
    let parts = grid.painted_so_far();
    prompt_label(grid, area, label, &surface);
    field.behind = surface.popup;
    prompt_field(grid, line, &field, parts, (measure, &surface));
}

/// Opens a prompt's box, its raised bar, as both routes draw one; what's painted from here
/// on is raised with its field (`prompt_field`).
pub fn prompt_bar(grid: &mut Grid, area: Rect, theme: &Theme) -> usize {
    raised_bar(grid, area, theme);
    grid.painted_so_far()
}

/// A prompt's question, dim at its box's top left.
pub fn prompt_label(grid: &mut Grid, area: Rect, label: &str, theme: &Theme) {
    let dim = Style {
        fg: theme.popup_dim,
        bg: theme.popup,
        ..theme.bar
    };
    let at = area.x + 2;
    grid.label_at(f32::from(at), at, area.y, label, dim, area.right(), 90);
}

/// A prompt's field on `line`, and all painted since `parts` raised so the box's foot is as
/// far from the bar's as the question's capitals are from its top: it stood 10 px from the
/// foot and 19 from the top. The caret goes up with them.
pub fn prompt_field(
    grid: &mut Grid,
    line: Rect,
    field: &Input,
    parts: usize,
    (measure, theme): (&dyn Measure, &Theme),
) {
    input(grid, line, field, measure, theme);
    if let (Some((caps, _)), Some((_, row))) = (
        crate::measures::words_in_row(measure),
        measure.cell_pixels(),
    ) {
        let row = row as f32;
        let line = row / measure.row_air().max(1.0);
        let (_, foot) = cellix_render::button_in_row(row, line);
        let lift = ((caps - (row - foot)) / 2.0).max(0.0) / row;
        grid.lift_since(parts, lift);
        if let Some(caret) = grid.caret.as_mut() {
            caret.y -= cellix_render::units(lift);
        }
    }
}

/// A floating bar around a text box or two, as the Find bar and a prompt are: `raised`, with
/// a little air past its rows above and below, which only paint can show.
pub fn raised_bar(grid: &mut Grid, area: Rect, theme: &Theme) {
    let base = Style {
        fg: theme.text.fg,
        bg: theme.popup,
        ..theme.bar
    };
    grid.fill(area, base);
    let bounds = Bounds::inset(area, 0.0, -BAR_AIR);
    grid.popup(bounds, 28, theme.popup, theme.popup_border);
}

/// Put the name first, with its folder and matching letters alongside.
pub fn name_file(parts: &mut Parts, label: &str, sought: &str) {
    let (folder, name) = label.rsplit_once(['/', '\\']).unwrap_or(("", label));
    let all = picked_out(sought, label, true);
    let start = label.chars().count() - name.chars().count();
    parts.hits = all.iter().filter_map(|at| at.checked_sub(start)).collect();
    parts.aside_hits = all.into_iter().filter(|at| at + 1 < start).collect();
    parts.words = name.to_string();
    parts.aside = folder.to_string();
    parts.aside_path = true;
}
