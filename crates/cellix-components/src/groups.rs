//! The side pane cut into groups, each a strip of tabs over the program in front of it. Both
//! routes lay a strip out and draw it by this: what's in a group and where its program goes is
//! the caller's.
use cellix_render::{Bounds, Font, Grid, Icon, Measure, Rect, RegionKind, Style, region};

use crate::icons::{draw_icon, icon_colour, initial};
use crate::look::Look;
use crate::measures::bar_chip;
use crate::program_tabs::{
    ACTION_ICON, ACTION_PILL, MARK_SIZE, TabMark, draw_mark_in, elide_name, front_tab, lead_bar,
    sheet_edge, tab_icon,
};

/// Columns of each button at a strip's end.
const BUTTON: u16 = 3;

/// One tab of a group.
#[derive(Clone, Debug, PartialEq)]
pub struct GroupTab {
    pub label: String,
    pub icon: Icon,
    pub exited: bool,
    pub mark: Option<TabMark>,
    /// How full its agent's context is, as it's said.
    pub context: Option<String>,
    /// The colour of the agent it helps.
    pub lead: Option<u8>,
}

/// One group: its strip on its area's first row, and the program under it.
#[derive(Clone, Debug, PartialEq)]
pub struct Group {
    pub area: Rect,
    /// Where its strip ends: short of the buttons at the window's top right.
    pub end: u16,
    pub tabs: Vec<GroupTab>,
    /// The tab in front of it.
    pub shown: Option<usize>,
    /// It has the keyboard.
    pub focused: bool,
}

/// Where a group stands among the others.
#[derive(Clone, Copy, Debug)]
pub struct Place<'a> {
    pub pane: Rect,
    pub all: &'a [Rect],
    /// Each group is a sheet of its own, as the agents layout has them.
    pub sheets: bool,
    /// One group has the whole pane.
    pub zoomed: bool,
}

/// The + and, with a program shown, the button that maximizes its group, each a three-column
/// cell. They stand from the row's right end, as the side pane's buttons do, so an empty
/// group's + takes the last place. The icon at the right end stands where the header's layouts
/// icon does.
pub fn buttons(area: Rect, end: u16, shown: bool) -> (Rect, Option<Rect>) {
    let last = end.saturating_sub(BUTTON + 2);
    let at = |x| Rect::new(x, area.y, BUTTON, 1);
    if shown {
        (at(last - BUTTON), Some(at(last)))
    } else {
        (at(last), None)
    }
}

/// Where the × of the tab in front of the group with the keyboard stands, where it has room.
pub fn close(tab: Rect) -> Option<Rect> {
    (tab.w >= 18).then(|| Rect::new(tab.right() - 3, tab.y, 2, 1))
}

/// Rows past a group's last that its sheet takes: what the line between it and the group under
/// it has beyond one column's width in pixels, so the gap is the same down as across.
pub fn gap_below(area: Rect, all: &[Rect], measure: &dyn Measure) -> f32 {
    let Some((col, row)) = measure.cell_pixels() else {
        return 0.;
    };
    let under = all
        .iter()
        .any(|o| o.y == area.bottom() + 1 && o.x < area.right() && area.x < o.right());
    if !under || row == 0 {
        return 0.;
    }
    (1. - col as f32 / row as f32).max(0.)
}

impl Group {
    pub fn buttons(&self) -> (Rect, Option<Rect>) {
        buttons(self.area, self.end, self.shown.is_some())
    }

    /// Where its tabs stand, by their index: the one in front alone where they'd all be too
    /// narrow, a chevron after it for the rest.
    pub fn places(&self, measure: &dyn Measure) -> Vec<(usize, Rect)> {
        let r = self.area;
        let mut tabs: Vec<usize> = (0..self.tabs.len()).collect();
        // The tabs end a column short of the +, and a chevron's two columns before that.
        let mut room = self.buttons().0.x.saturating_sub(r.x + 2);
        if tabs.len() > 1 && room / (tabs.len() as u16) < 8 {
            tabs = self.shown.into_iter().collect();
            room = room.saturating_sub(2);
        }
        let limit = room / tabs.len().max(1) as u16;
        let mut x = r.x + 1;
        // Reserve room for the state and close marks even when idle, so the
        // hit regions stay put as a session gains focus or starts working.
        tabs.into_iter()
            .map(|i| {
                let tab = &self.tabs[i];
                let text = measure.width(&tab.label, Font::default());
                let context = if tab.context.is_some() { 5 } else { 0 };
                let width = (text.ceil() as u16)
                    .saturating_add(11 + context)
                    .clamp(18, 28)
                    .min(limit);
                let cell = Rect::new(x, r.y, width, 1);
                x += width;
                (i, cell)
            })
            .collect()
    }

    /// The chevron that lists the tabs its strip has no room for.
    pub fn more(&self, measure: &dyn Measure) -> Option<Rect> {
        (self.places(measure).len() < self.tabs.len())
            .then(|| Rect::new(self.buttons().0.x - 3, self.area.y, 2, 1))
    }
}

/// A tab in `t`: `front` where it's in front of the group with the keyboard, `alone` where it has
/// no neighbour.
pub fn draw_tab(
    grid: &mut Grid,
    look: Look,
    tab: &GroupTab,
    (t, front, alone): (Rect, bool, bool),
    hover: Option<(u16, u16)>,
) {
    if t.w == 0 {
        return;
    }
    let (theme, measure) = (look.theme, look.measure);
    let hovered = hover.is_some_and(|(x, y)| t.contains(x, y));
    let style = Style {
        fg: if front || hovered {
            theme.text.fg
        } else {
            theme.tab_behind()
        },
        ..theme.sidebar
    };
    let style = if front && measure.in_cells() {
        crate::console::selected(style, theme.accent)
    } else {
        style
    };
    if front {
        front_tab(grid, t, theme, measure.in_cells());
    }
    let (label, icon) = (&tab.label, tab.icon);
    let color = if tab.exited {
        theme.disabled
    } else {
        icon_colour(icon, theme)
    };
    let mark = tab.mark.filter(|_| t.w >= 6);
    let close = close(t).filter(|_| front);
    let end = close.map_or(t.right() - 1, |r| r.x);
    let start = t.x + if t.w >= 8 { 4 } else { 1 };
    let icon_cell = t.x + u16::from(t.w > 2);
    tab_icon(
        grid,
        (icon, color, initial(icon, label)),
        (icon_cell as f32 + 0.9, icon_cell),
        t.y,
        style,
    );
    // A helper's tab starts with its lead's colour.
    if let Some(slot) = tab.lead.filter(|_| t.w >= 6) {
        let at = (t.x as f32 + 0.5, t.x);
        lead_bar(grid, at, t.y, slot, (measure, theme), style);
    }
    let idle = mark.is_none()
        && t.w >= 6
        && !tab.exited
        && matches!(
            icon,
            Icon::AgentClaude
                | Icon::AgentCodex
                | Icon::AgentGemini
                | Icon::AgentOpenCode
                | Icon::AgentCopilot
                | Icon::AgentCursor
                | Icon::AgentKiro
        );
    // An idle agent's dot keeps its room on every tier, as a state's mark does: kept on
    // cells alone, a title cut to its tab ran under the dot, "Release 0.39 and 0.40 au●.."
    // (to-do #251).
    let mut stop = end.saturating_sub(if mark.is_some() || idle { 3 } else { 0 });
    let mut next = icon_cell as f32 + 2.;
    let mut next_cell = icon_cell + 2;
    if t.w >= 8 && stop > start {
        // Context is useful only where it doesn't displace the name.
        let small = Font {
            size: 86,
            ..Font::default()
        };
        let context = tab.context.clone().filter(|s| {
            measure.width(label, Font::default()) + measure.width(s, small) + 1.5
                <= f32::from(stop - start)
        });
        if let Some(percent) = context.as_deref() {
            stop = stop.saturating_sub(measure.width(percent, small).ceil() as u16 + 1);
        }
        let title = elide_name(label, (stop - start) as f32, measure);
        next_cell = grid.label(start, t.y, &title, style, stop) + 1;
        next = start as f32 + measure.width(&title, Font::default()) + 0.85;
        if let Some(percent) = context {
            next_cell = grid.label_at(
                next,
                next_cell,
                t.y,
                &percent,
                Style {
                    fg: theme.gutter.fg,
                    ..style
                },
                end,
                small.size,
            ) + 1;
            next += measure.width(&percent, small) + 0.65;
        }
    }
    if idle {
        let at = next.min((end - 2) as f32);
        grid.dot_in(
            (at, next_cell.min(end - 2)),
            t.y,
            MARK_SIZE,
            theme.disabled,
            style,
        );
    }
    if let Some(mark) = mark {
        let at = next.min((end - 2) as f32);
        draw_mark_in(
            grid,
            ((at, next_cell.min(end - 2)), t.y),
            mark,
            style,
            theme,
        );
    }
    if let Some(close) = close {
        grid.small_glyph(close.x as f32, t.y, Icon::Close, theme.tab.fg, "×", style);
    }
    // A lone tab has no neighbour to be told from.
    if !alone {
        grid.hairline(
            Bounds::cells(t.right() as f32, t.y as f32 + 0.25, 0., 0.5),
            theme.border,
        );
    }
}

/// A group's strip, its edges and, with no program, what starts one: over its program, which is
/// drawn already.
pub fn draw(grid: &mut Grid, look: Look, group: &Group, place: Place, hover: Option<(u16, u16)>) {
    let (theme, measure) = (look.theme, look.measure);
    let r = group.area;
    // Terminal redraws can cover paint at the boundary of the first row.
    // Put the strip rule, active underline and sheet edges on top of them.
    grid.hairline(
        Bounds::cells(r.x as f32, r.y as f32 + 1., r.w as f32, 0.),
        theme.border,
    );
    let tabs = group.places(measure);
    let alone = group.tabs.len() == 1;
    let quiet = Style {
        fg: theme.tab.fg,
        ..theme.sidebar
    };
    if let Some(more) = group.more(measure) {
        grid.label(more.x, r.y, "⌄", quiet, more.right());
    }
    for (i, t) in tabs {
        let front = group.focused && Some(i) == group.shown;
        draw_tab(grid, look, &group.tabs[i], (t, front, alone), hover);
    }
    let (plus, zoom) = group.buttons();
    let on = |cell: Rect| hover.is_some_and(|(x, y)| cell.contains(x, y));
    // The + the side pane's tab row draws: a bigger plus sign, a chip under the pointer.
    let font = Font {
        size: 125,
        ..Default::default()
    };
    let wide = measure.width("+", font);
    let middle = plus.x as f32 + plus.w as f32 / 2.0;
    if on(plus) {
        let chip = ACTION_PILL.0;
        bar_chip(
            grid,
            (middle - chip / 2.0, r.y, chip),
            (16, theme.row_hover),
            measure,
        );
    }
    let plus_style = Style {
        fg: if on(plus) {
            theme.text.fg
        } else {
            theme.gutter.fg
        },
        ..theme.sidebar
    };
    grid.label_at(
        middle - wide / 2.0,
        middle as u16,
        r.y,
        "+",
        plus_style,
        r.right(),
        font.size,
    );
    if let Some(cell) = zoom {
        if on(cell) {
            let chip = ACTION_PILL.0;
            let at = cell.x as f32 + cell.w as f32 / 2.0 - chip / 2.0;
            bar_chip(grid, (at, r.y, chip), (30, theme.row_hover), measure);
        }
        let fg = if on(cell) {
            theme.text.fg
        } else {
            theme.gutter.fg
        };
        draw_icon(
            grid,
            (
                if place.zoomed {
                    Icon::Minimize
                } else {
                    Icon::Maximize
                },
                ACTION_ICON,
            ),
            cell,
            fg,
            theme.sidebar,
        );
    } else {
        if r.w >= 22 {
            grid.label(r.x + 2, r.y, "New session", quiet, plus.x);
        }
        let label = if r.w >= 20 {
            "+ Start session"
        } else {
            "+ Start"
        };
        let width = measure.width(label, Font::default());
        let x = r.x as f32 + (r.w as f32 - width) * 0.5;
        let y = r.y + r.h / 2;
        grid.chip(x - 1., y, width + 2., theme.row_hover);
        grid.label_at(
            x,
            x.round() as u16,
            y,
            label,
            Style {
                fg: theme.accent,
                ..quiet
            },
            r.right() - 1,
            100,
        );
    }
    if place.sheets {
        let line = if group.focused {
            theme.accent
        } else {
            theme.border
        };
        // Panes stand one gap apart down as across: the row between them is more
        // than a column is wide, so each takes back what's more.
        let extra = gap_below(r, place.all, measure);
        if extra > 0. {
            grid.exact_fill(
                Bounds::cells(r.x as f32, r.bottom() as f32, r.w as f32, extra),
                theme.sidebar.bg,
            );
        }
        let sheet = Bounds::cells(r.x as f32, r.y as f32, r.w as f32, r.h as f32 + extra);
        sheet_edge(grid, sheet, theme.activity.bg, line);
    } else {
        if r.x > place.pane.x {
            grid.hairline(
                Bounds::cells(r.x as f32 - 0.5, r.y as f32, 0., r.h as f32),
                theme.border,
            );
            grid.tag_since(
                grid.painted_so_far() - 1,
                RegionKind::Sash { across: false },
                Bounds::cells(r.x as f32 - 1., r.y as f32, 1., r.h as f32),
                region::key((r.x, r.y, false)),
            );
        }
        if r.y > place.pane.y {
            grid.hairline(
                Bounds::cells(r.x as f32, r.y as f32 - 0.5, r.w as f32, 0.),
                theme.border,
            );
            grid.tag_since(
                grid.painted_so_far() - 1,
                RegionKind::Sash { across: true },
                Bounds::cells(r.x as f32, r.y as f32 - 1., r.w as f32, 1.),
                region::key((r.x, r.y, true)),
            );
        }
        if group.focused {
            grid.panel(
                Bounds::cells(r.x as f32 + 1., r.y as f32, (r.w - 1) as f32, 0.07),
                0,
                Some(theme.accent),
                None,
            );
        }
    }
    if group.focused && measure.in_cells() {
        grid.put_str(
            r.x + 1,
            r.y,
            "▸",
            Style {
                fg: theme.accent,
                ..theme.sidebar
            },
            r.x + 2,
        );
    }
}
