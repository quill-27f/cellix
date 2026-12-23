//! The Ports list as data: what a workspace's programs listen on and what a window forwards,
//! as rows with a stable id each (the remote port) and the actions a row offers. Every client
//! lays out and draws the same rows; a press resolves to `(id, action)`, so a window that
//! draws from state can send it as it is.

use cellix_render::{Font, Grid, Measure, Rect, Style};
use serde::{Deserialize, Serialize};

use crate::measures;
use crate::theme::{Theme, readable};

/// A port something of the workspace listens on.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Listener {
    pub port: u16,
    /// The tab whose program, or one it started, listens.
    pub tab: String,
    /// What listens, as a person reads it: the program and its first words.
    pub command: String,
}

/// A row: a port on the workspace's machine, who listens on it, and where this window
/// forwards it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PortRow {
    /// The remote port: what a row is told by, however the list is sorted or scrolled.
    pub id: u16,
    pub listener: Option<Listener>,
    /// The port this window listens on, on its own computer, when it forwards this one.
    pub local: Option<u16>,
}

/// What a row's button does.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum PortAction {
    /// Opens the port's page in the window's browser, forwarding it where it must.
    Open,
    /// Cancels this window's forward of the port.
    Stop,
}

impl PortAction {
    pub fn label(self) -> &'static str {
        match self {
            Self::Open => "Open in browser",
            Self::Stop => "Stop forwarding",
        }
    }
}

impl PortRow {
    /// The buttons it has, first to last: Stop forwarding only where it's forwarded.
    pub fn actions(&self) -> Vec<PortAction> {
        let mut actions = vec![PortAction::Open];
        if self.local.is_some() {
            actions.push(PortAction::Stop);
        }
        actions
    }

    /// Whether the button does anything: Open needs something listening, or it opens a page
    /// that isn't there.
    pub fn can(&self, action: PortAction) -> bool {
        match action {
            PortAction::Open => self.listener.is_some(),
            PortAction::Stop => true,
        }
    }

    /// The address the row's page is at on this computer: where it's forwarded, else the
    /// port itself (VS Code's Local Address). It is what a press opens.
    pub fn address(&self) -> String {
        format!("localhost:{}", self.local.unwrap_or(self.id))
    }

    /// What stands before the address: an arrow where the port goes somewhere else.
    pub fn lead(&self) -> &'static str {
        if self.local.is_some() {
            "  \u{2192} "
        } else {
            "  "
        }
    }

    /// Who listens, after the address; a port nothing listens on says so on a line of its own
    /// (`reason`).
    pub fn who(&self) -> String {
        match &self.listener {
            Some(l) => format!("  {} \u{b7} {}", l.command, l.tab),
            None => String::new(),
        }
    }

    /// Why Open is dimmed, for the quiet line under a row nothing listens behind: it stays in
    /// view at any width, where beside two buttons it had no room.
    pub fn reason(&self) -> Option<String> {
        self.listener
            .is_none()
            .then(|| format!("nothing listens on {} yet", self.id))
    }

    /// How many lines the row takes: its own, and the reason's under it.
    pub fn lines(&self) -> u16 {
        1 + u16::from(self.listener.is_none())
    }

    /// The address with nothing but its port, for a list too narrow for "localhost:": a port
    /// is never cut, so this is the least a row says of where it goes.
    pub fn address_least(&self) -> String {
        self.local.unwrap_or(self.id).to_string()
    }
}

/// The rows: every port listened on, and forwards of ports nothing listens on now, by port.
/// `forwards` are `(remote, local)`.
pub fn rows(listeners: &[Listener], forwards: &[(u16, u16)]) -> Vec<PortRow> {
    let local = |port: u16| forwards.iter().find(|f| f.0 == port).map(|f| f.1);
    let mut rows: Vec<PortRow> = listeners
        .iter()
        .map(|l| PortRow {
            id: l.port,
            listener: Some(l.clone()),
            local: local(l.port),
        })
        .collect();
    for (remote, local) in forwards {
        if !rows.iter().any(|r| r.id == *remote) {
            rows.push(PortRow {
                id: *remote,
                listener: None,
                local: Some(*local),
            });
        }
    }
    rows.sort_by_key(|r| r.id);
    rows
}

/// The rows the list's heading takes above the first port.
pub const HEADER_ROWS: u16 = 1;

/// Cells the port number has before what follows it, so a three- and a five-digit port start
/// what they say in the same column.
const PORT_COLUMN: u16 = 5;

/// Cells a row's Stop takes at its end: a quiet stop square with a cell of air either side.
const STOP_WIDTH: u16 = 3;

/// Where a row's places that take a press stand, first to last: its address, which opens the
/// page (VS Code's Ports view makes the address the link), and, where this window forwards
/// it, the stop square at the row's end that stops forwarding.
pub struct PortButtons(pub Vec<(PortAction, Rect)>);

impl PortButtons {
    /// The action whose place holds the cell, if one does.
    pub fn at(&self, x: u16, y: u16) -> Option<PortAction> {
        self.0
            .iter()
            .find(|(_, place)| place.contains(x, y))
            .map(|(action, _)| *action)
    }
}

/// What a row says after its number, as the room allows.
struct Shown {
    lead: &'static str,
    address: String,
    who: String,
}

/// A row as laid out: what it says, where it can be pressed, and where its words end.
struct Placed {
    shown: Shown,
    places: PortButtons,
    /// Where the words stop: before the stop square when there is one.
    end: u16,
}

/// The list as a window draws and presses it: the rows, how far they're scrolled, where they
/// go and where the pointer is.
pub struct PortsView<'a> {
    pub rows: &'a [PortRow],
    /// The first row shown.
    pub top: usize,
    /// Where the rows go.
    pub screen: Rect,
    /// The whole pane, for the band under a row the pointer is on.
    pub pane: Rect,
    /// The pane's edge, in the screen's pixels, for that band.
    pub edge: f32,
    pub hover: Option<(u16, u16)>,
}

impl PortsView<'_> {
    /// Where the rows go: the screen under the heading.
    fn body(&self) -> Rect {
        let s = self.screen;
        let head = HEADER_ROWS.min(s.h.saturating_sub(1));
        Rect::new(s.x, s.y + head, s.w, s.h - head)
    }

    /// The rows shown, each with the line its first line is on: a row nothing listens behind
    /// takes a second line for its reason, and the last row shown may lose it to the screen's end.
    fn slots(&self) -> Vec<(usize, u16)> {
        let screen = self.body();
        let mut y = screen.y;
        let mut slots = Vec::new();
        for (index, row) in self.rows.iter().enumerate().skip(self.top) {
            if y >= screen.bottom() {
                break;
            }
            slots.push((index, y));
            y += row.lines();
        }
        slots
    }

    /// What the row says in `room` columns: the program and tab go first when it's short, then
    /// "localhost:". The port is never cut, so what's left of the address is its number.
    fn shown(row: &PortRow, room: f32, measure: &dyn Measure) -> Shown {
        let (lead, address, who) = (row.lead(), row.address(), row.who());
        let font = Font::default();
        let wide = |text: &str| measure.width(text, font);
        let forward = wide(lead) + wide(&address);
        if forward > room {
            let least = row.address_least();
            let fits = wide(lead) + wide(&least) <= room;
            return Shown {
                lead,
                address: if fits { least } else { String::new() },
                who: String::new(),
            };
        }
        // What room is left after the address goes to who listens, if it's enough to read.
        let left = room - forward;
        let who = if wide(&who) <= left {
            who
        } else if left >= 8.0 {
            measures::elide(&who, left, measure)
        } else {
            String::new()
        };
        Shown { lead, address, who }
    }

    /// The row at `y` laid out: the stop square keeps its place at the end, the address stands after
    /// the number, and a press on either does what it says.
    fn place(&self, row: &PortRow, y: u16, measure: &dyn Measure) -> Placed {
        let screen = self.body();
        let next = screen.x + 2 + PORT_COLUMN;
        let mut end = screen.right().saturating_sub(2);
        let mut places = Vec::new();
        let mut stop = None;
        if row.local.is_some() {
            end = end.saturating_sub(STOP_WIDTH);
            stop = Some(Rect::new(end, y, STOP_WIDTH, 1));
            end = end.saturating_sub(1);
        }
        let room = f32::from(end.saturating_sub(next));
        let shown = Self::shown(row, room, measure);
        if !shown.address.is_empty() {
            let font = Font::default();
            let from = f32::from(next) + measure.width(shown.lead, font);
            let to = from + measure.width(&shown.address, font);
            let x = from.floor() as u16;
            places.push((
                PortAction::Open,
                Rect::new(x, y, (to.ceil() as u16).saturating_sub(x).max(1), 1),
            ));
        }
        if let Some(stop) = stop {
            places.push((PortAction::Stop, stop));
        }
        Placed {
            shown,
            places: PortButtons(places),
            end,
        }
    }

    /// The row at `y` and where its places that take a press stand.
    pub fn buttons_at(&self, y: u16, measure: &dyn Measure) -> Option<(&PortRow, PortButtons)> {
        let (index, _) = self.slots().into_iter().find(|(_, at)| *at == y)?;
        let row = self.rows.get(index)?;
        Some((row, self.place(row, y, measure).places))
    }

    /// Whether the pointer is on the row whose first line is `y`, on either of its lines.
    fn pointed(&self, y: u16) -> bool {
        let lines = self
            .slots()
            .into_iter()
            .find(|(_, at)| *at == y)
            .and_then(|(index, _)| self.rows.get(index))
            .map_or(1, PortRow::lines);
        self.hover
            .is_some_and(|h| Rect::new(self.screen.x, y, self.screen.w, lines).contains(h.0, h.1))
    }

    /// What a press at the cell does: the row's id and the action of the place pressed.
    pub fn press(&self, x: u16, y: u16, measure: &dyn Measure) -> Option<(u16, PortAction)> {
        let (row, places) = self.buttons_at(y, measure)?;
        places
            .at(x, y)
            .filter(|action| row.can(*action))
            .map(|action| (row.id, action))
    }

    /// Draws the list.
    pub fn draw(&self, grid: &mut Grid, theme: &Theme, measure: &dyn Measure) {
        let screen = self.body();
        grid.fill(self.screen, theme.sidebar);
        let quiet = Style {
            fg: theme.gutter.fg,
            ..theme.sidebar
        };
        let head = Style {
            fg: theme.tab.fg,
            bold: true,
            ..theme.sidebar
        };
        if self.screen.h > HEADER_ROWS {
            let title = if self.rows.is_empty() {
                "PORTS".to_string()
            } else {
                format!("PORTS \u{b7} {}", self.rows.len())
            };
            grid.label(
                self.screen.x + 2,
                self.screen.y,
                &title,
                head,
                self.screen.right(),
            );
        }
        if self.rows.is_empty() {
            for (line, words) in [
                "No ports yet.",
                "Start a dev server in a terminal and it appears here,",
                "with its address as a link to open.",
            ]
            .into_iter()
            .enumerate()
            {
                // The first line says the state, in the text's colour; the others explain, quietly.
                let style = if line == 0 {
                    Style {
                        fg: theme.text.fg,
                        ..theme.sidebar
                    }
                } else {
                    quiet
                };
                grid.label(
                    screen.x + 2,
                    screen.y + line as u16,
                    words,
                    style,
                    screen.right(),
                );
            }
            return;
        }
        let font = Font::default();
        for (_, y) in self.slots() {
            let Some(row) = self
                .slots()
                .into_iter()
                .find(|(_, at)| *at == y)
                .and_then(|(index, _)| self.rows.get(index))
            else {
                continue;
            };
            let placed = self.place(row, y, measure);
            let end = placed.end;
            let pointed = self.pointed(y);
            if pointed {
                let pane = self.pane;
                let lines = row.lines().min(screen.bottom().saturating_sub(y));
                let whole = Rect::new(pane.x, y, pane.right().saturating_sub(pane.x), lines);
                let band = measures::band(whole, self.edge, 0.0, measure);
                grid.panel(band, 12, Some(theme.row_hover), None);
            }
            let ground = if pointed {
                theme.row_hover
            } else {
                theme.sidebar.bg
            };
            let words = Style {
                fg: if pointed {
                    readable(theme.gutter.fg, theme.row_hover, 5.0)
                } else {
                    theme.gutter.fg
                },
                ..theme.sidebar
            };
            let number = Style {
                fg: theme.text.fg,
                ..theme.sidebar
            };
            grid.label(screen.x + 2, y, &row.id.to_string(), number, end);
            let next = screen.x + 2 + PORT_COLUMN;
            let Shown { lead, address, who } = &placed.shown;
            let on_link =
                |action| {
                    placed.places.0.iter().any(|(a, r)| {
                        *a == action && self.hover.is_some_and(|h| r.contains(h.0, h.1))
                    })
                };
            // The address is the link where the page can be opened: in the accent, underlined
            // under the pointer; where nothing listens it is plain words.
            let link = row.can(PortAction::Open);
            let address_style = if link {
                Style {
                    fg: readable(theme.accent, ground, 4.5),
                    underline: on_link(PortAction::Open),
                    ..theme.sidebar
                }
            } else {
                words
            };
            let mut x = f32::from(next);
            let mut cell = next;
            for (text, style) in [
                (lead.to_string(), words),
                (address.clone(), address_style),
                (who.clone(), words),
            ] {
                if text.is_empty() {
                    continue;
                }
                cell = grid.label_at(x, cell, y, &text, style, end, 100);
                x += measure.width(&text, font);
            }
            // Why the page can't be opened, on the line under, standing where the address does
            // (after its lead, the arrow and a space), so it reads as the row's own. Measured:
            // with pictures the arrow and its spaces are not four cells wide, and four cells in
            // stood 27 px past "localhost" (0.39's release fix).
            if let Some(reason) = row.reason()
                && y + 1 < screen.bottom()
            {
                let at = f32::from(next) + measure.width(lead, font);
                grid.label_at(
                    at,
                    at.floor() as u16,
                    y + 1,
                    &reason,
                    words,
                    screen.right(),
                    100,
                );
            }
            if let Some((_, stop)) = placed.places.0.iter().find(|(a, _)| *a == PortAction::Stop) {
                self.draw_stop(grid, theme, measure, *stop, on_link(PortAction::Stop));
            }
        }
    }

    /// The quiet stop square at a forwarded row's end, lighter under the pointer: it stops forwarding.
    fn draw_stop(
        &self,
        grid: &mut Grid,
        theme: &Theme,
        measure: &dyn Measure,
        place: Rect,
        on_it: bool,
    ) {
        let fill = theme.quiet_button(theme.row_hover);
        // Dimmer than the words at rest, so it recedes, yet 3:1 against the pane as a control
        // needs (it was 2.99:1 in the light theme), and in the text's colour under the pointer.
        // A stop square, not a ×: the pane's own tab close is a × (the ui-expert's review of
        // #156).
        let style = Style {
            fg: if on_it {
                theme.text.fg
            } else {
                readable(
                    crate::theme::mix(theme.gutter.fg, theme.sidebar.bg, 0.3),
                    theme.sidebar.bg,
                    3.0,
                )
            },
            bg: if on_it { fill } else { theme.sidebar.bg },
            ..theme.sidebar
        };
        if on_it && !measure.in_cells() {
            let chip = cellix_render::Bounds::cells(
                f32::from(place.x),
                f32::from(place.y) + 0.1,
                f32::from(place.w),
                0.8,
            );
            grid.panel(chip, 22, Some(fill), None);
        }
        // In the middle of its box: an icon stands two columns wide from `GLYPH_LEAD` before
        // where it's put (it stood 5 px right of the middle). On the cell tier, the middle cell.
        let middle = f32::from(place.x) + f32::from(place.w) / 2.0;
        grid.glyph_in(
            (
                middle - 1.0 + cellix_render::GLYPH_LEAD,
                place.x + place.w / 2,
            ),
            place.y,
            (cellix_render::Icon::Stop, style.fg),
            "\u{25a0}",
            style,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn listener(port: u16) -> Listener {
        Listener {
            port,
            tab: "Terminal".into(),
            command: "node server.js".into(),
        }
    }

    #[test]
    fn rows_join_listeners_and_forwards_by_the_remote_port() {
        let rows = rows(
            &[listener(5173), listener(3000)],
            &[(5173, 51001), (8080, 51002)],
        );
        let ids: Vec<u16> = rows.iter().map(|r| r.id).collect();
        assert_eq!(ids, [3000, 5173, 8080]);
        assert_eq!(rows[0].local, None);
        assert_eq!(rows[1].local, Some(51001));
        assert_eq!(rows[2].listener, None);
        assert_eq!(rows[0].actions(), [PortAction::Open]);
        assert_eq!(rows[1].actions(), [PortAction::Open, PortAction::Stop]);
        assert_eq!(rows[2].who(), "", "the reason has a line of its own");
        assert_eq!(
            rows[2].reason(),
            Some("nothing listens on 8080 yet".to_string())
        );
        assert_eq!(rows[1].reason(), None);
        assert!(!rows[2].can(PortAction::Open) && rows[2].can(PortAction::Stop));
        assert!(rows[1].can(PortAction::Open));
    }
}
