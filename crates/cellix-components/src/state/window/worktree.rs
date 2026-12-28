//! New Worktree. Retain the local draft while the checkout details arrive.
//! Never send Create twice, or send a draft to a different connection.
use super::super::replica::{Applied, Replica};
use super::{Out, Window};
use crate::worktree::{Form, Intent, Layout};
use cellix_input::{Command, Key};
use cellix_render::{Grid, Measure};
use cellix_wire::state::{Action, Outcome, Reply, SHELL, WorktreePress};
use cellix_wire::{Input, MouseKind};

#[derive(Clone, Debug, PartialEq, Eq)]
enum Stage {
    Opening(u64),
    Ready(u64),
    Creating { request: u64, offer: u64 },
    Disconnected,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Draft {
    form: Form,
    stage: Stage,
}

impl Draft {
    pub(super) fn disconnect(&mut self) {
        self.form.error = Some(
            match self.stage {
                Stage::Creating { .. } => {
                    "Connection lost. Check the worktree before trying again."
                }
                _ => "Reconnected. Copy the branch name and reopen New Worktree.",
            }
            .into(),
        );
        self.stage = Stage::Disconnected;
    }
}

impl Window {
    pub(super) fn new_worktree(&mut self, replica: &Replica) -> Vec<Out> {
        if self.worktree.is_some() {
            return Vec::new();
        }
        let out = self.act_on(replica, SHELL, Action::Worktree(WorktreePress::New));
        self.worktree = Some(Box::new(Draft {
            stage: Stage::Opening(self.serial),
            form: Form::new(("…".into(), "…".into()), String::new(), Vec::new()),
        }));
        out
    }

    pub(super) fn take_worktree(&mut self, applied: &Applied) {
        let Some(draft) = &mut self.worktree else {
            return;
        };
        if applied.snapshot && draft.stage != Stage::Disconnected {
            draft.disconnect();
        } else if let Some(info) = &applied.worktree
            && draft.stage == Stage::Opening(info.serial)
        {
            draft.form.from.clone_from(&info.from);
            draft.form.prefix.clone_from(&info.prefix);
            draft.form.agents.clone_from(&info.agents);
            draft.stage = Stage::Ready(info.serial);
        }
    }

    pub(super) fn worktree_reply(&mut self, reply: &Reply) -> bool {
        let Some(draft) = &mut self.worktree else {
            return false;
        };
        match draft.stage {
            Stage::Opening(serial) if serial == reply.serial && reply.outcome != Outcome::Done => {
                self.worktree = None;
                false // Let the window show why it couldn't open.
            }
            Stage::Creating { request, offer } if request == reply.serial => {
                if reply.outcome == Outcome::Done {
                    self.worktree = None;
                } else {
                    draft.stage = Stage::Ready(offer);
                    draft.form.error = Some(
                        reply
                            .correction
                            .clone()
                            .unwrap_or_else(|| "Could not create the worktree".into()),
                    );
                }
                true
            }
            _ => false,
        }
    }

    pub(super) fn draw_worktree(&self, grid: &mut Grid, measure: &dyn Measure) {
        if let Some(draft) = &self.worktree {
            Layout {
                size: self.size,
                measure,
                theme: &self.theme,
            }
            .draw(
                grid,
                &draft.form,
                self.hover.map(|_| self.pointer),
                matches!(draft.stage, Stage::Ready(_)),
            );
        }
    }

    pub(super) fn worktree_command(&mut self, command: Command) -> Vec<Out> {
        let Some(draft) = &mut self.worktree else {
            return Vec::new();
        };
        if matches!(draft.stage, Stage::Creating { .. }) {
            return Vec::new();
        }
        let field = &mut draft.form.branch;
        if matches!(command, Command::Copy | Command::Cut) {
            let text = field.selected().map(str::to_owned);
            if command == Command::Cut {
                field.delete_selection();
            }
            return text.into_iter().map(Out::Clipboard).collect();
        }
        field.run(command);
        Vec::new()
    }

    pub(super) fn worktree_input(
        &mut self,
        replica: &mut Replica,
        input: &Input,
        measure: &dyn Measure,
    ) -> Vec<Out> {
        let Some(draft) = &mut self.worktree else {
            return Vec::new();
        };
        if matches!(draft.stage, Stage::Creating { .. }) {
            return Vec::new();
        }
        let notice = (draft.stage == Stage::Disconnected).then(|| draft.form.error.clone());
        let intent = match input {
            Input::Mouse {
                kind: MouseKind::Left,
                x,
                y,
                ..
            } => Layout {
                size: self.size,
                measure,
                theme: &self.theme,
            }
            .click(&mut draft.form, (*x, *y)),
            Input::Mouse { .. } => return Vec::new(),
            Input::Text(text) => {
                draft.form.paste(text);
                Intent::Stay
            }
            Input::Key { key, mods, repeat } => {
                let key = cellix_wire::key_event(*key, *mods);
                if *repeat && matches!(key.key, Key::Enter | Key::Esc) {
                    return Vec::new();
                }
                let command = self.bindings.command(key);
                if let Some(command @ (Command::Copy | Command::Cut)) = command {
                    return self.worktree_command(command);
                }
                if command == Some(Command::CommandPalette)
                    && matches!(draft.stage, Stage::Opening(_))
                {
                    self.worktree = None;
                    return self
                        .key_command(replica, Command::CommandPalette)
                        .unwrap_or_default();
                }
                draft.form.key(key, command)
            }
        };
        if let Some(notice) = notice {
            draft.form.error = notice;
        }
        match intent {
            Intent::Cancel => self.worktree = None,
            Intent::Stay => {}
            Intent::Create => {
                let Stage::Ready(serial) = draft.stage else {
                    return Vec::new();
                };
                let picked = draft.form.picked;
                let branch = draft.form.branch.text().to_string();
                let agent = (picked < draft.form.agents.len()).then_some(picked as u32);
                draft.stage = Stage::Creating {
                    request: self.serial + 1,
                    offer: serial,
                };
                return self.act_on(
                    replica,
                    SHELL,
                    Action::Worktree(WorktreePress::Create {
                        serial,
                        branch,
                        agent,
                    }),
                );
            }
        }
        Vec::new()
    }
}
