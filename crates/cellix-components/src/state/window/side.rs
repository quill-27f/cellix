//! The side pane of a state window (1.30's programs): its place at the window's right, the
//! window's own choice of whether it shows, how wide, and which program is in front, its strip
//! of program tabs, and the line between it and the editor that's dragged to size it. The
//! editor's splits divide only what's left of it (claude-surfaces' layout).

use cellix_render::{Bounds, Grid, Measure, Rect, Style};
use cellix_wire::state::{ObjectId, ProgramTab};

use super::Hit;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Panel {
    Agents,
    Ports,
    Problems,
    Comments,
    Preview(ObjectId),
}

impl Panel {
    pub(super) fn tab(self) -> (&'static str, cellix_render::Icon, Hit, Hit) {
        use cellix_render::Icon;
        match self {
            Self::Agents => ("Agents", Icon::Agents, Hit::Agents, Hit::AgentsClose),
            Self::Ports => ("Ports", Icon::Ports, Hit::Ports, Hit::PortsClose),
            Self::Problems => ("Problems", Icon::CircleX, Hit::Problems, Hit::ProblemsClose),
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

/// Where the side pane stands: the line at its left, its strip of tabs, and its body. Under the
/// file it shares the file's sheet, with no column of its own for a line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SideArea {
    pub divider: Rect,
    pub tabs: Rect,
    pub body: Rect,
    pub under: bool,
    /// At the window's left, the frame and the file after it: the line to drag is at its right.
    pub left: bool,
}

/// What the window's icons take of the pane's row.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Room {
    /// Columns at its end, for those at the window's top right.
    pub end: u16,
    /// Columns at its start, where they lead it in a narrow window: Comments and Agents have
    /// no tab then, as the icon of the one showing is named.
    pub lead: Option<u16>,
}

/// How the pane stands in a window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stand {
    /// Over the whole of the editor's room.
    Whole,
    /// Beside the file, this many columns wide.
    Beside(u16),
    /// Under the file, this many rows tall.
    Under(u16),
}

impl SideArea {
    /// The column its edge beside the file stands at the start of.
    pub(super) fn edge(self) -> u16 {
        if self.left {
            self.tabs.right()
        } else {
            self.divider.x
        }
    }

    /// Cards measure from the pane edge and supply their own air.
    pub(super) fn panel(self) -> Rect {
        let x = self.divider.x;
        Rect::new(x, self.body.y, self.tabs.right() - x, self.body.h)
    }

    /// Whether `at` is in the air at either side of the body, level with its rows.
    pub(super) fn beside_body(self, (x, y): (u16, u16)) -> bool {
        (self.tabs.x..self.tabs.right()).contains(&x)
            && (self.body.y..self.body.bottom()).contains(&y)
    }

    /// The frame's dock_screen. Only the PTY leaves out the last
    /// column on pixels. Lists and pictures supply their own inset.
    pub(super) fn screen(self) -> Rect {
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
    /// Settings puts it at the window's left, where it stands beside the file.
    pub(super) on_left: bool,
    /// Shown: opened when the shell first lists a program, then as the person chooses.
    pub open: bool,
    /// The shell has listed a program, which opened it once.
    pub(super) listed: bool,
    /// A file was named as the window opened, and has the keyboard.
    pub(crate) file_named: bool,
    /// Columns the person dragged it to.
    pub width: Option<u16>,
    /// The person put it under the file, where there's room for it beside.
    pub(super) under: bool,
    /// Rows the person dragged it to where it stands under the file.
    pub height: Option<u16>,
    /// The programs that are conversations, which need more rows there.
    talks: Vec<ObjectId>,
    /// The rows a card keeps under its heading, by the window's own rows.
    gap: u16,
    /// It has the keyboard, not the editor's pane.
    pub focused: bool,
    /// Full window until restored. Leave the dragged width alone.
    pub maximized: bool,
    /// It was put away while it had the window, and takes it again as it's brought back.
    owed: bool,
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
    /// The panel whose tab is held, to drag the pane to another side of the file.
    pub(super) panel_held: Option<(Panel, crate::tab_drag::Held)>,
    /// What's asked of the server about its layouts (`side_groups`).
    pub(super) layouts: super::side_groups::Asked,
}

/// How thick the pane's edge is drawn while it's dragged, in rows.
const DRAG_LINE: f32 = 0.12;

impl super::Window {
    /// Set the tier before the first watch. Waiting for the first draw
    /// would send a cell terminal's PTY size to a pixel window.
    pub fn display_cell(&mut self, cell: Option<(u32, u32)>, rows_tall: f32) -> bool {
        let changed = self.preview_cell(cell);
        let sheet = self
            .picture_cell()
            .map(|(col, row)| (col, crate::measures::rule_pixels(row, rows_tall)));
        self.side.gap = u16::from(!crate::measures::roomy_rows(rows_tall));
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
            let beside = area.divider.w > 0;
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
            let kept = self.side_room(replica, area, look.measure);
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
        self.come_out();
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
                Panel::Problems => 3,
                Panel::Ports => 4,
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

    /// Takes the shell's programs: the pane opens where the window finds some running as it
    /// comes, and not for one started later by an agent or elsewhere. The program in front
    /// stays, or the first takes its place when it's gone.
    pub fn take_programs(&mut self, programs: &[ProgramTab], empty_start: bool) {
        self.talks = (programs.iter().filter(|p| p.acp).map(|p| p.id)).collect();
        // One brought back stands where the stopped one did, in its half of a split pane.
        for tab in programs {
            if let Some(was) = tab.was
                && !programs.iter().any(|p| p.id == was)
            {
                self.replaced(was, tab.id);
            }
        }
        let arrived = !std::mem::replace(&mut self.listed, true);
        if self.panel.is_some() && self.active.is_none() {
            return;
        }
        if programs.is_empty() {
            // A layout keeps its groups, and the window where it has that, with nothing in them.
            if self.splits.cuts.is_empty() {
                self.maximized = false;
            }
            if self.active.is_some() && self.panels.is_empty() {
                self.focused = false;
            }
            self.active = None;
            return;
        }
        if arrived {
            // A conversation can be the only thing open on arrival. Let it
            // take typing then, never when another window opens one later.
            if empty_start && matches!(programs,[tab] if tab.acp && !tab.exited) {
                self.focused = true;
            }
            self.open = true;
        }
        if self
            .active
            .is_none_or(|id| !programs.iter().any(|p| p.id == id))
        {
            self.active = programs.first().map(|p| p.id);
        }
    }

    /// As the window comes: with an agent in front of the open pane the keyboard starts there,
    /// as on frames, so what's typed first never goes into the file. A file named at the
    /// command line keeps it.
    pub(super) fn place_keys(&mut self, programs: &[ProgramTab]) {
        if self.open && self.agent_in_front(programs) && !self.file_named {
            self.focused = true;
        }
    }

    /// Whether the program in front is an agent, or a shell with one in it.
    pub(super) fn agent_in_front(&self, programs: &[ProgramTab]) -> bool {
        let front = (programs.iter()).find(|p| Some(p.id) == self.active);
        front.is_some_and(|p| {
            let own = !p.shell && !p.browser && !p.task;
            !p.exited && (own || p.agent.is_some())
        })
    }

    /// Whether it's open, and the program or page in front.
    pub(super) fn in_front(&self) -> (bool, Option<ObjectId>, Option<Panel>) {
        let panel = self.panel.filter(|_| self.active.is_none());
        (self.open, self.active, panel)
    }

    /// Brings it with the keyboard, for a program on its way.
    pub fn bring(&mut self) {
        self.listed = true;
        self.come_out();
        self.focused = true;
    }

    /// Opens it as it was when it was put away, with the window where it had that, as on frames.
    pub(super) fn come_out(&mut self) {
        if !std::mem::replace(&mut self.open, true) {
            self.maximized |= std::mem::take(&mut self.owed);
        }
    }

    /// Puts it away, as the person chooses: a program listed later doesn't bring it back.
    pub fn put_away(&mut self) {
        self.listed = true;
        if self.open {
            self.owed = self.maximized;
        }
        self.open = false;
        self.maximized = false;
        self.focused = false;
    }

    /// Where it stands in a window `size` with `left` columns of tree, or none while it's put
    /// away or has nothing to show. A window too small for it beside the editor or under it
    /// shows it over the whole of the editor's room while it has the keyboard, and not
    /// otherwise. `whole` is for one that's maximized.
    pub fn area(&self, size: (u16, u16), left: u16, whole: bool) -> Option<SideArea> {
        if !self.open || !self.holds() || !self.focused && self.covers(size, left, whole) {
            return None;
        }
        Some(self.open_area(size, left, whole))
    }

    /// The columns it and the file have no use of, with `left` of them the frame's: a pane at
    /// the left with nothing of the frame after it keeps one between the two sheets.
    fn taken(&self, left: u16) -> u16 {
        left + u16::from(self.on_left && left == 0)
    }

    fn stand(&self, (w, h): (u16, u16), left: u16, whole: bool) -> Stand {
        if whole {
            return Stand::Whole;
        }
        let under = self.under && h > side_pane::STACK_HEIGHT;
        match side_pane::width(w.saturating_sub(self.taken(left)), self.width) {
            Some(width) if !under => Stand::Beside(width),
            _ if h > side_pane::STACK_HEIGHT => {
                // The one behind a view counts too: the pane doesn't jump as they change places.
                let program = self.active.or(self.previous);
                let talks = program.is_some_and(|id| self.talks.contains(&id));
                let talks = talks.then_some(self.gap);
                Stand::Under(side_pane::stacked_rows(h - 1, self.height, talks))
            }
            _ => Stand::Whole,
        }
    }

    /// Where it would stand put on the other side: under the file, or back beside it. None
    /// where there's no room for that.
    pub(super) fn moved(&self, (w, h): (u16, u16), left: u16) -> Option<Rect> {
        let other = Self {
            under: !self.under,
            on_left: self.on_left,
            width: self.width,
            height: self.height,
            talks: self.talks.clone(),
            gap: self.gap,
            active: self.active,
            previous: self.previous,
            ..Default::default()
        };
        match other.stand((w, h), left, false) {
            Stand::Under(rows) if other.under => {
                Some(Rect::new(left, h - 1 - rows, w.saturating_sub(left), rows))
            }
            Stand::Beside(width) => {
                let x = if self.on_left { 0 } else { w - width };
                Some(Rect::new(x, 1, width, h.saturating_sub(2)))
            }
            _ => None,
        }
    }

    /// Whether it takes the editor's whole room, so it's in view only with the keyboard.
    pub(super) fn covers(&self, size: (u16, u16), left: u16, whole: bool) -> bool {
        self.stand(size, left, whole) == Stand::Whole
    }

    /// The pane as it will be when a new program opens.
    pub(super) fn open_area(&self, size: (u16, u16), left: u16, whole: bool) -> SideArea {
        let (w, h) = size;
        let rows = h.saturating_sub(1);
        let stand = self.stand(size, left, whole);
        let (x, y, line, under) = match stand {
            Stand::Whole => (left.min(w), 0, 0, false),
            Stand::Beside(_) if self.on_left => (0, 0, 1, false),
            Stand::Beside(width) => (w - width, 0, 1, false),
            Stand::Under(tall) => (left.min(w), rows - tall, 0, true),
        };
        let (width, rows) = match stand {
            Stand::Beside(width) => (width, rows),
            _ => (w - x, rows - y),
        };
        // Under the file its sheet starts with its first column.
        let air = match self.sheet.filter(|_| !under) {
            Some((col, line)) => side_pane::sheet_air(width, col, line),
            None => 1,
        }
        .min(width);
        let right = u16::from(self.sheet.is_some());
        SideArea {
            divider: Rect::new(x, y, line, rows),
            tabs: Rect::new(x + line, y, width - line, 1),
            body: Rect::new(
                x + air,
                y + 1,
                width.saturating_sub(air + right),
                rows.saturating_sub(1),
            ),
            under,
            left: self.on_left && matches!(stand, Stand::Beside(_)),
        }
    }

    /// The width a drag of its line to `at` gives it in a window `size` with `left` columns of
    /// tree, or the height under the file: each side keeps its least.
    pub fn drag(&mut self, at: (u16, u16), size: (u16, u16), left: u16) {
        if matches!(self.stand(size, left, false), Stand::Under(_)) {
            self.height = Some(size.1.saturating_sub(at.1 + 1));
            return;
        }
        let room = size.0.saturating_sub(self.taken(left));
        let asked = if self.on_left {
            at.0
        } else {
            size.0.saturating_sub(at.0)
        };
        if let Some(width) = side_pane::width(room, Some(asked)) {
            self.width = Some(width);
        }
    }

    /// The line over a pane that stands under the file, on the sheet they share, and the one
    /// under its tabs, which a program's own ground covered.
    pub(super) fn draw_stacked_lines(&self, look: Look, area: SideArea, grid: &mut Grid) {
        let tabs = area.tabs;
        let (x, y, w) = (f32::from(tabs.x), f32::from(tabs.y), f32::from(tabs.w));
        grid.hairline(Bounds::cells(x, y, w, 0.0), look.theme.border);
        if !look.measure.in_cells() && self.group_rects(area).is_empty() {
            grid.hairline(Bounds::cells(x, y + 1.0, w, 0.0), look.theme.border);
        }
    }

    /// Its edge while it's dragged, in the accent, as on frames.
    pub(super) fn draw_drag(&self, look: Look, area: SideArea, grid: &mut Grid) {
        if !self.dragging {
            return;
        }
        let accent = look.theme.accent;
        let whole = Self::whole(area);
        let (x, y) = (f32::from(whole.x), f32::from(whole.y));
        if !look.measure.in_cells() {
            let line = if area.under {
                let top = y - DRAG_LINE / 2.0;
                Bounds::cells(x, top, f32::from(whole.w), DRAG_LINE)
            } else {
                let x = f32::from(area.edge());
                Bounds::cells(x - DRAG_LINE / 4.0, y, DRAG_LINE / 2.0, f32::from(whole.h))
            };
            grid.panel(line, 0, Some(accent), None);
            return;
        }
        let (cells, mark) = if area.under {
            (Rect::new(whole.x, whole.y, whole.w, 1), "─")
        } else {
            // At the left in its last column, as at the right it's in its first.
            let x = area.edge() - u16::from(area.left);
            (Rect::new(x, whole.y, 1, whole.h), "│")
        };
        for y in cells.y..cells.bottom().min(grid.height()) {
            for x in cells.x..cells.right().min(grid.width()) {
                let style = Style {
                    fg: accent,
                    painted: false,
                    ..grid.cell(x, y).style
                };
                grid.put_str(x, y, mark, style, x + 1);
            }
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
            } else if !area.left {
                grid.hairline(Bounds::cells(middle, 0.0, 0.0, rows), theme.border);
            }
            if area.left {
                // Under the tab row, its last column or the first after it, over what's there.
                let top = area.tabs.bottom();
                let rows = area.divider.bottom().saturating_sub(top);
                let line = Rect::new(area.edge() - 1, top, 2, rows);
                hits.insert(0, (line, Hit::SideLine));
            } else {
                hits.push((area.divider, Hit::SideLine));
            }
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
    pub(super) fn draw_chrome(
        &mut self,
        look: Look,
        replica: &Replica,
        (area, kept): (SideArea, Room),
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
        (area, kept): (SideArea, Room),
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
                Panel::Problems => 14,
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
                tabbed: kept.lead.is_none() || !matches!(panel, Panel::Comments | Panel::Agents),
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
        // edge of the sheet. Under the file it's flush, after the icons where they lead it.
        let lead = match kept.lead {
            Some(lead) => lead.min(tabs.w),
            None => u16::from(area.divider.w == 0 && !area.under),
        };
        let row = Rect::new(tabs.x + lead, tabs.y, tabs.w.saturating_sub(1 + lead), 1);
        let (end, air) = match kept.end {
            // At the left the button that hides it is in the window's corner.
            0 if area.left => (row.right().saturating_sub(1), 0),
            0 => (row.right().saturating_sub(3), 0),
            end => (tabs.right().saturating_sub(end), 1),
        };
        let faces: Vec<Face> = views.chain(programs).collect();
        let front = Some(self.front(&replica.shell.programs)).filter(|at| *at < faces.len());
        Row {
            faces,
            front,
            area: row,
            end,
            air,
            under: area.under,
            hides: !area.left,
            left: self.on_left,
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
    pub(super) fn every_tab(
        &self,
        replica: &Replica,
        icons_lead: bool,
    ) -> Vec<(String, Result<ObjectId, Panel>)> {
        let named = |panel: &Panel| icons_lead && matches!(panel, Panel::Comments | Panel::Agents);
        let views = (self.panels.iter().filter(|p| !named(p)))
            .map(|panel| (panel.tab().0.to_string(), Err(*panel)));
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
