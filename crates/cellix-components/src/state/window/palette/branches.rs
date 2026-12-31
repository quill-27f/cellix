//! The list of branches: the workspace answers with its repository's, and a pick names one.

use super::{Entry, Open, Out, Replica, Window};
use crate::state::replica::Applied;
use crate::state::window::go_to_line::Prompt;
use cellix_input::Command;
use cellix_wire::branches::{List, Press, SINCE};
use cellix_wire::state::{Action, SHELL};

impl Window {
    pub(in crate::state::window) fn open_branches(&mut self, replica: &Replica) -> Vec<Out> {
        if replica.minor < SINCE {
            self.said = Some("Update the server to switch branches from here".into());
            return Vec::new();
        }
        let out = self.act_on(replica, SHELL, Action::Branches(Press::List));
        self.palette.open = Some(Open {
            branches: Some(List {
                serial: self.serial,
                rows: Vec::new(),
            }),
            ..Open::default()
        });
        out
    }

    /// The answer to the list asked for; anything else in its place puts the list away.
    pub(super) fn take_branches(&mut self, replica: &Replica, applied: &Applied) {
        let Some(open) = self.palette.open.as_mut() else {
            return;
        };
        let Some(asked) = open.branches.as_ref() else {
            return;
        };
        if applied.snapshot {
            self.palette.close();
            return;
        }
        if !open.items.is_empty() || replica.through < asked.serial {
            return;
        }
        let answer = applied.branches.as_ref();
        let Some(list) = answer.filter(|list| list.serial == asked.serial) else {
            self.palette.close();
            return;
        };
        open.items = (0..list.rows.len()).map(Entry::Branch).collect();
        open.items.extend([Entry::Gap, Entry::NewBranch]);
        open.branches = Some(list.clone());
        open.filter();
    }

    /// What Enter does in the list, None where another list is open.
    pub(super) fn pick_branch(&mut self, replica: &Replica) -> Option<Vec<Out>> {
        let open = self.palette.open.as_ref()?;
        let list = open.branches.as_ref()?;
        let name = match open.current() {
            Some(Entry::Branch(index)) => list.rows[index].0.clone(),
            Some(Entry::NewBranch) => {
                self.palette.close();
                self.prompt = Some((Prompt::Branch, Default::default()));
                return Some(Vec::new());
            }
            _ => return Some(Vec::new()),
        };
        self.palette.close();
        Some(self.act_on(replica, SHELL, Action::Branches(Press::Switch(name))))
    }

    pub(super) fn branch_command(
        &mut self,
        replica: &Replica,
        command: Command,
    ) -> Option<Vec<Out>> {
        (command == Command::SwitchBranch).then(|| self.open_branches(replica))
    }
}
