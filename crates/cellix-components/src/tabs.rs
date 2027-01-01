//! The strip of a window's open files, as every window lays it out and draws it (#115 step
//! 4): which tabs fit, the chips at either end for those out of view, and each tab's mark,
//! name and × or unsaved dot. A frame window and a state window give it the same tabs and
//! get the same row, the same regions and the same places to press.

use cellix_render::{Bounds, Font, Grid, Icon, Measure, Paint, Rect, RegionKind, Style, region};

use crate::look::Look;
use crate::measures;

/// How thick the accent's line under the tab in front is, in rows.
pub const LINE: f32 = 0.06;
/// The chip under the pointer on a file tab's ×, across in columns and down in the rows words
/// are set for: about 30 by 28 px, round the ×'s 16 px of ink, which leaves a row of 50 px 8
/// px and more between its foot and the line under the tab in front.
pub const CLOSE_CHIP: (f32, f32) = (1.75, 0.78);
/// The dot an unsaved file's tab has where its × is: how far after the ×'s place it starts,
/// and how wide it is, in columns.
pub const DIRTY_DOT: (f32, f32) = (0.45, 0.56);
/// How far into a tab's mark's box its ink starts, in columns: about 2 px.
pub const MARK_INK: f32 = 0.12;
/// Columns of a tab that aren't its name, on cells: margins, the gap and the close button.
pub const PADDING: u16 = 5;
/// Columns the Task page's tab keeps for its mark, before its name, on cells.
pub const TASK_ICON: u16 = 2;
/// How tall a file's icon on its tab is, where there are pictures, in rows: 13 pt, smaller
/// than the tree's, as a tab's × is quieter than a row's. Where it stands is the anatomy
/// every tab has (`measures::TAB_MARK`).
pub const ICON_SIZE: f32 = cellix_render::SMALL_GLYPH;
/// How tall the Task page's mark is, in rows.
pub const TASK_MARK: f32 = 0.6;
/// How round a chip on the row is.
pub const PILL_RADIUS: u8 = 30;
/// Columns either side of the words in a "‹ 2 more" chip at the end of the tabs, on cells.
pub const MORE_PADDING: u16 = 1;
/// Where there are pictures: how far the chip at the strip's start stands in from the sheet's
/// edge, half a column, 8 px; and the air either side of its words inside it, 14 px, the same
/// at both ends. It stood 3 px from the edge, with 14 px before its words and 24 after.
pub const MORE_EDGE: f32 = 0.5;
pub const MORE_AIR: f32 = 0.85;
/// The size its words are set at, a little under the tabs'.
pub const MORE_FONT: Font = Font {
    mono: false,
    bold: false,
    italic: false,
    size: 92,
};

/// What a tab shows before its name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mark {
    /// A file, its kind's icon in its kind's colour.
    File,
    /// A document from another machine: a cloud, in the accent.
    Remote,
    /// The Task page: its mark, which it has on cells too.
    Task,
    /// A program of the side pane: its mark (`icons::program_icon`), in the accent, where
    /// there are pictures, in a file's mark's room.
    Program(cellix_render::Icon),
}

/// One tab, as the window knows it.
#[derive(Clone, Copy, Debug)]
pub struct Tab<'a> {
    pub name: &'a str,
    pub mark: Mark,
    pub dirty: bool,
    /// The tab in front.
    pub front: bool,
    /// Its region's key: the same on every route for the same tab.
    pub key: u64,
}

/// The tabs that fit, as (index, x, width), and a chip at each end saying how many are out of
/// view there.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Strip {
    pub tabs: Vec<(usize, u16, u16)>,
    pub before: Option<(Rect, usize)>,
    pub after: Option<(Rect, usize)>,
}

/// The key that shows tab `number` of `total`, which a tab's hover names: Ctrl+1 to Ctrl+8 for
/// the first eight, and Ctrl+9 for the last of nine or more. None for a ninth that isn't the
/// last, which no key reaches.
pub fn tab_key(number: usize, total: usize) -> Option<String> {
    match number {
        9.. if number == total => Some("Ctrl+9".into()),
        1..=8 => Some(format!("Ctrl+{number}")),
        _ => None,
    }
}

/// The key a file's tab's region has: its place in the strip and its name, which a window
/// that draws itself derives as the workspace's own window does.
pub fn key(index: usize, name: &str) -> u64 {
    region::key(("editor", index, name))
}

/// Columns a tab with a name `name` cells wide takes: on cells its letters and the columns
/// round them; where there are pictures, its mark, its name, its × and the air every tab
/// has, rounded as the side pane's tabs are.
pub fn columns(measure: &dyn Measure, name: f32) -> u16 {
    if measure.in_cells() {
        return name.ceil() as u16 + PADDING;
    }
    measures::tab_columns(measures::tab_painted(name, 0.0))
}

/// Columns tab `tab` takes, which hug its name: proportional text is narrower than its cells.
/// On cells the Task page's keeps room for its mark, which a file's has only where there are
/// pictures.
pub fn width(measure: &dyn Measure, tab: &Tab) -> u16 {
    let name = measure.width(tab.name, Font::default());
    let task = tab.mark == Mark::Task && measure.in_cells();
    columns(measure, name) + if task { TASK_ICON } else { 0 }
}

/// The column between two tabs of the strip: on cells, where nothing else parts them. Where
/// there are pictures they abut, each with its own air, as the side pane's do.
pub fn gap(measure: &dyn Measure) -> u16 {
    u16::from(measure.in_cells())
}

/// What a "‹ 3 more" or "2 more ›" at the end of the tabs says, for tabs out of view.
pub fn more_label(count: usize, before: bool) -> String {
    if before {
        format!("‹ {count} more")
    } else {
        format!("{count} more ›")
    }
}

/// Columns a "more" chip takes, with its padding and the gap after it: where there are
/// pictures, the one at the strip's start has its 8 px from the sheet's edge too.
pub fn more_width(measure: &dyn Measure, count: usize, before: bool) -> u16 {
    let text = measure.width(&more_label(count, before), MORE_FONT);
    if measure.in_cells() {
        return text.ceil() as u16 + MORE_PADDING * 2 + 1;
    }
    let edge = if before { MORE_EDGE } else { 0.0 };
    (edge + MORE_AIR * 2.0 + text).ceil() as u16 + 1
}

/// The tabs of `widths` that fit in `area`, and where tabs are out of view, a chip at that
/// end saying how many: at the start for those scrolled off, at the end for those past it. A
/// tab is shown whole or not at all, unless the window can't hold even `active`. `turned` is
/// where the wheel left the strip, (its first tab, the tab in front then), which holds until
/// another tab comes to the front.
pub fn strip(
    measure: &dyn Measure,
    area: Rect,
    widths: &[u16],
    active: usize,
    turned: Option<(usize, usize)>,
) -> Strip {
    let gap = gap(measure);
    let widths: Vec<u16> = widths.iter().map(|w| w + gap).collect();
    let count = widths.len();
    let place = |first: usize, last: usize, left: u16| {
        let mut x = area.x + left;
        let mut tabs = Vec::new();
        for (i, width) in widths.iter().enumerate().take(last).skip(first) {
            tabs.push((i, x, (*width - gap).min(area.right().saturating_sub(x))));
            x += width;
        }
        tabs
    };
    if widths.iter().sum::<u16>() <= area.w {
        return Strip {
            tabs: place(0, count, 0),
            ..Strip::default()
        };
    }
    // The strip from its `first` tab on: as many whole tabs as fit, with a chip at each end
    // for those out of view, and where it ends.
    let from = |first: usize| {
        let left = if first > 0 {
            more_width(measure, first, true)
        } else {
            0
        };
        let mut end = first;
        let mut used = left;
        while end < count && used + widths[end] <= area.w {
            used += widths[end];
            end += 1;
        }
        // Room for the chip at the end, giving up tabs for it if need be.
        while end < count && end > first && used + more_width(measure, count - end, false) > area.w
        {
            end -= 1;
            used -= widths[end];
        }
        let tabs = place(first, end, left);
        let chip = |x: u16, w: u16| Rect::new(x, area.y, w.saturating_sub(1), 1);
        let before = (first > 0).then(|| (chip(area.x, left), first));
        let after = (end < count).then(|| {
            let width = more_width(measure, count - end, false);
            (chip(area.x + used, width), count - end)
        });
        (
            Strip {
                tabs,
                before,
                after,
            },
            end,
        )
    };
    // Turned by the wheel, it stays where it was turned to until another tab is chosen.
    if let Some((first, then)) = turned
        && then == active
        && first < count
    {
        let (strip, end) = from(first);
        if end > first {
            return strip;
        }
    }
    for first in 0..=active.min(count.saturating_sub(1)) {
        let (strip, end) = from(first);
        if end > active {
            return strip;
        }
    }
    // Too narrow for anything but the tab in front, which gets what there is.
    Strip {
        tabs: place(active, active + 1, 0),
        ..Strip::default()
    }
}

impl Strip {
    /// Where the wheel leaves the strip, a tab on or back, as `turned` for `strip`: the tab in
    /// front stays in front, and may go out of view, as it does in VS Code.
    pub fn turned(&self, on: bool, active: usize) -> Option<(usize, usize)> {
        let &(first, ..) = self.tabs.first()?;
        let next = match (on, self.before.is_some(), self.after.is_some()) {
            (true, _, true) => first + 1,
            (false, true, _) => first - 1,
            _ => return None,
        };
        Some((next, active))
    }

    /// The tab under column `x` of the row, by its index, and whether `x` is on its ×: a
    /// little wider than the glyph, so it isn't a pixel hunt.
    pub fn at(&self, x: u16) -> Option<(usize, bool)> {
        let &(i, at, width) = self.tabs.iter().find(|(_, at, w)| x >= *at && x < at + w)?;
        Some((i, x + 3 >= at + width))
    }

    /// The chip under column `x`, by which end it's at (`true` for the start).
    pub fn chip_at(&self, x: u16) -> Option<(Rect, bool)> {
        [(self.before, true), (self.after, false)]
            .into_iter()
            .find_map(|(chip, side)| {
                let (rect, _) = chip.filter(|(r, _)| x >= r.x && x < r.right())?;
                Some((rect, side))
            })
    }
}

/// The tab in front's style: graphical tabs have an accent line, and a console uses bold
/// accent text.
pub fn front_style(look: Look) -> Style {
    let active = look.theme.tab_active;
    if look.measure.in_cells() {
        crate::console::selected(active, look.theme.accent)
    } else {
        active
    }
}

/// Where a file tab named `name`, `width` columns from `x`, has its parts where there are
/// pictures, as (its mark, its name, its ×): the anatomy every tab has, a third of its whole
/// columns' slack before the mark, a third before the × and a third after it.
pub fn places(measure: &dyn Measure, name: &str, x: u16, width: u16) -> (f32, f32, f32) {
    let wide = measure.width(name, Font::default());
    let painted = measures::tab_painted(wide, 0.0);
    let slack = f32::from(width) - painted;
    let third = if (-1.0..1.0).contains(&slack) {
        slack / 3.0
    } else {
        0.0
    };
    let lead = f32::from(x) + third;
    let close = lead + measures::TAB_NAME + wide + third;
    let close =
        (close + measures::TAB_CLOSE_AIR).min(f32::from(x + width) - measures::TAB_CLOSE_END);
    (lead + measures::TAB_MARK, lead + measures::TAB_NAME, close)
}

/// Where what a tab paints ends, to the ink, with its × showing only under the pointer: its
/// unsaved dot where its × would be, where that's in view (`shown`), or its name's last
/// letter, which its measure runs past. From its measure, the line after it stood 37 px after
/// README.md and 32 before PLAN.md (0.11.0's release check, m4-tabs-wheel). A tab behind
/// keeps its ×'s room, as VS Code's do, so a line after it can't be nearer than about 34 px
/// to either.
pub fn painted_end(
    measure: &dyn Measure,
    tab: &Tab,
    (name_at, close): (f32, f32),
    shown: bool,
) -> f32 {
    if tab.dirty && shown {
        return close + DIRTY_DOT.0 + DIRTY_DOT.1;
    }
    let wide = measure.width(tab.name, Font::default());
    (name_at + wide - measures::words_run_on(measure)).min(close)
}

/// Columns the sidebar's button takes at the start of the tabs.
pub const MENU_BUTTON: u16 = 3;

/// The column the bar that shows where a dragged tab would go stands at, before the tab `slot`
/// of `tabs`, or after the last in view where `slot` isn't: in the gap on cells. Where there are
/// pictures, in the middle of the air before the tab's mark's ink, from the sheet's line or from
/// what the tab before paints, where the line between two tabs stands: at the start of the strip
/// it stood on the sheet's line and read as that line lit (0.11.0's release check,
/// 97-tab-drag-reorder). `button` is the sheet's first column where the sidebar's button stands
/// before the tabs, its icon `tall` rows.
pub fn gap_before(
    measure: &dyn Measure,
    (tabs, strip): (&[Tab], &Strip),
    (slot, area): (usize, Rect),
    button: Option<(u16, f32)>,
) -> f32 {
    let drawn = &strip.tabs;
    let Some(at) = drawn.iter().position(|(index, ..)| *index == slot) else {
        return drawn.last().map_or(f32::from(area.x), |(_, at, width)| {
            f32::from(at + width) + 0.5
        });
    };
    let (index, x, width) = drawn[at];
    if measure.in_cells() {
        // Never left of the bar.
        return (f32::from(x) - 0.5).max(f32::from(area.x) + 0.2);
    }
    let (mark_at, ..) = places(measure, tabs[index].name, x, width);
    let ink = mark_at + MARK_INK;
    let before = match at.checked_sub(1).map(|p| drawn[p]) {
        Some((p, px, pw)) => {
            let (_, name_at, close) = places(measure, tabs[p].name, px, pw);
            let shown = (px + pw).saturating_sub(1) < area.right();
            painted_end(measure, &tabs[p], (name_at, close), shown)
        }
        // The button at the start of the tabs, to its icon's ink.
        None if let Some((sheet, tall)) = button.filter(|_| x == area.x) => {
            let side = tall * measures::rows_to_columns(measure) / measure.row_air();
            let middle = f32::from(sheet) + f32::from(MENU_BUTTON) / 2.0;
            // Its box from `tall` before its middle, its ink ending about 2 of its 24 before
            // the box does.
            middle - tall + side * (1.0 - 2.0 / 24.0)
        }
        // The sheet's line, as thick as it's painted.
        None if x == area.x => {
            let line = measures::line_pixels(measure);
            f32::from(x) + measures::columns(line, measure).unwrap_or(0.0)
        }
        None => f32::from(x) - 1.0,
    };
    (before + ink) / 2.0
}

/// Draws `strip` of `tabs` on `area`'s row, with the pointer at `hover`: each tab, the line
/// between two behind the one in front, and the chips for those out of view. Tags each tab's
/// region with its key.
pub fn draw(
    grid: &mut Grid,
    look: Look,
    area: Rect,
    tabs: &[Tab],
    strip: &Strip,
    hover: Option<(u16, u16)>,
) {
    let theme = look.theme;
    let measure = look.measure;
    let pictures = !measure.in_cells();
    // The tab before, where it ended, whether it was in front or under the pointer, and
    // where what it paints ends, for the line between two behind it side by side, as the
    // side pane's have.
    let mut before: Option<(u16, bool, Option<f32>)> = None;
    for &(i, x, width) in &strip.tabs {
        let Some(tab) = tabs.get(i) else {
            continue;
        };
        let start = grid.painted_so_far();
        let active = tab.front;
        let task = tab.mark == Mark::Task;
        let hovered = hover.is_some_and(|h| h.1 == area.y && h.0 >= x && h.0 < x + width);
        let style = if active {
            front_style(look)
        } else {
            Style {
                fg: theme.tab_behind(),
                ..theme.tab
            }
        };
        let rect = Rect::new(x, area.y, width.min(area.right().saturating_sub(x)), 1);
        grid.fill(rect, style);
        if active && pictures {
            let top = area.y as f32 + 1.0 - LINE;
            let edge = Bounds::cells(x as f32, top, rect.w as f32, LINE);
            grid.panel(edge, 0, Some(theme.accent), None);
        }
        let shut = before.filter(|(end, was, _)| !was && *end == x && !active && pictures);
        let name = tab.name;
        // Where its parts stand: on cells by columns; where there are pictures, the anatomy
        // every tab has, its whole columns' slack shared by its two ends.
        let (mark_at, name_at, close) = if pictures {
            places(measure, name, x, width)
        } else {
            let lead = if task { f32::from(TASK_ICON) } else { 0.0 };
            let close = f32::from(x + width.saturating_sub(2));
            (f32::from(x) + 1.0, f32::from(x) + lead + 1.5, close)
        };
        // The screen's text has the × in the tab's last column and the name's letters up to
        // it, as the side pane's tabs do: painted words are narrower than their letters, and
        // stopped where the × is painted, a name lost its last letters.
        let close_x = if pictures {
            (x + width).saturating_sub(1)
        } else {
            close.floor() as u16
        };
        // Between two tabs behind the one in front, a line in the middle of the air between
        // what the one before paints and this one's mark: at their edge, it stood 55 px after
        // a name whose × shows only under the pointer and 16 px before the next mark (0.11.0's
        // release review, m4). Not beside one under the pointer, whose × and its chip stand
        // there.
        if let Some((_, _, Some(end))) = shut {
            let middle = (end + mark_at + MARK_INK) / 2.0;
            let line = Bounds::cells(middle, f32::from(area.y) + 0.28, 0.0, 0.44);
            grid.hairline(line, theme.border);
        }
        let shown = close_x < area.right();
        let end = (!hovered).then(|| painted_end(measure, tab, (name_at, close), shown));
        before = Some((x + width, active, end));
        // The Task page's tab has its mark before its name, in the accent colour, and a
        // file's has its kind's icon in that kind's; on cells only the Task page's.
        let mark = match tab.mark {
            Mark::Task => Some((Icon::ListTask, TASK_MARK, theme.accent)),
            // A remote doc's cloud, in the accent: where it's from.
            Mark::Remote if pictures => Some((Icon::Cloud, ICON_SIZE, theme.accent)),
            Mark::Program(icon) if pictures => Some((icon, ICON_SIZE, theme.accent)),
            Mark::File if pictures => {
                let kind = crate::icons::file_icon(name);
                Some((kind, ICON_SIZE, crate::icons::file_color(name)))
            }
            _ => None,
        };
        if let Some((icon, size, color)) = mark.filter(|_| x + 3 < close_x) {
            // Its box as wide as a file's icon's, whatever its size, centred in that.
            let across = size * 2.0;
            let left = mark_at + (ICON_SIZE * 2.0 - across) / 2.0;
            let top = f32::from(area.y) + (1.0 - size) / 2.0;
            grid.paint.push(Paint::Icon {
                bounds: Bounds::cells(left, top, across, size),
                icon,
                color,
            });
            let shown = Style {
                fg: color,
                painted: true,
                ..style
            };
            let fallback = crate::icons::fallback(icon);
            grid.put_str(x + 1, area.y, fallback, shown, x + 2);
        }
        let lead = if task { TASK_ICON } else { 0 };
        let at = if pictures { x + 3 } else { x + lead + 2 };
        grid.label_at(name_at, at, area.y, name, style, close_x, 100);
        if close_x < area.right() {
            let shown = if tab.dirty { "●" } else { "×" };
            let mark = Style {
                painted: true,
                ..style
            };
            if tab.dirty && !hovered {
                grid.put_str(close_x, area.y, shown, mark, area.right());
                let (lead, wide) = DIRTY_DOT;
                let dot = Bounds::cells(close + lead, area.y as f32 + 0.36, wide, 0.28);
                grid.panel(dot, 14, Some(theme.sidebar.fg), None);
            } else if active || hovered {
                let from = close.floor() as u16;
                let on_close =
                    hover.is_some_and(|h| h.1 == area.y && h.0 >= from && h.0 < x + width);
                if on_close {
                    // A chip about the ×, 28 px of a row of 50 and kept at that height on a
                    // taller row, its middle the ×'s: grown to the row's chip it was 37 px
                    // with its foot 3 px over the line under the tab in front (0.11.0's
                    // release review, 29 and 41).
                    let side = cellix_render::GLYPH * measures::rows_to_columns(measure)
                        / measure.row_air();
                    let middle = close - cellix_render::GLYPH_LEAD + side / 2.0;
                    let (wide, high) = CLOSE_CHIP;
                    let top = area.y as f32 + (1.0 - high) / 2.0;
                    grid.paint.push(Paint::Panel {
                        bounds: Bounds::cells(middle - wide / 2.0, top, wide, high),
                        radius: 16,
                        fill: Some(theme.row_hover),
                        border: None,
                        shadow: false,
                        dashed: false,
                        inset: true,
                    });
                }
                let color = if hovered { theme.text.fg } else { theme.tab.fg };
                let at = (close, close_x);
                grid.glyph_in(at, area.y, (Icon::Close, color), shown, style);
            } else {
                grid.put_str(close_x, area.y, shown, mark, area.right());
            }
        }
        let mut state = 0;
        if hovered {
            state |= region::HOVER;
        }
        if active {
            state |= region::SELECTED;
        }
        if tab.dirty {
            state |= region::DIRTY;
        }
        grid.tag(
            start,
            RegionKind::Tab { closable: true },
            Bounds::inset(rect, 0., 0.),
            tab.key,
            state,
            Some(name),
        );
    }
    for (chip, side) in [(strip.before, true), (strip.after, false)] {
        let Some((rect, count)) = chip else {
            continue;
        };
        let hovered = hover.is_some_and(|h| rect.contains(h.0, h.1));
        // A chip of its own, so it can't be taken for a tab: as wide as its words and their
        // air, the one at the strip's start 8 px in from the sheet's edge.
        let fill = if hovered { theme.tint } else { theme.row_hover };
        let label = more_label(count, side);
        let words = measure.width(&label, MORE_FONT);
        let left = f32::from(rect.x) + if side { MORE_EDGE } else { 0.15 };
        // As tall as the row's other chips, the icons' and the sidebar button's.
        let at = (left, rect.y, words + MORE_AIR * 2.0);
        measures::bar_chip(grid, at, (PILL_RADIUS, fill), measure);
        let style = Style {
            fg: if hovered {
                theme.text.fg
            } else {
                theme.status.fg
            },
            ..theme.tab
        };
        let at = left + MORE_AIR;
        grid.label_at(
            at,
            rect.x + MORE_PADDING,
            rect.y,
            &label,
            style,
            rect.right(),
            92,
        );
    }
}

#[cfg(test)]
mod tests;

/// A page's tab, standing alone at the start of `area`, the tab row, as Settings' does: its
/// mark in the tab's own colour, its name and its ×, with the accent's line under it as under
/// every tab in front. Both routes draw it; what's round it on the row is theirs. The tab's
/// room is returned, for its presses.
pub fn draw_page(grid: &mut Grid, look: Look, area: Rect, name: &str, icon: Icon) -> Rect {
    let (measure, theme) = (look.measure, look.theme);
    let wide = measure.width(name, Font::default());
    let tab = Rect::new(area.x, area.y, columns(measure, wide), 1);
    let active = theme.tab_active;
    if measure.in_cells() {
        let style = crate::console::selected(active, theme.accent);
        grid.fill(tab, style);
        let close = tab.right().saturating_sub(2);
        let (x, y) = (area.x, area.y);
        grid.label_at(f32::from(x) + 1.5, x + 2, y, name, style, close, 100);
        grid.glyph(close as f32, area.y, Icon::Close, theme.tab.fg, "×", style);
        return tab;
    }
    let style = active;
    grid.fill(tab, style);
    let top = tab.y as f32 + 1.0 - LINE;
    let edge = Bounds::cells(tab.x as f32, top, tab.w as f32, LINE);
    grid.panel(edge, 0, Some(theme.accent), None);
    let third = (f32::from(tab.w) - measures::tab_painted(wide, 0.0)) / 3.0;
    let lead = f32::from(tab.x) + third;
    let mark = Bounds::cells(
        lead + measures::TAB_MARK,
        f32::from(tab.y) + (1.0 - ICON_SIZE) / 2.0,
        ICON_SIZE * 2.0,
        ICON_SIZE,
    );
    grid.paint.push(Paint::Icon {
        bounds: mark,
        icon,
        color: theme.tab.fg,
    });
    let last = tab.right().saturating_sub(1);
    let at = lead + measures::TAB_NAME;
    grid.label_at(at, tab.x + 3, tab.y, name, style, last, 100);
    let close = at + wide + measures::TAB_CLOSE_AIR + third;
    grid.glyph_in(
        (close, last),
        tab.y,
        (Icon::Close, theme.tab.fg),
        "×",
        style,
    );
    tab
}
