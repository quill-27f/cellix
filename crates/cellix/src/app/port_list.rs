//! The Ports tab of the side pane: what the workspace's programs listen on, and the ports a
//! window forwards to its own computer (Desktop, over SSH). A row opens its port in a
//! browser, and stops its forward. Looked for every few seconds while the tab stands, off the
//! main thread.

use super::*;
use crate::clash::Tab;
use crate::ports::{self, Listener};
use cellix_components::ports::{self as model, PortAction, PortRow};

/// How often it looks while the tab stands.
const EVERY: std::time::Duration = std::time::Duration::from_secs(3);

/// What's been found, and the look under way.
#[derive(Default)]
pub(super) struct Watch {
    looking: Option<std::sync::mpsc::Receiver<Vec<Listener>>>,
    last: Option<std::time::Instant>,
    /// What listens now, as the last look found.
    pub now: Vec<Listener>,
}

/// Where a row's buttons stand, first to last.
pub(super) struct PortButtons(pub Vec<(PortAction, Rect)>, pub bool);

impl PortButtons {
    /// What a button says: the short word where the list is narrow.
    pub fn say(&self, action: PortAction) -> &'static str {
        if self.1 {
            action.short()
        } else {
            action.label()
        }
    }
}

impl App {
    /// The tabs whose programs' ports are listed.
    fn port_tabs(&self) -> Vec<Tab> {
        self.dock
            .sessions
            .iter()
            .zip(self.dock.session_names())
            .filter(|(s, _)| !s.exited && !s.browser)
            .filter_map(|(s, (name, _))| {
                Some(Tab {
                    name,
                    pid: s.program_pid()?,
                })
            })
            .collect()
    }

    /// Takes in a finished look, and starts the next once it's due. Says whether anything
    /// changed.
    pub(super) fn poll_ports(&mut self) -> bool {
        if !self.dock.ports {
            return false;
        }
        let mut changed = false;
        if let Some(found) = self.ports.looking.as_ref().and_then(|r| r.try_recv().ok()) {
            self.ports.looking = None;
            changed = self.ports.now != found;
            self.ports.now = found;
        }
        let due = self.ports.last.is_none_or(|at| at.elapsed() >= EVERY);
        if self.ports.looking.is_none() && due {
            self.ports.last = Some(std::time::Instant::now());
            let tabs = self.port_tabs();
            let (sender, receiver) = crate::wake::channel();
            std::thread::spawn(move || {
                let _ = sender.send(ports::look(&tabs));
            });
            self.ports.looking = Some(receiver);
        }
        changed
    }

    /// What a test says is listening, for the list to show without a look at the machine.
    #[cfg(test)]
    pub(crate) fn set_listeners(&mut self, found: Vec<Listener>) {
        self.ports.now = found;
        self.ports.last = Some(std::time::Instant::now());
    }

    /// The rows: every port listened on, then forwards of ports nothing listens on now.
    pub(super) fn port_rows(&self) -> Vec<PortRow> {
        model::rows(&self.ports.now, &self.view.forwards)
    }

    pub(super) fn ports_screen(&self) -> Option<Rect> {
        self.dock_screen().map(under_strip)
    }

    pub(super) fn ports_last(&self) -> usize {
        let height = self.ports_screen().map_or(0, |s| s.h as usize);
        self.port_rows().len().saturating_sub(height)
    }

    fn ports_top(&self) -> usize {
        self.dock.tops.of(Front::Ports).min(self.ports_last())
    }

    /// Opens or closes the list of ports.
    pub(super) fn toggle_ports(&mut self) {
        if self.dock.open && self.dock.front == Front::Ports {
            self.dock.close_view(Front::Ports);
            return;
        }
        self.dock.ports = true;
        self.dock.tops.set(Front::Ports, 0);
        self.dock.open = true;
        self.dock.front = Front::Ports;
        self.dock.focused = false;
        // Look at once, not in a few seconds.
        self.ports.last = None;
    }

    /// Where the buttons of the row at `y` stand, the last at the row's end.
    pub(super) fn port_buttons_at(&self, y: u16) -> Option<(PortRow, PortButtons)> {
        if self.dock.front != Front::Ports || !self.nothing_over() {
            return None;
        }
        let screen = self.ports_screen()?;
        let line = y.checked_sub(screen.y).filter(|_| y < screen.bottom())?;
        let row = self
            .port_rows()
            .into_iter()
            .nth(self.ports_top() + line as usize)?;
        let measure = &*self.view.measure;
        // The number always keeps its place: a button that would cover it isn't drawn, the
        // last button (Stop forwarding) first to stay. Where the whole words don't fit, the
        // short ones go in.
        let least = screen.x + 2 + row.id.to_string().len() as u16 + 2;
        let lay = |short: bool| {
            let mut right = screen.right().saturating_sub(2);
            let mut placed = Vec::new();
            let mut all = true;
            for action in row.actions().into_iter().rev() {
                let words = if short {
                    action.short()
                } else {
                    action.label()
                };
                let w = measures::button_cells(words, measure).chars().count() as u16;
                if right.saturating_sub(w) < least {
                    all = false;
                    break;
                }
                right = right.saturating_sub(w);
                placed.push((action, Rect::new(right, y, w, 1)));
                right = right.saturating_sub(2);
            }
            placed.reverse();
            (placed, all)
        };
        let (mut placed, whole) = lay(false);
        let mut short = false;
        if !whole {
            let (words, all) = lay(true);
            if all {
                (placed, short) = (words, true);
            }
        }
        // Where the buttons would leave too little for the number and where it goes, they
        // wait for the pointer: what the row says outranks what it can do.
        let first = placed.first().map_or(screen.right(), |(_, r)| r.x);
        let (forward, _) = row.parts();
        let said = format!("{}{forward}", row.id);
        let room = f32::from(first.saturating_sub(2).saturating_sub(screen.x + 2));
        let crowded = crate::context::elide(&said, room, measure) != said;
        let pointed = self
            .view
            .hover
            .is_some_and(|h| Rect::new(screen.x, y, screen.w, 1).contains(h.0, h.1));
        if crowded && !pointed {
            placed.clear();
        }
        Some((row, PortButtons(placed, short)))
    }

    pub(super) fn draw_ports(&self, grid: &mut Grid, screen: Rect) {
        let theme = &self.view.theme;
        grid.fill(screen, theme.sidebar);
        let quiet = Style {
            fg: theme.gutter.fg,
            ..theme.sidebar
        };
        let rows = self.port_rows();
        if rows.is_empty() {
            grid.label(
                screen.x + 2,
                screen.y + 1,
                "Nothing here listens on a port",
                quiet,
                screen.right(),
            );
            return;
        }
        for (index, row) in rows
            .iter()
            .skip(self.ports_top())
            .take(screen.h as usize)
            .enumerate()
        {
            let y = screen.y + index as u16;
            let buttons = self.port_buttons_at(y);
            let end = buttons
                .as_ref()
                .and_then(|(_, b)| b.0.first().map(|(_, r)| r.x.saturating_sub(2)))
                .unwrap_or(screen.right());
            let pointed = self
                .view
                .hover
                .is_some_and(|h| Rect::new(screen.x, y, screen.w, 1).contains(h.0, h.1));
            if pointed {
                let pane = self.dock_area().unwrap_or(screen);
                let whole = Rect::new(pane.x, y, pane.right().saturating_sub(pane.x), 1);
                let band = measures::band(whole, self.pane_edge(), 0.0, &*self.view.measure);
                grid.panel(band, 12, Some(theme.row_hover), None);
            }
            let words = Style {
                fg: if pointed {
                    crate::theme::readable(theme.gutter.fg, theme.row_hover, 5.0)
                } else {
                    theme.gutter.fg
                },
                ..theme.sidebar
            };
            let number = Style {
                fg: theme.text.fg,
                ..theme.sidebar
            };
            let next = grid.label(screen.x + 2, y, &row.id.to_string(), number, end);
            let (forward, who) = row.parts();
            let room = f32::from(end.saturating_sub(next));
            let measure = &*self.view.measure;
            // Where it's forwarded outranks who listens: the program goes first when short.
            let both = format!("{forward}{who}");
            let mut said = crate::context::elide(&both, room, measure);
            if said != both && !forward.is_empty() {
                said = crate::context::elide(&forward, room, measure);
            }
            grid.label(next, y, &said, words, end);
            if let Some((_, buttons)) = buttons {
                for &(action, chip) in &buttons.0 {
                    self.draw_port_button(grid, chip, buttons.say(action));
                }
            }
        }
    }

    /// A quiet button at the end of a row, lighter under the pointer, as Problems' Ask Agent.
    fn draw_port_button(&self, grid: &mut Grid, chip: Rect, words: &str) {
        let theme = &self.view.theme;
        let quiet = theme.quiet_button(theme.row_hover);
        let on_it = self.view.hover.is_some_and(|h| chip.contains(h.0, h.1));
        let fill = if on_it {
            theme.quiet_button(quiet)
        } else {
            quiet
        };
        let cells = measures::button_cells(words, &*self.view.measure);
        let style = Style {
            fg: theme.text.fg,
            bg: if self.view.measure.in_cells() {
                fill
            } else {
                theme.sidebar.bg
            },
            ..theme.sidebar
        };
        let from = grid.painted_so_far();
        grid.row_button((chip.x, chip.y), &cells, words, fill, style);
        grid.lift_since(from, measures::row_button_foot_lift(&*self.view.measure));
    }

    /// A press on the list: a button does what it says.
    pub(super) fn ports_press(&mut self, x: u16, y: u16) {
        let Some((row, buttons)) = self.port_buttons_at(y) else {
            return;
        };
        if let Some((action, _)) = buttons.0.into_iter().find(|(_, chip)| chip.contains(x, y)) {
            self.port_act(row.id, action);
        }
    }

    /// What a button of the row for `id` does: the same for a press here and for one a window
    /// that draws the list itself sends.
    pub(crate) fn port_act(&mut self, id: u16, action: PortAction) {
        match action {
            PortAction::Open => self.open_page(format!("http://localhost:{id}")),
            PortAction::Stop => {
                self.view.stop_forward = Some(id);
                self.say(format!("Stopped forwarding port {id}"));
            }
        }
    }
}
