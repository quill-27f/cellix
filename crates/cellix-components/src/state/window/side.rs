//! The side pane of a state window (1.30's programs): its place at the window's right, the
//! window's own choice of whether it shows, how wide, and which program is in front, its strip
//! of program tabs, and the line between it and the editor that's dragged to size it. The
//! editor's splits divide only what's left of it (claude-surfaces' layout).

use cellix_render::{Bounds, Grid, Rect};
use cellix_wire::state::{ObjectId, ProgramTab};

use super::Hit;
use super::corner::PILL;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Panel {
    Ports,
    Comments,
}

impl Panel {
    fn tab(self) -> (&'static str, cellix_render::Icon, Hit, Hit) {
        use cellix_render::Icon;
        match self {
            Self::Ports => ("Ports", Icon::Ports, Hit::Ports, Hit::PortsClose),
            Self::Comments => ("Comments", Icon::Comment, Hit::Comments, Hit::CommentsClose),
        }
    }
}
use crate::look::Look;
use crate::state::replica::Replica;
use crate::tabs;

/// Columns between the side pane's program's text and what stands at each side of it: its
/// line, and the window's edge.
const INSET: u16 = 1;
/// Share of the room right of the tree the pane opens with, in percent, as the frame route's
/// (`dock.rs`' `SHARE`).
const SHARE: u16 = 46;
/// The pane's least columns at the width it opens, and the editor's beside it (`MIN_WIDTH`,
/// `MIN_MAIN`).
const LEAST: u16 = 40;
const LEAST_EDITOR: u16 = 44;
/// Columns each side keeps however far the line between them is dragged (`DRAGGED_LEAST`).
const DRAGGED_LEAST: u16 = 24;

/// Where the side pane stands: the line at its left, its strip of tabs, and its body.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SideArea {
    pub divider: Rect,
    pub tabs: Rect,
    pub body: Rect,
}

/// The window's own side pane: nothing of it goes over the wire.
#[derive(Debug, Default)]
pub struct Side {
    /// Shown: opened when the shell first lists a program, then as the person chooses.
    pub open: bool,
    /// The shell has listed a program, which opened it once.
    listed: bool,
    /// Columns the person dragged it to.
    pub width: Option<u16>,
    /// It has the keyboard, not the editor's pane.
    pub focused: bool,
    /// Full window until restored. Leave the dragged width alone.
    pub maximized: bool,
    /// The program in front.
    pub active: Option<ObjectId>,
    /// Extra tabs keep their place when the person switches between them.
    panels: Vec<Panel>,
    panel: Option<Panel>,
    pub(super) previous: Option<ObjectId>,
    /// The line between it and the editor is being dragged.
    pub dragging: bool,
    strip: tabs::Strip,
    turned: Option<(usize, usize)>,
}

/// Where a button's chip starts, in its middle: the chip the icons beside it have.
fn chip_at(button: Rect) -> f32 {
    f32::from(button.x) + (f32::from(button.w) - PILL) / 2.0
}

impl Side {
    /// The tree yields before squeezing a side tab out of the window.
    pub(super) fn fits_beside_tree(&self, room: u16) -> bool {
        !self.open
            || (self.active.is_none() && self.panels.is_empty())
            || room >= LEAST_EDITOR + 1 + LEAST
    }

    pub fn shows_ports(&self) -> bool {
        self.shows(Panel::Ports)
    }

    pub(super) fn has(&self, panel: Panel) -> bool {
        self.panels.contains(&panel)
    }

    pub(super) fn shows(&self, panel: Panel) -> bool {
        self.open && self.active.is_none() && self.panel == Some(panel)
    }

    pub(super) fn show(&mut self, panel: Panel, compact: bool) {
        if let Some(id) = self.active.take() {
            self.previous = Some(id);
        }
        if !self.has(panel) {
            self.panels.push(panel);
        }
        self.panel = Some(panel);
        self.open = true;
        self.focused = compact;
    }

    pub(super) fn close(&mut self, panel: Panel, programs: &[ProgramTab]) {
        self.panels.retain(|p| *p != panel);
        if self.panel == Some(panel) {
            self.panel = self.panels.last().copied();
        }
        if self.panel.is_none() && self.active.is_none() {
            self.active = self
                .previous
                .take()
                .filter(|id| programs.iter().any(|p| p.id == *id))
                .or_else(|| programs.first().map(|p| p.id));
            if self.active.is_none() {
                self.put_away();
            }
        }
    }

    fn front(&self, programs: &[ProgramTab]) -> usize {
        programs
            .iter()
            .position(|p| Some(p.id) == self.active)
            .unwrap_or_else(|| {
                programs.len()
                    + self
                        .panels
                        .iter()
                        .position(|p| Some(*p) == self.panel)
                        .unwrap_or_default()
            })
    }

    /// Takes the shell's programs: the pane opens the first time it lists any, and the
    /// program in front stays, or the first takes its place when it's gone.
    pub fn take_programs(&mut self, programs: &[ProgramTab], empty_start: bool) {
        if self.panel.is_some() && self.active.is_none() {
            return;
        }
        if programs.is_empty() {
            self.maximized = false;
            if self.active.is_some() && self.panels.is_empty() {
                self.focused = false;
            }
            self.active = None;
            return;
        }
        if !self.listed {
            // A conversation can be the only thing open on arrival. Let it
            // take typing then, never when another window opens one later.
            if empty_start && matches!(programs,[tab] if tab.acp && !tab.exited) {
                self.focused = true;
            }
            self.listed = true;
            self.open = true;
        }
        if self
            .active
            .is_none_or(|id| !programs.iter().any(|p| p.id == id))
        {
            self.active = programs.first().map(|p| p.id);
        }
    }

    /// Whether it's open, and the program or page in front.
    pub(super) fn in_front(&self) -> (bool, Option<ObjectId>, Option<Panel>) {
        let panel = self.panel.filter(|_| self.active.is_none());
        (self.open, self.active, panel)
    }

    /// Brings it with the keyboard, for a program on its way.
    pub fn bring(&mut self) {
        self.listed = true;
        self.open = true;
        self.focused = true;
    }

    /// Puts it away, as the person chooses: a program listed later doesn't bring it back.
    pub fn put_away(&mut self) {
        self.listed = true;
        self.open = false;
        self.maximized = false;
        self.focused = false;
    }

    /// Where it stands in a window `size` with `left` columns of tree, or none while it's put
    /// away or has nothing to show. A window too narrow for it beside the editor shows it
    /// over the whole of the editor's room while it has the keyboard, and not otherwise.
    pub fn area(&self, size: (u16, u16), left: u16, compact: bool) -> Option<SideArea> {
        if !self.open || (self.panels.is_empty() && self.active.is_none()) {
            return None;
        }
        if compact && !self.focused {
            return None;
        }
        self.open_area(size, left, compact)
    }

    /// The pane as it will be when a new program opens.
    pub(super) fn open_area(&self, size: (u16, u16), left: u16, compact: bool) -> Option<SideArea> {
        let (w, h) = size;
        let room = w.saturating_sub(left);
        let rows = h.saturating_sub(1);
        let (x, width) = if compact {
            (left, room)
        } else {
            let width = match self.width {
                Some(width) => width.min(room.saturating_sub(DRAGGED_LEAST + 1)),
                None => (room * SHARE / 100)
                    .max(LEAST)
                    .min(room.saturating_sub(LEAST_EDITOR + 1)),
            };
            if width < DRAGGED_LEAST {
                return None;
            }
            (w - width, width)
        };
        let divider = if compact {
            Rect::new(x, 0, 0, rows)
        } else {
            Rect::new(x - 1, 0, 1, rows)
        };
        // The program's text stands a column off the line, level with its tab's icon, and a
        // column off the window's edge, as the frame route's pane holds it inside its sheet.
        Some(SideArea {
            divider,
            tabs: Rect::new(x, 0, width, 1),
            body: Rect::new(
                x + INSET,
                1,
                width.saturating_sub(2 * INSET),
                rows.saturating_sub(1),
            ),
        })
    }

    /// The width a drag of its line to column `x` gives it in a window `w` wide with `left`
    /// columns of tree: each side keeps its least.
    pub fn drag(&mut self, x: u16, w: u16, left: u16) {
        let room = w.saturating_sub(left);
        let width = w.saturating_sub(x + 1);
        self.width = Some(width.clamp(DRAGGED_LEAST, room.saturating_sub(DRAGGED_LEAST + 1)));
    }

    /// Draws the line at its left, and its strip of tabs, as every window draws a strip
    /// (`tabs`), the program in front in front, and says where presses land.
    pub fn draw_chrome(
        &mut self,
        look: Look,
        replica: &Replica,
        (area, kept): (SideArea, u16),
        hover: Option<(u16, u16)>,
        grid: &mut Grid,
        hits: &mut Vec<(Rect, Hit)>,
    ) {
        let theme = look.theme;
        let pictures = !look.measure.in_cells();
        // Where there are pictures the column is the frame's, as the frame route has it: its
        // half beside the file the frame's colour, its other half the start of the pane's
        // sheet, whose edge the window draws round it. On cells, a line down its middle.
        let sheet = f32::from(area.divider.x) + if pictures { 0.5 } else { 0.0 };
        if area.divider.w > 0 {
            let middle = f32::from(area.divider.x) + 0.5;
            let rows = f32::from(area.divider.h);
            if pictures {
                grid.fill(area.divider, theme.activity);
                let own = Bounds::cells(middle, 0.0, 0.5, rows);
                grid.panel(own, 0, Some(theme.sidebar.bg), None);
            } else {
                grid.fill(area.divider, theme.tab);
                grid.hairline(Bounds::cells(middle, 0.0, 0.0, rows), theme.border);
            }
            hits.push((area.divider, Hit::SideLine));
        }
        let tabs_area = area.tabs;
        grid.fill(tabs_area, theme.tab);
        // From the sheet's edge, under the half column it starts in.
        let from = if area.divider.w > 0 {
            sheet
        } else {
            f32::from(tabs_area.x)
        };
        let under = Bounds::cells(
            from,
            f32::from(tabs_area.y) + 1.0,
            f32::from(tabs_area.right()) - from,
            0.0,
        );
        grid.hairline(under, theme.border);
        let programs = &replica.shell.programs;
        let mut each: Vec<tabs::Tab> = (programs.iter().enumerate())
            .map(|(i, p)| tabs::Tab {
                name: &p.label,
                mark: tabs::Mark::Program(crate::icons::program_icon(&p.name, p.shell, p.browser)),
                dirty: false,
                front: Some(p.id) == self.active,
                key: tabs::key(i, &p.label),
            })
            .collect();
        for panel in &self.panels {
            let (name, icon, _, _) = panel.tab();
            each.push(tabs::Tab {
                name,
                mark: tabs::Mark::Program(icon),
                dirty: false,
                front: self.shows(*panel),
                key: tabs::key(each.len(), name),
            });
        }
        let widths: Vec<u16> = each.iter().map(|t| tabs::width(look.measure, t)).collect();
        let front = self.front(programs);
        let plus = replica.minor >= cellix_wire::state::STARTERS_SINCE && tabs_area.w >= 7;
        let mut slots = tabs_area;
        if tabs_area.w >= 11 {
            use cellix_render::Icon;
            // A column clear of the pane's edge, which its chip would touch.
            slots.w -= 4;
            let button = Rect::new(slots.right(), slots.y, 3, 1);
            let lit = hover.is_some_and(|(x, y)| button.contains(x, y));
            let (icon, bg) = if self.maximized {
                (Icon::Minimize, theme.tint)
            } else {
                (Icon::Maximize, theme.row_hover)
            };
            let fg = if self.maximized || lit {
                crate::measures::bar_chip(
                    grid,
                    (chip_at(button), slots.y, PILL),
                    (tabs::PILL_RADIUS, bg),
                    look.measure,
                );
                theme.text.fg
            } else {
                theme.gutter.fg
            };
            // Where chips can't be painted, the cells say it's on.
            let ground = cellix_render::Style {
                bg: if self.maximized && look.measure.in_cells() {
                    theme.tint
                } else {
                    theme.tab.bg
                },
                ..theme.tab
            };
            grid.fill(button, ground);
            crate::icons::draw_icon(grid, (icon, cellix_render::GLYPH), button, fg, ground);
            hits.push((button, Hit::MaximizeSide));
            // Those at the window's top right stand before it, their room counted from the end.
            slots.w = slots.w.min(tabs_area.w.saturating_sub(kept));
        }
        if plus {
            slots.w -= 3;
        }
        let strip = tabs::strip(look.measure, slots, &widths, front, self.turned);
        tabs::draw(grid, look, slots, &each, &strip, hover);
        if plus {
            let edge = strip.tabs.last().map_or(slots.x, |&(_, x, w)| x + w);
            let x = if strip.after.is_some() {
                slots.right()
            } else {
                edge.min(slots.right())
            };
            let button = Rect::new(x, slots.y, 3, 1);
            let lit = hover.is_some_and(|(x, y)| button.contains(x, y));
            let font = cellix_render::Font {
                size: 125,
                ..Default::default()
            };
            let left = f32::from(x) + (3.0 - look.measure.width("+", font)) / 2.0;
            let mut style = theme.tab;
            style.fg = if lit { theme.text.fg } else { theme.gutter.fg };
            if lit {
                crate::measures::bar_chip(
                    grid,
                    (chip_at(button), slots.y, PILL),
                    (tabs::PILL_RADIUS, theme.row_hover),
                    look.measure,
                );
                if !pictures {
                    style.bg = theme.row_hover;
                    grid.fill(button, style);
                }
            }
            grid.label_at(left, x + 1, slots.y, "+", style, button.right(), font.size);
            hits.push((button, Hit::StartProgram));
        }
        for &(i, x, w) in &strip.tabs {
            if let Some(program) = programs.get(i) {
                hits.push((Rect::new(x, tabs_area.y, w, 1), Hit::Program(program.id)));
            } else {
                let (_, _, pick, close) = self.panels[i - programs.len()].tab();
                let name = w.saturating_sub(3);
                hits.push((Rect::new(x, tabs_area.y, name, 1), pick));
                hits.push((Rect::new(x + name, tabs_area.y, w - name, 1), close));
            }
        }
        self.strip = strip;
    }

    /// Draw after the conversation. A tip covering even the heading
    /// keeps the permission from counting as seen on either tier.
    pub(super) fn zoom_tip(&self, grid: &mut Grid, look: Look, tabs: Rect) {
        let words = if self.maximized {
            "Restore pane"
        } else {
            "Maximize pane"
        };
        tip(grid, look, tabs, words);
    }

    /// Turns its strip a tab on, or back, as the wheel over it does.
    pub fn turn(&mut self, replica: &Replica, on: bool) {
        let front = self.front(&replica.shell.programs);
        if let Some(turned) = self.strip.turned(on, front) {
            self.turned = Some(turned);
        }
    }
}

/// What a button at the end of the tab row `tabs` does, said under the row.
pub(super) fn tip(grid: &mut Grid, look: Look, tabs: Rect, words: &str) {
    let w = (words.len() as u16 + 4)
        .max(look.measure.width(words, Default::default()).ceil() as u16 + 4);
    if w > tabs.w || grid.height() < 5 {
        return;
    }
    if look.measure.in_cells() {
        // No border or shadow parts it from a card there: one row, on a ground of its own.
        let row = Rect::new(tabs.right() - w, tabs.bottom(), w, 1);
        let style = cellix_render::Style {
            fg: look.theme.text.fg,
            bg: look.theme.tint,
            ..look.theme.bar
        };
        grid.clear_paint_in(row);
        grid.fill(row, style);
        grid.label(row.x + 2, row.y, words, style, row.right() - 1);
        return;
    }
    let area = Rect::new(tabs.right() - w, tabs.bottom(), w, 3);
    let style = cellix_render::Style {
        fg: look.theme.text.fg,
        bg: look.theme.popup_ground(look.measure.in_cells()),
        ..look.theme.bar
    };
    grid.clear_paint_in(area);
    grid.fill(area, style);
    grid.popup(
        Bounds::cells(area.x.into(), area.y.into(), area.w.into(), area.h.into()),
        8,
        style.bg,
        look.theme.popup_border,
    );
    grid.label(area.x + 2, area.y + 1, words, style, area.right() - 1);
}
