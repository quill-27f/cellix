//! Side pane partitions. Each cut divides an existing rectangle and appends its new half.
use super::*;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Cut {
    parent: usize,
    right: bool,
    percent: u16,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Splits {
    pub(super) layout: usize,
    #[serde(skip)]
    pub(super) initial: Option<usize>,
    pub(super) agents_view: bool,
    cuts: Vec<Cut>,
    tabs: BTreeMap<String, usize>,
    front: BTreeMap<usize, String>,
    zoom: bool,
    #[serde(skip)]
    target: Option<usize>,
}
pub(super) fn key(s: &Session) -> String {
    s.kept_as()
        .unwrap_or_else(|| format!("local-{}", s.local_id))
}
pub(super) fn drop_label(side: Option<bool>) -> &'static str {
    match side {
        Some(true) => "Split Right",
        Some(false) => "Split Down",
        None => "Move to Split",
    }
}
impl Splits {
    pub(crate) fn group(&self, s: &Session) -> usize {
        self.tabs.get(&key(s)).copied().unwrap_or(0)
    }
    pub(super) fn replace(&mut self, old: String, s: &Session) {
        if let Some(g) = self.tabs.remove(&old) {
            self.tabs.insert(key(s), g);
            if self.front.get(&g) == Some(&old) {
                self.front.insert(g, key(s));
            }
        }
    }
    /// A chosen layout owns its empty slots. A split made by dragging a tab
    /// in the single-strip view lasts only as long as that tab group does.
    pub(crate) fn keeps_slots(&self) -> bool {
        self.layout != 0 && !self.cuts.is_empty()
    }
    pub(crate) fn remove(&mut self, s: &Session) {
        let k = key(s);
        if let Some(g) = self.tabs.remove(&k) {
            if self.front.get(&g) == Some(&k) {
                self.front.remove(&g);
            }
            if !self.keeps_slots() {
                self.collapse(g);
            } else if !self.tabs.values().any(|v| *v == g) {
                self.zoom = false;
            }
        }
    }
    fn collapse(&mut self, g: usize) {
        if self.cuts.is_empty() || self.tabs.values().any(|v| *v == g) {
            return;
        }
        // Promote the sibling, retaining any cuts made within it.
        let child = self
            .cuts
            .iter()
            .rposition(|c| c.parent == g)
            .map_or(g, |i| i + 1);
        if child == 0 || child > self.cuts.len() {
            return;
        }
        let parent = self.cuts.remove(child - 1).parent;
        let map = |i: usize| {
            if i == child {
                parent
            } else {
                i - usize::from(i > child)
            }
        };
        for cut in &mut self.cuts {
            cut.parent = map(cut.parent)
        }
        for v in self.tabs.values_mut() {
            *v = map(*v)
        }
        self.front.remove(&g);
        self.front = std::mem::take(&mut self.front)
            .into_iter()
            .map(|(i, k)| (map(i), k))
            .collect();
        self.target = None;
        self.zoom = false;
    }
    /// `stacked` lays every cut down, in halves, for a width too narrow for panes side by
    /// side: the groups keep their numbers, and stand one above another.
    fn rectangles(&self, area: Rect, stacked: bool) -> (Vec<Rect>, Vec<Rect>) {
        let mut cells = vec![area];
        let mut lines = vec![];
        for c in self.cuts.iter().take(3) {
            let Some(a) = cells.get_mut(c.parent) else {
                break;
            };
            let whole = *a;
            let right = c.right && !stacked;
            let span = if right { a.w } else { a.h };
            let min = if right { 12 } else { 4 };
            if span < 2 * min + 1 {
                return (vec![area], vec![]);
            }
            let percent = if stacked { 50 } else { c.percent };
            let n = ((span as u32 * percent as u32 / 100) as u16).clamp(min, span - min - 1);
            let mut b = whole;
            if right {
                a.w = n;
                b.x += n + 1;
                b.w -= n + 1;
            } else {
                a.h = n;
                b.y += n + 1;
                b.h -= n + 1;
            }
            lines.push(whole);
            cells.push(b);
        }
        (cells, lines)
    }
}
impl App {
    pub(super) fn current_splits(&self) -> Splits {
        let mut s = self.dock.splits.clone();
        if s.cuts.is_empty() {
            s.tabs.clear();
            s.front.clear();
            return s;
        }
        let live: std::collections::BTreeSet<_> = self
            .dock
            .sessions
            .iter()
            .filter(|s| s.tabbed)
            .map(key)
            .collect();
        s.tabs.retain(|k, _| live.contains(k));
        s.front.retain(|_, k| live.contains(k));
        {
            for session in self.dock.sessions.iter().filter(|s| s.tabbed) {
                s.tabs.entry(key(session)).or_default();
            }
            if let Some(active) = self.dock.session() {
                s.front.insert(s.group(active), key(active));
            }
        }
        s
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
        self.dock.session().map_or(0, |s| self.dock.splits.group(s))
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
        widest.min((self.view.size.0 * 3 / 10).max(RAIL_LEAST))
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
        self.agents_layout() && a.w < 2 * PANE_LEAST + 1
    }
    /// Columns between a pane's border and its program at either side: the side pane's
    /// one, the border's own column, or as many as keep `PROGRAM_AIR` pixels where a
    /// column is narrower, so the air is the same in a terminal of any cell size.
    fn program_air(&self) -> u16 {
        let col = self.view.measure.cell_pixels().map_or(0, |(w, _)| w as u16);
        if col == 0 {
            1
        } else {
            PROGRAM_AIR.div_ceil(col).max(1)
        }
    }
    /// Where a pane's program is drawn and sized: under the strip, and in the agents layout
    /// the same air in from the border at the right as at the left, so its rules and prompt
    /// keep clear of it.
    pub(super) fn program_rect(&self, r: Rect) -> Rect {
        let air = self.program_air();
        if self.agents_layout() && r.w > 2 * air + 2 {
            Rect::new(r.x + air, r.y + 1, r.w - 2 * air, r.h.saturating_sub(1))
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
        let line = measures::line_pixels(measure);
        let air = ((f32::from(PROGRAM_AIR) + line) / col as f32 + SHEET_EDGE).ceil() as u16;
        if r.w > 2 * air + 2 { air.max(1) } else { 1 }
    }
    /// Rows past a pane's last that its sheet takes: what the line between it and the pane
    /// under it has beyond one column's width in pixels, so the gap is the same down as across.
    fn gap_below(&self, r: Rect, groups: &[(usize, Rect)]) -> f32 {
        let Some((col, row)) = self.view.measure.cell_pixels() else {
            return 0.;
        };
        let under = groups
            .iter()
            .any(|(_, o)| o.y == r.bottom() + 1 && o.x < r.right() && r.x < o.right());
        if !under || row == 0 {
            return 0.;
        }
        (1. - col as f32 / row as f32).max(0.)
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
        if g > s.cuts.len() || i >= self.dock.sessions.len() {
            return;
        }
        let k = key(&self.dock.sessions[i]);
        let old = s.group(&self.dock.sessions[i]);
        for tab in self.dock.sessions.iter().filter(|v| v.tabbed) {
            s.tabs.entry(key(tab)).or_default();
        }
        let dest = if let Some(right) = side {
            if s.cuts.len() >= 3 {
                return;
            }
            s.cuts.push(Cut {
                parent: g,
                right,
                percent: 50,
            });
            s.cuts.len()
        } else {
            g
        };
        if old == g && side.is_some() && s.tabs.values().filter(|v| **v == old).count() == 1 {
            // Keep a sole session running in place and offer the empty half for a new tab.
            s.target = Some(dest);
        } else {
            s.tabs.insert(k.clone(), dest);
            s.front.insert(dest, k);
            s.collapse(old);
        }
        s.zoom = false;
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
    pub(super) fn session_menu(&mut self, i: usize, x: u16, y: u16) {
        let g = self.dock.splits.group(&self.dock.sessions[i]);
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
            .filter(|(_, s)| s.tabbed && self.dock.splits.group(s) == g)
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
    /// The + and, with a session shown, the button that maximizes its pane, each a
    /// three-column cell. They stand from the row's right end, as the side pane's
    /// buttons do, so an empty pane's + takes the last place.
    fn pane_buttons(&self, g: usize, r: Rect) -> (Rect, Option<Rect>) {
        // The icon at the right end stands where the header's layouts icon does.
        let last = self.strip_end(r).saturating_sub(ACTION_WIDTH + 2);
        if self.visible_tab(g).is_some() {
            (
                Rect::new(last - 3, r.y, 3, 1),
                Some(Rect::new(last, r.y, 3, 1)),
            )
        } else {
            (Rect::new(last, r.y, 3, 1), None)
        }
    }
    fn strip_end(&self, r: Rect) -> u16 {
        self.pane_actions()
            .into_iter()
            .map(|(cell, ..)| cell)
            .find(|cell| cell.y == r.y && cell.x >= r.x + 12 && cell.x < r.right())
            .map_or(r.right(), |cell| cell.x)
    }
    fn group_tabs(&self, g: usize, r: Rect) -> Vec<(usize, Rect)> {
        let mut tabs = self.members(g);
        // The tabs end a column short of the +, and a chevron's two columns before that.
        let mut room = self.pane_buttons(g, r).0.x.saturating_sub(r.x + 2);
        if tabs.len() > 1 && room / (tabs.len() as u16) < 8 {
            tabs = self.visible_tab(g).into_iter().collect();
            room = room.saturating_sub(2);
        }
        let limit = room / tabs.len().max(1) as u16;
        let mut x = r.x + 1;
        // Reserve room for the state and close marks even when idle, so the
        // hit regions stay put as a session gains focus or starts working.
        let names = self.dock.session_names();
        tabs.into_iter()
            .map(|i| {
                let text = self.view.measure.width(&names[i].0, Font::default());
                let context = if self.dock.sessions[i].context().is_some() {
                    5
                } else {
                    0
                };
                let width = (text.ceil() as u16)
                    .saturating_add(11 + context)
                    .clamp(18, 28)
                    .min(limit);
                let tab = Rect::new(x, r.y, width, 1);
                x += width;
                (i, tab)
            })
            .collect()
    }
    // A close button belongs only to the focused tab. Keep the same hit area
    // while drawing and handling the press, before the click changes focus.
    fn split_close(&self, i: usize, t: Rect) -> Option<Rect> {
        (t.w >= 18 && self.dock.focused && self.dock.active == Some(i))
            .then(|| Rect::new(t.right() - 3, t.y, 2, 1))
    }

    fn draw_group_tab(
        &self,
        grid: &mut Grid,
        i: usize,
        t: Rect,
        shown: bool,
        focused: bool,
        alone: bool,
    ) {
        use crate::dock::{draw_mark_in, elide_name, icon_colour, initial, tab_icon};
        if t.w == 0 {
            return;
        }
        let theme = &self.view.theme;
        let measure = self.view.measure.as_ref();
        let front = focused && shown;
        let hovered = self.view.hover.is_some_and(|(x, y)| t.contains(x, y));
        let style = Style {
            fg: if front || hovered {
                theme.text.fg
            } else {
                theme.tab_behind()
            },
            ..theme.sidebar
        };
        let style = if front && measure.in_cells() {
            cellix_components::console::selected(style, theme.accent)
        } else {
            style
        };
        if front {
            crate::dock::front_tab(grid, t, theme, measure.in_cells());
        }
        let session = &self.dock.sessions[i];
        let label = self.dock.session_label(i);
        let icon = session.icon();
        let color = if session.exited {
            theme.disabled
        } else {
            icon_colour(icon, theme)
        };
        let mark = session.mark().filter(|_| t.w >= 6);
        let close = self.split_close(i, t);
        let end = close.map_or(t.right() - 1, |r| r.x);
        let start = t.x + if t.w >= 8 { 4 } else { 1 };
        let icon_cell = t.x + u16::from(t.w > 2);
        tab_icon(
            grid,
            (icon, color, initial(icon, &label)),
            (icon_cell as f32 + 0.9, icon_cell),
            t.y,
            style,
        );
        // A helper's tab starts with its lead's colour.
        if let Some(slot) = crate::team_core::lead_over(&self.dock.sessions, i).filter(|_| t.w >= 6)
        {
            let at = (t.x as f32 + 0.5, t.x);
            crate::agents::lead_bar(grid, at, t.y, slot, (measure, theme), style);
        }
        let idle = mark.is_none()
            && t.w >= 6
            && !session.exited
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
            let context = session.context().filter(|s| {
                measure.width(&label, Font::default()) + measure.width(s, small) + 1.5
                    <= f32::from(stop - start)
            });
            if let Some(percent) = context.as_deref() {
                stop = stop.saturating_sub(measure.width(percent, small).ceil() as u16 + 1);
            }
            let title = elide_name(&label, (stop - start) as f32, measure);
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
                crate::dock::MARK_SIZE,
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

    pub(super) fn draw_groups(&self, grid: &mut Grid, record: crate::rows_shown::Record) -> bool {
        let groups = self.group_rects();
        if groups.is_empty() {
            return false;
        }
        let theme = &self.view.theme;
        let area = self.dock_area().unwrap();
        let agents = self.agents_layout();
        grid.fill(area, theme.activity);
        for &(g, r) in &groups {
            grid.fill(r, theme.sidebar);
            let shown = self.visible_tab(g);
            let focused = g == self.focus_group() && self.dock.focused;
            let screen = self.program_rect(r);
            if let Some(i) = shown {
                if self.dock.active == Some(i) {
                    self.draw_pane_view(grid, (r, screen, screen), record);
                    self.note_answers_drawn(screen, record);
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

            // Terminal redraws can cover paint at the boundary of the first row.
            // Put the strip rule, active underline and sheet edges on top of them.
            grid.hairline(
                Bounds::cells(r.x as f32, r.y as f32 + 1., r.w as f32, 0.),
                theme.border,
            );
            let tabs = self.group_tabs(g, r);
            let tabs_alone = self.members(g).len() == 1;
            let quiet = Style {
                fg: theme.tab.fg,
                ..theme.sidebar
            };
            if tabs.len() < self.members(g).len() {
                let x = self.pane_buttons(g, r).0.x - 3;
                grid.label(x, r.y, "⌄", quiet, x + 2);
            }
            for (i, t) in tabs {
                self.draw_group_tab(grid, i, t, Some(i) == shown, focused, tabs_alone);
            }
            let (plus, zoom) = self.pane_buttons(g, r);
            let hover = self.view.hover;
            let on = |cell: Rect| hover.is_some_and(|(x, y)| cell.contains(x, y));
            // The + the side pane's tab row draws: a bigger plus sign, a chip under the pointer.
            let font = Font {
                size: 125,
                ..Default::default()
            };
            let wide = self.view.measure.width("+", font);
            let middle = plus.x as f32 + plus.w as f32 / 2.0;
            if on(plus) {
                let chip = crate::dock::ACTION_PILL.0;
                crate::measures::bar_chip(
                    grid,
                    (middle - chip / 2.0, r.y, chip),
                    (16, theme.row_hover),
                    self.view.measure.as_ref(),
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
                    let chip = crate::dock::ACTION_PILL.0;
                    let at = cell.x as f32 + cell.w as f32 / 2.0 - chip / 2.0;
                    crate::measures::bar_chip(
                        grid,
                        (at, r.y, chip),
                        (30, theme.row_hover),
                        self.view.measure.as_ref(),
                    );
                }
                let fg = if on(cell) {
                    theme.text.fg
                } else {
                    theme.gutter.fg
                };
                crate::toolbar::draw_icon(
                    grid,
                    (
                        if self.dock.splits.zoom {
                            Icon::Minimize
                        } else {
                            Icon::Maximize
                        },
                        crate::dock::ACTION_ICON,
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
                let width = self.view.measure.width(label, Font::default());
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
            if agents {
                let line = if focused { theme.accent } else { theme.border };
                // Panes stand one gap apart down as across: the row between them is more
                // than a column is wide, so each takes back what's more.
                let extra = self.gap_below(r, &groups);
                if extra > 0. {
                    grid.exact_fill(
                        Bounds::cells(r.x as f32, r.bottom() as f32, r.w as f32, extra),
                        theme.sidebar.bg,
                    );
                }
                let sheet = Bounds::cells(r.x as f32, r.y as f32, r.w as f32, r.h as f32 + extra);
                sheet_edge(grid, sheet, theme.activity.bg, line);
            } else {
                if r.x > area.x {
                    grid.hairline(
                        Bounds::cells(r.x as f32 - 0.5, r.y as f32, 0., r.h as f32),
                        theme.border,
                    );
                    grid.tag_since(
                        grid.painted_so_far() - 1,
                        cellix_render::RegionKind::Sash { across: false },
                        Bounds::cells(r.x as f32 - 1., r.y as f32, 1., r.h as f32),
                        cellix_render::region::key((r.x, r.y, false)),
                    );
                }
                if r.y > area.y {
                    grid.hairline(
                        Bounds::cells(r.x as f32, r.y as f32 - 0.5, r.w as f32, 0.),
                        theme.border,
                    );
                    grid.tag_since(
                        grid.painted_so_far() - 1,
                        cellix_render::RegionKind::Sash { across: true },
                        Bounds::cells(r.x as f32, r.y as f32 - 1., r.w as f32, 1.),
                        cellix_render::region::key((r.x, r.y, true)),
                    );
                }
                if focused {
                    grid.panel(
                        Bounds::cells(r.x as f32 + 1., r.y as f32, (r.w - 1) as f32, 0.07),
                        0,
                        Some(theme.accent),
                        None,
                    );
                }
            }
            if focused && self.view.measure.in_cells() {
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
        let (g, r) = groups.into_iter().find(|(_, r)| r.contains(x, y))?;
        if self.docked() || self.view.in_pane {
            return None;
        }
        let other = g != self.dock.splits.group(self.dock.sessions.get(i)?);
        if y > r.y && self.dock.splits.cuts.len() < 3 {
            if y >= r.bottom() - r.h / 4 {
                return Some(Landing::Group(g, Some(false)));
            }
            if x >= r.right() - r.w / 4 {
                return Some(Landing::Group(g, Some(true)));
            }
        }
        other.then_some(Landing::Group(g, None))
    }
    pub(super) fn draw_group_drop(&self, grid: &mut Grid, g: usize, side: Option<bool>) {
        if let Some(mut r) = self
            .group_rects()
            .into_iter()
            .find(|(i, _)| *i == g)
            .map(|(_, r)| r)
            .or_else(|| self.dock_area())
        {
            match side {
                Some(true) => {
                    r.x += r.w / 2;
                    r.w /= 2
                }
                Some(false) => {
                    r.y += r.h / 2;
                    r.h /= 2
                }
                _ => {}
            }
            if self.view.measure.in_cells() {
                grid.set_style(r, |style| Style {
                    bg: self.view.theme.selection,
                    ..style
                });
            }
            grid.wash(
                Bounds::cells(r.x as f32, r.y as f32, r.w as f32, r.h as f32),
                28,
                (self.view.theme.accent, DROP_WASH),
                Some(self.view.theme.accent),
            );
            let label = drop_label(side);
            let width = self.view.measure.width(label, Font::default());
            let x = r.x as f32 + ((r.w as f32 - width) / 2.).max(0.);
            let cell = r.x + r.w.saturating_sub(label.len() as u16) / 2;
            grid.label_at(
                x,
                cell,
                r.y + r.h / 2,
                label,
                self.view.theme.text,
                r.right(),
                100,
            );
        }
    }
}

pub(crate) use cellix_components::settings_page::Miniature;

/// The miniature of a layout cut as `cuts`, beside the file unless it's the agents' own.
fn miniature(cuts: Vec<Cut>, agents: bool) -> Miniature {
    let pane = if agents {
        Rect::new(0, 0, 100, 100)
    } else {
        Rect::new(65, 0, 35, 100)
    };
    let (panes, _) = Splits {
        cuts,
        ..Default::default()
    }
    .rectangles(pane, false);
    Miniature {
        panes,
        file: (!agents).then_some(Rect::new(0, 0, 64, 100)),
    }
}

fn builtin_cuts(i: usize) -> Vec<Cut> {
    let cut = |parent, right| Cut {
        parent,
        right,
        percent: 50,
    };
    match i {
        1 => vec![cut(0, false)],
        2 => vec![cut(0, false), cut(0, true), cut(1, true)],
        _ => vec![],
    }
}
const BUILTINS: [&str; 3] = ["Code and agent", "Code and agents", "Agents"];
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
        let mut items = vec![MenuItem::heading("LAYOUTS")];
        let builtins = BUILTINS.iter().enumerate().map(|(i, name)| {
            let detail = match i {
                1 => Some("2 splits".to_owned()),
                2 => Some("the grid, as herdr".to_owned()),
                _ => None,
            };
            (name.to_string(), miniature(builtin_cuts(i), i == 2), detail)
        });
        let saved = self.library().saved.into_iter().map(|s| {
            let detail = match s.launches.len() {
                0 => None,
                1 => Some("1 session".to_owned()),
                n => Some(format!("{n} sessions")),
            };
            (s.name, miniature(s.cuts, s.agents_view), detail)
        });
        for (i, (name, mini, detail)) in builtins.chain(saved).enumerate() {
            if i == BUILTINS.len() {
                items.push(MenuItem::heading("YOURS").after_rule())
            }
            let mut item = MenuItem::new(name, MenuAction::Run(Command::Layout(i)));
            item.layout_preview = Some((mini, self.dock.splits.layout == i));
            item.detail = detail.map(Into::into);
            items.push(item);
        }
        items.push(
            MenuItem::new("Save Current Layout…", MenuAction::Run(Command::SaveLayout))
                .after_rule(),
        );
        items.push(MenuItem::new(
            "Manage Layouts…",
            MenuAction::Run(Command::ManageLayouts),
        ));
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
                if saved.cuts.len() > 3 || saved.cuts.iter().enumerate().any(|(i, c)| c.parent > i)
                {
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
        for (n, session) in self.dock.sessions.iter().filter(|s| s.tabbed).enumerate() {
            let g = if s.agents_view && s.cuts.len() == 3 {
                [0, 2, 1, 3][n.min(3)]
            } else {
                n.min(s.cuts.len())
            };
            s.tabs.insert(key(session), g);
            s.front.entry(g).or_insert_with(|| key(session));
        }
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
            if empty.contains(&g)
                && (program == crate::agents::SHELL.1
                    || crate::agents::AGENTS.iter().any(|a| a.1 == program)
                    || self
                        .agents
                        .installed_agents()
                        .iter()
                        .any(|o| o.program == program))
            {
                self.dock.splits.target = Some(g);
                self.open_agent(&program);
                self.dock.splits.target = None;
            }
        }
        self.fit_dock();
    }
}

/// The widest the left list goes in the agents layout, and the least it keeps.
pub(crate) const RAIL: u16 = 38;
const RAIL_LEAST: u16 = 26;
/// Columns a pane keeps at the least. Two side by side need twice this, with their line:
/// narrower, the panes stack in one column instead. A grid of 55-column panes still beats
/// strips of nine rows, where a permission prompt doesn't fit.
pub(crate) const PANE_LEAST: u16 = 40;
/// Pixels of air between a pane's border and its program, at either side: a column of the
/// tour's 17 px terminal, which the side pane's terminal has.
const PROGRAM_AIR: u16 = 16;

enum HeaderAction {
    Layouts,
    File { name: String, dirty: bool },
    Changes(String),
    Files,
}

impl App {
    pub(crate) fn agents_layout(&self) -> bool {
        self.dock.splits.agents_view
            && self.view.maximized == Some(Maximized::Pane)
            && self.dock.open
            && !self.docked()
            && !self.view.in_pane
            && self.view.size.1 >= 12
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
        Rect::new(self.view.size.0 - ACTION_WIDTH - 2, 0, ACTION_WIDTH, 1)
    }

    /// Place actions from the right, with a column between adjacent targets.
    /// The file takes only its displayed width, and no space at all if absent.
    fn header_buttons(&self) -> Vec<(Rect, HeaderAction)> {
        let menu = self.layouts_button();
        let mut items = vec![(menu, HeaderAction::Layouts)];
        let mut end = menu.x - 1;
        if let Some((name, dirty)) = self.layout_file() {
            let dot = if dirty { 2 } else { 0 };
            let font = Font {
                size: 91,
                ..Font::default()
            };
            let name = crate::context::elide_in(
                &name,
                (18 - dot) as f32,
                font,
                self.view.measure.as_ref(),
            );
            let width = self.view.measure.width(&name, font).ceil() as u16 + dot + 2;
            let file = Rect::new(end - width, 0, width, 1);
            items.push((file, HeaderAction::File { name, dirty }));
            end = file.x - 1;
        }
        let count = self.source.entries.len().to_string();
        // Changes has an icon, its label, a gap and a padded count.
        let width = 11 + count.len() as u16;
        let changes = Rect::new(end - width, 0, width, 1);
        let files = Rect::new(changes.x - 8, 0, 7, 1);
        let reserved = if self.view.direct_desktop { 0 } else { RAIL };
        if files.x >= reserved + 14 {
            items.push((changes, HeaderAction::Changes(count)));
            items.push((files, HeaderAction::Files));
        }
        items
    }
    pub(super) fn draw_agents_header(&self, grid: &mut Grid) {
        let theme = &self.view.theme;
        let dim = theme.activity;
        let strong = Style {
            fg: theme.text.fg,
            bold: true,
            ..dim
        };
        let buttons = self.header_buttons();
        let name = file_name_of(self.workspace.root());
        let live = self.dock.sessions.iter().filter(|s| !s.exited);
        let (tabs, helpers): (Vec<_>, Vec<_>) = live.partition(|s| s.tabbed);
        let text_end = buttons.last().unwrap().0.x - 2;
        // Its helpers too: "1 sessions" stood over nine running (to-do #129).
        let suffix = if text_end >= self.agents_rail() + 28 {
            let mut said = match tabs.len() {
                1 => " · 1 session".to_string(),
                n => format!(" · {n} sessions"),
            };
            match helpers.len() {
                0 => {}
                1 => said.push_str(" · 1 helper"),
                n => said.push_str(&format!(" · {n} helpers")),
            }
            said
        } else {
            String::new()
        };
        let rail = self.agents_rail();
        // Desktop's list is this workspace's own, and the title stands over it.
        let title = if self.own_rail() { 2 } else { rail + 2 };
        // What it is then starts where the panes' words do, as the title starts where the
        // list's do.
        let start = if self.own_rail() { rail + 2 } else { rail + 10 };
        let prefix = if text_end.saturating_sub(start) >= 28 {
            "layout · "
        } else {
            ""
        };
        let fixed = (prefix.chars().count() + suffix.chars().count()) as u16;
        let room = text_end.saturating_sub(start + fixed);
        let name = crate::context::elide(&name, room as f32, self.view.measure.as_ref());
        // Where the folder's name has no room left, what follows it starts the line, without
        // the dot that stood between them.
        let said = if name.is_empty() || name == "…" {
            format!("{prefix}{}", suffix.trim_start_matches(" · "))
        } else {
            format!("{prefix}{name}{suffix}")
        };
        // The names, their marks with them, stand on one line, raised so the file's, tails and all, stands in the
        // middle of its chip in whatever pixels it's drawn with: Desktop's and a terminal's.
        let rise = if grid.roomy {
            crate::measures::ink_rise(91, self.view.measure.as_ref())
        } else {
            0.0
        };
        // Those on the left stand on that line too, each of its own size.
        let onto = |size: u8| {
            if grid.roomy {
                let measure = self.view.measure.as_ref();
                rise + crate::measures::rise_to(91, measure)
                    - crate::measures::rise_to(size, measure)
            } else {
                0.0
            }
        };
        let (first, then) = (onto(85), onto(89));
        let from = grid.painted_so_far();
        grid.label_at(f32::from(title), title, 0, "AGENTS", strong, start, 85);
        grid.lift_since(from, first);
        let from = grid.painted_so_far();
        grid.label_at(start as f32, start, 0, &said, dim, text_end, 89);
        grid.lift_since(from, then);
        for (cell, action) in buttons {
            match action {
                HeaderAction::Files => {
                    let x = cell.x + 2;
                    let from = grid.painted_so_far();
                    grid.small_glyph(cell.x as f32, 0, Icon::File, dim.fg, "▤", dim);
                    grid.label_at(x as f32, x, 0, "Files", dim, cell.right(), 91);
                    grid.lift_since(from, rise);
                }
                HeaderAction::Changes(count) => {
                    let x = cell.x + 2;
                    let from = grid.painted_so_far();
                    grid.small_glyph(cell.x as f32, 0, Icon::Git, dim.fg, "⎇", dim);
                    grid.label_at(x as f32, x, 0, "Changes", dim, x + 8, 91);
                    grid.lift_since(from, rise);
                    let chip = Style {
                        fg: theme.button_text,
                        bg: if self.view.measure.in_cells() {
                            theme.accent
                        } else {
                            dim.bg
                        },
                        bold: true,
                        ..dim
                    };
                    let font = Font {
                        size: 82,
                        bold: true,
                        ..Font::default()
                    };
                    let count_width = self.view.measure.width(&count, font);
                    let width = count_width.max(1.);
                    let from = f32::from(x + 8);
                    grid.row_chip((from - 0.65, from + width + 0.65), 0, theme.accent);
                    // One digit is narrower than the column its chip keeps for it.
                    let first = from + (width - count_width) / 2.;
                    // Digits have no tails: a capital's height in the middle, as a button's.
                    let from = grid.painted_so_far();
                    grid.label_at(first, x + 8, 0, &count, chip, cell.right(), 82);
                    grid.centre_span_since(from);
                }
                HeaderAction::File { name, dirty } => {
                    let x = cell.x + 1;
                    let at = x + if dirty { 2 } else { 0 };
                    grid.chip(cell.x as f32, 0, cell.w as f32, theme.row_active);
                    // Letters are narrower than their columns: what the chip holds stands in
                    // its middle, never closer to its start than a column.
                    let font = Font {
                        size: 91,
                        ..Font::default()
                    };
                    let holds = f32::from(at - x) + self.view.measure.width(&name, font);
                    let air = ((f32::from(cell.w) - holds) / 2.).max(1.);
                    let first = f32::from(cell.x) + air;
                    if dirty {
                        grid.dot(first, 0, 0.65, theme.git_modified, dim);
                    }
                    let from = grid.painted_so_far();
                    grid.label_at(
                        first + f32::from(at - x),
                        at,
                        0,
                        &name,
                        Style {
                            fg: theme.text.fg,
                            ..dim
                        },
                        cell.right() - 1,
                        91,
                    );
                    grid.lift_since(from, rise);
                }
                HeaderAction::Layouts => self.draw_header_icon(grid, cell, Icon::Layout, dim),
            }
        }
    }
    pub(super) fn press_agents_header(&mut self, x: u16) {
        let Some((_, action)) = self
            .header_buttons()
            .into_iter()
            .find(|(cell, _)| cell.contains(x, 0))
        else {
            return;
        };
        if matches!(action, HeaderAction::Layouts) {
            self.layout_menu();
            return;
        }
        self.select_layout(1);
        self.dock.focused = false;
        self.leave_review(super::Until::Asked);
        if matches!(action, HeaderAction::Files) {
            self.show_explorer();
            self.view.show_sidebar = true;
        }
        if matches!(action, HeaderAction::Changes(_)) {
            self.show_explorer();
            self.run_here(Command::ShowSourceControl)
        }
    }
}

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
    pub(super) fn write_library(&mut self, lib: &Library) -> bool {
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
        if let Err(e) = write() {
            self.say(format!("Could not save layouts: {e}"));
            false
        } else {
            true
        }
    }
    pub(crate) fn save_layout(&mut self, name: &str, start: bool, default: bool) {
        if name.is_empty()
            || self
                .layout_names()
                .iter()
                .any(|n| n.eq_ignore_ascii_case(name))
        {
            self.say("Choose a new layout name");
            return;
        }
        let mut lib = self.library();
        let index = 3 + lib.saved.len();
        let s = &self.dock.splits;
        let launches = self
            .dock
            .sessions
            .iter()
            .filter(|v| start && v.tabbed && !v.browser)
            .filter_map(|v| {
                let program = if v.shell {
                    crate::agents::SHELL.1
                } else if let Some(p) = crate::agents::program_of(&v.name) {
                    p
                } else {
                    &self
                        .agents
                        .installed_agents()
                        .iter()
                        .find(|o| o.name == v.name)?
                        .program
                };
                Some((s.group(v), program.to_string()))
            })
            .collect();
        lib.saved.push(Saved {
            name: name.into(),
            cuts: s.cuts.clone(),
            width: self.dock.width,
            height: self.dock.height,
            under: self.dock.under,
            agents_view: s.agents_view,
            launches,
        });
        if default {
            lib.default = index
        }
        if self.write_library(&lib) {
            self.dock.splits.layout = index;
            self.refresh_layouts();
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
            if self.write_library(&lib) {
                self.dock.splits.layout = after(self.dock.splits.layout);
            }
        } else {
            lib.default = i;
            self.write_library(&lib);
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
            self.write_library(&lib);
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
            first.w >= PANE_LEAST,
            "each pane keeps {PANE_LEAST} columns: {}",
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
            app.draw_group_tab(&mut grid, 0, tab, true, false, true);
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
    let groups = app.group_rects();
    let (g, r) = groups.iter().min_by_key(|(_, r)| r.y).copied().unwrap();
    let extra = app.gap_below(r, &groups);
    // A row is 36 px and a column 17: the sheet takes the rest of the row.
    assert!(
        (extra - (1. - 17. / 36.)).abs() < 0.01,
        "{extra} for group {g}"
    );
    let (_, last) = groups.iter().max_by_key(|(_, r)| r.y).copied().unwrap();
    assert_eq!(app.gap_below(last, &groups), 0.);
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
