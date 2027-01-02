//! This window's Ports tab. Its rows come from the server with this
//! window's own local addresses. A press names the row the window drew.
use cellix_render::{Grid, Measure, Rect, Style};
use cellix_wire::state::{Action, SHELL};
use cellix_wire::{Input, Key, MouseKind};

use super::side::Panel;
use super::{Hit, Out, Replica, SideArea, Window};
use crate::ports::{PortAction, PortRow, PortsView};

#[derive(Debug, Default)]
pub(super) struct Part {
    top: usize,
    last: usize,
    places: Vec<(Rect, PortRow, PortAction)>,
}

impl Part {
    pub(super) fn scroll_to(&mut self, top: usize) {
        self.top = top;
    }

    pub fn points(&self, x: u16, y: u16) -> bool {
        self.places.iter().any(|(place, ..)| place.contains(x, y))
    }

    fn scroll(&mut self, down: bool, by: usize) {
        self.top = if down {
            self.top.saturating_add(by).min(self.last)
        } else {
            self.top.saturating_sub(by)
        };
    }
}

impl Window {
    pub(super) fn toggle_ports(&mut self, replica: &Replica) -> Vec<Out> {
        if self.side.shows_ports() {
            return self.close_ports(replica);
        }
        let subscribe = !self.side.has(Panel::Ports);
        self.show_ports();
        if subscribe {
            self.act_on(replica, SHELL, Action::WatchPorts(true))
        } else {
            Vec::new()
        }
    }

    fn show_ports(&mut self) {
        self.show_panel(Panel::Ports);
    }

    fn close_ports(&mut self, replica: &Replica) -> Vec<Out> {
        self.side.close(Panel::Ports, &replica.shell.programs);
        self.ports = Part::default();
        self.act_on(replica, SHELL, Action::WatchPorts(false))
    }

    /// The list as Find reads it: its place, its scroll and how far it goes.
    pub(super) fn look_ports(
        &self,
        replica: &Replica,
        area: SideArea,
        measure: &dyn Measure,
        grid: Option<&mut Grid>,
    ) -> Option<(Rect, usize, usize)> {
        let rows = replica.shell.ports.as_deref()?;
        let air = u16::from(area.body.h > 1);
        let (body, width) = (area.body, area.screen().w);
        let screen = Rect::new(body.x, body.y + air, width, body.h - air);
        let (top, last) = (self.ports.top, crate::ports::last(rows, screen.h));
        if let Some(grid) = grid {
            let view = PortsView {
                rows,
                top: top.min(last),
                screen,
                pane: area.panel(),
                edge: 0.0,
                hover: None,
            };
            view.draw(grid, &self.theme, measure);
        }
        Some((screen, top, last))
    }

    pub(super) fn draw_ports(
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
        self.ports.places.clear();
        let Some(rows) = replica.shell.ports.as_deref() else {
            grid.label(
                pane.x + 2,
                pane.y,
                "Loading ports…",
                theme.sidebar,
                pane.right(),
            );
            return;
        };
        let air = u16::from(area.body.h > 1);
        let screen = Rect::new(
            area.body.x,
            area.body.y + air,
            area.screen().w,
            area.body.h - air,
        );
        self.ports.last = crate::ports::last(rows, screen.h);
        self.ports.top = self.ports.top.min(self.ports.last);
        let view = PortsView {
            rows,
            top: self.ports.top,
            screen,
            pane,
            edge: if measure.in_cells() || area.divider.w == 0 {
                0.0
            } else {
                0.5
            },
            hover: self.hover.filter(|_| clear),
        };
        view.draw(grid, theme, measure);
        if !clear {
            return;
        }
        for (row, buttons) in view.controls(measure) {
            for (action, place) in buttons.0 {
                if !row.can(action) {
                    continue;
                }
                self.ports.places.push((place, row.clone(), action));
                if action == PortAction::Stop
                    && view.hover.is_some_and(|(x, y)| place.contains(x, y))
                {
                    let text = action.label();
                    let width = (measure.width(text, Default::default()).ceil() as u16)
                        .max(text.len() as u16)
                        + 4;
                    if width > pane.w || pane.h < 2 {
                        continue;
                    }
                    // Keep the meaning of the square in the heading, clear
                    // of every address, including the one a row below it.
                    let y = if screen.w >= width + 15 {
                        screen.y
                    } else {
                        pane.y
                    };
                    let x = pane.right().saturating_sub(width);
                    let style = Style {
                        fg: theme.text.fg,
                        ..theme.sidebar
                    };
                    grid.label(x + 2, y, text, style, pane.right() - 2);
                }
            }
        }
    }

    pub(super) fn ports_input(
        &mut self,
        replica: &Replica,
        input: &Input,
        area: SideArea,
    ) -> Option<Vec<Out>> {
        match input {
            Input::Mouse {
                kind, x, y, steps, ..
            } => {
                let (x, y) = (x.max(0.) as u16, y.max(0.) as u16);
                if matches!(kind, MouseKind::Left | MouseKind::Middle) {
                    match self.hit(x, y) {
                        Some(Hit::PortsClose) => return Some(self.close_ports(replica)),
                        Some(Hit::Ports) if *kind == MouseKind::Middle => {
                            return Some(self.close_ports(replica));
                        }
                        Some(Hit::Ports) => {
                            self.show_ports();
                            return Some(Vec::new());
                        }
                        _ => {}
                    }
                }
                if !self.side.shows_ports() || !area.screen().contains(x, y) {
                    return None;
                }
                match kind {
                    MouseKind::Left => {
                        if let Some((_, row, action)) =
                            self.ports.places.iter().find(|(r, ..)| r.contains(x, y))
                        {
                            let action = Action::Port {
                                row: row.clone(),
                                action: *action,
                            };
                            return Some(self.act_on(replica, SHELL, action));
                        }
                    }
                    MouseKind::ScrollUp | MouseKind::ScrollDown => {
                        self.ports.scroll(
                            *kind == MouseKind::ScrollDown,
                            3 * usize::from((*steps).max(1)),
                        );
                    }
                    _ => {}
                }
            }
            Input::Key { key, .. } if self.side.shows_ports() && self.side.focused => match key {
                Key::Esc => return Some(self.close_ports(replica)),
                Key::Down | Key::Up => self.ports.scroll(*key == Key::Down, 1),
                Key::PageDown | Key::PageUp => self.ports.scroll(
                    *key == Key::PageDown,
                    area.body.h.saturating_sub(2) as usize,
                ),
                _ => {}
            },
            _ => return None,
        }
        Some(Vec::new())
    }
}
