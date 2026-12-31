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
    Preview(ObjectId),
}

impl Panel {
    fn tab(self) -> (&'static str, cellix_render::Icon, Hit, Hit) {
        use cellix_render::Icon;
        match self {
            Self::Ports => ("Ports", Icon::Ports, Hit::Ports, Hit::PortsClose),
            Self::Comments => ("Comments", Icon::Comment, Hit::Comments, Hit::CommentsClose),
            Self::Preview(id) => (
                "Preview",
                Icon::Picture,
                Hit::Preview(id),
                Hit::PreviewClose(id),
            ),
        }
    }
}
use crate::look::Look;
use crate::state::replica::Replica;
use crate::tabs;

use crate::side_pane;

/// Where the side pane stands: the line at its left, its strip of tabs, and its body.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SideArea {
    pub divider: Rect,
    pub tabs: Rect,
    pub body: Rect,
}

impl SideArea {
    /// Cards measure from the pane edge and supply their own air.
    pub(super) fn panel(self) -> Rect {
        let x = if self.tabs.right() < side_pane::MIN_MAIN + side_pane::MIN_WIDTH {
            self.tabs.x
        } else {
            self.divider.x
        };
        Rect::new(x, self.body.y, self.tabs.right() - x, self.body.h)
    }

    /// The frame's dock_screen. Only the PTY leaves out the last
    /// column on pixels. Lists and pictures supply their own inset.
    pub(super) fn screen(self) -> Rect {
        if self.tabs.right() < side_pane::MIN_MAIN + side_pane::MIN_WIDTH {
            return self.body;
        }
        Rect {
            w: self.tabs.right().saturating_sub(self.body.x),
            ..self.body
        }
    }
}

/// The window's own side pane: nothing of it goes over the wire.
#[derive(Debug, Default)]
pub struct Side {
    /// Device pixels per column and rule. On cells the divider is the only inset.
    pub(in crate::state) sheet: Option<(u32, f32)>,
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
    /// How it's cut into groups of programs (`side_groups`), and the cut whose line is dragged.
    pub(super) splits: crate::splits::Splits,
    pub(super) cut: Option<usize>,
    /// The program whose tab is held, to drag it to another group (`side_groups`).
    pub(super) held: Option<(ObjectId, crate::tab_drag::Held)>,
    /// What's asked of the server about its layouts (`side_groups`).
    pub(super) layouts: super::side_groups::Asked,
    strip: tabs::Strip,
    turned: Option<(usize, usize)>,
}

/// Where a button's chip starts, in its middle: the chip the icons beside it have.
fn chip_at(button: Rect) -> f32 {
    f32::from(button.x) + (f32::from(button.w) - PILL) / 2.0
}

impl super::Window {
    /// Set the tier before the first watch. Waiting for the first draw
    /// would send a cell terminal's PTY size to a pixel window.
    pub fn display_cell(&mut self, cell: Option<(u32, u32)>, rows_tall: f32) -> bool {
        let changed = self.preview_cell(cell);
        let sheet = self
            .picture_cell()
            .map(|(col, row)| (col, crate::measures::rule_pixels(row, rows_tall)));
        let changed = changed || self.side.sheet != sheet;
        self.views_above = sheet.is_some();
        self.side.sheet = sheet;
        changed
    }
}

impl Side {
    pub(super) fn crowded(&self, width: u16) -> bool {
        self.open && self.holds() && width < side_pane::CROWDED_WIDTH
    }

    /// Whether it has anything to show: a program, a view, or a chosen layout's empty groups.
    fn holds(&self) -> bool {
        self.active.is_some() || !self.panels.is_empty() || !self.splits.cuts.is_empty()
    }

    /// Opens it on its programs, a view it showed behind them.
    pub(super) fn show_programs(&mut self, programs: &[ProgramTab]) {
        self.listed = true;
        self.open = true;
        self.panel = None;
        if self.active.is_none() {
            let before = self.previous.take();
            self.active = (programs.iter().map(|p| p.id))
                .find(|id| Some(*id) == before)
                .or_else(|| programs.first().map(|p| p.id));
        }
        self.focused = self.active.is_some();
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
        if !self.open || !self.holds() {
            return None;
        }
        if compact && !self.focused {
            return None;
        }
        self.open_area(size, left, compact)
    }

    // Where frames stack the pane, keep the state window's narrow split
    // and both of its one-column insets until it can stack too (#134).
    // Width still counts the divider, including when dragged across a resize.
    fn narrow_width(room: u16, asked: Option<u16>) -> Option<u16> {
        let least = side_pane::DRAGGED_LEAST + 1;
        let width = match asked {
            Some(w) => w
                .max(least)
                .min(room.saturating_sub(side_pane::DRAGGED_LEAST)),
            None => room.saturating_sub(side_pane::MIN_MAIN),
        };
        (width >= least).then_some(width)
    }

    fn width(room: u16, asked: Option<u16>) -> Option<u16> {
        side_pane::width(room, asked).or_else(|| Self::narrow_width(room, asked))
    }

    /// The pane as it will be when a new program opens.
    pub(super) fn open_area(&self, size: (u16, u16), left: u16, compact: bool) -> Option<SideArea> {
        let (w, h) = size;
        let room = w.saturating_sub(left);
        let rows = h.saturating_sub(1);
        let width = if compact {
            room
        } else {
            Self::width(room, self.width)?
        };
        let x = w - width;
        let divider = Rect::new(x, 0, u16::from(!compact), rows);
        if room < side_pane::MIN_MAIN + side_pane::MIN_WIDTH {
            let tabs = Rect::new(divider.right(), 0, width - divider.w, 1);
            return Some(SideArea {
                divider,
                tabs,
                body: Rect::new(
                    tabs.x.saturating_add(1),
                    1,
                    tabs.w.saturating_sub(2),
                    rows.saturating_sub(1),
                ),
            });
        }
        let gap = divider.w;
        let left = self
            .sheet
            .map_or(1, |(col, line)| side_pane::sheet_air(width, col, line))
            .min(width);
        let right = u16::from(self.sheet.is_some());
        Some(SideArea {
            divider,
            tabs: Rect::new(x + gap, 0, width - gap, 1),
            body: Rect::new(
                x + left,
                1,
                width.saturating_sub(left + right),
                rows.saturating_sub(1),
            ),
        })
    }

    /// The width a drag of its line to column `x` gives it in a window `w` wide with `left`
    /// columns of tree: each side keeps its least.
    pub fn drag(&mut self, x: u16, w: u16, left: u16) {
        let room = w.saturating_sub(left);
        if let Some(width) = Self::width(room, Some(w.saturating_sub(x))) {
            self.width = Some(width);
        }
    }

    /// Draws the line at its left, and says where a press takes hold of it.
    fn draw_divider(
        &self,
        look: Look,
        area: SideArea,
        grid: &mut Grid,
        hits: &mut Vec<(Rect, Hit)>,
    ) {
        let theme = look.theme;
        // Where there are pictures the column is the frame's, as the frame route has it: its
        // half beside the file the frame's colour, its other half the start of the pane's
        // sheet, whose edge the window draws round it. On cells, a line down its middle.
        if area.divider.w > 0 {
            let middle = f32::from(area.divider.x) + 0.5;
            let rows = f32::from(area.divider.h);
            if !look.measure.in_cells() {
                let own = Bounds::cells(middle, 0.0, 0.5, rows);
                grid.panel(own, 0, Some(theme.sidebar.bg), None);
            } else {
                grid.hairline(Bounds::cells(middle, 0.0, 0.0, rows), theme.border);
            }
            hits.push((area.divider, Hit::SideLine));
        }
    }

    /// The same beside groups, once they're drawn: the lines under their strips start at the
    /// sheet's edge, and not in the window's half of the column.
    pub(super) fn draw_groups_edge(
        &self,
        look: Look,
        area: SideArea,
        grid: &mut Grid,
        hits: &mut Vec<(Rect, Hit)>,
    ) {
        let (x, rows) = (f32::from(area.divider.x), f32::from(area.divider.h));
        if area.divider.w > 0 && !look.measure.in_cells() {
            let ground = Some(look.theme.activity.bg);
            grid.panel(Bounds::cells(x, 0.0, 0.5, rows), 0, ground, None);
        }
        self.draw_divider(look, area, grid, hits);
        if area.divider.w > 0 && !look.measure.in_cells() {
            // Which covered the start of the lines under the strips.
            for (_, r) in self.group_rects(area) {
                if r.x == area.divider.x {
                    let under = Bounds::cells(x + 0.5, f32::from(r.y) + 1.0, 0.5, 0.0);
                    grid.hairline(under, look.theme.border);
                }
            }
        }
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
        self.draw_divider(look, area, grid, hits);
        let sheet = f32::from(area.divider.x) + if pictures { 0.5 } else { 0.0 };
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
        // Maximized, the strip reaches the rail. Its first tab still
        // stands one column in from the edge of the sheet.
        if area.divider.w == 0 && slots.w >= side_pane::MIN_MAIN + side_pane::MIN_WIDTH {
            slots.x += 1;
            slots.w -= 1;
        }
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
            slots.w = slots.w.saturating_sub(kept.saturating_sub(4));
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
                let close = if replica.minor >= cellix_wire::state::WRAP_SINCE {
                    3.min(w)
                } else {
                    0
                };
                let name = Rect::new(x, tabs_area.y, w - close, 1);
                hits.push((name, Hit::Program(program.id)));
                if close > 0 {
                    let close = Rect::new(name.right(), tabs_area.y, close, 1);
                    hits.push((close, Hit::CloseProgram(program.id)));
                }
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
    pub(super) fn zoom_tip(&self, grid: &mut Grid, look: Look, tabs: Rect, button: Rect) {
        let words = if self.maximized {
            "Restore pane"
        } else {
            "Maximize pane"
        };
        let middle = f32::from(button.x) + f32::from(button.w) / 2.0;
        let within = (tabs.x, tabs.right());
        crate::tip::draw(grid, look, words, (middle, tabs.bottom()), within);
    }

    /// Turns its strip a tab on, or back, as the wheel over it does.
    pub fn turn(&mut self, replica: &Replica, on: bool) {
        let front = self.front(&replica.shell.programs);
        if let Some(turned) = self.strip.turned(on, front) {
            self.turned = Some(turned);
        }
    }
}
