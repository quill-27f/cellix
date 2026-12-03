//! A workspace's side of the layer above every workspace (`crate::above`): what asks for it,
//! and the button at the right end of the bar at the foot, before Compass and the bell, that
//! opens it on Workspaces. The layer itself belongs to the workspaces around this one.

use super::*;
use crate::above::Tab;

impl App {
    /// Asks the workspaces around this one for the layer above them all, on `tab`: up, or put
    /// away if it's up on that tab already. Inside Claude Code's pane there are no workspaces
    /// around it and no bar with the items that open it, so there's no layer either.
    pub(crate) fn ask_above(&mut self, tab: Tab) {
        if self.in_pane {
            self.say(format!(
                "{} opens over Cellix's own window, not inside Claude Code's pane",
                tab.name()
            ));
            return;
        }
        self.workspace_request = Some(WorkspaceRequest::Above(tab));
    }

    /// Where the button that opens Workspaces sits in the status bar, as (start, end)
    /// columns: before Compass's item, or the bell where Compass has none.
    pub(crate) fn status_workspaces(&self) -> Option<(u16, u16)> {
        if self.in_pane {
            return None;
        }
        let next = self.status_compass().or_else(|| self.status_bell());
        let end = match next {
            Some((at, _)) => at.saturating_sub(1),
            None => {
                let edge = self.size.0.saturating_sub(1);
                self.quit_button()
                    .map_or(edge, |cell| cell.x.saturating_sub(QUIT_LEAD))
            }
        };
        Some((end.saturating_sub(BELL_WIDTH), end))
    }

    /// The button itself: the four squares, the bell's size and in its kind of chip, lit while
    /// the layer shows Workspaces.
    pub(super) fn draw_status_workspaces(&self, grid: &mut Grid, (at, end): (u16, u16), y: u16) {
        let theme = &self.theme;
        let bar = theme.status;
        let hovered = self
            .hover
            .is_some_and(|h| h.1 == y && h.0 >= at && h.0 < end);
        let showing = self.above.get() == Some(Tab::Workspaces);
        let icon = status_icon(self.measure.as_ref());
        let side = icon + STATUS_PAD;
        let middle = at as f32 + f32::from(BELL_WIDTH) - side;
        let (top, bottom) = status_chip(self.measure.as_ref());
        let level = y as f32 + (top + bottom) / 2.0;
        if hovered || showing {
            let fill = if showing { theme.tint } else { theme.row_hover };
            let chip = Bounds::cells(middle - side, y as f32 + top, side * 2.0, bottom - top);
            grid.panel(chip, 22, Some(fill), None);
        }
        let color = if hovered || showing {
            theme.text.fg
        } else {
            bar.fg
        };
        grid.glyph(at as f32, y, Icon::Workspaces, color, "⊞", bar);
        if let Some(Paint::Icon { bounds, .. }) = grid.paint.last_mut() {
            *bounds = Bounds::cells(middle - icon, level - icon / 2.0, icon * 2.0, icon);
        }
    }

    /// The pointer has gone where this workspace isn't drawn: nothing here stays lit.
    pub(crate) fn unpoint(&mut self) {
        self.hover = None;
    }

    /// Only the bar at the foot, for when the layer above the workspaces covers the rest: the
    /// frame's colour everywhere else, which the layer draws over.
    pub(crate) fn draw_foot(&self, grid: &mut Grid) {
        grid.turn = self.turn();
        grid.cursor = None;
        grid.roomy = measures::roomy(self.measure.as_ref());
        grid.row_air = (self.measure.row_air() * 100.0).round() as u16;
        grid.fill(grid.area(), self.theme.activity);
        grid.edge = Some(self.theme.activity.bg);
        self.draw_status(grid);
    }

    /// This workspace's card in the layer: its name, folder and branch, its agents and what
    /// each is doing as the Agents list says it, how Compass has it, and what it last did.
    /// `index` is its place among the window's workspaces, and `here` whether the layer was
    /// opened from it.
    pub(crate) fn above_card(&self, index: usize, here: bool) -> crate::above::Card {
        use crate::above::{AgentLine, Card, State};
        use crate::agents::Urgency;
        let root = self.workspace.root().to_path_buf();
        let rows = self.agent_rows();
        let tops: Vec<&crate::agents::Row> = rows.iter().filter(|r| r.parent.is_none()).collect();
        let agents = tops
            .iter()
            .map(|row| {
                // Hooks' words often start with the agent's own name, which the line says first.
                let detail = (row.detail.strip_prefix(row.name.as_str()))
                    .map_or(row.detail.as_str(), str::trim_start)
                    .to_string();
                let row = crate::agents::Row {
                    detail,
                    ..(*row).clone()
                };
                let words = match row.urgency {
                    Urgency::NeedsYou if row.tells() && !row.detail.is_empty() => {
                        row.detail.clone()
                    }
                    Urgency::NeedsYou => "needs you".to_string(),
                    Urgency::Working if row.tells() => row.detail.clone(),
                    Urgency::Working => "working".to_string(),
                    Urgency::Done => match row.since {
                        Some(at) if since_words(at) == "now" => "done just now".to_string(),
                        Some(at) => format!("done {} ago", since_words(at)),
                        None => "done".to_string(),
                    },
                    Urgency::Idle => "idle".to_string(),
                };
                AgentLine {
                    name: row.name,
                    urgency: row.urgency,
                    words,
                }
            })
            .collect();
        let since = |urgency: Urgency| {
            (tops.iter())
                .filter(|r| r.urgency == urgency)
                .filter_map(|r| r.since)
                .min()
        };
        let tile = self.tile_state();
        let state = match tile {
            TileState::NeedsYou => State::Asking,
            TileState::Working => State::Working,
            TileState::Done(_) => State::Done,
            TileState::Stopped(_) => State::Stopped,
            TileState::Idle | TileState::Nothing => State::Idle,
        };
        let last = match tile {
            TileState::NeedsYou => match since(Urgency::NeedsYou).map(since_words) {
                Some(words) if words != "now" => format!("Waiting {words}"),
                _ => "Waiting for you".to_string(),
            },
            TileState::Working => match since(Urgency::Working) {
                Some(at) => format!("Working for {}", since_words(at)),
                None => "Working".to_string(),
            },
            TileState::Done(at) => match since_words(at).as_str() {
                "now" => "Finished just now".to_string(),
                words => format!("Finished {words} ago"),
            },
            TileState::Stopped(n) => {
                let what = if n == 1 { "session" } else { "sessions" };
                format!("{n} {what} stopped with the machine")
            }
            TileState::Idle | TileState::Nothing => {
                let commit = self.compass.project_of(&root).and_then(|p| p.last_commit);
                match commit {
                    Some(at) => format!(
                        "Last commit {}",
                        crate::compass_view::when_words(at, crate::compass::now_ms())
                    ),
                    None if !tops.is_empty() => "Its agents are idle".to_string(),
                    None => "Open, nothing running".to_string(),
                }
            }
        };
        Card {
            name: crate::compass_view::folder_name(&root),
            place: crate::above::tilde(&root, self.branch.as_deref()),
            index: Some(index),
            here,
            state,
            agents,
            tracked: crate::above::tracked(&self.compass, &root),
            last,
            resume: self.stopped_count() > 0,
            root,
        }
    }
}

/// How long since, in the words a card says: "2 min", "3 h", "now".
fn since_words(at: std::time::Instant) -> String {
    crate::inbox::age(at, std::time::Instant::now())
}
