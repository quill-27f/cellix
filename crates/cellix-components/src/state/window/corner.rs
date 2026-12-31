//! What's in reach at the window's top right, as on frames: Comments, the terminal and the
//! browser, each opening the side pane at its own, the agents, and Layouts, which cuts it. After
//! them, at the far end, what hides the side pane and shows it. The agents' icon lists
//! them to pick from until they have a tab of their own in the pane.

use cellix_input::Command;
use cellix_render::{Grid, Icon, Measure, Rect};
use cellix_wire::state::{Action, ObjectId};

use super::side::Panel;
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
/// A window's columns from which they stand as far apart as Desktop's.
const ROOMY: u16 = 160;

impl Window {
    /// Where they stand: on the side pane's tab row before its own button, else at the end of
    /// the files'. None where a tab has no room beside them, or from a server that has no
    /// comments to show, where a press would do nothing.
    pub(super) fn corner(&self, replica: &Replica, measure: &dyn Measure) -> Vec<Rect> {
        if replica.minor < cellix_wire::comments::SINCE || self.agents_layout() {
            return Vec::new();
        }
        let layout = self.layout();
        let (row, tail, least) = match layout.side {
            Some(side) => (side.tabs, TOGGLE, PANE_TABS),
            None if self.over().is_none() => (layout.tabs, TOGGLE, FILE_TABS),
            None => return Vec::new(),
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
    /// shows, whether or not the icons have room before it.
    fn show_side(&self) -> Option<Rect> {
        let layout = self.layout();
        if self.agents_layout() || layout.side.is_some() || self.over().is_some() {
            return None;
        }
        let x = layout.tabs.right().checked_sub(TOGGLE)?;
        (x >= layout.tabs.x + PANE_TABS).then(|| Rect::new(x, layout.tabs.y, TOGGLE - 1, 1))
    }

    /// Hides the side pane, what runs in it going on, or shows it where it was left. With
    /// nothing in it, it opens as Ctrl+J opens it, on a terminal.
    pub(super) fn toggle_side(&mut self, replica: &mut Replica) -> Vec<Out> {
        if self.layout().side.is_some() {
            self.side.put_away();
            return Vec::new();
        }
        if self.side.holds() {
            self.side.bring();
            return Vec::new();
        }
        (self.key_command(replica, Command::ToggleTerminal)).unwrap_or_default()
    }

    /// Every tab of the side pane, under the chevron at column `x` that lists them.
    pub(super) fn list_side_tabs(&mut self, replica: &Replica, x: u16, measure: &dyn Measure) {
        use super::LinkPick;
        let items = (self.side.every_tab(replica).into_iter())
            .map(|(name, pick)| {
                let pick = match pick {
                    Ok(id) => LinkPick::ShowProgram(id),
                    Err(panel) => LinkPick::ShowPanel(panel),
                };
                crate::menu::Item::new(name, pick)
            })
            .collect();
        let screen = Rect::new(0, 0, self.size.0.saturating_sub(1), self.size.1);
        self.menu = Some(crate::menu::Menu::new((x, 1), items, measure, screen));
    }

    /// The columns of a tab row that ends at `right` they and the air before them take.
    pub(super) fn corner_room(&self, replica: &Replica, right: u16, measure: &dyn Measure) -> u16 {
        let icons = (self.corner(replica, measure).first())
            .map(|cell| right.saturating_sub(cell.x - MARGIN));
        let toggle = self.show_side().map(|_| TOGGLE + MARGIN);
        icons.or(toggle).unwrap_or(0)
    }

    /// Where the files' tabs go in their row: up to what stands at the window's top right,
    /// unless that's on the side pane's.
    pub fn file_strip(&self, replica: &Replica, measure: &dyn Measure) -> Rect {
        let layout = self.layout();
        let kept = match layout.side {
            Some(_) => 0,
            None => self.corner_room(replica, layout.tabs.right(), measure),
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
            let icon = (Icon::ShowPane, cellix_render::GLYPH);
            let mark = Rect::new(cell.x, cell.y, 2, 1);
            crate::toolbar::draw_icon(grid, icon, mark, ink, ground);
            self.hits.push((cell, Hit::SideToggle));
        }
        for (i, (cell, (icon, command, _))) in cells.into_iter().zip(ACTIONS).enumerate() {
            if cell.w == 0 {
                continue;
            }
            let hot = self.hover.is_some_and(|(x, y)| cell.contains(x, y));
            let on = match command {
                Command::ShowComments => self.side.shows(Panel::Comments),
                Command::LayoutMenu | Command::ListAgents => false,
                Command::ShowBrowser => {
                    self.side.open
                        && self.side.on_programs()
                        && (self.side.active).is_some_and(|id| browser(replica, id))
                }
                _ => self.side.open && self.side.active.is_some_and(|id| shell(replica, id)),
            };
            // With no tab to say so, the icon does.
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
    }

    pub(super) fn corner_tip(&self, grid: &mut Grid, look: Look) {
        let Some((x, y)) = self.hover else { return };
        let layout = self.layout();
        let (cell, words) = match self.hit_cell(x, y) {
            Some((cell, Hit::Corner(i))) => (cell, ACTIONS[i].2),
            Some((cell, Hit::SideToggle)) if layout.side.is_some() => {
                (cell, "Hide pane. What runs here keeps running.")
            }
            Some((cell, Hit::SideToggle)) => (cell, "Show Side Pane"),
            _ => return,
        };
        let row = layout.side.map_or(layout.tabs, |side| side.tabs);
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
        let kept = self.corner_room(replica, area.tabs.right(), look.measure);
        let row = self.side.row(replica, (area, kept), look.measure);
        if let Some(name) = row.cut_name(x) {
            let within = (area.tabs.x, area.tabs.right());
            crate::tip::draw(grid, look, &name, (f32::from(x), 1), within);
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
