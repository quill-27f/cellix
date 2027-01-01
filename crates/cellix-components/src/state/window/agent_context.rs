//! Agent Context in the sidebar. The server reads what the agent works from while it's shown;
//! the folds, the scroll and the row picked are this window's.
use super::{Input, Key, MouseKind, Out, Replica, Window};
use crate::context::{Hit, View};
use crate::state::replica::Applied;
use cellix_render::Measure;
use cellix_wire::context::{Press, SINCE};
use cellix_wire::state::{Action, SHELL};

#[derive(Debug, Default)]
pub(super) struct Panel {
    pub shown: bool,
    watching: bool,
    pub view: View,
    /// What was last on the screen, which a press is for.
    pub drawn: Option<u64>,
}

impl Panel {
    pub fn take(&mut self, applied: &Applied) {
        if applied.snapshot {
            self.watching = false;
        }
        if let Some(page) = &applied.context {
            self.view.take((**page).clone());
        }
    }
}

impl Window {
    /// Agent Context as this window holds it.
    pub fn agent_context(&self) -> &cellix_wire::context::Page {
        &self.agent_context.view.page
    }

    pub(super) fn show_agent_context(&mut self, replica: &Replica) -> Vec<Out> {
        let was = self.agent_context.shown;
        self.show_files();
        self.tree_hidden = was && !self.tree_hidden;
        self.agent_context.shown = true;
        self.side.focused = false;
        self.lay_out();
        let mut out = self.watch_agent_context(replica);
        out.extend(self.watch_source(replica));
        out.extend(self.watch_outline(replica));
        out.extend(self.watch_todos(replica));
        out
    }

    pub(super) fn watch_agent_context(&mut self, replica: &Replica) -> Vec<Out> {
        let shown = self.agent_context.shown && !self.tree_hidden && replica.minor >= SINCE;
        if self.agent_context.watching == shown {
            return Vec::new();
        }
        self.agent_context.watching = shown;
        let press = if shown { Press::Show } else { Press::Hide };
        self.act_on(replica, SHELL, Action::Context(press))
    }

    pub(super) fn agent_context_input(
        &mut self,
        replica: &Replica,
        input: &Input,
        measure: &dyn Measure,
    ) -> Option<Vec<Out>> {
        if !self.agent_context.shown || self.tree_hidden {
            return None;
        }
        let area = self.layout().tree?;
        if self.compact() && !self.side.focused && matches!(input, Input::Key { key: Key::Esc, .. })
        {
            self.tree_hidden = true;
            return Some(self.watch_agent_context(replica));
        }
        let Input::Mouse {
            x, y, kind, steps, ..
        } = input
        else {
            return None;
        };
        let (x, y) = (*x as u16, *y as u16);
        if !area.contains(x, y) {
            return None;
        }
        let panel = &mut self.agent_context;
        match kind {
            MouseKind::ScrollDown | MouseKind::ScrollUp => {
                let by = isize::from((*steps).max(1)) * 3;
                let by = if *kind == MouseKind::ScrollUp {
                    -by
                } else {
                    by
                };
                panel.view.scroll_by(by, measure);
            }
            MouseKind::Left => {
                let serial = panel.view.page.serial;
                if panel.drawn != Some(serial) {
                    self.said = Some("Agent Context changed. Choose the row again".into());
                    return Some(Vec::new());
                }
                let hit = panel.view.hit(area, y, measure)?;
                let press = match panel.view.click(hit, measure) {
                    Some(Hit::Agent) => Press::Next,
                    Some(Hit::Open(row)) => Press::Open { serial, row },
                    _ => return Some(Vec::new()),
                };
                self.side.focused = false;
                let mut out = Vec::new();
                if matches!(press, Press::Open { .. }) {
                    self.mark_jump(replica);
                    // The file comes in front of Compass's page or Review's, which closes.
                    out.extend(self.close_compass(replica));
                    out.extend(self.close_setup(replica));
                    out.extend(self.close_review(replica));
                    if self.compact() {
                        self.tree_hidden = true;
                    }
                }
                out.extend(self.act_on(replica, SHELL, Action::Context(press)));
                return Some(out);
            }
            _ => {}
        }
        Some(Vec::new())
    }
}
