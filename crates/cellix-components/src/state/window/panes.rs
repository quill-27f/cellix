//! The editor's panes side by side, and what takes the window while the rest waits, as on
//! frames. All of it is this window's own: nothing goes over the wire.

use cellix_input::Command;
use cellix_render::Rect;
use cellix_wire::state::ObjectId;

use super::{Hit, Out, Pane, Replica, Window, side};

/// What shows, compared before and after something happens, so a maximized part gives the
/// window back when what was asked for is hidden behind it.
#[derive(Clone, PartialEq)]
pub(super) struct InView {
    side: (bool, Option<ObjectId>, Option<side::Panel>),
    sidebar: [bool; 5],
    editor: (Option<ObjectId>, usize),
    panes: usize,
    over: Option<super::Over>,
}

impl Window {
    pub(super) fn in_view(&self, replica: &Replica) -> InView {
        InView {
            side: self.side.in_front(),
            sidebar: [
                self.tree_hidden,
                self.todos.shown,
                self.outline.shown,
                self.source.shown,
                self.project.shown,
            ],
            editor: (self.active(), replica.shell.tabs.len()),
            panes: self.panes.len(),
            over: self.over(),
        }
    }

    /// What a maximized part hides, in the frame route's words, and the way back from a file.
    pub(super) fn hidden_said(&self, replica: &Replica) -> Option<String> {
        // The Agents layout's header names the file itself.
        if self.over().is_some() || self.agents_layout() {
            return None;
        }
        let id = self.active()?;
        let name = &replica.shell.tabs.iter().find(|tab| tab.id == id)?.label;
        if self.editor_maximized {
            Some(format!(
                "Sidebar and panes hidden while {name} is maximized · double-click its tab to restore"
            ))
        } else if self.side.maximized && self.side.in_front().0 {
            Some(format!("{name} hidden while the pane is maximized"))
        } else {
            None
        }
    }

    /// Gives the window back when what was just asked for stands behind what's maximized.
    pub(super) fn keep_in_view(&mut self, before: &InView, replica: &Replica) {
        if !self.editor_maximized && !self.side.maximized {
            return;
        }
        let now = self.in_view(replica);
        let around = now.sidebar != before.sidebar
            || now.panes != before.panes
            || now.over != before.over && now.over.is_some();
        if self.editor_maximized && (around || now.side.0 && now.side != before.side) {
            self.editor_maximized = false;
        }
        if self.side.maximized && (around || !now.side.0 || now.editor != before.editor) {
            self.side.maximized = false;
        }
        self.lay_out();
    }

    /// The panes' areas in `body`: equal shares with a column between, or all of it for the
    /// one with the keyboard where there's no room for two or it's maximized.
    pub(super) fn pane_areas(&self, body: Rect) -> Vec<Rect> {
        let n = self.panes.len().max(1);
        if n > 1 && (self.compact() || self.editor_maximized) {
            return (0..n)
                .map(|i| {
                    Rect::new(
                        body.x,
                        body.y,
                        if i == self.focus { body.w } else { 0 },
                        body.h,
                    )
                })
                .collect();
        }
        let width = body.w / n as u16;
        (0..n)
            .map(|i| {
                let x = body.x + width * i as u16;
                let w = if i + 1 == n {
                    body.right() - x
                } else {
                    width.saturating_sub(1)
                };
                Rect::new(x, body.y, w, body.h)
            })
            .collect()
    }

    /// The panes' commands. None for any other.
    pub(super) fn pane_command(&mut self, replica: &Replica, command: Command) -> Option<Vec<Out>> {
        match command {
            Command::SplitPane if self.compact() => {
                self.said = Some("Not enough room to split".into());
            }
            Command::SplitPane => {
                self.clear_carets();
                let mut pane = Pane::showing(self.active());
                if let (Some(id), Some(from)) = (self.active(), self.panes.get(self.focus)) {
                    pane.set_view(id, from.view());
                    pane.fold_as(from);
                }
                self.panes.push(pane);
                self.focus = self.panes.len() - 1;
            }
            Command::FocusNextPane => {
                self.clear_carets();
                self.focus = (self.focus + 1) % self.panes.len();
            }
            Command::MaximizeEditor => self.maximize_editor(),
            Command::MaximizePane => {
                if self.side.maximized {
                    self.side.maximized = false;
                } else if self.side.in_front().1.is_none() && self.side.in_front().2.is_none() {
                    // As Ctrl+J: the server starts a terminal when there's nothing to show.
                    self.side.bring();
                    let toggle = super::Action::Command("toggle_terminal".into());
                    let on = self.file().unwrap_or(super::SHELL);
                    return Some(self.act_on(replica, on, toggle));
                } else {
                    self.editor_maximized = false;
                    self.side.bring();
                    self.side.maximized = true;
                }
            }
            _ => return self.group_command(replica, command),
        }
        self.lay_out();
        Some(Vec::new())
    }

    /// Lets the editor in front take the window, or gives it back.
    pub(super) fn maximize_editor(&mut self) {
        if self.editor_maximized {
            self.editor_maximized = false;
        } else if self.active().is_none() {
            self.said = Some("Open a file to maximize it".into());
        } else {
            self.side.focused = false;
            self.side.maximized = false;
            self.editor_maximized = true;
        }
        self.lay_out();
    }

    /// A pane whose file closed goes with it while another is left to show.
    pub(super) fn close_panes(&mut self, open: &[ObjectId]) {
        let mut i = 0;
        while i < self.panes.len() {
            let closed = self.panes[i].doc.is_some_and(|id| !open.contains(&id));
            if closed && self.panes.len() > 1 {
                self.panes.remove(i);
                if self.focus > i || self.focus == self.panes.len() {
                    self.focus -= 1;
                }
                // Hits name panes by their place.
                self.hits
                    .retain(|(_, hit)| !matches!(hit, Hit::Text { .. }));
                self.scrolling = None;
            } else {
                i += 1;
            }
        }
    }
}
