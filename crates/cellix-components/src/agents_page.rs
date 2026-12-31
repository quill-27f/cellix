//! The Agents layout's page: how wide its list is, and the header over its panes. Both routes
//! draw and press it by this; what a press does is the caller's.
use cellix_render::{Font, Grid, Icon, Measure, Rect, Style};

use crate::look::Look;
use crate::measures;
use crate::splits::Splits;

/// The widest the left list goes, and the least it keeps.
pub const RAIL: u16 = 38;
pub const RAIL_LEAST: u16 = 26;
/// Columns a pane keeps at the least. Two side by side need twice this, with their line:
/// narrower, the panes stack in one column instead. A grid of 55-column panes still beats
/// strips of nine rows, where a permission prompt doesn't fit.
pub const PANE_LEAST: u16 = 40;
/// A window with fewer rows has no room for the header and panes under it.
pub const ROWS_LEAST: u16 = 12;
/// Columns of a button at the header's end.
const BUTTON: u16 = 3;
/// The chip under a button the pointer is on, in columns.
const BUTTON_PILL: f32 = 1.95;

/// The list's columns in a window `width` wide: under a third of it, never under `RAIL_LEAST`,
/// and `widest` where there's room.
pub fn rail(width: u16, widest: u16) -> u16 {
    widest.min((width * 3 / 10).max(RAIL_LEAST))
}

/// The panes' area: right of the list, between the header and the bar at the foot.
pub fn panes(size: (u16, u16), rail: u16) -> Rect {
    Rect::new(
        rail,
        1,
        size.0.saturating_sub(rail),
        size.1.saturating_sub(2),
    )
}

/// Whether the panes stand one above another: `area` is too narrow for two to keep
/// `PANE_LEAST` columns each.
pub fn stacked(splits: &Splits, area: Rect) -> bool {
    splits.agents_view && area.w < 2 * PANE_LEAST + 1
}

/// Where a pane's program is: under its strip, `air` columns in from the border at the right
/// as at the left, so its rules and prompt keep clear of it. None where it has no room for it.
pub fn program(pane: Rect, air: u16) -> Option<Rect> {
    (pane.w > 2 * air + 2).then(|| {
        Rect::new(
            pane.x + air,
            pane.y + 1,
            pane.w - 2 * air,
            pane.h.saturating_sub(1),
        )
    })
}

/// Columns between a pane's border and its program: as many as keep the side pane's pixels
/// where a column is `col` pixels wide.
pub fn air(col: Option<u32>) -> u16 {
    match col.map_or(0, |col| col as u16) {
        0 => 1,
        col => crate::side_pane::PROGRAM_AIR.div_ceil(col).max(1),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Press {
    Layouts,
    File,
    Changes,
    Files,
}

/// The header over the panes: what's running at its left, and at its right the ways back to the
/// file and its views, then the layouts.
#[derive(Clone, Copy, Debug)]
pub struct Header<'a> {
    /// The window's columns, and the list's.
    pub width: u16,
    pub rail: u16,
    /// The workspace draws the list itself, under this header, as in Desktop.
    pub own_rail: bool,
    /// The columns the buttons leave clear at the left.
    pub reserved: u16,
    /// The workspace folder's name.
    pub root: &'a str,
    pub sessions: usize,
    pub helpers: usize,
    /// The file in front, and whether it has unsaved changes.
    pub file: Option<(&'a str, bool)>,
    pub changes: usize,
}

pub fn layouts_button(width: u16) -> Rect {
    Rect::new(width.saturating_sub(BUTTON + 2), 0, BUTTON, 1)
}

const FILE: Font = Font {
    mono: false,
    bold: false,
    italic: false,
    size: 91,
};

impl Header<'_> {
    /// The buttons from the right, with a column between adjacent targets. The file takes only
    /// its displayed width, and no space at all if absent.
    pub fn buttons(&self, measure: &dyn Measure) -> Vec<(Rect, Press)> {
        let menu = layouts_button(self.width);
        let mut items = vec![(menu, Press::Layouts)];
        let mut end = menu.x.saturating_sub(1);
        if let Some((name, dirty)) = self.file {
            let name = shown(name, dirty, measure);
            let width = measure.width(&name, FILE).ceil() as u16 + dot(dirty) + 2;
            let file = Rect::new(end.saturating_sub(width), 0, width, 1);
            items.push((file, Press::File));
            end = file.x.saturating_sub(1);
        }
        // Changes has an icon, its label, a gap and a padded count.
        let width = 11 + self.changes.to_string().len() as u16;
        let changes = Rect::new(end.saturating_sub(width), 0, width, 1);
        let files = Rect::new(changes.x.saturating_sub(8), 0, 7, 1);
        if files.x >= self.reserved + 14 {
            items.push((changes, Press::Changes));
            items.push((files, Press::Files));
        }
        items
    }

    pub fn draw(&self, grid: &mut Grid, look: Look, hover: Option<(u16, u16)>) {
        let Look { theme, measure } = look;
        let dim = theme.activity;
        let strong = Style {
            fg: theme.text.fg,
            bold: true,
            ..dim
        };
        let buttons = self.buttons(measure);
        let first = buttons.last().map_or(self.width, |(cell, _)| cell.x);
        let text_end = first.saturating_sub(2);
        // Its helpers too: "1 sessions" stood over nine running (to-do #129).
        let suffix = if text_end >= self.rail + 28 {
            let mut said = match self.sessions {
                1 => " · 1 session".to_string(),
                n => format!(" · {n} sessions"),
            };
            match self.helpers {
                0 => {}
                1 => said.push_str(" · 1 helper"),
                n => said.push_str(&format!(" · {n} helpers")),
            }
            said
        } else {
            String::new()
        };
        // Desktop's list is this workspace's own, and the title stands over it. What it is then
        // starts where the panes' words do, as the title starts where the list's do.
        let (title, start) = if self.own_rail {
            (2, self.rail + 2)
        } else {
            (self.rail + 2, self.rail + 10)
        };
        let prefix = if text_end.saturating_sub(start) >= 28 {
            "layout · "
        } else {
            ""
        };
        let fixed = (prefix.chars().count() + suffix.chars().count()) as u16;
        let room = text_end.saturating_sub(start + fixed);
        let name = measures::elide(self.root, f32::from(room), measure);
        // Where the folder's name has no room left, what follows it starts the line, without
        // the dot that stood between them.
        let said = if name.is_empty() || name == "…" {
            format!("{prefix}{}", suffix.trim_start_matches(" · "))
        } else {
            format!("{prefix}{name}{suffix}")
        };
        // The names, their marks with them, stand on one line, raised so the file's, tails and
        // all, stands in the middle of its chip in whatever pixels it's drawn with: Desktop's
        // and a terminal's.
        let roomy = grid.roomy;
        let rise = if roomy {
            measures::ink_rise(FILE.size, measure)
        } else {
            0.0
        };
        // Those on the left stand on that line too, each of its own size.
        let onto = |size: u8| {
            if !roomy {
                return 0.0;
            }
            rise + measures::rise_to(FILE.size, measure) - measures::rise_to(size, measure)
        };
        let from = grid.painted_so_far();
        grid.label_at(f32::from(title), title, 0, "AGENTS", strong, start, 85);
        grid.lift_since(from, onto(85));
        let from = grid.painted_so_far();
        grid.label_at(f32::from(start), start, 0, &said, dim, text_end, 89);
        grid.lift_since(from, onto(89));
        for (cell, press) in buttons {
            let x = cell.x + 2;
            match press {
                Press::Files => {
                    let from = grid.painted_so_far();
                    grid.small_glyph(f32::from(cell.x), 0, Icon::File, dim.fg, "▤", dim);
                    grid.label_at(f32::from(x), x, 0, "Files", dim, cell.right(), FILE.size);
                    grid.lift_since(from, rise);
                }
                Press::Changes => {
                    let from = grid.painted_so_far();
                    grid.small_glyph(f32::from(cell.x), 0, Icon::Git, dim.fg, "⎇", dim);
                    grid.label_at(f32::from(x), x, 0, "Changes", dim, x + 8, FILE.size);
                    grid.lift_since(from, rise);
                    self.draw_count(grid, look, (x + 8, cell.right()));
                }
                Press::File => self.draw_file(grid, look, cell, rise),
                Press::Layouts => draw_button(grid, look, cell, Icon::Layout, hover),
            }
        }
    }

    fn draw_count(&self, grid: &mut Grid, look: Look, (x, right): (u16, u16)) {
        let Look { theme, measure } = look;
        let count = self.changes.to_string();
        let chip = Style {
            fg: theme.button_text,
            bg: if measure.in_cells() {
                theme.accent
            } else {
                theme.activity.bg
            },
            bold: true,
            ..theme.activity
        };
        let font = Font {
            size: 82,
            bold: true,
            ..Font::default()
        };
        let count_width = measure.width(&count, font);
        let width = count_width.max(1.);
        let from = f32::from(x);
        grid.row_chip((from - 0.65, from + width + 0.65), 0, theme.accent);
        // One digit is narrower than the column its chip keeps for it.
        let first = from + (width - count_width) / 2.;
        // Digits have no tails: a capital's height in the middle, as a button's.
        let from = grid.painted_so_far();
        grid.label_at(first, x, 0, &count, chip, right, font.size);
        grid.centre_span_since(from);
    }

    fn draw_file(&self, grid: &mut Grid, look: Look, cell: Rect, rise: f32) {
        let Look { theme, measure } = look;
        let Some((name, dirty)) = self.file else {
            return;
        };
        let name = shown(name, dirty, measure);
        let before = dot(dirty);
        grid.chip(f32::from(cell.x), 0, f32::from(cell.w), theme.row_active);
        // Letters are narrower than their columns: what the chip holds stands in its middle,
        // never closer to its start than a column.
        let holds = f32::from(before) + measure.width(&name, FILE);
        let air = ((f32::from(cell.w) - holds) / 2.).max(1.);
        let first = f32::from(cell.x) + air;
        if dirty {
            grid.dot(first, 0, 0.65, theme.git_modified, theme.activity);
        }
        let from = grid.painted_so_far();
        grid.label_at(
            first + f32::from(before),
            cell.x + 1 + before,
            0,
            &name,
            Style {
                fg: theme.text.fg,
                ..theme.activity
            },
            cell.right() - 1,
            FILE.size,
        );
        grid.lift_since(from, rise);
    }
}

/// Columns the dot of unsaved changes takes before a name.
fn dot(dirty: bool) -> u16 {
    if dirty { 2 } else { 0 }
}

fn shown(name: &str, dirty: bool, measure: &dyn Measure) -> String {
    measures::elide_in(name, f32::from(18 - dot(dirty)), FILE, measure)
}

fn draw_button(grid: &mut Grid, look: Look, cell: Rect, icon: Icon, hover: Option<(u16, u16)>) {
    let hovered = hover.is_some_and(|(x, y)| cell.contains(x, y));
    if hovered {
        let left = f32::from(cell.x) + (f32::from(cell.w) - BUTTON_PILL) / 2.0;
        let round = (crate::tabs::PILL_RADIUS, look.theme.row_hover);
        measures::bar_chip(grid, (left, cell.y, BUTTON_PILL), round, look.measure);
    }
    let color = if hovered {
        look.theme.text.fg
    } else {
        look.theme.activity.fg
    };
    // Snap the half-height first so the two edges round around the same centre.
    let half = cellix_render::UNIT as f32 / 2.0;
    let side = (crate::program_tabs::ACTION_ICON * half).round() / half;
    crate::toolbar::draw_icon(grid, (icon, side), cell, color, look.theme.activity);
}
