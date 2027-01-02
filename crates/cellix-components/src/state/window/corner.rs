//! What's in reach at the window's top right, as on frames: Comments, the terminal and the
//! browser, each opening the side pane at its own, the agents, and Layouts, which cuts it. After
//! them, at the far end, what hides the side pane and shows it.

use cellix_input::Command;
use cellix_render::{Grid, Icon, Measure, Rect};
use cellix_wire::state::{Action, ObjectId};

use super::side::{Panel, Room};
use super::{Hit, Out, Window};
use crate::look::Look;
use crate::state::replica::Replica;

const ACTIONS: [(Icon, Command, &str); 5] = [
    (Icon::Comment, Command::ShowComments, "Comments"),
    (Icon::Terminal, Command::ToggleTerminal, "Terminal"),
    (Icon::Globe, Command::ShowBrowser, "Browser"),
    (Icon::Agents, Command::ListAgents, "Agents"),
    (
        Icon::Layout,
        Command::LayoutMenu,
        "Layouts (Ctrl+Alt+L · Ctrl+Alt+Shift+L)",
    ),
];
const BROWSER: usize = 2;
/// Columns a tab strip keeps before them: the side pane's, and the files'.
const PANE_TABS: u16 = 14;
const FILE_TABS: u16 = 20;
/// Columns clear on each side of them.
const MARGIN: u16 = 1;
/// Columns the button that hides the side pane takes, with the one clear after it.
const TOGGLE: u16 = 4;
/// Columns each icon takes where they lead the pane's row, and the one that shows or hides the
/// pane at the window's top right there.
const LEADING: u16 = 3;
/// Columns kept for the sidebar's button and the files' tabs before that one.
const FILES_LEAST: u16 = 17;
/// A window's columns from which they stand as far apart as Desktop's.
const ROOMY: u16 = 160;

impl Window {
    /// Whether they lead the row of the pane under the file, as they do in a window about as
    /// narrow as Claude Code leaves Cellix, where one that shows or hides the pane is all that
    /// stands at the top right.
    pub(super) fn icons_lead(&self) -> bool {
        self.size.0 < crate::page_menu::DOCK_WIDTH
            && !self.agents_layout()
            && self.layout().side.is_none_or(|side| side.under)
    }

    /// The button at the top right that shows or hides the pane, where the icons lead its row.
    fn panel_toggle(&self) -> Option<Rect> {
        if !self.icons_lead() {
            return None;
        }
        let tabs = self.layout().tabs;
        let x = tabs.right().checked_sub(MARGIN + LEADING)?;
        (x >= tabs.x + FILES_LEAST).then(|| Rect::new(x, tabs.y, LEADING, 1))
    }

    /// The name beside the icon of the view that's showing, where they lead the pane's row.
    fn named(&self, replica: &Replica, command: Command) -> Option<String> {
        match command {
            Command::ShowComments if self.side.shows(Panel::Comments) => {
                let threads = replica.comments.as_ref().map(|c| &c.threads);
                Some(
                    match threads.map_or(0, |t| t.iter().filter(|t| open(t)).count()) {
                        0 => "Comments".to_string(),
                        count => format!("Comments {count}"),
                    },
                )
            }
            Command::ListAgents if self.side.shows(Panel::Agents) => Some("Agents".to_string()),
            _ => None,
        }
    }

    /// The icons at the start of the row of the pane under the file.
    fn leading(
        &self,
        replica: &Replica,
        side: super::SideArea,
        measure: &dyn Measure,
    ) -> Vec<Rect> {
        // With pictures a column in from the sheet's edge, for the chip of the one showing.
        let mut x = side.tabs.x + u16::from(!measure.in_cells());
        (ACTIONS.iter())
            .map(|(_, command, _)| {
                let name = self.named(replica, *command).map_or(0, |name| {
                    measure.width(&name, cellix_render::Font::default()).ceil() as u16 + 1
                });
                let gone = *command == Command::ShowBrowser
                    && replica.minor < cellix_wire::state::REVIVE_SINCE;
                let wide = if gone { 0 } else { LEADING + name };
                let cell = Rect::new(x, side.tabs.y, wide, 1);
                x += wide;
                cell
            })
            .collect()
    }

    /// Where they stand: on the side pane's tab row before its own button, else at the end of
    /// the files', or at the start of the row of a pane under the file. None where a tab has no room beside them, or from a server that has no
    /// comments to show, where a press would do nothing.
    pub(super) fn corner(&self, replica: &Replica, measure: &dyn Measure) -> Vec<Rect> {
        if replica.minor < cellix_wire::comments::SINCE || self.agents_layout() {
            return Vec::new();
        }
        let layout = self.layout();
        if self.icons_lead() {
            return (layout.side)
                .map_or_else(Vec::new, |side| self.leading(replica, side, measure));
        }
        let (row, tail, least) = match layout.side.filter(|side| !side.under && !side.left) {
            Some(side) => (side.tabs, TOGGLE, PANE_TABS),
            None => (layout.tabs, TOGGLE, FILE_TABS),
        };
        let spans: [u16; ACTIONS.len()] = match (measure.in_cells(), self.size.0 >= ROOMY) {
            (true, true) => crate::console::ACTION_SPANS,
            (true, false) => crate::console::LETTER_SPANS,
            (false, true) => [4; ACTIONS.len()],
            (false, false) => [2, 3, 2, 3, 2],
        };
        let mut spans = spans;
        // An older server can't open it from here: the rest close up.
        if replica.minor < cellix_wire::state::REVIVE_SINCE {
            spans[BROWSER] = 0;
        }
        let wide = spans.iter().sum::<u16>() + tail + MARGIN;
        let Some(start) = (row.right().checked_sub(wide)).filter(|x| *x >= row.x + least) else {
            return Vec::new();
        };
        let mut x = start;
        (spans.iter())
            .map(|w| {
                let cell = Rect::new(x, row.y, *w, 1);
                x += w;
                cell
            })
            .collect()
    }

    /// The button that shows a hidden side pane, where the one that hides it stands while it
    /// shows, whether or not the icons have room before it. One at the left is hidden from
    /// here too: its row ends by the sidebar, far from the corner the icons keep.
    fn show_side(&self) -> Option<Rect> {
        let layout = self.layout();
        let in_row = layout.side.is_some_and(|side| !side.left);
        if self.agents_layout() || self.icons_lead() || in_row {
            return None;
        }
        let x = layout.tabs.right().checked_sub(TOGGLE)?;
        (x >= layout.tabs.x + PANE_TABS).then(|| Rect::new(x, layout.tabs.y, TOGGLE - 1, 1))
    }

    /// Hides the side pane, what runs in it going on, or shows it where it was left. With
    /// nothing in it, it opens on the agents there are to start and how they work, as on frames.
    /// An older server has no list of them: then on a terminal, as Ctrl+J does.
    pub(super) fn toggle_side(&mut self, replica: &mut Replica) -> Vec<Out> {
        if self.layout().side.is_some() {
            self.side.put_away();
            return Vec::new();
        }
        // A drawer over a narrow window would stand over it.
        self.drawer_away();
        if self.side.holds() {
            self.side.bring();
            return Vec::new();
        }
        if replica.minor >= cellix_wire::agents_list::SINCE {
            return self.toggle_agents(replica);
        }
        (self.key_command(replica, Command::ToggleTerminal)).unwrap_or_default()
    }

    /// Every tab of the side pane, under the chevron at column `x` that lists them.
    pub(super) fn list_side_tabs(&mut self, replica: &Replica, x: u16, measure: &dyn Measure) {
        use super::LinkPick;
        let under = self.layout().side.map_or(1, |side| side.tabs.bottom());
        let lead = self.icons_lead();
        let items = (self.side.every_tab(replica, lead).into_iter())
            .map(|(name, pick)| {
                let pick = match pick {
                    Ok(id) => LinkPick::ShowProgram(id),
                    Err(panel) => LinkPick::ShowPanel(panel),
                };
                crate::menu::Item::new(name, pick)
            })
            .collect();
        let screen = Rect::new(0, 0, self.size.0.saturating_sub(1), self.size.1);
        self.menu = Some(crate::menu::Menu::new((x, under), items, measure, screen));
    }

    /// The columns of tab row `row` they and the air beside them take.
    pub(super) fn corner_room(&self, replica: &Replica, row: Rect, measure: &dyn Measure) -> Room {
        let cells = self.corner(replica, measure);
        let here = |cell: &&Rect| cell.y == row.y;
        let lead = self.icons_lead() && self.layout().side.is_some_and(|s| s.tabs.y == row.y);
        if lead {
            let last = cells.iter().filter(here).map(|cell| cell.right()).max();
            return Room {
                end: 0,
                lead: last.map(|end| (end + 1).saturating_sub(row.x)),
            };
        }
        let icons =
            (cells.iter().find(here)).map(|cell| row.right().saturating_sub(cell.x - MARGIN));
        let toggle = (self.show_side().map(|_| TOGGLE + MARGIN))
            .or(self.panel_toggle().map(|_| LEADING + 2 * MARGIN));
        Room {
            end: icons.or(toggle.filter(|_| row.y == 0)).unwrap_or(0),
            lead: None,
        }
    }

    /// The same for the row of the side pane itself.
    pub(super) fn side_room(
        &self,
        replica: &Replica,
        side: super::SideArea,
        measure: &dyn Measure,
    ) -> Room {
        if side.left {
            return Room::default();
        }
        self.corner_room(replica, side.tabs, measure)
    }

    /// Where the files' tabs go in their row: up to what stands at the window's top right,
    /// unless that's on the side pane's.
    pub fn file_strip(&self, replica: &Replica, measure: &dyn Measure) -> Rect {
        let layout = self.layout();
        let kept = match layout.side {
            Some(side) if !side.under && !side.left => 0,
            _ => self.corner_room(replica, layout.tabs, measure).end,
        };
        Rect::new(
            layout.tabs.x,
            layout.tabs.y,
            layout.tabs.w.saturating_sub(kept),
            layout.tabs.h,
        )
    }

    pub(super) fn draw_corner(&mut self, grid: &mut Grid, look: Look, replica: &Replica) {
        let theme = look.theme;
        let ground = theme.tab;
        let cells = self.corner(replica, look.measure);
        let words = self.size.0 >= ROOMY;
        if let Some(cell) = self.show_side() {
            let hot = self.hover.is_some_and(|(x, y)| cell.contains(x, y));
            grid.fill(cell, ground);
            if hot {
                let wide = crate::pane_tabs::BESIDE_LINE_PILL.0;
                let left = f32::from(cell.x) + 1.0 - wide / 2.0;
                let round = (crate::tabs::PILL_RADIUS, theme.row_hover);
                crate::measures::bar_chip(grid, (left, cell.y, wide), round, look.measure);
            }
            let ink = if hot {
                theme.text.fg
            } else {
                theme.activity.fg
            };
            let icon = match (self.layout().side.is_some(), self.side.on_left) {
                (true, _) => Icon::HidePaneLeft,
                (false, true) => Icon::ShowPaneLeft,
                (false, false) => Icon::ShowPane,
            };
            let icon = (icon, cellix_render::GLYPH);
            let mark = Rect::new(cell.x, cell.y, 2, 1);
            crate::toolbar::draw_icon(grid, icon, mark, ink, ground);
            self.hits.push((cell, Hit::SideToggle));
        }
        if let Some(cell) = self.panel_toggle() {
            let hot = self.hover.is_some_and(|(x, y)| cell.contains(x, y));
            let on = self.layout().side.is_some();
            grid.fill(cell, ground);
            if on || hot {
                let fill = if on { theme.tint } else { theme.row_hover };
                let left = f32::from(cell.x) + (f32::from(cell.w) - PILL) / 2.0;
                let round = (crate::tabs::PILL_RADIUS, fill);
                crate::measures::bar_chip(grid, (left, cell.y, PILL), round, look.measure);
            }
            let ink = if on || hot {
                theme.text.fg
            } else {
                theme.activity.fg
            };
            if look.measure.in_cells() {
                crate::console::draw_action(grid, (Icon::Panel, false), cell, ink, ground, on);
            } else {
                let icon = (Icon::Panel, cellix_render::GLYPH);
                crate::toolbar::draw_icon(grid, icon, cell, ink, ground);
            }
            self.hits.push((cell, Hit::SideToggle));
        }
        let lead = self.icons_lead();
        for (i, (cell, (icon, command, _))) in cells.into_iter().zip(ACTIONS).enumerate() {
            if cell.w == 0 {
                continue;
            }
            let name = lead.then(|| self.named(replica, command)).flatten();
            if let Some(name) = name {
                // Named beside its icon, as its own tab was.
                grid.fill(cell, ground);
                let mark = Rect::new(cell.x, cell.y, LEADING, 1);
                let icon = (icon, cellix_render::GLYPH);
                crate::toolbar::draw_icon(grid, icon, mark, theme.accent, ground);
                let style = cellix_render::Style {
                    fg: theme.accent,
                    ..ground
                };
                let start = cell.x + LEADING;
                let at = f32::from(start);
                grid.label_at(at, start, cell.y, &name, style, cell.right(), 100);
                self.hits.push((cell, Hit::Corner(i)));
                continue;
            }
            let hot = self.hover.is_some_and(|(x, y)| cell.contains(x, y));
            let on = match command {
                Command::ShowComments => self.side.shows(Panel::Comments),
                Command::LayoutMenu => false,
                Command::ListAgents => self.side.shows(Panel::Agents),
                Command::ShowBrowser => {
                    self.side.open
                        && self.side.on_programs()
                        && (self.side.active).is_some_and(|id| browser(replica, id))
                }
                _ => self.side.open && self.side.active.is_some_and(|id| shell(replica, id)),
            };
            // With no tab to say so, the icon does. The agents' says so over their list too.
            let waiting = match command {
                Command::ListAgents => super::views::needs_you(replica),
                Command::ShowComments => {
                    !on && (replica.comments.as_ref()).is_some_and(|c| c.threads.iter().any(open))
                }
                _ => false,
            };
            // The globe almost fills its chip: on, the mark takes the accent instead.
            let accent = command == Command::ShowBrowser && on;
            let ink = if waiting {
                theme.attention
            } else if accent {
                theme.accent
            } else if on || hot {
                theme.text.fg
            } else {
                theme.activity.fg
            };
            grid.fill(cell, ground);
            if (on || hot) && !accent {
                let fill = if on { theme.tint } else { theme.row_hover };
                let left = f32::from(cell.x) + (f32::from(cell.w) - PILL) / 2.0;
                let round = (crate::tabs::PILL_RADIUS, fill);
                crate::measures::bar_chip(grid, (left, cell.y, PILL), round, look.measure);
            }
            if look.measure.in_cells() {
                crate::console::draw_action(grid, (icon, words), cell, ink, ground, on);
            } else {
                let icon = (icon, cellix_render::GLYPH);
                crate::toolbar::draw_icon(grid, icon, cell, ink, ground);
            }
            self.hits.push((cell, Hit::Corner(i)));
        }
        // An empty stretch of the row of a pane under the file moves it, as its line does.
        if let Some(side) = self.layout().side.filter(|side| side.under) {
            self.hits.push((side.tabs, Hit::SideLine));
        }
    }

    pub(super) fn corner_tip(&self, grid: &mut Grid, look: Look) {
        let Some((x, y)) = self.hover else { return };
        let layout = self.layout();
        let (cell, words) = match self.hit_cell(x, y) {
            Some((cell, Hit::Corner(i))) => (cell, ACTIONS[i].2),
            Some((cell, Hit::SideToggle)) if self.panel_toggle() == Some(cell) => {
                (cell, "Toggle Panel")
            }
            Some((cell, Hit::SideToggle)) if layout.side.is_some() => {
                (cell, "Hide pane. What runs here keeps running.")
            }
            Some((cell, Hit::SideToggle)) => (cell, "Show Side Pane"),
            _ => return,
        };
        let row = (layout.side.map(|side| side.tabs))
            .filter(|row| row.contains(cell.x, cell.y))
            .unwrap_or(layout.tabs);
        let middle = f32::from(cell.x) + f32::from(cell.w) / 2.0;
        let within = (row.x, row.right());
        crate::tip::draw(grid, look, words, (middle, row.bottom()), within);
    }

    /// The whole name of a tab of the side pane that shows less of it, under the pointer.
    pub(super) fn side_tab_tip(&self, grid: &mut Grid, look: Look, replica: &Replica) {
        let (Some((x, y)), Some(area)) = (self.hover, self.layout().side) else {
            return;
        };
        if !area.tabs.contains(x, y) || !self.side.group_rects(area).is_empty() {
            return;
        }
        let kept = self.side_room(replica, area, look.measure);
        let row = self.side.row(replica, (area, kept), look.measure);
        if let Some(name) = row.cut_name(x) {
            let within = (area.tabs.x, area.tabs.right());
            crate::tip::draw(
                grid,
                look,
                &name,
                (f32::from(x), area.tabs.bottom()),
                within,
            );
        }
    }

    /// The browser there is, or a new one at the page of the file in front. Never closes it, as
    /// a press on its icon doesn't in this window for the terminal either.
    pub(super) fn show_browser(&mut self, replica: &Replica) -> Option<Vec<Out>> {
        if replica.minor < cellix_wire::state::REVIVE_SINCE {
            return None;
        }
        let live = (replica.shell.programs.iter()).find(|p| p.browser && !p.exited);
        if let Some(id) = live.map(|p| p.id) {
            self.show_program(replica, id);
            self.side.focused = true;
            return Some(Vec::new());
        }
        let file = self.file().unwrap_or(cellix_wire::state::SHELL);
        let command = Action::Command("show_browser".into());
        Some(self.act_on(replica, file, command))
    }

    /// Opens the link at the caret, or the file in front as a page, in the browser.
    pub(super) fn open_in_browser(&mut self, replica: &Replica) -> Vec<Out> {
        if replica.minor < cellix_wire::review::AROUND_SINCE {
            self.said = Some("Update the server to use Open in Browser".into());
            return Vec::new();
        }
        let Some(id) = self.file() else {
            self.said =
                Some("Nothing to open: put the cursor on a link, or open an HTML file".into());
            return Vec::new();
        };
        let (line, column) = self.panes[self.focus].view().caret;
        let Some(at) = (self.shown(replica, id)).and_then(|doc| doc.byte_at(line, column)) else {
            self.said = Some("Waiting for the file before opening it".into());
            return Vec::new();
        };
        self.act_on(replica, id, Action::OpenInBrowser(at))
    }

    /// Runs one, as its key does.
    pub(super) fn press_corner(&mut self, replica: &mut Replica, index: usize) -> Vec<Out> {
        self.key_command(replica, ACTIONS[index].1)
            .unwrap_or_default()
    }
}

/// The chip behind one that's on or under the pointer, in columns: the frame's.
pub(super) const PILL: f32 = 2.75;

fn shell(replica: &Replica, id: ObjectId) -> bool {
    (replica.shell.programs.iter()).any(|p| p.id == id && p.shell)
}

fn browser(replica: &Replica, id: ObjectId) -> bool {
    (replica.shell.programs.iter()).any(|p| p.id == id && p.browser)
}

fn open(thread: &cellix_wire::comments::Card) -> bool {
    !thread.thread.resolved
}
