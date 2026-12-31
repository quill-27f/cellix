//! The + belongs to the window. Only one answer to its own request
//! can open the menu. A pick sends the row number back to the workspace.
use super::{Applied, Hit, LinkPick, Out, Replica, Window};
use cellix_render::{Measure, Rect};
use cellix_wire::state::{Action, SHELL, StartPress, StarterKind, Starters};

#[derive(Default, Debug)]
pub(super) struct Pending {
    request: Option<u64>,
    answer: Option<Starters>,
}

impl Window {
    pub(super) fn ask_starters(&mut self, replica: &Replica) -> Vec<Out> {
        let out = self.act_on(replica, SHELL, Action::StartProgram(StartPress::List));
        self.starters.request = Some(self.serial);
        out
    }

    pub(super) fn take_starters(&mut self, replica: &Replica, applied: &Applied) {
        if applied.snapshot || !self.side.open {
            self.starters = Pending::default();
            if matches!(
                self.menu.as_ref().and_then(|m| m.action(0)),
                Some(LinkPick::StartProgram { .. })
            ) {
                self.menu = None;
            }
            return;
        }
        if let Some(serial) = self.starters.request
            && replica.through >= serial
        {
            self.starters.request = None;
            self.starters.answer = applied
                .starters
                .as_ref()
                .filter(|s| s.serial == serial)
                .cloned();
        }
    }

    pub(super) fn starter_menu(&mut self, measure: &dyn Measure, clear: bool) {
        let Some(answer) = self.starters.answer.take() else {
            return;
        };
        if !clear || self.menu.is_some() || self.palette.is_open() {
            return;
        }
        let from = match self.side.splits.target {
            Some(g) => Hit::StartIn(g),
            None => Hit::StartProgram,
        };
        let Some((button, _)) = self.hits.iter().find(|(_, hit)| *hit == from) else {
            return;
        };
        let serial = answer.serial;
        let rows = answer.rows.into_iter().enumerate().map(|(index, row)| {
            let action = match row.kind {
                StarterKind::Worktree => LinkPick::NewWorktree,
                _ => LinkPick::StartProgram {
                    serial,
                    index: index as u32,
                    launch: !matches!(row.kind, StarterKind::ReviewWaiting),
                },
            };
            (row, action)
        });
        let items = crate::agents::start_items(rows, &self.theme);
        let screen = Rect::new(0, 0, self.size.0.saturating_sub(1), self.size.1);
        let at = (button.x, button.bottom());
        let mut menu = crate::menu::Menu::new(at, items, measure, screen);
        if menu.top() == at.1 {
            menu.hang(measure, screen);
        }
        menu.from = Some((button.x + 1, button.y));
        self.menu = Some(menu);
    }

    pub(super) fn pick_starter(
        &mut self,
        replica: &Replica,
        serial: u64,
        index: u32,
        launch: bool,
    ) -> Vec<Out> {
        let out = self.act_on(
            replica,
            SHELL,
            Action::StartProgram(StartPress::Pick { serial, index }),
        );
        if launch {
            self.launching = Some(super::launch::Launch::new(self.serial));
        } else {
            self.side.focused = false;
        }
        out
    }
}
