//! A tab being dragged: when a press becomes a drag, where in the side pane's groups it would
//! land, and how both are shown. Both routes drag by this; what a tab is and what a landing does
//! is the caller's.
use cellix_render::{Bounds, Font, Grid, Icon, Paint, Rect, Style};

use crate::look::Look;
use crate::splits::{MOST, drop_label};

/// Columns a press on a tab moves before it's a drag.
const START: u16 = 2;
/// The wash where something would land: the accent at about 14%.
pub const DROP_WASH: u8 = 36;

/// Where the button went down on a tab, and where the pointer is now.
#[derive(Clone, Copy, Debug)]
pub struct Held {
    pub from: (u16, u16),
    pub at: (u16, u16),
    pub fine_x: f32,
    pub moving: bool,
}

impl Held {
    pub fn new((x, y): (u16, u16)) -> Self {
        Self {
            from: (x, y),
            at: (x, y),
            fine_x: f32::from(x),
            moving: false,
        }
    }

    pub fn follow(&mut self, (x, y): (u16, u16), fine_x: f32) {
        self.at = (x, y);
        self.fine_x = fine_x;
        self.moving |= x.abs_diff(self.from.0) >= START || y != self.from.1;
    }
}

/// Where a program's tab let go at `(x, y)` goes: the group, and whether a new one is cut from
/// it, at its right when true and under it when false. `own` is the group it's in, `cuts` how
/// many there are. None where it would stay.
pub fn landing(
    groups: &[(usize, Rect)],
    (x, y): (u16, u16),
    own: usize,
    cuts: usize,
) -> Option<(usize, Option<bool>)> {
    let (g, r) = *groups.iter().find(|(_, r)| r.contains(x, y))?;
    if y > r.y && cuts < MOST {
        if y >= r.bottom() - r.h / 4 {
            return Some((g, Some(false)));
        }
        if x >= r.right() - r.w / 4 {
            return Some((g, Some(true)));
        }
    }
    (g != own).then_some((g, None))
}

/// The part of the group at `r` a tab would take there, washed and named.
pub fn draw_landing(grid: &mut Grid, look: Look, mut r: Rect, side: Option<bool>) {
    let Look { theme, measure } = look;
    match side {
        Some(true) => {
            r.x += r.w / 2;
            r.w /= 2;
        }
        Some(false) => {
            r.y += r.h / 2;
            r.h /= 2;
        }
        None => {}
    }
    if measure.in_cells() {
        grid.set_style(r, |style| Style {
            bg: theme.selection,
            ..style
        });
    }
    grid.wash(
        Bounds::cells(r.x as f32, r.y as f32, r.w as f32, r.h as f32),
        28,
        (theme.accent, DROP_WASH),
        Some(theme.accent),
    );
    let label = drop_label(side);
    let width = measure.width(label, Font::default());
    let x = r.x as f32 + ((r.w as f32 - width) / 2.).max(0.);
    let cell = r.x + r.w.saturating_sub(label.len() as u16) / 2;
    grid.label_at(x, cell, r.y + r.h / 2, label, theme.text, r.right(), 100);
}

/// The tab itself, below and right of the pointer, so what it's aiming at stays in sight.
pub fn draw_held(
    grid: &mut Grid,
    look: Look,
    held: &Held,
    (icon, name): (Icon, &str),
    (w, h): (u16, u16),
) {
    let Look { theme, measure } = look;
    let font = Font::default();
    let wide = measure.width(name, font) + 4.5;
    let left = (held.fine_x + 0.7).min(f32::from(w) - wide - 0.5);
    let top = (f32::from(held.at.1) + 1.0).min(f32::from(h) - 2.4);
    if measure.in_cells() {
        let label = format!(" {name} ");
        grid.put_str(left as u16, top.round() as u16, &label, theme.tab_active, w);
        return;
    }
    let bounds = Bounds::cells(left, top, wide, 1.0);
    grid.popup(bounds, 26, theme.tint, theme.popup_border);
    let icon_bounds = Bounds::cells(left + 0.8, top + 0.13, 2.0, 0.74);
    grid.paint.push(Paint::Icon {
        bounds: icon_bounds,
        icon,
        color: theme.text.fg,
    });
    let colour = (theme.text.fg, false);
    grid.text_run((left + 3.0, top), left + wide, name, colour, font);
}

/// The narrowest a file's pane is cut.
pub const LEAST_PANE: u16 = 20;
/// What the status bar says while a file's tab is over its strip, over the middle of a pane and
/// over neither.
pub const DROP_TAB: &str = "Drop to move the tab here";
pub const DROP_SHOW: &str = "Drop to show it in this pane";
pub const DROP_NOWHERE: &str =
    "Drop on the tab bar to move it, or on a pane to split it · Esc cancels";

/// What it says over a pane's side.
pub fn drop_split(right: bool) -> String {
    let side = if right { "right" } else { "left" };
    format!("Drop to split {side} · on the tab bar to move it there")
}

/// What a file's tab let go over a pane does there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OnPane {
    Show,
    /// A pane of its own is cut, at the right or the left.
    Split(bool),
}

/// Where a file's tab let go at column `x` of the pane `area` goes: shown in it from its middle
/// third, and beside it from either side where there's `room` for one more pane. `here` is
/// whether the pane shows it already.
pub fn on_pane(area: Rect, x: u16, here: bool, room: bool) -> Option<OnPane> {
    let third = area.w / 3;
    let middle = x >= area.x + third && x < area.right() - third;
    if !here && (middle || !room) {
        return Some(OnPane::Show);
    }
    room.then_some(OnPane::Split(x >= area.x + area.w / 2))
}

/// The part of the pane `area` the tab would take there.
pub fn pane_zone(area: Rect, on: OnPane) -> Rect {
    let half = area.w / 2;
    match on {
        OnPane::Show => area,
        OnPane::Split(right) => {
            let x = if right { area.x + half } else { area.x };
            Rect::new(x, area.y, area.w - half, area.h)
        }
    }
}

/// The accent bar at column `x` of a strip's row `y`, where a tab let go would stand.
pub fn draw_bar(grid: &mut Grid, look: Look, (x, y): (f32, u16), right: u16) {
    let Look { theme, measure } = look;
    if measure.in_cells() {
        let style = Style {
            fg: theme.accent,
            ..theme.tab
        };
        grid.put_str(x.round() as u16, y, "▏", style, right);
        return;
    }
    let bounds = Bounds::cells(x - 0.06, f32::from(y) + 0.18, 0.12, 0.64);
    grid.panel(bounds, 6, Some(theme.accent), None);
}

/// The accent wash, with a border, over where a dragged tab would land.
pub fn draw_zone(grid: &mut Grid, look: Look, zone: Rect) {
    let Look { theme, measure } = look;
    if zone.w < 3 || zone.h < 2 {
        return;
    }
    if measure.in_cells() {
        grid.set_style(zone, |style| Style {
            bg: theme.tint,
            ..style
        });
        return;
    }
    // Clear of the edges, as the design's 12 px are.
    let bounds = Bounds::cells(
        f32::from(zone.x) + 0.7,
        f32::from(zone.y) + 0.35,
        f32::from(zone.w) - 1.4,
        f32::from(zone.h) - 0.7,
    );
    grid.wash(bounds, 28, (theme.accent, DROP_WASH), Some(theme.accent));
}
