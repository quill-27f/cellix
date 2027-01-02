//! The side pane cut into groups, so several programs show at once. A window's groups are its
//! own, laid out and drawn as frames' (`splits`, `groups`); each program in front of one is
//! watched and sized to its own area.
use std::collections::VecDeque;

use cellix_input::Command;
use cellix_render::{Grid, Measure, Rect};
use cellix_wire::layouts::{self, Press, Save};
use cellix_wire::state::{Action, ObjectId, Outcome, ProgramTab, Reply, SHELL};
use cellix_wire::{MouseKind, Pointer};

use super::side::{Panel, Side, SideArea};
use super::{Hit, LinkPick, Out, Window};
use crate::agents_page::{self, Header};
use crate::groups::{self, Group, GroupTab};
use crate::look::Look;
use crate::menu::{Item, Menu};
use crate::program_tabs::TabMark;
use crate::splits::{self, BUILTINS, Cut, Listed, Splits};
use crate::state::replica::Replica;
use crate::tab_drag;

/// What a window has asked the server about the person's layouts, and what it last had of them.
#[derive(Clone, Debug, Default)]
pub(super) struct Asked {
    /// The menu opens as the window is next drawn.
    menu: bool,
    /// Settings, once it comes, shows the layouts alone.
    pub(super) manage: bool,
    /// The layout being saved, which becomes the one in use.
    saving: Option<(u64, String)>,
    /// The groups the sessions being started go in, in the order they start.
    starting: Option<(u64, VecDeque<usize>)>,
    names: Vec<String>,
    /// Whether the layout the workspace opened in was taken.
    opened: bool,
    /// How the workspace last heard the pane stands.
    stood: layouts::Standing,
}

impl Asked {
    /// What was started by act `through` has come: anything after it is another's.
    pub(super) fn answered(&mut self, through: u64) {
        self.starting.take_if(|(serial, _)| *serial <= through);
    }

    fn next_group(&mut self) -> Option<usize> {
        self.starting.as_mut()?.1.pop_front()
    }
}

fn key(id: ObjectId) -> String {
    id.to_string()
}

fn keys(programs: &[ProgramTab]) -> Vec<String> {
    programs.iter().map(|p| key(p.id)).collect()
}

/// Whether `area` is the Agents layout's: its panes stand under the header, and the side
/// pane's start at the window's top.
fn agents(area: SideArea) -> bool {
    area.divider.y > 0 && !area.under
}

impl Side {
    /// Whether the programs are in front, not a view: groups hold programs alone.
    pub(super) fn on_programs(&self) -> bool {
        self.in_front().2.is_none()
    }

    /// The whole of the pane, the line beside the file included.
    pub(super) fn whole(area: SideArea) -> Rect {
        let right = area.tabs.right();
        let left = area.divider.x;
        Rect::new(left, area.divider.y, right - left, area.divider.h)
    }

    pub(super) fn focus_group(&self) -> usize {
        self.active.map_or(0, |id| self.splits.group(&key(id)))
    }

    /// The groups in view, by number: none where the pane is one strip of tabs.
    pub(super) fn group_rects(&self, area: SideArea) -> Vec<(usize, Rect)> {
        let whole = Self::whole(area);
        if self.splits.cuts.is_empty() || !self.on_programs() || whole.w < 12 || whole.h < 4 {
            return Vec::new();
        }
        // Given the window back, the Agents layout is one strip until it's chosen again.
        if self.splits.agents_view && !agents(area) {
            return Vec::new();
        }
        if self.splits.zoom {
            return vec![(self.focus_group(), whole)];
        }
        let (cells, _) = self.splits.rectangles(whole, self.stacked(area));
        if cells.len() != self.splits.cuts.len() + 1 {
            return Vec::new();
        }
        cells.into_iter().enumerate().collect()
    }

    fn stacked(&self, area: SideArea) -> bool {
        agents(area) && agents_page::stacked(&self.splits, Self::whole(area))
    }

    /// Deals the programs out to the groups of a layout just chosen. A helper goes behind the
    /// last of the others, and never takes a pane that would be empty.
    fn deal(splits: &mut Splits, programs: &[ProgramTab]) {
        let (helpers, own): (Vec<_>, Vec<_>) = programs.iter().partition(|p| p.helper);
        splits.deal(&own.iter().map(|p| key(p.id)).collect::<Vec<_>>());
        let last = own.last().map_or(0, |p| splits.group(&key(p.id)));
        (splits.tabs).extend(helpers.iter().map(|p| (key(p.id), last)));
    }

    /// Where group `r`'s program is: under its strip, clear of the line at its left.
    fn program_rect(&self, area: SideArea, r: Rect) -> Rect {
        if agents(area) {
            let air = agents_page::air(self.sheet.map(|(col, _)| col));
            if let Some(inner) = agents_page::program(r, air) {
                return inner;
            }
        }
        let beside = !area.under && r.x == area.divider.x && r.w > 1;
        let left = match self.sheet.filter(|_| beside) {
            Some((col, line)) => crate::side_pane::sheet_air(r.w, col, line),
            None => 1,
        };
        // As far from the window's corner at the right as one program alone stands.
        let corner = self.sheet.is_some() && r.right() == area.tabs.right();
        Rect::new(
            r.x + left,
            r.y + 1,
            r.w.saturating_sub(left + u16::from(corner)).max(1),
            r.h.saturating_sub(1),
        )
    }

    /// The pane's area, its body the program's in front where it's cut into groups.
    pub(super) fn grouped(&self, area: SideArea) -> SideArea {
        let front = self.focus_group();
        let group = (self.group_rects(area).into_iter()).find(|(g, _)| *g == front);
        match group {
            Some((_, r)) => SideArea {
                body: self.program_rect(area, r),
                ..area
            },
            None => area,
        }
    }

    /// The tab in front of group `g`: the program with the keyboard, or its last there.
    fn shown(&self, g: usize, programs: &[ProgramTab]) -> Option<ObjectId> {
        let mut members = (programs.iter().map(|p| p.id))
            .filter(|id| self.splits.group(&key(*id)) == g)
            .peekable();
        let first = members.peek().copied();
        let front = self.splits.front.get(&g);
        let mut last = None;
        for id in members {
            if self.active == Some(id) {
                return Some(id);
            }
            if front == Some(&key(id)) {
                last = Some(id);
            }
        }
        last.or(first)
    }

    /// The programs in view and where each is.
    pub(super) fn in_view(&self, area: SideArea, programs: &[ProgramTab]) -> Vec<(ObjectId, Rect)> {
        let groups = self.group_rects(area);
        if groups.is_empty() {
            return self.active.map(|id| (id, area.body)).into_iter().collect();
        }
        (groups.into_iter())
            .filter_map(|(g, r)| Some((self.shown(g, programs)?, self.program_rect(area, r))))
            .collect()
    }

    /// The room program `id` has where it's in front of its group.
    pub(super) fn body_of(&self, id: ObjectId, area: SideArea) -> Option<Rect> {
        let groups = self.group_rects(area);
        if groups.is_empty() {
            return Some(area.body);
        }
        let g = self.splits.group(&key(id));
        let (_, r) = groups.into_iter().find(|(at, _)| *at == g)?;
        Some(self.program_rect(area, r))
    }

    /// Keeps the groups to the programs there are: one that ended leaves its own, one that
    /// started goes where it was asked for, or beside the program with the keyboard.
    pub(super) fn regroup(&mut self, programs: &[ProgramTab]) {
        if self.splits.cuts.is_empty() {
            return;
        }
        let keys = keys(programs);
        let gone: Vec<String> = (self.splits.tabs.keys())
            .filter(|k| !keys.contains(k))
            .cloned()
            .collect();
        for tab in gone {
            self.splits.remove(&tab);
        }
        for tab in &keys {
            if !self.splits.tabs.contains_key(tab) {
                let asked = self
                    .layouts
                    .next_group()
                    .or_else(|| self.splits.target.take());
                let g = asked.unwrap_or_else(|| self.focus_group());
                self.splits.tabs.insert(tab.clone(), g);
                self.splits.front.insert(g, tab.clone());
            }
        }
        self.remember(programs);
    }

    /// `new` stands where `old` did, as the browser started again does.
    pub(super) fn replaced(&mut self, old: ObjectId, new: ObjectId) {
        if old == new {
            return;
        }
        self.splits.replace(&key(old), key(new));
        if self.active == Some(old) {
            self.active = Some(new);
        }
    }

    /// The program with the keyboard stays in front of its group when another takes over.
    pub(super) fn remember(&mut self, programs: &[ProgramTab]) {
        if !self.splits.cuts.is_empty() {
            let active = self.active.map(key);
            self.splits = self.splits.now(&keys(programs), active.as_deref());
        }
    }

    fn group(
        &self,
        r: Rect,
        end: u16,
        g: usize,
        programs: &[ProgramTab],
    ) -> (Group, Vec<ObjectId>) {
        let members: Vec<&ProgramTab> = (programs.iter())
            .filter(|p| self.splits.group(&key(p.id)) == g)
            .collect();
        let shown = self.shown(g, programs);
        let tabs = (members.iter())
            .map(|p| GroupTab {
                label: p.label.clone(),
                icon: match &p.agent {
                    Some(agent) => crate::icons::program_icon(agent, false, false),
                    None => crate::icons::program_icon(&p.name, p.shell || p.task, p.browser),
                },
                exited: p.exited,
                mark: p.mark.and_then(TabMark::of),
                context: p.context.map(|percent| format!("{percent}%")),
                lead: None,
            })
            .collect();
        let group = Group {
            area: r,
            end,
            tabs,
            shown: members.iter().position(|p| Some(p.id) == shown),
            focused: self.focused && g == self.focus_group(),
        };
        (group, members.iter().map(|p| p.id).collect())
    }
}

impl Window {
    /// The groups' programs, strips and edges, over the pane's own ground. `kept` columns of the
    /// top row are the icons' at the window's right.
    pub(super) fn draw_groups(
        &mut self,
        look: Look,
        replica: &Replica,
        (area, kept): (SideArea, super::side::Room),
        hover: Option<(u16, u16)>,
        grid: &mut Grid,
    ) {
        let programs = &replica.shell.programs;
        let rects = self.side.group_rects(area);
        let whole = Side::whole(area);
        let all: Vec<Rect> = rects.iter().map(|(_, r)| *r).collect();
        grid.fill(whole, look.theme.activity);
        for &(g, r) in &rects {
            grid.fill(r, look.theme.sidebar);
            let end = if r.y == whole.y && r.right() == whole.right() {
                r.right().saturating_sub(kept.end)
            } else {
                r.right()
            };
            let (group, ids) = self.side.group(r, end, g, programs);
            let shown = group.shown.map(|at| ids[at]);
            if let Some(part) = (self.programs.iter()).find(|p| Some(p.id) == shown) {
                let body = self.side.program_rect(area, r);
                let from = grid.painted_so_far();
                self.draw_program(look, replica, (part, body), group.focused, grid);
                if (replica.program(part.id)).is_some_and(|p| p.head.conversation.is_none()) {
                    let ground = look.theme.sidebar.bg;
                    crate::measures::inset_program(grid, body, from, ground, look.measure);
                }
            }
            let place = groups::Place {
                pane: whole,
                all: &all,
                sheets: agents(area),
                zoomed: self.side.splits.zoom,
            };
            groups::draw(grid, look, &group, place, hover);

            let (plus, zoom) = group.buttons();
            self.hits.push((plus, Hit::StartIn(g)));
            self.hits.extend(zoom.map(|cell| (cell, Hit::ZoomSplit)));
            self.hits.extend(
                group
                    .more(look.measure)
                    .map(|cell| (cell, Hit::MoreTabs(g))),
            );
            for (at, cell) in group.places(look.measure) {
                let front = group.focused && Some(at) == group.shown;
                if let Some(close) = groups::close(cell).filter(|_| front) {
                    self.hits.push((close, Hit::CloseProgram(ids[at])));
                }
                self.hits.push((cell, Hit::Program(ids[at])));
            }
            if shown.is_none() {
                let under = Rect::new(r.x, r.y + 1, r.w, r.h.saturating_sub(1));
                self.hits.push((under, Hit::StartIn(g)));
            }
        }
    }

    /// Whether the Agents layout has the window: its panes and a header, right of the list the
    /// layer round the window draws.
    pub fn agents_layout(&self) -> bool {
        self.side.splits.agents_view
            && self.side.maximized
            && self.side.open
            && self.side.on_programs()
            && self.over().is_none()
            && self.foot.framed
            && self.size.1 >= agents_page::ROWS_LEAST
    }

    pub fn agents_rail(&self) -> u16 {
        agents_page::rail(self.size.0, agents_page::RAIL)
    }

    /// Whether the agent the list calls `session` has the keyboard's pane.
    pub fn agent_in_front(&self, replica: &Replica, session: &str) -> bool {
        (replica.shell.programs.iter())
            .find(|p| Some(p.id) == self.side.active)
            .is_some_and(|p| p.session.as_deref() == Some(session))
    }

    /// Where the Agents layout's panes stand.
    pub(super) fn agents_area(&self) -> SideArea {
        let whole = agents_page::panes(self.size, self.agents_rail());
        SideArea {
            divider: Rect::new(whole.x, whole.y, 0, whole.h),
            tabs: Rect::new(whole.x, whole.y, whole.w, 1),
            body: Rect::new(whole.x, whole.y + 1, whole.w, whole.h.saturating_sub(1)),
            under: false,
            left: false,
        }
    }

    fn with_agents_header<T>(&self, replica: &Replica, run: impl FnOnce(Header) -> T) -> T {
        let shell = &replica.shell;
        let live = shell.programs.iter().filter(|p| !p.exited);
        let (helpers, own): (Vec<_>, Vec<_>) = live.partition(|p| p.helper);
        let file = (shell.tabs.iter()).find(|t| Some(t.id) == self.active());
        run(Header {
            width: self.size.0,
            rail: self.agents_rail(),
            own_rail: false,
            reserved: agents_page::RAIL,
            root: &shell.root,
            sessions: own.len(),
            helpers: helpers.len(),
            file: file.map(|t| (t.label.as_str(), t.dirty)),
            changes: shell.changed_files.into(),
        })
    }

    pub(super) fn draw_agents_header(&mut self, look: Look, replica: &Replica, grid: &mut Grid) {
        let hover = self.hover;
        let buttons = self.with_agents_header(replica, |header| {
            header.draw(grid, look, hover);
            header.buttons(look.measure)
        });
        let hits = buttons.into_iter();
        (self.hits).extend(hits.map(|(cell, press)| (cell, Hit::AgentsHeader(press))));
    }

    /// The header's ways out: the layouts' menu, or the file, its tree or its changes, with the
    /// agents beside it.
    pub(super) fn press_agents_header(
        &mut self,
        replica: &mut Replica,
        press: agents_page::Press,
        measure: &dyn Measure,
    ) -> Vec<Out> {
        use agents_page::Press;
        if press == Press::Layouts {
            self.side.layouts.menu = true;
            return Vec::new();
        }
        let mut out = self.choose_layout(replica, 1);
        self.side.focused = false;
        self.lay_out();
        match press {
            Press::Changes if !self.source.shown => {
                let shown = self.command(replica, Command::ShowSourceControl, measure);
                out.extend(shown.unwrap_or_default());
            }
            Press::Files => self.show_files(),
            _ => {}
        }
        out
    }

    /// The groups a dragged tab can go to: the whole pane where it isn't cut yet.
    fn drop_groups(&self) -> Vec<(usize, Rect)> {
        let Some(area) = self.layout().side else {
            return Vec::new();
        };
        let groups = self.side.group_rects(area);
        if groups.is_empty() {
            return vec![(0, Side::whole(area))];
        }
        groups
    }

    fn held_landing(&self) -> Option<(usize, Option<bool>)> {
        let (id, held) = self.side.held.as_ref().filter(|(_, h)| h.moving)?;
        let splits = &self.side.splits;
        let own = splits.group(&key(*id));
        tab_drag::landing(&self.drop_groups(), held.at, own, splits.cuts.len())
    }

    /// Where the pane goes with a tab of it let go at `at`: under the file from its lower half,
    /// and from there back beside it at the window's edge. None where it would stay.
    fn pane_landing(&self, at: (u16, u16)) -> Option<Rect> {
        let layout = self.layout();
        let area = layout.side?;
        if self.side.maximized || self.agents_layout() {
            return None;
        }
        let (w, h) = self.size;
        let wanted = if area.under {
            let edge = (w / 12).max(6);
            let on_edge = if self.side.on_left {
                at.0 < edge
            } else {
                at.0 + edge >= w
            };
            self.side.under && on_edge && at.1 + 1 < h
        } else {
            let file = layout.tabs;
            at.0 >= file.x && at.0 < file.right() && at.1 >= (h - 1) / 2 && at.1 + 1 < h
        };
        if !wanted {
            return None;
        }
        self.side.moved(self.size, self.side_left())
    }

    /// What letting go of a tab of the pane would do, for the status bar.
    fn pane_drop_said(&self, at: (u16, u16)) -> String {
        if let Some((_, side)) = self.held_landing() {
            return crate::splits::drop_label(side).into();
        }
        let word = if self.side.on_left { "left" } else { "right" };
        match self.pane_landing(at) {
            Some(_) if self.side.under => format!("Drop to put the pane back on the {word}"),
            Some(_) => {
                format!("Drop to put the pane under the file · on the {word} edge to put it back")
            }
            None => format!(
                "Drop under the file, or on the {word} edge, to move the pane · Esc cancels"
            ),
        }
    }

    /// Holds the tab of a panel pressed in the pane, as a program's is, to drag the pane by it.
    /// The press is still the panel's own.
    pub(super) fn hold_panel(&mut self, hit: Option<Hit>, at: (u16, u16)) {
        let panel = match hit {
            Some(Hit::Comments) => Panel::Comments,
            Some(Hit::Agents) => Panel::Agents,
            Some(Hit::Ports) => Panel::Ports,
            Some(Hit::Problems) => Panel::Problems,
            Some(Hit::Preview(id)) => Panel::Preview(id),
            _ => return,
        };
        self.side.panel_held = Some((panel, tab_drag::Held::new(at)));
    }

    /// Follows a held panel's tab, and moves the pane when it's let go. False where none is
    /// being dragged.
    pub(super) fn drag_panel(&mut self, kind: MouseKind, x: f32, y: f32) -> bool {
        let at = (x.max(0.0) as u16, y.max(0.0) as u16);
        let Some((_, held)) = &mut self.side.panel_held else {
            return false;
        };
        if matches!(kind, MouseKind::Drag) || kind == MouseKind::Up && held.moving {
            held.follow(at, x.max(0.0));
        }
        let moving = held.moving;
        if kind == MouseKind::Drag {
            if moving {
                self.said = Some(self.pane_drop_said(at));
            }
            return true;
        }
        self.side.panel_held = None;
        if kind != MouseKind::Up || !moving {
            return false;
        }
        self.said = None;
        self.move_pane(at);
        true
    }

    fn move_pane(&mut self, at: (u16, u16)) {
        if self.pane_landing(at).is_some() {
            self.side.under = !self.side.under;
            self.lay_out();
        }
    }

    /// Follows a held tab, and lands it when it's let go. False where none is held.
    pub(super) fn drag_held(&mut self, replica: &Replica, kind: MouseKind, x: f32, y: f32) -> bool {
        let Some((id, held)) = &mut self.side.held else {
            return false;
        };
        let id = *id;
        match kind {
            MouseKind::Drag => {
                held.follow((x.max(0.0) as u16, y.max(0.0) as u16), x.max(0.0));
                let (moving, at) = (held.moving, held.at);
                if moving {
                    self.said = Some(self.pane_drop_said(at));
                }
            }
            MouseKind::Up => {
                let moving = held.moving;
                if moving {
                    held.follow((x.max(0.0) as u16, y.max(0.0) as u16), x.max(0.0));
                }
                let at = held.at;
                let landing = self.held_landing();
                self.side.held = None;
                if moving {
                    self.said = None;
                    if landing.is_none() {
                        self.move_pane(at);
                    }
                }
                let keys = keys(&replica.shell.programs);
                if let Some((g, side)) = landing
                    && keys.contains(&key(id))
                {
                    let mut splits = self.side.splits.now(&keys, Some(&key(id)));
                    if splits.place(&key(id), g, side, &keys) {
                        self.side.splits = splits;
                        self.side.active = Some(id);
                        self.side.focused = true;
                    }
                }
            }
            // The button came up unseen, outside the window.
            _ => {
                self.side.held = None;
                return false;
            }
        }
        true
    }

    /// Lets go of a held tab where it was. Whether one was being dragged.
    pub(super) fn let_go_of_tab(&mut self) -> bool {
        let panel = self.side.panel_held.take().map(|(_, held)| held);
        let program = self.side.held.take().map(|(_, held)| held);
        let moving = panel.or(program).is_some_and(|held| held.moving);
        if moving {
            self.said = None;
        }
        moving
    }

    /// Where a dragged tab would land, and the tab under the pointer.
    pub(super) fn draw_held_tab(&self, look: Look, replica: &Replica, grid: &mut Grid) {
        let panel = self.side.panel_held.as_ref().filter(|(_, h)| h.moving);
        let held = panel.map(|(_, held)| held);
        let held = held.or(self
            .side
            .held
            .as_ref()
            .map(|(_, held)| held)
            .filter(|h| h.moving));
        if let Some(held) = held
            && self.held_landing().is_none()
            && let Some(zone) = self.pane_landing(held.at)
        {
            tab_drag::draw_zone(grid, look, zone);
        }
        if let Some((panel, held)) = panel {
            let (name, icon, ..) = panel.tab();
            tab_drag::draw_held(grid, look, held, (icon, name), self.size);
            return;
        }
        let Some((id, held)) = self.side.held.as_ref().filter(|(_, h)| h.moving) else {
            return;
        };
        let Some(program) = replica.shell.programs.iter().find(|p| p.id == *id) else {
            return;
        };
        if let Some((g, side)) = self.held_landing()
            && let Some((_, r)) = self.drop_groups().into_iter().find(|(at, _)| *at == g)
        {
            tab_drag::draw_landing(grid, look, r, side);
        }
        let icon = crate::icons::program_icon(&program.name, program.shell, program.browser);
        tab_drag::draw_held(grid, look, held, (icon, &program.label), self.size);
    }

    /// A press on what starts, closes or lists programs in the pane's strips. None for any other.
    pub(super) fn press_strip(
        &mut self,
        replica: &Replica,
        hit: Hit,
        measure: &dyn Measure,
    ) -> Option<Vec<Out>> {
        let starts = replica.minor >= cellix_wire::state::STARTERS_SINCE;
        match hit {
            Hit::StartProgram if starts => {
                self.side.splits.target = None;
                Some(self.ask_starters(replica))
            }
            Hit::StartIn(g) if starts => {
                self.side.splits.target = Some(g);
                Some(self.ask_starters(replica))
            }
            Hit::CloseProgram(id) => Some(self.close_program(replica, id)),
            Hit::MoreTabs(g) => {
                self.list_tabs(replica, g, measure);
                Some(Vec::new())
            }
            _ => None,
        }
    }

    /// Closes a program's tab: at once where it's idle, and after the server's question where
    /// what it does would stop.
    pub(super) fn close_program(&mut self, replica: &Replica, id: ObjectId) -> Vec<Out> {
        if replica.minor < cellix_wire::state::WRAP_SINCE {
            return Vec::new();
        }
        self.act_on(replica, id, Action::Close)
    }

    pub(super) fn show_program(&mut self, replica: &Replica, id: ObjectId) {
        let programs = &replica.shell.programs;
        if programs.iter().any(|p| p.id == id) {
            self.side.remember(programs);
            self.side.bring();
            self.side.active = Some(id);
        } else {
            self.said = Some("That program has closed".into());
        }
    }

    /// Brings the pane's tab numbered `n` to the front: 1 to 8 as they stand, 9 the last. A
    /// number past the last does nothing.
    pub(super) fn show_side_tab(&mut self, replica: &Replica, n: u8) {
        let tabs = self.side.every_tab(replica, self.icons_lead());
        let tab = match n {
            9.. => tabs.last(),
            _ => (usize::from(n).checked_sub(1)).and_then(|at| tabs.get(at)),
        };
        match tab.map(|(_, tab)| *tab) {
            Some(Ok(id)) => self.show_program(replica, id),
            Some(Err(panel)) => self.side.show(panel, true),
            None => {}
        }
    }

    fn list_tabs(&mut self, replica: &Replica, g: usize, measure: &dyn Measure) {
        let button = self.hits.iter().find(|(_, hit)| *hit == Hit::MoreTabs(g));
        let Some((button, _)) = button else {
            return;
        };
        let items = (replica.shell.programs.iter())
            .filter(|p| self.side.splits.group(&key(p.id)) == g)
            .map(|p| Item::new(p.label.clone(), LinkPick::ShowProgram(p.id)))
            .collect();
        let screen = Rect::new(0, 0, self.size.0.saturating_sub(1), self.size.1);
        let at = (button.x, button.bottom());
        self.menu = Some(Menu::new(at, items, measure, screen));
    }

    /// The program under the pointer takes the keyboard, as a press on frames' groups does.
    pub(super) fn focus_group_at(&mut self, replica: &Replica, at: (u16, u16)) {
        let Some(area) = self.layout().side else {
            return;
        };
        let programs = &replica.shell.programs;
        let under = (self.side.group_rects(area).into_iter())
            .find(|(_, r)| r.contains(at.0, at.1) && at.1 > r.y)
            .and_then(|(g, _)| self.side.shown(g, programs));
        if under.is_some() && under != self.side.active {
            self.side.remember(programs);
            self.side.active = under;
            self.lay_out();
        }
    }

    /// The cut whose line is at `at`, and what it divides.
    fn cut_at(&self, at: (u16, u16)) -> Option<usize> {
        let area = self.layout().side?;
        let groups = self.side.group_rects(area);
        if groups.len() < 2 || groups.iter().any(|(_, r)| r.contains(at.0, at.1)) {
            return None;
        }
        let (_, lines) = self
            .side
            .splits
            .rectangles(Side::whole(area), self.side.stacked(area));
        lines.iter().rposition(|r| r.contains(at.0, at.1))
    }

    /// Takes the drag of the line between two groups. None where the pointer isn't on one.
    pub(super) fn cut_mouse(&mut self, kind: MouseKind, at: (u16, u16)) -> bool {
        let Some(i) = self.side.cut else {
            self.side.cut = self.cut_at(at).filter(|_| kind == MouseKind::Left);
            return self.side.cut.is_some();
        };
        match kind {
            MouseKind::Drag => {
                let Some(area) = self.layout().side else {
                    return true;
                };
                let (_, lines) = self
                    .side
                    .splits
                    .rectangles(Side::whole(area), self.side.stacked(area));
                let cut = self.side.splits.cuts.get_mut(i);
                if let (Some(r), Some(cut)) = (lines.get(i), cut) {
                    let (to, span) = if cut.right {
                        (at.0.saturating_sub(r.x), r.w)
                    } else {
                        (at.1.saturating_sub(r.y), r.h)
                    };
                    let percent = 100 * u32::from(to) / u32::from(span.max(1));
                    cut.percent = percent.clamp(5, 95) as u16;
                }
            }
            MouseKind::Up => self.side.cut = None,
            _ => {}
        }
        true
    }

    /// The arrow over a line between two groups, and while it's dragged.
    pub(super) fn cut_pointer(&self, at: Option<(u16, u16)>) -> Option<Pointer> {
        let i = self.side.cut.or_else(|| self.cut_at(at?))?;
        Some(if self.side.splits.cuts.get(i)?.right {
            Pointer::EwResize
        } else {
            Pointer::NsResize
        })
    }

    /// The groups' commands. None for any other.
    pub(super) fn group_command(
        &mut self,
        replica: &Replica,
        command: Command,
    ) -> Option<Vec<Out>> {
        match command {
            Command::SplitSideRight | Command::SplitSideDown => {
                self.split_side(replica, command == Command::SplitSideRight);
            }
            Command::ZoomSplit => {
                if !self.side.splits.cuts.is_empty() {
                    self.side.splits.zoom = !self.side.splits.zoom;
                }
            }
            Command::Layout(i) => {
                let out = self.choose_layout(replica, i);
                self.lay_out();
                return Some(out);
            }
            Command::NextLayout | Command::PreviousLayout => {
                let all: Vec<usize> = self.layouts(replica).map(|l| l.index).collect();
                let now = (all.iter().position(|i| *i == self.side.splits.layout)).unwrap_or(0);
                let step = if command == Command::NextLayout {
                    1
                } else {
                    all.len() - 1
                };
                let out = self.choose_layout(replica, all[(now + step) % all.len()]);
                self.lay_out();
                return Some(out);
            }
            Command::LayoutMenu => self.side.layouts.menu = true,
            Command::SaveLayout if replica.minor < layouts::SINCE => {
                self.said = Some("Update the server to save layouts".into());
            }
            Command::SaveLayout => {
                let form = crate::layout_form::Form {
                    start: true,
                    default: false,
                };
                self.prompt = Some((super::go_to_line::Prompt::Layout(form), Default::default()));
            }
            Command::ManageLayouts => {
                self.side.maximized = false;
                self.side.layouts.manage = true;
                let open = crate::commands::id_of(Command::OpenSettings)?;
                return Some(self.act_on(replica, SHELL, Action::Command(open.into())));
            }
            _ => return None,
        }
        self.lay_out();
        Some(Vec::new())
    }

    fn split_side(&mut self, replica: &Replica, right: bool) {
        let programs = &replica.shell.programs;
        let Some(id) = self.side.active.filter(|_| self.side.open) else {
            self.said = Some("Open a terminal or an agent to split its pane".into());
            return;
        };
        let g = self.side.focus_group();
        let keys = keys(programs);
        let mut splits = self.side.splits.now(&keys, Some(&key(id)));
        if splits.place(&key(id), g, Some(right), &keys) {
            self.side.splits = splits;
            self.side.focused = true;
        } else {
            self.said = Some("The pane has no room for another split".into());
        }
    }

    /// Puts a program in another group, or in one cut beside or under group `g`.
    pub(super) fn place_program(
        &mut self,
        replica: &Replica,
        id: ObjectId,
        g: usize,
        side: Option<bool>,
    ) {
        let keys = keys(&replica.shell.programs);
        if !keys.contains(&key(id)) {
            self.said = Some("That tab was closed".into());
            return;
        }
        self.show_program(replica, id);
        let mut splits = self.side.splits.now(&keys, Some(&key(id)));
        if splits.place(&key(id), g, side, &keys) {
            self.side.splits = splits;
            self.side.focused = true;
        } else {
            self.said = Some("The pane has no room for another split".into());
        }
    }

    /// The layouts this window can show, built in and the person's own. The agents' own page
    /// has its list drawn beside the window, which nothing does in Desktop yet.
    pub(super) fn layouts<'a>(&self, replica: &'a Replica) -> impl Iterator<Item = Listed> + 'a {
        let own = replica.shell.layouts.saved.iter().enumerate();
        let own = own.map(|(at, saved)| Listed {
            index: BUILTINS.len() + at,
            name: saved.name.clone(),
            cuts: cuts(&saved.cuts),
            agents: saved.agents,
            detail: splits::sessions(saved.starts.len()),
        });
        let framed = self.foot.framed;
        (splits::builtins().chain(own))
            .filter(move |l| (framed || !l.agents) && splits::sound(&l.cuts))
    }

    fn choose_layout(&mut self, replica: &Replica, i: usize) -> Vec<Out> {
        let Some(chosen) = self.layouts(replica).find(|l| l.index == i) else {
            self.said = Some("This window can't show that layout yet".into());
            return Vec::new();
        };
        let mut splits = Splits {
            layout: i,
            cuts: chosen.cuts,
            agents_view: chosen.agents,
            ..Default::default()
        };
        Side::deal(&mut splits, &replica.shell.programs);
        self.side.splits = splits;
        self.side.show_programs(&replica.shell.programs);
        self.sidebar_drawer = false;
        self.side.maximized = chosen.agents;
        self.editor_maximized = false;
        let saved = i.checked_sub(BUILTINS.len());
        let Some(saved) = saved.and_then(|at| replica.shell.layouts.saved.get(at)) else {
            return Vec::new();
        };
        self.side.width = saved.width;
        (self.side.under, self.side.height) = (saved.under, saved.height);
        // What it starts, in the groups left with nothing in them.
        let groups = &self.side.splits;
        let empty =
            |g: &usize| *g <= groups.cuts.len() && !groups.tabs.values().any(|taken| taken == g);
        let starting: VecDeque<usize> = (saved.starts.iter())
            .map(|g| usize::from(*g))
            .filter(empty)
            .collect();
        if starting.is_empty() {
            return Vec::new();
        }
        let mut into: Vec<u16> = starting.iter().map(|g| *g as u16).collect();
        into.sort_unstable();
        into.dedup();
        let press = Press::Start {
            name: saved.name.clone(),
            groups: into,
        };
        let out = self.act_on(replica, SHELL, Action::Layouts(press));
        self.side.layouts.starting = Some((self.serial, starting));
        out
    }

    /// Opens the layout button's menu where it was asked for, unless something floats.
    pub(super) fn layout_menu(&mut self, replica: &Replica, measure: &dyn Measure, clear: bool) {
        if !std::mem::take(&mut self.side.layouts.menu) || !clear || self.menu.is_some() {
            return;
        }
        let items = splits::menu(
            self.layouts(replica),
            self.side.splits.layout,
            LinkPick::Run,
        );
        let screen = Rect::new(0, 0, self.size.0, self.size.1);
        let mut menu = Menu::new((self.size.0.saturating_sub(42), 1), items, measure, screen);
        if menu.top() == 1 {
            menu.hang(measure, screen);
        }
        self.menu = Some(menu);
    }

    /// What the save form says the layout would start again.
    pub(super) fn layout_sessions(replica: &Replica) -> Vec<&str> {
        (replica.shell.programs.iter())
            .filter(|p| !p.browser && !p.task)
            .filter_map(|p| match (p.shell, &p.agent) {
                (true, _) => Some("Terminal"),
                (false, Some(_)) => Some(p.name.as_str()),
                (false, None) => None,
            })
            .collect()
    }

    pub(super) fn save_layout(
        &mut self,
        replica: &Replica,
        name: String,
        form: crate::layout_form::Form,
    ) -> Vec<Out> {
        let small = |n: usize| u16::try_from(n).unwrap_or(u16::MAX);
        let splits = &self.side.splits;
        let save = Save {
            name: name.clone(),
            start: form.start,
            default: form.default,
            cuts: (splits.cuts.iter())
                .map(|c| (small(c.parent), c.right, c.percent))
                .collect(),
            width: self.side.width,
            under: self.side.under,
            height: self.side.height,
            agents: splits.agents_view,
            groups: (replica.shell.programs.iter())
                .map(|p| (p.id, small(splits.group(&key(p.id)))))
                .collect(),
        };
        let out = self.act_on(replica, SHELL, Action::Layouts(Press::Save(Box::new(save))));
        self.side.layouts.saving = Some((self.serial, name));
        out
    }

    /// A refusal: nothing was saved, and nothing starts.
    pub(super) fn layout_reply(&mut self, reply: &Reply) {
        if !matches!(reply.outcome, Outcome::Done) {
            let asked = &mut self.side.layouts;
            asked.saving.take_if(|(serial, _)| *serial == reply.serial);
            asked
                .starting
                .take_if(|(serial, _)| *serial == reply.serial);
        }
    }

    /// The person's layouts as the workspace has them now: the one in use keeps its place in
    /// the list as others come and go, and one just saved is the one in use.
    pub(super) fn take_layouts(&mut self, replica: &Replica) {
        let own = &replica.shell.layouts.saved;
        let first = BUILTINS.len();
        let names: Vec<String> = own.iter().map(|l| l.name.clone()).collect();
        let asked = &mut self.side.layouts;
        let before = std::mem::replace(&mut asked.names, names);
        let names = &asked.names;
        let at = |name: &String| names.iter().position(|n| n == name);
        if let Some(used) = self.side.splits.layout.checked_sub(first) {
            let now = before.get(used).and_then(at);
            // Renamed where it stands, as many as before: still the same one.
            let same = before.len() == names.len();
            self.side.splits.layout = match now {
                Some(now) => now + first,
                None if same => used + first,
                None => 0,
            };
        }
        if let Some(saved) = asked.saving.as_ref().and_then(|(_, name)| at(name)) {
            self.side.splits.layout = saved + first;
            asked.saving = None;
        }
        if std::mem::replace(&mut asked.opened, true) {
            return;
        }
        let list = &replica.shell.layouts;
        // Divided before its programs had places, it's dealt as the layout is.
        let standing = list.standing.as_ref().filter(|s| !s.groups.is_empty());
        if let Some(standing) = standing {
            self.stand_as(replica, standing);
        } else if list.opened > 0 {
            self.open_in(replica, usize::from(list.opened));
        } else if let Some(standing) = &list.standing {
            self.side.width = standing.width;
            (self.side.under, self.side.height) = (standing.under, standing.height);
        }
        self.side.layouts.stood = self.standing(replica);
    }

    /// The pane as it last stood in a window, over a restart too.
    fn stand_as(&mut self, replica: &Replica, was: &layouts::Standing) {
        let here = |id: &ObjectId| replica.shell.programs.iter().any(|p| p.id == *id);
        self.side.width = was.width;
        (self.side.under, self.side.height) = (was.under, was.height);
        self.side.splits = Splits {
            layout: was.layout.into(),
            cuts: cuts(&was.cuts),
            agents_view: was.agents,
            zoom: was.zoom,
            tabs: (was.groups.iter())
                .filter(|(id, _)| here(id))
                .map(|(id, g)| (key(*id), usize::from(*g)))
                .collect(),
            front: (was.front.iter())
                .filter(|(_, id)| here(id))
                .map(|(g, id)| (usize::from(*g), key(*id)))
                .collect(),
            ..Default::default()
        };
        self.side.maximized = was.agents;
    }

    fn standing(&self, replica: &Replica) -> layouts::Standing {
        let small = |n: usize| u16::try_from(n).unwrap_or(u16::MAX);
        let splits = &self.side.splits;
        let divided = !splits.cuts.is_empty();
        let ids = || (replica.shell.programs.iter().map(|p| p.id)).filter(|_| divided);
        layouts::Standing {
            layout: small(splits.layout),
            cuts: (splits.cuts.iter())
                .map(|c| (small(c.parent), c.right, c.percent))
                .collect(),
            agents: splits.agents_view,
            zoom: splits.zoom,
            width: self.side.width,
            under: self.side.under,
            height: self.side.height,
            groups: ids()
                .map(|id| (id, small(splits.group(&key(id)))))
                .collect(),
            front: (splits.front.iter())
                .filter_map(|(g, k)| Some((small(*g), ids().find(|id| key(*id) == *k)?)))
                .collect(),
        }
    }

    /// Tells the workspace how the pane stands once that has changed, and not while a line of
    /// it is being dragged.
    pub(super) fn say_standing(&mut self, replica: &Replica) -> Vec<Out> {
        let held = self.side.dragging || self.side.cut.is_some();
        if replica.minor < layouts::SINCE || !self.side.layouts.opened || held {
            return Vec::new();
        }
        let now = self.standing(replica);
        if now == self.side.layouts.stood {
            return Vec::new();
        }
        self.side.layouts.stood = now.clone();
        self.act_on(replica, SHELL, Action::Layouts(Press::Stand(Box::new(now))))
    }

    /// The layout the workspace opened in, as the window opens: the keyboard stays where it is,
    /// and the workspace has started what it starts.
    fn open_in(&mut self, replica: &Replica, i: usize) {
        let Some(chosen) = self.layouts(replica).find(|l| l.index == i) else {
            return;
        };
        let mut splits = Splits {
            layout: i,
            cuts: chosen.cuts,
            agents_view: chosen.agents,
            ..Default::default()
        };
        Side::deal(&mut splits, &replica.shell.programs);
        self.side.splits = splits;
        self.side.open = true;
        self.side.maximized = chosen.agents;
        let own = i.checked_sub(BUILTINS.len());
        if let Some(saved) = own.and_then(|at| replica.shell.layouts.saved.get(at)) {
            self.side.width = saved.width;
            (self.side.under, self.side.height) = (saved.under, saved.height);
        }
    }
}

fn cuts(saved: &[layouts::Cut]) -> Vec<Cut> {
    (saved.iter())
        .map(|&(parent, right, percent)| Cut {
            parent: parent.into(),
            right,
            percent: percent.clamp(5, 95),
        })
        .collect()
}
