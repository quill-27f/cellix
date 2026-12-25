//! The Ports tab of the side pane: what the workspace's programs listen on, and the ports a
//! window forwards to its own computer (Desktop, over SSH). A row opens its port in a
//! browser, and stops its forward. Looked for every few seconds while the tab stands, off the
//! main thread.

use super::*;
use crate::clash::Tab;
use crate::ports::{self, Listener};
use cellix_components::ports::{self as model, PortAction, PortRow, PortsView};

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
                    key: s.tab_key(),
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
        model::rows(&self.ports.now, &self.forwards())
    }

    /// The forwards this window reported; for a picture of the list in the tour, whose
    /// terminal client forwards nothing, `CELLIX_TEST_FORWARDS=5173:51173,8080:51080` stands in.
    fn forwards(&self) -> Vec<(u16, u16)> {
        if !self.view.forwards.is_empty() {
            return self.view.forwards.clone();
        }
        std::env::var("CELLIX_TEST_FORWARDS")
            .unwrap_or_default()
            .split(',')
            .filter_map(|pair| {
                let (remote, local) = pair.split_once(':')?;
                Some((remote.parse().ok()?, local.parse().ok()?))
            })
            .collect()
    }

    pub(super) fn ports_screen(&self) -> Option<Rect> {
        self.dock_screen().map(under_strip)
    }

    pub(super) fn ports_last(&self) -> usize {
        let height = self.ports_screen().map_or(0, |s| {
            s.h.saturating_sub(model::HEADER_ROWS.min(s.h.saturating_sub(1))) as usize
        });
        // The first row from which the rest fit: a row nothing listens behind takes two lines.
        let rows = self.port_rows();
        let (mut lines, mut shown) = (0usize, 0usize);
        for row in rows.iter().rev() {
            lines += usize::from(row.lines());
            if lines > height {
                break;
            }
            shown += 1;
        }
        rows.len() - shown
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

    /// The list as it's drawn and pressed here.
    fn ports_view<'a>(&self, rows: &'a [PortRow]) -> Option<PortsView<'a>> {
        let screen = self.ports_screen()?;
        let pane = self.dock_area().unwrap_or(screen);
        Some(PortsView {
            rows,
            top: self.ports_top(),
            screen,
            pane,
            edge: self.pane_edge(),
            hover: self.view.hover,
        })
    }

    /// The row at `y` and where its places that take a press stand: none where something
    /// stands over the list. The stop square's tip asks it too.
    pub(super) fn port_buttons_at(
        &self,
        y: u16,
    ) -> Option<(PortRow, cellix_components::ports::PortButtons)> {
        if self.dock.front != Front::Ports || !self.nothing_over() {
            return None;
        }
        let rows = self.port_rows();
        let view = self.ports_view(&rows)?;
        let (row, buttons) = view.buttons_at(y, &*self.view.measure)?;
        Some((row.clone(), buttons))
    }

    /// The stop square under the pointer, if it's over one. It says no words on its row, so
    /// its tip says what it does.
    pub(super) fn port_stop_at(&self, x: u16, y: u16) -> Option<Rect> {
        let (_, places) = self.port_buttons_at(y)?;
        let stop = PortAction::Stop;
        (places.0.into_iter())
            .find(|(action, place)| *action == stop && place.contains(x, y))
            .map(|(_, place)| place)
    }

    pub(super) fn draw_ports(&self, grid: &mut Grid, screen: Rect) {
        let rows = self.port_rows();
        let Some(mut view) = self.ports_view(&rows) else {
            return;
        };
        view.screen = screen;
        // Buttons answer the pointer only where nothing stands over the list.
        if !self.nothing_over() {
            view.hover = None;
        }
        view.draw(grid, &self.view.theme, &*self.view.measure);
    }

    /// A press on the list: a button does what it says.
    pub(super) fn ports_press(&mut self, x: u16, y: u16) {
        if self.dock.front != Front::Ports || !self.nothing_over() {
            return;
        }
        let rows = self.port_rows();
        let Some(view) = self.ports_view(&rows) else {
            return;
        };
        if let Some((id, action)) = view.press(x, y, &*self.view.measure) {
            self.port_act(id, action);
        }
    }

    /// What a button of the row for `id` does: the same for a press here and for one a window
    /// that draws the list itself sends.
    pub(crate) fn port_act(&mut self, id: u16, action: PortAction) {
        // Only what the row offers and can do now: Open on a port nothing listens on, or Stop on
        // one this window doesn't forward, is nothing, whoever sends it.
        let allowed = self
            .port_rows()
            .iter()
            .find(|row| row.id == id)
            .is_some_and(|row| row.actions().contains(&action) && row.can(action));
        if !allowed {
            return;
        }
        match action {
            PortAction::Open => self.open_page(format!("http://localhost:{id}")),
            PortAction::Stop => {
                self.view.stop_forward = Some(id);
                self.say(format!("Stopped forwarding port {id}"));
            }
        }
    }
}
