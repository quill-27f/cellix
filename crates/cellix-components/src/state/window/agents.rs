//! This window's Agents tab: who runs here and what each wants, what can be started, the
//! roles and the worktrees, drawn as today's window draws them (`crate::agents_list`). Its
//! words come from the workspace while the tab is there. A press names the row this window
//! drew, and a menu's rows come back in words, picked by their place.
use cellix_input::Command;
use cellix_render::{Grid, Measure, Rect};
use cellix_wire::agents_list::{Menu as Offer, MenuRow, Panel as Shown, Press};
use cellix_wire::state::{Action, ObjectId, SHELL};
use cellix_wire::{Input, Key, MouseKind};

use super::side::Panel;
use super::{Applied, Hit, LinkPick, Out, Replica, SideArea, Window};
use crate::agents_list::{ENDED_ROW, Hit as On, View};
use crate::menu::{Item, Menu};

#[derive(Debug, Default)]
pub(super) struct Part {
    top: usize,
    last: usize,
    /// The rows a press does something on, and the chevrons that fold a lead's helpers.
    places: Vec<(Rect, On)>,
    folds: Vec<(Rect, String)>,
    /// The act that may bring a menu, and where that hangs.
    pub asked: Option<(u64, Hangs)>,
    offer: Option<(Offer, Hangs)>,
}

/// Where a menu opens: at a cell, and whose row it is.
#[derive(Clone, Copy, Debug)]
pub(super) struct Hangs {
    pub at: (u16, u16),
    /// From an agent's row, which stays lit while it's open.
    pub lit: bool,
    /// From New Role…, dropped clear of the row.
    pub drop: bool,
    /// From this program's tab, whose menu has rows of the window's own.
    pub tab: Option<ObjectId>,
    /// From this agent's row: its program, which the window asks a name for.
    pub agent: Option<ObjectId>,
}

impl Part {
    pub(super) fn scroll_to(&mut self, top: usize) {
        self.top = top;
    }

    pub fn points(&self, x: u16, y: u16) -> bool {
        self.places.iter().any(|(place, _)| place.contains(x, y))
    }

    /// Lets go of a menu that hasn't come: nothing asked before this is waited for.
    pub fn forget(&mut self) {
        self.asked = None;
        self.offer = None;
    }

    fn scroll(&mut self, down: bool, by: usize) {
        self.top = if down {
            self.top.saturating_add(by).min(self.last)
        } else {
            self.top.saturating_sub(by)
        };
    }
}

fn items(rows: Vec<MenuRow>, serial: u64, over: &[u16]) -> Vec<Item<LinkPick>> {
    let row = |(at, row): (usize, MenuRow)| {
        let mut path = over.to_vec();
        path.push(at as u16);
        let mut item = if row.heading {
            Item::heading(row.label)
        } else if row.sub.is_empty() {
            let pick = LinkPick::Offered { serial, path };
            Item::new(row.label, pick).when(row.on)
        } else {
            let mut item = Item::submenu("", items(row.sub, serial, &path));
            item.label = row.label.into();
            item
        };
        item.rule = row.rule;
        item.detail = row.detail.map(Into::into);
        item
    };
    rows.into_iter().enumerate().map(row).collect()
}

impl Window {
    /// The Agents tab in front, or closed where it was, as the icon and the command do.
    pub(super) fn toggle_agents(&mut self, replica: &Replica) -> Vec<Out> {
        if self.side.shows(Panel::Agents) {
            return self.close_agents(replica);
        }
        let subscribe = !self.side.has(Panel::Agents);
        self.show_panel(Panel::Agents);
        if subscribe {
            self.act_on(replica, SHELL, Action::WatchAgents(true))
        } else {
            Vec::new()
        }
    }

    pub(super) fn close_agents(&mut self, replica: &Replica) -> Vec<Out> {
        self.side.close(Panel::Agents, &replica.shell.programs);
        self.agents = Part::default();
        self.act_on(replica, SHELL, Action::WatchAgents(false))
    }

    /// The list as Find reads it: its place, its scroll and how far it goes.
    pub(super) fn look_agents(
        &self,
        replica: &Replica,
        area: SideArea,
        measure: &dyn Measure,
        grid: Option<&mut Grid>,
    ) -> Option<(Rect, usize, usize)> {
        let Shown { rows, list } = replica.shell.agents.as_deref()?;
        let screen = area.panel();
        let view = View::new(list, false);
        let (top, last) = (self.agents.top, view.last_top(screen.h, rows));
        if let Some(grid) = grid {
            let shown = (top.min(last), rows.as_slice(), 0.0);
            view.draw(grid, screen, shown, None, (measure, &self.theme));
        }
        Some((screen, top, last))
    }

    pub(super) fn draw_agents(
        &mut self,
        replica: &Replica,
        area: SideArea,
        grid: &mut Grid,
        measure: &dyn Measure,
        clear: bool,
    ) {
        let theme = &self.theme;
        let pane = area.panel();
        grid.fill(pane, theme.sidebar);
        self.agents.places.clear();
        self.agents.folds.clear();
        let Some(Shown { rows, list }) = replica.shell.agents.as_deref() else {
            let (x, y) = (pane.x + 2, pane.y + 1);
            grid.label(x, y, "Loading agents…", theme.sidebar, pane.right());
            return;
        };
        let screen = pane;
        let edge = if measure.in_cells() || area.divider.w == 0 {
            0.0
        } else {
            0.5
        };
        let view = View::new(list, false);
        self.agents.last = view.last_top(screen.h, rows);
        self.agents.top = self.agents.top.min(self.agents.last);
        let shown = (self.agents.top, rows.as_slice(), edge);
        // The row a menu is open for stays lit: the menu takes the pointer.
        let hover = match &self.menu {
            Some(menu) => menu.from,
            None => self.hover.filter(|_| clear),
        };
        view.draw(grid, screen, shown, hover, (measure, theme));
        if clear {
            self.agents.places = (screen.y..screen.bottom())
                .filter_map(|y| {
                    let on = view.hit(screen, y, self.agents.top, rows)?;
                    Some((Rect::new(screen.x, y, screen.w, 1), on))
                })
                .collect();
            self.agents.folds = view.folds.into_inner();
        }
    }

    pub(super) fn agents_input(
        &mut self,
        replica: &mut Replica,
        input: &Input,
        area: SideArea,
    ) -> Option<Vec<Out>> {
        let front = self.side.shows(Panel::Agents);
        match input {
            Input::Mouse {
                kind, x, y, steps, ..
            } => {
                let (x, y) = (x.max(0.) as u16, y.max(0.) as u16);
                if matches!(kind, MouseKind::Left | MouseKind::Middle) {
                    match self.hit(x, y) {
                        Some(Hit::AgentsClose) => return Some(self.close_agents(replica)),
                        Some(Hit::Agents) if *kind == MouseKind::Middle => {
                            return Some(self.close_agents(replica));
                        }
                        Some(Hit::Agents) => {
                            self.show_panel(Panel::Agents);
                            return Some(Vec::new());
                        }
                        _ => {}
                    }
                }
                if !front || !area.panel().contains(x, y) {
                    return None;
                }
                match kind {
                    MouseKind::Left | MouseKind::Right => {
                        let right = *kind == MouseKind::Right;
                        return Some(self.press_agents(replica, (x, y), right));
                    }
                    MouseKind::ScrollUp | MouseKind::ScrollDown => {
                        let by = 3 * usize::from((*steps).max(1));
                        self.agents.scroll(*kind == MouseKind::ScrollDown, by);
                    }
                    _ => {}
                }
            }
            Input::Key { key, .. } if front && self.side.focused => match key {
                Key::Esc => return Some(self.close_agents(replica)),
                Key::Down | Key::Up => self.agents.scroll(*key == Key::Down, 1),
                Key::PageDown | Key::PageUp => {
                    let by = area.body.h.saturating_sub(2) as usize;
                    self.agents.scroll(*key == Key::PageDown, by);
                }
                _ => {}
            },
            _ => return None,
        }
        Some(Vec::new())
    }

    fn press_agents(&mut self, replica: &mut Replica, (x, y): (u16, u16), menu: bool) -> Vec<Out> {
        let places = self.agents.places.iter();
        let on = places.clone().find(|(place, _)| place.contains(x, y));
        let Some((_, on)) = on.cloned() else {
            return Vec::new();
        };
        let Some(Shown { list, .. }) = replica.shell.agents.as_deref() else {
            return Vec::new();
        };
        let fold = |id: &String| {
            (self.agents.folds.iter()).any(|(cells, of)| of == id && cells.contains(x, y))
        };
        let named = |at: usize, name: &String| (at as u16, name.clone());
        let press = match on {
            On::Agent(id) if !menu && fold(&id) => Press::Fold(id),
            On::Agent(id) => {
                let tab = (replica.shell.programs.iter())
                    .find(|p| p.session.as_deref() == Some(&*id))
                    .map(|p| p.id);
                if let Some(tab) = tab.filter(|_| !menu) {
                    self.show_program(replica, tab);
                    self.side.focused = true;
                    return Vec::new();
                }
                Press::Agent(id)
            }
            On::Tree(at) => {
                let (at, name) = named(at, &list.trees[at].branch);
                Press::Tree(at, name)
            }
            On::Role(at) => {
                let (at, name) = named(at, &list.roles[at].name);
                Press::Role(at, name)
            }
            _ if menu => return Vec::new(),
            On::Start(at) => {
                let (at, name) = named(at, &list.starters[at].name);
                Press::Start(at, name)
            }
            On::NewRole => Press::NewRole,
            On::OwnWorktree => Press::OwnWorktree,
            On::Harness => {
                let command = if list.harness.is_some() {
                    Command::ManageProjectHarness
                } else {
                    Command::AdoptProjectHarness
                };
                return self.run_command(replica, command).unwrap_or_default();
            }
            On::Copy => {
                self.said = Some("Copied where Cellix looked for agents".into());
                let all = list.none_found.as_ref().map(|(_, all)| all.clone());
                return all.map(Out::Clipboard).into_iter().collect();
            }
        };
        let agent = match &press {
            Press::Agent(id) if menu => (replica.shell.programs.iter())
                .find(|p| p.session.as_ref() == Some(id))
                .map(|p| p.id),
            _ => None,
        };
        let hangs = match &press {
            Press::NewRole => {
                let screen = self.layout().side.map_or(0, |side| side.screen().x);
                Some((screen + 1, false, true))
            }
            Press::Agent(id) if menu || id.starts_with(ENDED_ROW) => Some((x, true, false)),
            _ => menu.then_some((x, false, false)),
        };
        let hangs = hangs.map(|(x, lit, drop)| Hangs {
            at: (x, y + 1),
            lit,
            drop,
            tab: None,
            agent,
        });
        // One that starts something takes the keyboard to its tab, as the + menu's do.
        let starts = !menu && matches!(press, Press::Start(..) | Press::Role(..));
        let out = self.act_on(replica, SHELL, Action::Agents { press, menu });
        self.agents.asked = hangs.map(|at| (self.serial, at));
        if starts {
            self.launching = Some(super::launch::Launch::new(self.serial));
        }
        out
    }

    pub(super) fn take_offer(&mut self, replica: &Replica, applied: &Applied) {
        if applied.snapshot {
            self.agents.forget();
            let first = self.menu.as_ref().and_then(|menu| menu.first_action());
            if matches!(first, Some(LinkPick::Offered { .. })) {
                self.menu = None;
            }
            return;
        }
        if let Some((serial, at)) = self.agents.asked
            && replica.through >= serial
        {
            self.agents.asked = None;
            let offer = applied.menu.as_ref().filter(|menu| menu.serial == serial);
            self.agents.offer = offer.map(|offer| (offer.clone(), at));
        }
    }

    pub(super) fn offered_menu(&mut self, replica: &Replica, measure: &dyn Measure, clear: bool) {
        let Some((offer, hangs)) = self.agents.offer.take() else {
            return;
        };
        if !clear || self.menu.is_some() || self.palette.is_open() {
            return;
        }
        let mut rows = items(offer.rows, offer.serial, &[]);
        if let Some(id) = hangs.tab {
            rows = self.program_rows(replica, id, rows);
        }
        if let Some(id) = hangs.agent {
            let stop = rows.iter().position(|row| row.label == "Stop…");
            let name = LinkPick::Tab(super::tab_menu::Pick::Rename(id));
            let row = Item::new("Rename…", name).after_rule();
            rows.insert(stop.unwrap_or(rows.len()), row);
        }
        self.hang_menu(rows, hangs, measure);
    }

    /// Opens a menu where a press was, off the lines it would stand on.
    pub(super) fn hang_menu(
        &mut self,
        rows: Vec<Item<LinkPick>>,
        Hangs { at, lit, drop, .. }: Hangs,
        measure: &dyn Measure,
    ) {
        let screen = Rect::new(0, 0, self.size.0, self.size.1);
        let mut menu = Menu::new(at, rows, measure, screen);
        // On the row under the tab row it would stand on that row's line.
        let under = |row: Rect| menu.top() == row.bottom();
        let layout = self.layout();
        if drop || under(layout.tabs) || layout.side.is_some_and(|side| under(side.tabs)) {
            menu.hang(measure, screen);
        }
        // Nor do its sides stand on a sheet's line, as on frames.
        if !measure.in_cells() {
            let mut lines = vec![f32::from(layout.tabs.x), f32::from(layout.tabs.right())];
            if let Some(side) = layout.side.filter(|side| !side.under) {
                let left = f32::from(side.divider.x) + 0.5;
                lines.extend([left, f32::from(side.tabs.right())]);
            }
            let by = crate::measures::clear_of_lines(&lines, menu.edges(), measure);
            if by != 0 {
                menu.move_along(by, measure, screen);
            }
        }
        menu.from = lit.then(|| (at.0, at.1.saturating_sub(1)));
        self.menu = Some(menu);
    }
}
