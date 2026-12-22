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

    /// What a narrow list says instead.
    pub fn short(self) -> &'static str {
        match self {
            Self::Open => "Open",
            Self::Stop => "Stop",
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

    /// Where it's forwarded, then who listens: what stands after its number.
    pub fn parts(&self) -> (String, String) {
        let forward = self
            .local
            .map(|local| format!("  \u{2192} localhost:{local}"))
            .unwrap_or_default();
        // Who listens; a port nothing listens on says so on a line of its own (`reason`).
        let who = match &self.listener {
            Some(l) => format!("  {} \u{b7} {}", l.command, l.tab),
            None => String::new(),
        };
        (forward, who)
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

    /// The forward with nothing but its port, for a list too narrow for "localhost:": a port is
    /// never cut, so this is the least a row says of where it goes.
    pub fn forward_least(&self) -> String {
        self.local
            .map(|local| format!("  \u{2192} {local}"))
            .unwrap_or_default()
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

/// Where a row's buttons stand, first to last, and whether they say the short words.
pub struct PortButtons(pub Vec<(PortAction, Rect)>, pub bool);

impl PortButtons {
    /// What a button says: the short word where the list is narrow.
    pub fn say(&self, action: PortAction) -> &'static str {
        if self.1 {
            action.short()
        } else {
            action.label()
        }
    }

    /// The action whose button holds the cell, if one does.
    pub fn at(&self, x: u16, y: u16) -> Option<PortAction> {
        self.0
            .iter()
            .find(|(_, chip)| chip.contains(x, y))
            .map(|(action, _)| *action)
    }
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

    /// The row at `y` and where its buttons stand, the last at the row's end. The number
    /// always keeps its place: a button that would cover it isn't drawn, the last button
    /// (Stop forwarding) the last to go. Where the whole words don't fit, the short ones go
    /// in; where even those would leave too little for the number and where it goes, they
    /// wait for the pointer, since what a row says outranks what it can do.
    pub fn buttons_at(&self, y: u16, measure: &dyn Measure) -> Option<(&PortRow, PortButtons)> {
        let screen = self.body();
        let (index, _) = self.slots().into_iter().find(|(_, at)| *at == y)?;
        let row = self.rows.get(index)?;
        let least = screen.x + 2 + PORT_COLUMN + 2;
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
        // The whole words where they and the forward both fit, else the short ones where those
        // do; where neither leaves the forward room, the buttons wait for the pointer, whole
        // where they fit the row at all, else short and as many as fit.
        let forward = row.forward_least();
        let said = format!("{:<1$}{forward}", row.id, PORT_COLUMN as usize);
        let leaves_room = |placed: &[(PortAction, Rect)]| {
            let first = placed.first().map_or(screen.right(), |(_, r)| r.x);
            let room = f32::from(first.saturating_sub(2).saturating_sub(screen.x + 2));
            measures::elide(&said, room, measure) == said
        };
        let (whole, whole_all) = lay(false);
        let (short, short_all) = lay(true);
        let (placed, short) = if whole_all && leaves_room(&whole) {
            (whole, false)
        } else if short_all && leaves_room(&short) {
            (short, true)
        } else if !self.pointed(y) {
            (Vec::new(), false)
        } else if whole_all {
            (whole, false)
        } else {
            (short, true)
        };
        Some((row, PortButtons(placed, short)))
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

    /// What a press at the cell does: the row's id and the action of the button pressed.
    pub fn press(&self, x: u16, y: u16, measure: &dyn Measure) -> Option<(u16, PortAction)> {
        let (row, buttons) = self.buttons_at(y, measure)?;
        buttons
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
                "with a button to open it in a browser.",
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
        for (_, y) in self.slots() {
            let Some((row, buttons)) = self.buttons_at(y, measure) else {
                continue;
            };
            let end = buttons
                .0
                .first()
                .map_or(screen.right(), |(_, r)| r.x.saturating_sub(2));
            let pointed = self.pointed(y);
            if pointed {
                let pane = self.pane;
                let lines = row.lines().min(screen.bottom().saturating_sub(y));
                let whole = Rect::new(pane.x, y, pane.right().saturating_sub(pane.x), lines);
                let band = measures::band(whole, self.edge, 0.0, measure);
                grid.panel(band, 12, Some(theme.row_hover), None);
            }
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
            let (forward, who) = row.parts();
            let room = f32::from(end.saturating_sub(next));
            // Where it's forwarded outranks who listens: the program goes first when short.
            let both = format!("{forward}{who}");
            // What goes first when the room is short: the program and tab, then "localhost:".
            // A port number is never cut.
            let mut said = measures::elide(&both, room, measure);
            if said != both && !forward.is_empty() {
                said = if measures::elide(&forward, room, measure) == forward {
                    forward.clone()
                } else {
                    let least = row.forward_least();
                    if measures::elide(&least, room, measure) == least {
                        least
                    } else {
                        String::new()
                    }
                };
            }
            grid.label(next, y, &said, words, end);
            // Why Open is dimmed, on the line under, standing where the forward's address does
            // (the arrow and a space come before it), so it reads as the row's own.
            if let Some(reason) = row.reason()
                && y + 1 < screen.bottom()
            {
                // Where its words stand is measured: with pictures the arrow and its spaces are
                // not four cells wide, and four cells in stood 27 px past "localhost".
                let at = f32::from(next) + measure.width("  \u{2192} ", Font::default());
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
            for &(action, chip) in &buttons.0 {
                self.draw_button(
                    grid,
                    theme,
                    measure,
                    chip,
                    buttons.say(action),
                    row.can(action),
                );
            }
        }
    }

    /// A quiet button at the end of a row, lighter under the pointer, as Problems' Ask Agent.
    fn draw_button(
        &self,
        grid: &mut Grid,
        theme: &Theme,
        measure: &dyn Measure,
        chip: Rect,
        words: &str,
        enabled: bool,
    ) {
        let quiet = theme.quiet_button(theme.row_hover);
        let on_it = enabled && self.hover.is_some_and(|h| chip.contains(h.0, h.1));
        let fill = if on_it {
            theme.quiet_button(quiet)
        } else {
            quiet
        };
        let cells = measures::button_cells(words, measure);
        let style = Style {
            // A button that does nothing now is dimmed; the row says why.
            fg: if enabled {
                theme.text.fg
            } else {
                theme.gutter.fg
            },
            bg: if measure.in_cells() {
                fill
            } else {
                theme.sidebar.bg
            },
            ..theme.sidebar
        };
        let from = grid.painted_so_far();
        grid.row_button((chip.x, chip.y), &cells, words, fill, style);
        grid.lift_since(from, measures::row_button_foot_lift(measure));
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
        assert_eq!(rows[2].parts().1, "", "the reason has a line of its own");
        assert_eq!(
            rows[2].reason(),
            Some("nothing listens on 8080 yet".to_string())
        );
        assert_eq!(rows[1].reason(), None);
        assert!(!rows[2].can(PortAction::Open) && rows[2].can(PortAction::Stop));
        assert!(rows[1].can(PortAction::Open));
    }
}
