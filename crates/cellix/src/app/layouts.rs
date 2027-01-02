//! Side pane partitions. Each cut divides an existing rectangle and appends its new half.
use super::*;
use cellix_components::agents_page::{self, Header, Press, RAIL, RAIL_LEAST};
use cellix_components::groups::{self, Group, GroupTab};
use cellix_components::look::Look;
use cellix_components::tab_drag;
use serde::{Deserialize, Serialize};

pub(crate) use cellix_components::splits::{
    self, BUILTINS, Cut, Listed, Splits, builtin_cuts, drop_label, miniature,
};

/// What a session's tab is called in the splits, over a restart too where it's kept.
pub(crate) fn key(s: &Session) -> String {
    s.kept_as()
        .unwrap_or_else(|| format!("local-{}", s.local_id))
}
impl App {
    pub(super) fn current_splits(&self) -> Splits {
        let tabs: Vec<_> = self.tabbed_keys();
        let active = self.dock.session().map(key);
        self.dock.splits.now(&tabs, active.as_deref())
    }
    /// The tabs a split can hold, in their order.
    fn tabbed_keys(&self) -> Vec<String> {
        let tabbed = self.dock.sessions.iter().filter(|s| s.tabbed);
        tabbed.map(key).collect()
    }
    pub(super) fn assign_started(&mut self, index: usize) {
        let g = self
            .dock
            .splits
            .target
            .take()
            .unwrap_or_else(|| self.focus_group());
        if !self.dock.splits.cuts.is_empty() {
            let k = key(&self.dock.sessions[index]);
            self.dock.splits.tabs.insert(k.clone(), g);
            self.dock.splits.front.insert(g, k);
        }
    }
    fn focus_group(&self) -> usize {
        self.dock
            .session()
            .map_or(0, |s| self.dock.splits.group(&key(s)))
    }
    pub(super) fn group_rects(&self) -> Vec<(usize, Rect)> {
        let Some(a) = self.dock_area() else {
            return vec![];
        };
        let s = &self.dock.splits;
        if s.cuts.is_empty()
            || (s.agents_view && !self.agents_layout())
            || self.view.in_pane
            || self.docked()
            || self.dock.front != Front::Session
        {
            return vec![];
        }
        if a.w < 12 || a.h < 4 {
            return vec![];
        }
        if s.zoom {
            return vec![(self.focus_group(), a)];
        }
        let (cells, _) = s.rectangles(a, self.stacked(a));
        if cells.len() != s.cuts.len() + 1 {
            return vec![];
        }
        cells.into_iter().enumerate().collect()
    }
    /// The agents layout's list, narrower in a narrow window: under a third of it, never
    /// under `RAIL_LEAST`, and `RAIL` where there's room.
    pub(crate) fn agents_rail(&self) -> u16 {
        // A terminal draws the list in Workspaces, and Desktop's workspace draws it itself
        // (`draw_own_rail`): Desktop's own sidebar lists workspaces, not agents, and with no
        // list here the person saw four panes and no way to their agents (to-do #129). Beside
        // that sidebar Desktop's list is narrower, its agents' rows alone: at the terminal's
        // width the two took half the window and stacked the panes in one column.
        let widest = if self.view.direct_desktop {
            RAIL_LEAST
        } else {
            RAIL
        };
        agents_page::rail(self.view.size.0, widest)
    }
    /// Whether this workspace draws the agents layout's list itself: Desktop paints its grid
    /// with no Workspaces layer round it to draw one.
    pub(crate) fn own_rail(&self) -> bool {
        self.view.direct_desktop && self.agents_layout()
    }
    /// The agents in the list this workspace draws, in its order, with how deep each stands:
    /// by what needs the person, each agent's helpers right under it.
    fn own_rail_rows(&self) -> Vec<(crate::agents::Row, crate::workspaces::RailLine)> {
        crate::workspaces::RailLine::of(&self.agent_rows(), self.agents_rail())
    }
    /// The agents layout's list in Desktop, down the window's left under the header: each
    /// agent a row as the terminal's list has it, a helper a step in under its agent.
    pub(super) fn draw_own_rail(&self, grid: &mut Grid) {
        if !self.own_rail() {
            return;
        }
        let theme = &self.view.theme;
        let rail = self.agents_rail();
        let foot = self.view.size.1.saturating_sub(1);
        grid.fill(
            Rect::new(0, 1, rail, foot.saturating_sub(1)),
            theme.activity,
        );
        let rows = self.own_rail_rows();
        if rows.is_empty() {
            let quiet = Style {
                fg: theme.popup_dim,
                ..theme.activity
            };
            grid.label_at(2.0, 2, 1, "No agents running", quiet, rail - 2, 89);
        }
        let shown = rows.iter().enumerate().skip(self.own_rail_top(rows.len()));
        // The Agents tab keeps its own there, beside this list.
        (self.agents.folds.borrow_mut()).retain(|(cells, _)| cells.x >= rail);
        for (i, (row, line)) in shown.take(self.own_rail_room()) {
            let y = 1 + (i - self.own_rail_top(rows.len())) as u16;
            let active = self.layout_session_active(&row.session);
            let measure = self.view.measure.as_ref();
            let fold = crate::workspaces::paint_rail_agent(
                grid,
                (y, rail),
                (row, line.goes.as_slice(), active),
                line.folded,
                theme,
                measure,
            );
            if let Some(cells) = fold {
                let folds = &self.agents.folds;
                folds.borrow_mut().push((cells, row.session.clone()));
            }
        }
    }
    /// A press on the list Desktop's workspace draws: the agent on that row is looked at, its
    /// pane in front or, for a helper, its screen in peek. Returns whether it was on the list:
    /// the rows it draws, not the header over them or the bar at the foot under them, whose
    /// branch took no press while the list took every one in its columns (Codex's review of
    /// batch 3, 9).
    pub(super) fn press_own_rail(&mut self, mouse: MouseEvent) -> bool {
        let rows = 1..=self.own_rail_room() as u16;
        if !self.own_rail()
            || self.overlay_is_open()
            || mouse.x >= self.agents_rail()
            || !rows.contains(&mouse.y)
        {
            return false;
        }
        let rows = self.own_rail_rows();
        let top = self.own_rail_top(rows.len());
        match mouse.kind {
            // Three rows a notch, as the terminal's list scrolls; it swallowed the wheel and
            // the rows past the foot couldn't be reached (Codex's review of batch 2, 13).
            MouseKind::ScrollUp => self.rail_top = top.saturating_sub(3),
            MouseKind::ScrollDown => {
                let most = rows.len().saturating_sub(self.own_rail_room());
                self.rail_top = (top + 3).min(most);
            }
            MouseKind::Left => {
                if let Some((row, _)) = rows.get(top + usize::from(mouse.y - 1)) {
                    let id = row.session.clone();
                    if self.agents.on_fold(mouse.x, mouse.y, &id) {
                        self.fold_agent(&id);
                    } else {
                        self.look_at_agent(&id);
                    }
                }
            }
            _ => {}
        }
        true
    }
    /// How many rows the list Desktop's workspace draws has room for: from under the header to
    /// over the bar at the foot.
    fn own_rail_room(&self) -> usize {
        usize::from(self.view.size.1.saturating_sub(2))
    }
    /// The first of `count` rows the list shows: as scrolled, and no further than shows its
    /// last row at its foot, as the list shrinks.
    fn own_rail_top(&self, count: usize) -> usize {
        self.rail_top
            .min(count.saturating_sub(self.own_rail_room()))
    }
    /// Whether the panes stand one above another: the agents layout's area is too narrow
    /// for two to keep `PANE_LEAST` columns each.
    pub(super) fn stacked(&self, a: Rect) -> bool {
        self.agents_layout() && agents_page::stacked(&self.dock.splits, a)
    }
    /// Columns between a pane's border and its program at either side: the side pane's
    /// one, the border's own column, or as many as keep `PROGRAM_AIR` pixels where a
    /// column is narrower, so the air is the same in a terminal of any cell size.
    fn program_air(&self) -> u16 {
        agents_page::air(self.view.measure.cell_pixels().map(|(w, _)| w))
    }
    /// Where a pane's program is drawn and sized: under the strip, and in the agents layout
    /// the same air in from the border at the right as at the left, so its rules and prompt
    /// keep clear of it.
    pub(super) fn program_rect(&self, r: Rect) -> Rect {
        let agents = self.agents_layout();
        if let Some(inner) = agents_page::program(r, self.program_air()).filter(|_| agents) {
            inner
        } else {
            let left = self.sheet_air(r);
            Rect::new(
                r.x + left,
                r.y + 1,
                r.w.saturating_sub(left),
                r.h.saturating_sub(1),
            )
        }
    }
    /// Columns from a pane's left edge to its program beside the file: one, the frame's
    /// own. With pictures the pane's sheet starts half way across that column, which left
    /// the program half a column less the line from it, 7 px in the tour; there it keeps
    /// `PROGRAM_AIR` from the line, as the agents layout keeps from its border (#126).
    pub(super) fn sheet_air(&self, r: Rect) -> u16 {
        let measure = &*self.view.measure;
        let Some((col, _)) = measure.cell_pixels().filter(|(w, _)| *w > 0) else {
            return 1;
        };
        let at_sheet_edge = self
            .dock_area()
            .is_some_and(|a| a.x == r.x && a.w > SHEET_GAP);
        if measure.in_cells() || self.dock_under() || !at_sheet_edge {
            return 1;
        }
        cellix_components::side_pane::sheet_air(r.w, col, measures::line_pixels(measure))
    }
    pub(super) fn active_group_area(&self) -> Option<Rect> {
        self.group_rects()
            .into_iter()
            .find(|(g, _)| *g == self.focus_group())
            .map(|(_, a)| a)
            .or_else(|| self.dock_area())
    }
    pub(super) fn split_active(&mut self, right: bool) {
        if let Some(i) = self.dock.active {
            self.place_session(i, self.focus_group(), Some(right))
        }
    }
    pub(super) fn place_session(&mut self, i: usize, g: usize, side: Option<bool>) {
        let mut s = self.current_splits();
        if i >= self.dock.sessions.len() {
            return;
        }
        if !s.place(&key(&self.dock.sessions[i]), g, side, &self.tabbed_keys()) {
            return;
        }
        self.dock.splits = s;
        self.dock.active = Some(i);
        self.dock.front = Front::Session;
        self.dock.focused = true;
        self.fit_dock();
    }
    pub(super) fn zoom_split(&mut self) {
        if !self.dock.splits.cuts.is_empty() {
            self.dock.splits.zoom = !self.dock.splits.zoom;
            self.fit_dock()
        }
    }
    /// The rows of a program's tab's menu that don't go by how a window has its panes cut.
    pub(super) fn session_rows(&self, i: usize) -> Vec<MenuItem> {
        let tab = SessionOf(self.dock.sessions[i].local_id);
        let mut items = vec![
            MenuItem::new("Open Transcript", MenuAction::Transcript(tab))
                .when(self.agent_word(i).is_some()),
            MenuItem::new("Rename…", MenuAction::RenameSession(tab)),
            // Its tab goes and it runs on, its row in Agents bringing it back (#199).
            MenuItem::new("Send to Background", MenuAction::SendToBackground(tab))
                .when(!self.dock.sessions[i].exited && self.dock.sessions[i].called().is_some()),
            MenuItem::new("Stop…", MenuAction::StopSession(tab))
                .when(!self.dock.sessions[i].exited),
        ];
        // An agent on another machine keeps its transcript there: nothing here to open.
        if self.away_at(i).is_some() {
            items.remove(0);
        }
        items.extend(self.put_under_items(i));
        items
    }

    pub(super) fn session_menu(&mut self, i: usize, x: u16, y: u16) {
        let g = self.dock.splits.group(&key(&self.dock.sessions[i]));
        let tab = SessionOf(self.dock.sessions[i].local_id);
        let mut items = self.session_rows(i);
        for right in [true, false] {
            items.push(
                MenuItem::new(
                    drop_label(Some(right)),
                    MenuAction::PlaceSession(tab, g, Some(right)),
                )
                .when(self.dock.splits.cuts.len() < 3),
            );
        }
        if !self.dock.splits.cuts.is_empty() {
            items.push(MenuItem::submenu(
                "Move to Split",
                (0..=self.dock.splits.cuts.len())
                    .filter(|n| *n != g)
                    .map(|n| {
                        MenuItem::new(
                            format!("Split {}", n + 1),
                            MenuAction::PlaceSession(tab, n, None),
                        )
                    })
                    .collect(),
            ));
            items.push(MenuItem::new(
                "Zoom Split",
                MenuAction::Run(Command::ZoomSplit),
            ));
        }
        // Moving it to another machine, or back, or reading what it changed there.
        let mut machine = self.machine_rows(i).into_iter().peekable();
        let grouped = machine.peek().is_some();
        if let Some(first) = machine.next() {
            items.push(first.after_rule());
            items.extend(machine);
        }
        let close = MenuItem::new("Close Tab", MenuAction::CloseSession(tab));
        items.push(if grouped { close.after_rule() } else { close });
        self.show_menu((x, y + 2), items);
    }
    fn members(&self, g: usize) -> Vec<usize> {
        self.dock
            .sessions
            .iter()
            .enumerate()
            .filter(|(_, s)| s.tabbed && self.dock.splits.group(&key(s)) == g)
            .map(|(i, _)| i)
            .collect()
    }
    pub(super) fn visible_tab(&self, g: usize) -> Option<usize> {
        let tabs = self.members(g);
        self.dock
            .active
            .filter(|i| tabs.contains(i))
            .or_else(|| {
                tabs.iter()
                    .find(|i| {
                        self.dock.splits.front.get(&g) == Some(&key(&self.dock.sessions[**i]))
                    })
                    .copied()
            })
            .or_else(|| tabs.first().copied())
    }
    pub(super) fn split_zoom_at(&self, x: u16, y: u16) -> bool {
        self.group_rects().iter().any(|(g, r)| {
            let cell = self.pane_buttons(*g, *r).1;
            y == r.y && cell.is_some_and(|c| c.contains(x, y)) && self.visible_tab(*g).is_some()
        })
    }
    fn pane_buttons(&self, g: usize, r: Rect) -> (Rect, Option<Rect>) {
        groups::buttons(r, self.strip_end(r), self.visible_tab(g).is_some())
    }
    fn strip_end(&self, r: Rect) -> u16 {
        self.pane_actions()
            .into_iter()
            .map(|(cell, ..)| cell)
            .find(|cell| cell.y == r.y && cell.x >= r.x + 12 && cell.x < r.right())
            .map_or(r.right(), |cell| cell.x)
    }
    /// Group `g` in `r` as both routes draw it: its tabs, and the session each one is.
    fn group(&self, g: usize, r: Rect) -> (Group, Vec<usize>) {
        let members = self.members(g);
        let names = self.dock.session_names();
        let tabs = (members.iter())
            .map(|&i| {
                let session = &self.dock.sessions[i];
                GroupTab {
                    label: names[i].0.clone(),
                    icon: session.icon(),
                    exited: session.exited,
                    mark: session.mark(),
                    context: session.context(),
                    lead: crate::team_core::lead_over(&self.dock.sessions, i),
                }
            })
            .collect();
        let shown = self.visible_tab(g);
        let group = Group {
            area: r,
            end: self.strip_end(r),
            tabs,
            shown: shown.and_then(|i| members.iter().position(|m| *m == i)),
            focused: g == self.focus_group() && self.dock.focused,
        };
        (group, members)
    }
    fn group_tabs(&self, g: usize, r: Rect) -> Vec<(usize, Rect)> {
        let (group, members) = self.group(g, r);
        (group.places(&*self.view.measure).into_iter())
            .map(|(at, cell)| (members[at], cell))
            .collect()
    }
    // A close button belongs only to the focused tab. Keep the same hit area
    // while drawing and handling the press, before the click changes focus.
    fn split_close(&self, i: usize, t: Rect) -> Option<Rect> {
        (self.dock.focused && self.dock.active == Some(i))
            .then(|| groups::close(t))
            .flatten()
    }

    pub(super) fn draw_groups(&self, grid: &mut Grid, record: crate::rows_shown::Record) -> bool {
        let groups = self.group_rects();
        if groups.is_empty() {
            return false;
        }
        let theme = &self.view.theme;
        let area = self.dock_area().unwrap();
        let agents = self.agents_layout();
        let rects: Vec<Rect> = groups.iter().map(|(_, r)| *r).collect();
        grid.fill(area, theme.activity);
        for &(g, r) in &groups {
            grid.fill(r, theme.sidebar);
            let shown = self.visible_tab(g);
            let screen = self.program_rect(r);
            if let Some(i) = shown {
                if self.dock.active == Some(i) {
                    self.draw_pane_view(grid, (r, screen, screen), record);
                } else {
                    let from = grid.painted_so_far();
                    self.draw_program(
                        grid,
                        screen,
                        &self.dock.sessions[i],
                        false,
                        theme.sidebar.bg,
                    );
                    self.inset_program(grid, screen, from);
                }
            }

            let place = groups::Place {
                pane: area,
                all: &rects,
                sheets: agents,
                zoomed: self.dock.splits.zoom,
            };
            let look = Look {
                theme,
                measure: &*self.view.measure,
            };
            groups::draw(grid, look, &self.group(g, r).0, place, self.view.hover);
        }
        true
    }
    pub(super) fn group_mouse(&mut self, m: MouseEvent) -> bool {
        let (x, y) = (m.x, m.y);
        let Some(a) = self.dock_area() else {
            return false;
        };
        if let Drag::Divider(i) = self.view.drag {
            if m.kind == MouseKind::Up {
                self.view.drag = Drag::None;
            } else if m.kind == MouseKind::Drag
                && !self.stacked(a)
                && let Some(r) = self.dock.splits.rectangles(a, false).1.get(i)
            {
                let c = &mut self.dock.splits.cuts[i];
                let (d, w) = if c.right {
                    (x.saturating_sub(r.x), r.w)
                } else {
                    (y.saturating_sub(r.y), r.h)
                };
                c.percent = (100 * d as u32 / w as u32).clamp(5, 95) as u16;
                self.fit_dock();
            }
            return true;
        }
        let groups = self.group_rects();
        if groups.is_empty() || !a.contains(x, y) {
            return false;
        }
        let Some((g, r)) = groups.iter().copied().find(|(_, r)| r.contains(x, y)) else {
            if m.kind == MouseKind::Left {
                let stacked = self.stacked(a);
                let lines = self.dock.splits.rectangles(a, stacked).1;
                for (i, r) in lines.iter().enumerate().rev().filter(|_| !stacked) {
                    if r.contains(x, y) {
                        self.view.drag = Drag::Divider(i);
                        break;
                    }
                }
            }
            return true;
        };
        if !matches!(
            m.kind,
            MouseKind::Left | MouseKind::Right | MouseKind::Middle
        ) {
            return false;
        }
        if y == r.y
            && x >= self.pane_buttons(g, r).0.x - 3
            && x < self.pane_buttons(g, r).0.x - 1
            && self.group_tabs(g, r).len() < self.members(g).len()
        {
            let items = self
                .members(g)
                .into_iter()
                .map(|i| {
                    MenuItem::new(
                        self.dock.session_label(i),
                        MenuAction::PaneTab(crate::dock::PaneTab::Session(i)),
                    )
                })
                .collect();
            self.show_menu((x, y + 1), items);
            return true;
        }
        let hit = self
            .group_tabs(g, r)
            .into_iter()
            .find(|(_, t)| t.contains(x, y));
        if let Some((i, t)) = hit
            && m.kind == MouseKind::Left
            && self
                .split_close(i, t)
                .is_some_and(|close| close.contains(x, y))
        {
            self.close_session_tab(i);
            return true;
        }
        let tab = hit.map(|(i, _)| i);
        if let Some(i) = tab.or_else(|| self.visible_tab(g)) {
            self.dock.splits = self.current_splits();
            self.dock.active = Some(i);
            self.dock.focused = true;
        }
        if y != r.y {
            if self.visible_tab(g).is_none() {
                if m.kind == MouseKind::Left {
                    self.dock.splits.target = Some(g);
                    self.show_start_menu((x, y));
                }
                return true;
            }
            return false;
        }
        if let Some(i) = tab {
            match m.kind {
                MouseKind::Right => self.session_menu(i, x, y),
                MouseKind::Middle => self.close_session_tab(i),
                _ => self.press_tab(Dragged::Session(i), x, y),
            }
        } else if self.visible_tab(g).is_some() && self.split_zoom_at(x, y) {
            self.zoom_split()
        } else {
            self.dock.splits.target = Some(g);
            self.show_start_menu((x, y + 1));
        }
        true
    }
    pub(super) fn group_drop(&self, i: usize, x: u16, y: u16) -> Option<Landing> {
        let mut groups = self.group_rects();
        if groups.is_empty() {
            groups.push((0, self.dock_area()?));
        }
        if self.docked() || self.view.in_pane {
            return None;
        }
        let own = (self.dock.splits).group(&key(self.dock.sessions.get(i)?));
        let cuts = self.dock.splits.cuts.len();
        let (g, side) = tab_drag::landing(&groups, (x, y), own, cuts)?;
        Some(Landing::Group(g, side))
    }
    pub(super) fn draw_group_drop(&self, grid: &mut Grid, g: usize, side: Option<bool>) {
        let groups = self.group_rects().into_iter();
        let at = groups.filter(|(i, _)| *i == g).map(|(_, r)| r).next();
        if let Some(r) = at.or_else(|| self.dock_area()) {
            let look = Look {
                theme: &self.view.theme,
                measure: &*self.view.measure,
            };
            tab_drag::draw_landing(grid, look, r, side);
        }
    }
}

use cellix_components::settings_page::Miniature;

impl App {
    pub(super) fn layout_names(&self) -> Vec<String> {
        BUILTINS
            .iter()
            .map(|s| s.to_string())
            .chain(self.library().saved.into_iter().map(|s| s.name))
            .collect()
    }
    fn miniatures(&self) -> Vec<Miniature> {
        (0..BUILTINS.len())
            .map(|i| miniature(builtin_cuts(i), i == 2))
            .chain(
                self.library()
                    .saved
                    .into_iter()
                    .map(|s| miniature(s.cuts, s.agents_view)),
            )
            .collect()
    }
    pub(super) fn layout_menu(&mut self) {
        let saved = self.library().saved.into_iter().enumerate();
        let saved = saved.map(|(i, s)| Listed {
            index: BUILTINS.len() + i,
            detail: splits::sessions(s.launches.len()),
            name: s.name,
            cuts: s.cuts,
            agents: s.agents_view,
        });
        let layouts = splits::builtins().chain(saved);
        let items = splits::menu(layouts, self.dock.splits.layout, MenuAction::Run);
        self.show_menu((self.view.size.0.saturating_sub(42), 1), items);
    }
    pub(super) fn cycle_layout(&mut self, back: bool) {
        let count = self.layout_names().len();
        let i = self.dock.splits.layout.min(count - 1);
        self.select_layout((i + if back { count - 1 } else { 1 }) % count);
    }
    pub(super) fn select_layout(&mut self, i: usize) {
        let mut s = Splits {
            layout: i,
            ..Default::default()
        };
        let mut launches = vec![];
        s.agents_view = i == 2;
        s.cuts = match i {
            0..=2 => builtin_cuts(i),
            _ => {
                let Some(saved) = self.library().saved.into_iter().nth(i - 3) else {
                    return;
                };
                if !splits::sound(&saved.cuts) {
                    self.say("Invalid saved layout");
                    return;
                }
                self.dock.under = saved.under;
                self.dock.width = saved.width;
                self.dock.height = saved.height;
                launches = saved.launches;
                s.agents_view = saved.agents_view;
                saved.cuts
            }
        };
        s.deal(&self.tabbed_keys());
        self.dock.splits = s;
        self.close_suggestions();
        self.settings_page = None;
        self.dock.open = true;
        self.dock.front = Front::Session;
        self.dock.agents_tab = false;
        if self.dock.splits.agents_view {
            self.dock.focused = self.dock.active.is_some();
            self.source.refresh(self.workspace.root());
        }
        self.view.drawer = false;
        self.view.maximized = self.dock.splits.agents_view.then_some(Maximized::Pane);
        let empty: Vec<_> = (0..=self.dock.splits.cuts.len())
            .filter(|g| self.members(*g).is_empty())
            .collect();
        for (g, program) in launches {
            if empty.contains(&g) && self.layout_starts(&program) {
                self.dock.splits.target = Some(g);
                self.open_agent(&program);
                self.dock.splits.target = None;
            }
        }
        self.fit_dock();
    }
}

impl App {
    pub(crate) fn agents_layout(&self) -> bool {
        self.dock.splits.agents_view
            && self.view.maximized == Some(Maximized::Pane)
            && self.dock.open
            && !self.docked()
            && !self.view.in_pane
            && self.view.size.1 >= agents_page::ROWS_LEAST
    }
    pub(crate) fn layout_branch(&self) -> (&str, bool) {
        (
            self.branch.as_deref().unwrap_or_default(),
            !self.source.entries.is_empty(),
        )
    }
    /// Whether the agent with this row is the one looked at: a helper while peek shows it, and
    /// otherwise the agent whose pane is in front.
    pub(crate) fn layout_session_active(&self, id: &str) -> bool {
        let tab = self.agent_tab(id);
        if self.peek.is_some() {
            return tab.is_some() && tab == self.peeked();
        }
        self.dock.active.is_some_and(|active| tab == Some(active))
    }
    fn layout_file(&self) -> Option<(String, bool)> {
        let buffer = &self.editors.get(self.active())?.buffer;
        Some((file_name_of(buffer.path()?), buffer.is_dirty()))
    }
    pub(super) fn layouts_button(&self) -> Rect {
        agents_page::layouts_button(self.view.size.0)
    }

    /// What the header over the panes is drawn from and pressed by.
    fn with_agents_header<T>(&self, run: impl FnOnce(Header) -> T) -> T {
        let live = self.dock.sessions.iter().filter(|s| !s.exited);
        let (tabs, helpers): (Vec<_>, Vec<_>) = live.partition(|s| s.tabbed);
        let file = self.layout_file();
        run(Header {
            width: self.view.size.0,
            rail: self.agents_rail(),
            own_rail: self.own_rail(),
            reserved: if self.view.direct_desktop { 0 } else { RAIL },
            root: &file_name_of(self.workspace.root()),
            sessions: tabs.len(),
            helpers: helpers.len(),
            file: file.as_ref().map(|(name, dirty)| (name.as_str(), *dirty)),
            changes: self.source.entries.len(),
        })
    }
    pub(super) fn draw_agents_header(&self, grid: &mut Grid) {
        let look = Look {
            theme: &self.view.theme,
            measure: &*self.view.measure,
        };
        self.with_agents_header(|header| header.draw(grid, look, self.view.hover));
    }
    pub(super) fn press_agents_header(&mut self, x: u16) {
        let buttons = self.with_agents_header(|h| h.buttons(self.view.measure.as_ref()));
        let pressed = buttons.into_iter().find(|(cell, _)| cell.contains(x, 0));
        let Some((_, press)) = pressed else {
            return;
        };
        if press == Press::Layouts {
            self.layout_menu();
            return;
        }
        self.select_layout(1);
        self.dock.focused = false;
        self.leave_review(super::Until::Asked);
        if press == Press::Files {
            self.show_explorer();
            self.view.show_sidebar = true;
        }
        if press == Press::Changes {
            self.show_explorer();
            self.run_here(Command::ShowSourceControl)
        }
    }
}

/// The layouts as last read, and when their file was last written.
pub(super) type Read = Option<(
    (std::time::SystemTime, u64),
    Vec<cellix_wire::layouts::Saved>,
)>;

#[derive(Default, Serialize, Deserialize)]
pub(super) struct Library {
    pub(super) default: usize,
    pub(super) saved: Vec<Saved>,
}
#[derive(Serialize, Deserialize)]
pub(super) struct Saved {
    pub(super) name: String,
    cuts: Vec<Cut>,
    width: Option<u16>,
    height: Option<u16>,
    #[serde(default)]
    under: bool,
    agents_view: bool,
    launches: Vec<(usize, String)>,
}
impl App {
    pub(super) fn library_file(&self) -> Option<PathBuf> {
        if cfg!(test) {
            return Some(self.workspace.root().join("layouts.json"));
        }
        Some(Settings::user_file()?.with_file_name("layouts.json"))
    }
    pub(super) fn library(&self) -> Library {
        self.library_file()
            .and_then(|p| std::fs::read(p).ok())
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default()
    }
    fn write_library(&self, lib: &Library) -> Result<(), String> {
        let write = || -> std::io::Result<()> {
            let path = self.library_file().ok_or(std::io::ErrorKind::NotFound)?;
            // Preserve a damaged or newer file for recovery instead of replacing it with defaults.
            if path.exists() {
                let _: Library = serde_json::from_slice(&std::fs::read(&path)?)?;
            }
            crate::private::parent(&path)?;
            let tmp = path.with_extension(format!("{}.tmp", std::process::id()));
            serde_json::to_writer_pretty(crate::private::create(&tmp)?, lib)?;
            std::fs::rename(tmp, path)
        };
        write().map_err(|e| format!("Could not save layouts: {e}"))
    }

    /// Writes it, saying why where it can't.
    fn keep_library(&mut self, lib: &Library) -> bool {
        let wrote = self.write_library(lib);
        let ok = wrote.is_ok();
        if let Err(why) = wrote {
            self.say(why);
        }
        ok
    }

    /// Whether a saved layout may start `program`: a terminal, or an agent known here.
    fn layout_starts(&self, program: &str) -> bool {
        let installed = self.agents.installed_agents();
        program == crate::agents::SHELL.1
            || crate::agents::AGENTS.iter().any(|a| a.1 == program)
            || installed.iter().any(|o| o.program == program)
    }

    /// The program a layout starts again for session `s`, and what the save form calls it.
    /// None for one it can't.
    fn layout_launch<'a>(&'a self, s: &'a Session) -> Option<(&'a str, &'a str)> {
        if !s.tabbed || s.browser {
            return None;
        }
        if s.shell {
            return Some((crate::agents::SHELL.1, "Terminal"));
        }
        if let Some(program) = crate::agents::program_of(&s.name) {
            return Some((program, &s.name));
        }
        let installed = self.agents.installed_agents();
        let offered = installed.iter().find(|o| o.name == s.name)?;
        Some((&offered.program, &s.name))
    }

    /// What the save form says it would start again.
    pub(super) fn layout_sessions(&self) -> Vec<&str> {
        (self.dock.sessions.iter())
            .filter_map(|s| Some(self.layout_launch(s)?.1))
            .collect()
    }

    pub(crate) fn save_layout(&mut self, name: &str, start: bool, default: bool) {
        let dock = &self.dock;
        let size = (dock.width, dock.height, dock.under);
        let splits = dock.splits.clone();
        match self.add_layout(name, (start, default), &splits, size) {
            Ok(index) => {
                self.dock.splits.layout = index;
                self.refresh_layouts();
            }
            Err(why) => self.say(why),
        }
    }

    /// Adds `s` to the person's layouts as `name`, and says its number: a frame window's own
    /// splits, or those of a window drawn from data. `start` keeps what runs in it to be started
    /// again, `default` opens new workspaces in it.
    pub(crate) fn add_layout(
        &mut self,
        name: &str,
        (start, default): (bool, bool),
        s: &Splits,
        (width, height, under): (Option<u16>, Option<u16>, bool),
    ) -> Result<usize, String> {
        let taken = |n: &String| n.eq_ignore_ascii_case(name);
        if name.is_empty() || self.layout_names().iter().any(taken) {
            return Err("Choose a new layout name".into());
        }
        let mut lib = self.library();
        let index = BUILTINS.len() + lib.saved.len();
        let launches = (self.dock.sessions.iter())
            .filter(|_| start)
            .filter_map(|v| {
                let (program, _) = self.layout_launch(v)?;
                Some((s.group(&key(v)), program.to_string()))
            })
            .collect();
        lib.saved.push(Saved {
            name: name.into(),
            cuts: s.cuts.clone(),
            width,
            height,
            under,
            agents_view: s.agents_view,
            launches,
        });
        if default {
            lib.default = index
        }
        self.write_library(&lib)?;
        Ok(index)
    }

    /// The person's own layouts, as a window drawn from data lists and cuts them. Read again
    /// only when the file has changed: this is asked with every shell.
    pub(crate) fn state_layouts(&self) -> Vec<cellix_wire::layouts::Saved> {
        let stamp = self.library_file().and_then(|path| {
            let meta = std::fs::metadata(path).ok()?;
            Some((meta.modified().ok()?, meta.len()))
        });
        let Some(stamp) = stamp else {
            return Vec::new();
        };
        let mut read = self.layouts_read.borrow_mut();
        if let Some((at, layouts)) = &*read
            && *at == stamp
        {
            return layouts.clone();
        }
        let small = |n: usize| u16::try_from(n).unwrap_or(u16::MAX);
        let layouts: Vec<_> = (self.library().saved.into_iter())
            .map(|s| cellix_wire::layouts::Saved {
                cuts: (s.cuts.iter())
                    .map(|c| (small(c.parent), c.right, c.percent))
                    .collect(),
                width: s.width,
                under: s.under,
                height: s.height,
                agents: s.agents_view,
                starts: s.launches.iter().map(|(g, _)| small(*g)).collect(),
                name: s.name,
            })
            .collect();
        *read = Some((stamp, layouts.clone()));
        layouts
    }

    /// How the pane last stood in a window, for one drawn from data to open with.
    pub(super) fn state_pane(&self) -> Option<Box<cellix_wire::layouts::Standing>> {
        let splits = &self.dock.splits;
        let dock = &self.dock;
        let sized = dock.width.is_some() || dock.height.is_some() || dock.under;
        if splits.cuts.is_empty() && !sized {
            return None;
        }
        let small = |n: usize| u16::try_from(n).unwrap_or(u16::MAX);
        let sessions = || self.dock.sessions.iter();
        Some(Box::new(cellix_wire::layouts::Standing {
            layout: small(splits.layout),
            cuts: (splits.cuts.iter())
                .map(|c| (small(c.parent), c.right, c.percent))
                .collect(),
            agents: splits.agents_view,
            zoom: splits.zoom,
            width: self.dock.width,
            under: self.dock.under,
            height: self.dock.height,
            groups: sessions()
                .filter_map(|s| Some((s.object, small(*splits.tabs.get(&key(s))?))))
                .collect(),
            front: (splits.front.iter())
                .filter_map(|(g, k)| Some((small(*g), sessions().find(|s| key(s) == *k)?.object)))
                .collect(),
        }))
    }

    /// A press on the layouts from a window drawn from data.
    pub(crate) fn state_layouts_press(
        &mut self,
        press: cellix_wire::layouts::Press,
    ) -> Result<(), String> {
        use cellix_wire::layouts::Press;
        match press {
            Press::Save(save) => {
                let mut s = Splits {
                    cuts: (save.cuts.iter())
                        .map(|&(parent, right, percent)| Cut {
                            parent: parent.into(),
                            right,
                            percent: percent.clamp(5, 95),
                        })
                        .collect(),
                    agents_view: save.agents,
                    ..Default::default()
                };
                if !splits::sound(&s.cuts) || save.name.chars().count() > 200 {
                    return Err("This layout can't be saved".into());
                }
                for (id, g) in save.groups {
                    let g = usize::from(g).min(s.cuts.len());
                    if let Some(session) = self.state_session(id) {
                        s.tabs.insert(key(session), g);
                    }
                }
                let size = (save.width, save.height, save.under);
                self.add_layout(save.name.trim(), (save.start, save.default), &s, size)?;
                self.refresh_layouts();
                Ok(())
            }
            Press::Stand(now) => {
                let cuts: Vec<_> = (now.cuts.iter())
                    .map(|&(parent, right, percent)| Cut {
                        parent: parent.into(),
                        right,
                        percent: percent.clamp(5, 95),
                    })
                    .collect();
                if !splits::sound(&cuts) {
                    return Err("The pane can't be divided so".into());
                }
                let most = cuts.len();
                let named = |id| self.state_session(id).map(key);
                let s = Splits {
                    layout: now.layout.into(),
                    agents_view: now.agents,
                    zoom: now.zoom,
                    tabs: (now.groups.iter())
                        .filter_map(|&(id, g)| Some((named(id)?, usize::from(g).min(most))))
                        .collect(),
                    front: (now.front.iter())
                        .filter(|(g, _)| usize::from(*g) <= most)
                        .filter_map(|&(g, id)| Some((g.into(), named(id)?)))
                        .collect(),
                    cuts,
                    ..Default::default()
                };
                self.dock.splits = s;
                if now.width.is_some() {
                    self.dock.width = now.width;
                }
                if now.height.is_some() {
                    self.dock.height = now.height;
                }
                self.dock.under = now.under;
                Ok(())
            }
            Press::Start { name, groups } => {
                let saved = self.library().saved;
                let layout = (saved.into_iter().find(|s| s.name == name))
                    .ok_or("That layout was deleted or renamed meanwhile")?;
                for (g, program) in layout.launches {
                    let empty = groups.iter().any(|&wanted| usize::from(wanted) == g);
                    if empty && self.layout_starts(&program) {
                        self.as_person(|app| app.open_agent(&program));
                    }
                }
                Ok(())
            }
            Press::Unknown => Err("Not something this server does".into()),
        }
    }
}

impl App {
    pub(super) fn refresh_layouts(&mut self) {
        let names = self.layout_names();
        let index = self.library().default;
        let previews = self.miniatures();
        if let Some(page) = &mut self.settings_page {
            page.previews = previews;
            page.layouts = names;
            page.layout_default = index;
        }
    }
    /// Asks before deleting the saved layout at `i` of the names Settings lists, naming it:
    /// a deleted layout can't be had back.
    pub(super) fn ask_delete_layout(&mut self, i: usize) {
        let Some(name) = self
            .layout_names()
            .get(i)
            .filter(|_| i >= BUILTINS.len())
            .cloned()
        else {
            return;
        };
        self.put_question(Confirm {
            title: format!("Delete the layout {name}?"),
            detail: "It's gone from every window, and can't be had back.".to_string(),
            buttons: vec![
                ("Delete", Choice::DeleteLayout(name)),
                ("Cancel", Choice::Cancel),
            ],
            selected: 1,
        });
    }

    /// Deletes the saved layout called `name`, wherever it now stands in the list, or says it
    /// has gone already.
    pub(super) fn delete_layout_named(&mut self, name: &str) {
        let saved = self.library().saved;
        match saved.iter().position(|layout| layout.name == name) {
            Some(at) => {
                self.manage_layout(at + BUILTINS.len(), true);
                self.say(format!("Deleted the layout {name}"));
            }
            None => self.say(format!("The layout {name} was deleted already")),
        }
    }

    pub(super) fn manage_layout(&mut self, i: usize, delete: bool) {
        let mut lib = self.library();
        if i >= lib.saved.len() + 3 {
            return;
        }
        if delete {
            if i < 3 {
                return;
            }
            lib.saved.remove(i - 3);
            let after = |n: usize| if n == i { 0 } else { n - usize::from(n > i) };
            lib.default = after(lib.default);
            if self.keep_library(&lib) {
                self.dock.splits.layout = after(self.dock.splits.layout);
            }
        } else {
            lib.default = i;
            self.keep_library(&lib);
        }
        self.refresh_layouts();
    }
    pub(super) fn rename_layout(&mut self, i: usize, name: &str) {
        if i < 3
            || name.is_empty()
            || self
                .layout_names()
                .iter()
                .enumerate()
                .any(|(n, v)| n != i && v.eq_ignore_ascii_case(name))
        {
            self.say("Choose a new layout name");
            return;
        }
        let mut lib = self.library();
        if let Some(saved) = lib.saved.get_mut(i - 3) {
            saved.name = name.into();
            self.keep_library(&lib);
            self.refresh_layouts();
        }
    }
}

#[cfg(all(test, unix))]
#[test]
fn layout_agents_outlines_the_focused_sheet_and_paints_the_live_tab() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(dir.path().into(), (150, 44));
    let i = app.tab_for("Codex", "review");
    app.dock.sessions[i].doing = crate::dock::Doing::Working;
    app.run(Command::Layout(2));
    let mut grid = Grid::new(150, 44, app.background());
    app.draw(&mut grid);
    let groups = app.group_rects();
    assert_eq!(groups.len(), 4);
    for &(g, r) in &groups {
        let expected = if g == app.focus_group() {
            app.view.theme.accent
        } else {
            app.view.theme.border
        };
        assert!(grid.paint.iter().any(|p|matches!(p,Paint::Panel{bounds,border:Some(c),radius,..} if *bounds==Bounds::inset(r,0.,0.) && *c==expected && *radius>0)));
    }
    let r = app.active_group_area().unwrap();
    assert!(
        grid.paint_on_row(r.y)
            .any(|p| matches!(p,Paint::Text{text,..} if text.contains("Codex")))
    );
    assert!(
        grid.paint_on_row(r.y)
            .any(|p| matches!(p,Paint::Spinner{color,..} if *color==app.view.theme.accent))
    );
    assert!(grid.row_text(r.y).contains("Codex"));
}

#[test]
fn desktop_layouts_keep_their_sheets_below_the_sidebar_breakpoint() {
    let dir = tempfile::tempdir().unwrap();
    for width in [80, 90, 96, 103, 104, 119, 120, 144] {
        let mut app = App::new(dir.path().into(), (width, 33));
        app.view.desktop = true;
        for (layout, n) in [(1, 2), (2, 4), (1, 2)] {
            app.run(Command::Layout(layout));
            let mut grid = Grid::new(width, 33, app.background());
            app.draw(&mut grid);
            assert_eq!(app.group_rects().len(), n, "width {width}, layout {layout}");
            for (_, r) in app.group_rects() {
                assert!(
                    grid.paint_on_row(r.y + r.h / 2)
                        .any(|p| matches!(p,Paint::Text{text,..} if text.contains("Start")))
                );
            }
        }
    }
}

#[cfg(all(test, unix))]
fn agents_at(width: u16, height: u16) -> App {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(dir.path().into(), (width, height));
    app.tab_for("Codex", "Cellix harness review of the whole narrow window");
    app.run(Command::Layout(2));
    app
}

#[cfg(all(test, unix))]
#[test]
fn narrow_agents_layout_gives_room_back_and_stacks_its_panes() {
    let wide = agents_at(190, 44);
    assert_eq!(wide.agents_rail(), RAIL);
    let side: Vec<_> = wide.group_rects().iter().map(|(_, r)| r.x).collect();
    assert!(side.iter().any(|x| *x != side[0]), "two columns when wide");
    for width in [96, 100, 108] {
        let app = agents_at(width, 44);
        let rail = app.agents_rail();
        assert!(
            rail >= RAIL_LEAST && rail * 10 <= width * 3 + 10,
            "rail {rail} at {width}"
        );
        let groups = app.group_rects();
        assert_eq!(groups.len(), 4, "width {width}");
        let first = groups[0].1;
        for pair in groups.windows(2) {
            let (a, b) = (pair[0].1, pair[1].1);
            assert_eq!((a.x, a.w), (b.x, b.w), "one column at {width}");
        }
        let mut ys: Vec<_> = groups.iter().map(|(_, r)| (r.y, r.h)).collect();
        ys.sort();
        for pair in ys.windows(2) {
            assert!(pair[0].0 + pair[0].1 < pair[1].0, "stacked without overlap");
        }
        assert!(
            first.w >= agents_page::PANE_LEAST,
            "each pane keeps {} columns: {}",
            agents_page::PANE_LEAST,
            first.w
        );
    }
}

#[cfg(all(test, unix))]
#[test]
fn narrow_pane_strip_cuts_the_tab_short_of_the_plus() {
    let app = agents_at(190, 44);
    for (g, r) in app.group_rects() {
        for width in [30u16, 26, 22] {
            let narrow = Rect::new(r.x, r.y, width, r.h);
            let (plus, zoom) = app.pane_buttons(g, narrow);
            for (_, t) in app.group_tabs(g, narrow) {
                assert!(
                    t.right() < plus.x,
                    "tab ends {} before the + at {} (width {width})",
                    t.right(),
                    plus.x
                );
            }
            if app.visible_tab(g).is_some() {
                assert!(zoom.is_some_and(|z| z.right() < narrow.right()));
            }
        }
    }
}

#[cfg(all(test, unix))]
#[test]
fn agents_program_keeps_clear_of_the_pane_border() {
    for width in [96, 190] {
        let app = agents_at(width, 44);
        for (_, r) in app.group_rects() {
            let program = app.program_rect(r);
            assert!(program.x > r.x, "in from the left border");
            assert_eq!(
                program.x - r.x,
                r.right() - program.right(),
                "the same air each side"
            );
            assert!(program.right() < r.right(), "a column in from the right");
            assert_eq!(program.y, r.y + 1);
        }
        let area = app.active_group_area().unwrap();
        assert_eq!(app.dock_screen(), Some(app.program_rect(area)));
        let mut grid = Grid::new(width, 44, app.background());
        app.draw(&mut grid);
        for (_, r) in app.group_rects() {
            let y = r.y + 2;
            assert_eq!(
                grid.cell(r.right() - 1, y).symbol.trim(),
                "",
                "right air at {width}"
            );
        }
    }
}

#[cfg(all(test, unix))]
#[test]
fn a_150_column_window_keeps_the_grid() {
    let app = agents_at(150, 44);
    let groups = app.group_rects();
    assert_eq!(groups.len(), 4);
    let xs: std::collections::BTreeSet<_> = groups.iter().map(|(_, r)| r.x).collect();
    assert_eq!(xs.len(), 2, "two columns");
    for (_, r) in groups {
        assert!(r.w >= 50 && r.h >= 15, "a pane of {}x{} reads", r.w, r.h);
    }
}

#[cfg(all(test, unix))]
fn in_pixels(app: &mut App) {
    app.set_measure(std::rc::Rc::new(cellix_render::FontMeasure::new(17, 36)));
}

#[cfg(all(test, unix))]
#[test]
fn pane_strip_has_no_lone_divider_no_grey_underline_and_an_idle_dot() {
    let mut app = agents_at(190, 44);
    in_pixels(&mut app);
    let mut grid = Grid::new(190, 44, app.background());
    app.draw(&mut grid);
    let groups = app.group_rects();
    let shown = groups
        .iter()
        .find(|(g, _)| app.visible_tab(*g).is_some())
        .copied()
        .unwrap();
    let r = shown.1;
    let unit = cellix_render::UNIT;
    // A lone tab has no divider of its own after it.
    let dividers = grid.paint_on_row(r.y).filter(|p| {
        matches!(p, Paint::Hairline { bounds, .. } if bounds.w == 0 && bounds.h > 0
            && bounds.x > i32::from(r.x) * unit && bounds.x < i32::from(r.right()) * unit)
    });
    assert_eq!(dividers.count(), 0, "no stray divider");
    // The tab of a pane that isn't focused has no line under it: only the accent's, in
    // the pane that is.
    let lines = grid
        .paint_on_row(r.y)
        .filter(|p| {
            matches!(p, Paint::Hairline { bounds, color }
            if bounds.h == 0 && bounds.w > 0 && *color == app.view.theme.popup_border)
        })
        .count();
    assert_eq!(lines, 0, "no grey line under a tab");
    // An idle agent shows its dot.
    assert!(
        grid.paint_on_row(r.y)
            .any(|p| matches!(p, Paint::Spinner { color, step: None, .. } if *color == app.view.theme.disabled)),
        "an idle dot"
    );
}

/// A tab's state stands after its title, never over it, however short the tab cuts the title
/// (#251: an idle agent's dot stood on the end of a cut one).
#[cfg(all(test, unix))]
#[test]
fn a_tabs_state_stands_clear_of_its_cut_title() {
    use crate::dock::Doing;
    let mut app = agents_at(190, 44);
    in_pixels(&mut app);
    app.dock.sessions[0].title =
        Some("Release 0.39 and 0.40 autonomously, then the later ones".into());
    let unit = cellix_render::UNIT;
    let mut cut = 0;
    for doing in [Doing::Idle, Doing::NeedsYou, Doing::Working] {
        app.dock.sessions[0].doing = doing;
        for width in 12u16..70 {
            let tab = Rect::new(40, 5, width, 1);
            let mut grid = Grid::new(190, 44, app.background());
            let (g, r) = app.group_rects()[0];
            let (group, members) = app.group(g, r);
            let at = members.iter().position(|m| *m == 0).expect("its tab");
            let look = Look {
                theme: &app.view.theme,
                measure: &*app.view.measure,
            };
            groups::draw_tab(&mut grid, look, &group.tabs[at], (tab, false, true), None);
            let (title, from, font) = grid
                .paint_on_row(5)
                .find_map(|p| match p {
                    Paint::Text { text, x, font, .. } => Some((text.clone(), *x, *font)),
                    _ => None,
                })
                .unwrap_or_else(|| panic!("a title at {width}"));
            cut += usize::from(title.ends_with('…'));
            let ends = from as f32 + app.view.measure.width(&title, font) * unit as f32;
            // A spinner's or a dot's square, or a mark's icon after the tool's own.
            let state = grid
                .paint_on_row(5)
                .filter_map(|p| match p {
                    Paint::Spinner { bounds, .. } | Paint::Icon { bounds, .. } => Some(*bounds),
                    _ => None,
                })
                .max_by_key(|b| b.x)
                .expect("its state");
            assert!(state.x > from, "{doing:?} at {width}: its state is shown");
            assert!(
                state.x as f32 >= ends,
                "{doing:?} at {width}: {title:?} ends at {ends}, its state starts at {}",
                state.x
            );
            assert!(
                state.x + state.w <= i32::from(tab.right()) * unit,
                "{doing:?} at {width}: inside its tab"
            );
        }
    }
    assert!(cut > 20, "titles were cut");
}

/// The agents layout's header, at any width: its line never starts with the dot that stands
/// between two things, and the file's name in its chip stands on the line of Files and Changes
/// beside it, in the chip's middle (the person's rule on words in boxes, 0.41).
#[cfg(all(test, unix))]
#[test]
fn the_layouts_header_starts_with_words_and_its_file_stands_on_their_line() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("queue.rs");
    std::fs::write(&file, "fn main() {}\n").unwrap();
    let (mut chips, mut counts) = (0, 0);
    for width in 80u16..=190 {
        let mut app = agents_at(width, 44);
        app.set_measure(std::rc::Rc::new(
            cellix_render::FontMeasure::new(19, 56).with_type_row(40),
        ));
        app.open(&file).unwrap();
        app.run(Command::Layout(2));
        let mut grid = Grid::new(width, 44, app.background());
        grid.roomy = true;
        app.draw_agents_header(&mut grid);
        let words: Vec<(String, i32)> = (grid.paint_on_row(0))
            .filter_map(|p| match p {
                Paint::Text { text, y, .. } => Some((text.clone(), *y)),
                _ => None,
            })
            .collect();
        for (text, _) in &words {
            assert!(!text.trim_start().starts_with('·'), "{text:?} at {width}");
        }
        let line = |word: &str| words.iter().find(|(text, _)| text == word).map(|(_, y)| *y);
        if let (Some(file), Some(files)) = (line("queue.rs"), line("Files")) {
            assert_eq!(file, files, "one line at {width}");
            // As far from its chip's start as from its end, the count of changes too.
            let row: Vec<&Paint> = grid.paint_on_row(0).collect();
            let count = (row.iter().enumerate())
                .find_map(|(i, p)| match p {
                    Paint::Text { text, .. } if text == "Changes" => Some(i + 2),
                    _ => None,
                })
                .expect("Changes, then its count's chip and the count");
            let file = (row.iter())
                .position(|p| matches!(p, Paint::Text { text, .. } if text == "queue.rs"))
                .unwrap();
            let counted = matches!(row.get(count), Some(Paint::Text { text, .. })
                if text.parse::<usize>().is_ok());
            for at in [Some(file), counted.then_some(count)].into_iter().flatten() {
                let chip = (row[..at].iter().rev())
                    .find_map(|p| match p {
                        Paint::Panel { bounds, .. } => Some(*bounds),
                        _ => None,
                    })
                    .expect("its chip");
                let Paint::Text { x, font, text, .. } = row[at] else {
                    unreachable!()
                };
                let unit = cellix_render::UNIT as f32;
                let wide = app.view.measure.width(text, *font) * unit;
                let before = (x - chip.x) as f32;
                let after = (chip.x + chip.w - x) as f32 - wide;
                let off = (before - after).abs();
                assert!(off <= 2.0, "{text}: {before} and {after} at {width}");
            }
            counts += usize::from(counted);
            chips += 1;
        }
    }
    assert!(chips > 20, "the chip was there: {chips}");
    assert!(counts > 20, "the count was there: {counts}");
}

/// What the header's chips hold stands in their middle by its ink, in Desktop's pixels and in
/// terminals': the file's name from its capitals' tops to its tails' feet, and the count by its
/// digit. Centred for a terminal alone, the name stood 10 px under its chip's top in Desktop
/// and 6 over its foot (claude-1's check of 0.41).
#[cfg(all(test, unix))]
#[test]
fn the_headers_chips_hold_their_ink_in_the_middle_in_every_measure() {
    use cellix_render::{FontMeasure, Rasterizer, Rgb, SoftwareRasterizer, UNIT};
    let dir = tempfile::tempdir().unwrap();
    // A capital's height and a tail in one name.
    let file = dir.path().join("happy.rs");
    std::fs::write(&file, "fn main() {}\n").unwrap();
    for (wide, tall, set, desktop) in [
        (16, 50, 36, true),
        (17, 50, 36, false),
        (19, 56, 40, false),
        (17, 54, 36, false),
    ] {
        let mut app = agents_at(150, 44);
        app.set_measure(std::rc::Rc::new(
            FontMeasure::new(wide, tall).with_type_row(set),
        ));
        app.view.direct_desktop = desktop;
        app.open(&file).unwrap();
        app.run(Command::Layout(2));
        let mut grid = Grid::new(150, 44, app.background());
        grid.roomy = true;
        app.draw_agents_header(&mut grid);
        let image = (SoftwareRasterizer::new(wide, tall).unwrap())
            .with_type_row(set)
            .row(&grid, 0);
        let row: Vec<&Paint> = grid.paint_on_row(0).collect();
        let mut seen = 0;
        for (at, paint) in row.iter().enumerate() {
            let Paint::Text { text, x, color, .. } = paint else {
                continue;
            };
            let count = text.parse::<usize>().is_ok();
            if text != "happy.rs" && !count {
                continue;
            }
            let Some(Paint::Panel {
                fill: Some(fill), ..
            }) = (row[..at].iter().rev()).find(|p| matches!(p, Paint::Panel { .. }))
            else {
                panic!("{text} has no chip");
            };
            seen += 1;
            let pixel = |x: usize, y: usize| {
                let i = (y * image.width + x) * 3;
                Rgb(image.rgb[i], image.rgb[i + 1], image.rgb[i + 2])
            };
            let left = (*x as f32 * wide as f32 / UNIT as f32) as usize;
            let right = left + wide * if count { 1 } else { 5 };
            // The chip's own height, in a column of it before the words.
            let chip: Vec<usize> = (0..image.height)
                .filter(|y| pixel(left - 4, *y) == *fill)
                .collect();
            // More than half way from the chip's colour to the words'.
            let far = |a: Rgb, b: Rgb| {
                i32::from(a.0.abs_diff(b.0))
                    + i32::from(a.1.abs_diff(b.1))
                    + i32::from(a.2.abs_diff(b.2))
            };
            let ink: Vec<usize> = (chip[0]..=chip[chip.len() - 1])
                .filter(|y| {
                    (left..right).any(|x| far(pixel(x, *y), *fill) * 2 > far(*color, *fill))
                })
                .collect();
            let above = ink[0] - chip[0];
            let below = chip[chip.len() - 1] - ink[ink.len() - 1];
            assert!(
                above.abs_diff(below) <= 1 && above.min(below) >= if count { 6 } else { 8 },
                "{text}: {above} over and {below} under at {wide}x{tall}"
            );
        }
        assert_eq!(seen, 2, "the file and the count at {wide}x{tall}");
    }
}

/// The header's words on the left stand on the line of Files and Changes on the right, by the
/// feet of their first letters as drawn, in Desktop's pixels and in terminals': raised for their
/// chip, those stood 1 px higher (found in 0.41's scenes).
#[cfg(all(test, unix))]
#[test]
fn the_headers_words_stand_on_one_line_in_every_measure() {
    use cellix_render::{FontMeasure, Rasterizer, SoftwareRasterizer, UNIT};
    for (wide, tall, set, desktop) in [
        (16, 50, 36, true),
        (17, 50, 36, false),
        (19, 56, 40, false),
        (17, 54, 36, false),
    ] {
        let mut app = agents_at(150, 44);
        app.set_measure(std::rc::Rc::new(
            FontMeasure::new(wide, tall).with_type_row(set),
        ));
        app.view.direct_desktop = desktop;
        app.run(Command::Layout(2));
        let mut grid = Grid::new(150, 44, app.background());
        grid.roomy = true;
        app.draw_agents_header(&mut grid);
        let image = (SoftwareRasterizer::new(wide, tall).unwrap())
            .with_type_row(set)
            .row(&grid, 0);
        let mut feet = Vec::new();
        for paint in grid.paint_on_row(0) {
            let Paint::Text { text, x, color, .. } = paint else {
                continue;
            };
            if !["AGENTS", "layout", "Files", "Changes"]
                .iter()
                .any(|word| text.starts_with(word))
            {
                continue;
            }
            let left = (*x as f32 * wide as f32 / UNIT as f32) as usize;
            let pixel = |x: usize, y: usize| {
                let i = (y * image.width + x) * 3;
                [image.rgb[i], image.rgb[i + 1], image.rgb[i + 2]]
            };
            let far = |a: [u8; 3], b: [u8; 3]| -> i32 {
                (a.iter().zip(b))
                    .map(|(a, b)| i32::from(a.abs_diff(b)))
                    .sum()
            };
            let under = pixel(left.saturating_sub(4), image.height / 2);
            let ink = [color.0, color.1, color.2];
            // Its first letter, which has no tail.
            let foot = (0..image.height)
                .rev()
                .find(|y| {
                    (left..left + wide / 2).any(|x| far(pixel(x, *y), under) * 2 > far(ink, under))
                })
                .expect("its first letter is drawn");
            feet.push((text.clone(), foot));
        }
        assert_eq!(feet.len(), 4, "{feet:?} at {wide}x{tall}");
        assert!(
            feet.iter().all(|(_, foot)| *foot == feet[0].1),
            "{feet:?} at {wide}x{tall}"
        );
    }
}

#[cfg(all(test, unix))]
#[test]
fn pane_buttons_end_where_the_headers_layout_icon_does() {
    for width in [96, 190] {
        let app = agents_at(width, 44);
        let menu = app.layouts_button();
        for (g, r) in app.group_rects() {
            if r.right() == width {
                let (plus, zoom) = app.pane_buttons(g, r);
                let last = zoom.unwrap_or(plus);
                assert_eq!(last.x, menu.x, "same cell at {width}");
            }
        }
    }
}

#[cfg(all(test, unix))]
#[test]
fn stacked_panes_keep_one_gap_down_as_across() {
    let mut app = agents_at(96, 46);
    in_pixels(&mut app);
    let shown = app.group_rects();
    let (g, r) = shown.iter().min_by_key(|(_, r)| r.y).copied().unwrap();
    let all: Vec<Rect> = shown.iter().map(|(_, r)| *r).collect();
    let extra = groups::gap_below(r, &all, &*app.view.measure);
    // A row is 36 px and a column 17: the sheet takes the rest of the row.
    assert!(
        (extra - (1. - 17. / 36.)).abs() < 0.01,
        "{extra} for group {g}"
    );
    let (_, last) = shown.iter().max_by_key(|(_, r)| r.y).copied().unwrap();
    assert_eq!(groups::gap_below(last, &all, &*app.view.measure), 0.);
}

#[test]
fn layout_thumbnails_leave_room_inside_the_selected_menu_row() {
    // The selection wash stands 39 px tall in the tour's 50 px row.
    for index in 0..3 {
        let mut grid = Grid::new(8, 1, Style::default());
        let miniature = miniature(builtin_cuts(index), index == 2);
        miniature.draw(&mut grid, 1., 0., Style::default());
        assert!(!grid.paint.is_empty());
        for piece in &grid.paint {
            let cellix_render::Paint::Panel { bounds, .. } = piece else {
                panic!()
            };
            let (top, height) = cellix_render::stood(bounds.y, bounds.h, 50., 36.);
            assert!(
                top.round() >= 13. && (top + height).round() <= 37.,
                "{index}: {bounds:?}"
            );
        }
    }
}

#[test]
#[cfg_attr(not(unix), ignore = "the test session needs a Unix shell")]
fn desktop_keeps_the_agents_list_beside_the_panes_in_the_agents_layout() {
    // Desktop's sidebar lists workspaces, not agents: with the list's room given to the panes,
    // the person saw four panes and no way to their agents (to-do #129). Desktop's workspace
    // draws the list itself where the terminal's Workspaces layer draws it.
    #[cfg(unix)]
    {
        let mut app = agents_at(130, 44);
        let width = app.view.size.0;
        let terminal = app.dock_area().unwrap();
        assert_eq!(terminal.x, RAIL);
        assert!(!app.own_rail(), "the terminal's Workspaces layer draws it");
        app.view.desktop = true;
        app.view.direct_desktop = true;
        assert!(app.own_rail());
        // Narrower beside Desktop's own sidebar, and the panes take the rest.
        let rail = app.agents_rail();
        assert!(rail >= RAIL_LEAST && rail < terminal.x, "{rail}");
        let desktop = app.dock_area().unwrap();
        assert_eq!((desktop.x, desktop.right()), (rail, terminal.right()));
        let groups = app.group_rects();
        assert_eq!(groups.len(), 4);
        assert!(groups.iter().all(|(_, r)| r.x >= app.agents_rail()));
        assert!(groups.iter().any(|(_, r)| r.right() == width));
    }
}
