//! The side pane of a state window (1.30's programs): its place at the window's right, the
//! window's own choice of whether it shows, how wide, and which program is in front, its strip
//! of program tabs, and the line between it and the editor that's dragged to size it. The
//! editor's splits divide only what's left of it (claude-surfaces' layout).

use cellix_render::{Bounds, Grid, Measure, Rect};
use cellix_wire::state::{ObjectId, ProgramTab};

use super::Hit;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Panel {
    Agents,
    Ports,
    Comments,
    Preview(ObjectId),
}

impl Panel {
    fn tab(self) -> (&'static str, cellix_render::Icon, Hit, Hit) {
        use cellix_render::Icon;
        match self {
            Self::Agents => ("Agents", Icon::Agents, Hit::Agents, Hit::AgentsClose),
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
use crate::pane_tabs::{Face, Row, RowHit};
use crate::program_tabs::TabMark;
use crate::state::replica::Replica;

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

impl super::Window {
    /// What its agent asks over its first row, and under one that has ended what to do next.
    pub(super) fn draw_pane_lines(
        &self,
        look: Look,
        replica: &Replica,
        (area, id): (SideArea, ObjectId),
        grid: &mut Grid,
    ) {
        let Some(head) = replica.program(id).map(|p| &p.head) else {
            return;
        };
        let theme = (look.theme, look.measure);
        let tab = replica.shell.programs.iter().find(|p| p.id == id);
        if let Some(line) = &head.asking {
            let asks = (tab.and_then(|t| t.mark).and_then(TabMark::of))
                .unwrap_or(TabMark::NeedsYou { question: false });
            let beside = area.divider.w > 0 && area.body.x > area.divider.right();
            let sheet = beside.then(|| (area.divider.x + 1, f32::from(area.divider.x) + 0.5));
            crate::pane_lines::asking(grid, (area.screen(), sheet), (line, asks), theme);
            // The wash covered the sheet's own half of the column beside the file, and the line
            // under the tabs, which are drawn last on frames.
            if area.divider.w > 0 && !look.measure.in_cells() {
                let (x, y) = (
                    f32::from(area.divider.x) + 0.5,
                    f32::from(area.tabs.y) + 1.0,
                );
                let own = Bounds::cells(x, y, 0.5, f32::from(area.divider.h) - y);
                grid.panel(own, 0, Some(look.theme.sidebar.bg), None);
                let across = f32::from(area.tabs.right()) - x;
                grid.hairline(Bounds::cells(x, y, across, 0.0), look.theme.border);
            }
        }
        if let Some(tab) = tab.filter(|_| head.exited && head.stopped.is_none()) {
            let kept = self.corner_room(replica, area.tabs.right(), look.measure);
            let another = self.side.row(replica, (area, kept), look.measure).another();
            crate::pane_lines::ended(grid, area.screen(), (&tab.name, another), theme);
        }
    }
}

impl Side {
    pub(super) fn crowded(&self, width: u16) -> bool {
        self.open && self.holds() && width < side_pane::CROWDED_WIDTH
    }

    /// Whether it has anything to show: a program, a view, or a chosen layout's empty groups.
    pub(super) fn holds(&self) -> bool {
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
            // In the order the frame's views come in.
            self.panels.sort_by_key(|panel| match panel {
                Panel::Comments => 0,
                Panel::Agents => 1,
                Panel::Preview(_) => 2,
                Panel::Ports => 3,
            });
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

    /// The place of the tab in front among them all, its views' before its programs'.
    fn front(&self, programs: &[ProgramTab]) -> usize {
        let program = (programs.iter()).position(|p| Some(p.id) == self.active);
        match program {
            Some(at) => self.panels.len() + at,
            None => (self.panels.iter())
                .position(|p| Some(*p) == self.panel)
                .unwrap_or_default(),
        }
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
        let row = self.row(replica, (area, kept), look.measure);
        row.draw_tabs(grid, (hover, self.maximized), look.theme);
        // Where each press lands, in runs of columns that mean the same.
        let starts = replica.minor >= cellix_wire::state::STARTERS_SINCE;
        let mut run: Option<(u16, Hit)> = None;
        for x in row.area.x..=row.area.right() {
            let hit = (row.hit(x).filter(|_| x < row.area.right())).and_then(|hit| match hit {
                RowHit::Tab(at) => Some(self.tab_hit(replica, at, false)),
                RowHit::Close(at) => Some(self.tab_hit(replica, at, true)),
                RowHit::New => starts.then_some(Hit::StartProgram),
                RowHit::Maximize => Some(Hit::MaximizeSide),
                RowHit::Hide => Some(Hit::SideToggle),
                RowHit::Pick => Some(Hit::PickTab),
            });
            if run.as_ref().map(|r| &r.1) == hit.as_ref() {
                continue;
            }
            let ended = std::mem::replace(&mut run, hit.map(|hit| (x, hit)));
            if let Some((from, hit)) = ended {
                hits.push((Rect::new(from, row.area.y, x - from, 1), hit));
            }
        }
    }

    /// Its row of tabs, its views' before its programs', as the frame's: `kept` columns of its
    /// end are the icons' at the window's top right.
    pub(super) fn row<'a>(
        &self,
        replica: &Replica,
        (area, kept): (SideArea, u16),
        measure: &'a dyn Measure,
    ) -> Row<'a> {
        let pictures = !measure.in_cells();
        let threads = (replica.comments.as_ref()).map_or(0, |c| {
            c.threads.iter().filter(|t| !t.thread.resolved).count()
        });
        let views = self.panels.iter().map(|panel| {
            let (name, icon, _, _) = panel.tab();
            let counted = *panel == Panel::Comments && threads > 0;
            let text = if counted {
                format!("{name} {threads}")
            } else {
                name.to_string()
            };
            let columns = match panel {
                Panel::Comments => {
                    14 + if counted {
                        2 + u16::from(threads > 9)
                    } else {
                        0
                    }
                }
                Panel::Preview(_) => 13,
                Panel::Agents => 12,
                Panel::Ports => 11,
            };
            Face {
                text,
                whole: name.to_string(),
                icon: pictures.then_some(icon),
                mark: icon,
                context: None,
                state: None,
                serial: None,
                exited: false,
                lead: None,
                tabbed: true,
                columns: Some(columns),
            }
        });
        let programs = replica.shell.programs.iter().map(|p| {
            let icon = match &p.agent {
                Some(agent) => crate::icons::program_icon(agent, false, false),
                None => crate::icons::program_icon(&p.name, p.shell || p.task, p.browser),
            };
            let marked = pictures || (!p.browser && (!p.shell || p.running));
            Face {
                text: p.label.clone(),
                whole: p.whole.clone(),
                icon: marked.then_some(icon),
                mark: icon,
                context: p.context.map(|percent| format!("{percent}%")),
                state: p.mark.and_then(TabMark::of),
                serial: Some(p.serial),
                exited: p.exited,
                lead: None,
                // A helper with no tab of its own has one while it's in front.
                tabbed: !p.helper || Some(p.id) == self.active,
                columns: None,
            }
        });
        // A column short of the window's edge, which the button that hides the pane keeps.
        let tabs = area.tabs;
        // Maximized, the row reaches the rail: its first tab still stands a column in from the
        // edge of the sheet.
        let whole = area.divider.w == 0 && tabs.w >= side_pane::MIN_MAIN + side_pane::MIN_WIDTH;
        let lead = u16::from(whole);
        let row = Rect::new(tabs.x + lead, tabs.y, tabs.w.saturating_sub(1 + lead), 1);
        let (end, air) = match kept {
            0 => (row.right().saturating_sub(3), 0),
            kept => (tabs.right().saturating_sub(kept), 1),
        };
        let faces: Vec<Face> = views.chain(programs).collect();
        let front = Some(self.front(&replica.shell.programs)).filter(|at| *at < faces.len());
        Row {
            faces,
            front,
            area: row,
            end,
            air,
            under: false,
            hides: true,
            starts: replica.minor >= cellix_wire::state::STARTERS_SINCE,
            measure,
        }
    }

    fn tab_hit(&self, replica: &Replica, at: usize, closes: bool) -> Hit {
        if let Some(panel) = self.panels.get(at) {
            let (_, _, pick, close) = panel.tab();
            return if closes { close } else { pick };
        }
        let id = replica.shell.programs[at - self.panels.len()].id;
        if closes && replica.minor >= cellix_wire::state::WRAP_SINCE {
            Hit::CloseProgram(id)
        } else {
            Hit::Program(id)
        }
    }

    /// Every tab in its row and what it's called, a program's or a view's, for the list the
    /// chevron opens.
    pub(super) fn every_tab(&self, replica: &Replica) -> Vec<(String, Result<ObjectId, Panel>)> {
        let views = (self.panels.iter()).map(|panel| (panel.tab().0.to_string(), Err(*panel)));
        let programs = (replica.shell.programs.iter())
            .filter(|p| !p.helper || Some(p.id) == self.active)
            .map(|p| (p.label.clone(), Ok(p.id)));
        views.chain(programs).collect()
    }

    /// Draw after the conversation. A tip covering even the heading
    /// keeps the permission from counting as seen on either tier.
    pub(super) fn zoom_tip(&self, grid: &mut Grid, look: Look, tabs: Rect, button: Rect) {
        let words = if self.maximized {
            "Restore or double-click the tab"
        } else {
            "Maximize or double-click the tab"
        };
        let middle = f32::from(button.x) + f32::from(button.w) / 2.0;
        let within = (tabs.x, tabs.right());
        crate::tip::draw(grid, look, words, (middle, tabs.bottom()), within);
    }
}
