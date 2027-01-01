//! Git's lists from the palette: stashes, a file's history and what to compare it with. The
//! workspace answers with the rows, and a pick names one.

use super::{Entry, Open, Out, Replica, Window};
use crate::state::replica::Applied;
use crate::state::window::go_to_line::Prompt;
use cellix_input::Command;
use cellix_wire::git::{Conflict, List, Press, StashPick};
use cellix_wire::source::Keep;
use cellix_wire::state::{Action, SHELL};

pub(super) fn command(command: Command) -> bool {
    keep(command).is_some()
        || matches!(
            command,
            Command::PopStash
                | Command::ApplyStash
                | Command::PickStashToPop
                | Command::DropStash
                | Command::CompareWith
                | Command::FileHistory
                | Command::CompareConflict
                | Command::NextConflict
                | Command::PreviousConflict
        )
}

fn keep(command: Command) -> Option<Keep> {
    match command {
        Command::Stash => Some(Keep::Tracked),
        Command::StashUntracked => Some(Keep::Untracked),
        Command::StashStaged => Some(Keep::Staged),
        _ => None,
    }
}

impl Window {
    pub(super) fn git_command(&mut self, replica: &Replica, command: Command) -> Vec<Out> {
        if let Some(keep) = keep(command) {
            self.prompt = Some((Prompt::GitStash(keep), Default::default()));
            return Vec::new();
        }
        let stashes = match command {
            Command::ApplyStash => Some(StashPick::Apply),
            Command::PickStashToPop => Some(StashPick::Pop),
            Command::DropStash => Some(StashPick::Drop),
            Command::PopStash => {
                return self.act_on(replica, SHELL, Action::Git(Press::PopLatest));
            }
            _ => None,
        };
        if let Some(pick) = stashes {
            return self.open_git_list(replica, SHELL, Press::Stashes(pick));
        }
        if let Some(out) = self.kept_from_file(replica, command) {
            return out;
        }
        let Some(id) = self.file() else {
            let why = match command {
                Command::FileHistory => "Open a file in the workspace to see its history",
                Command::CompareWith => "Open a file in the workspace to compare it",
                _ => "No conflicts in this file",
            };
            self.said = Some(why.into());
            return Vec::new();
        };
        let how = match command {
            Command::FileHistory => return self.open_git_list(replica, id, Press::History),
            Command::CompareWith => {
                let copied = self.copied.clone();
                return self.open_git_list(replica, id, Press::Compare { copied });
            }
            Command::NextConflict => Conflict::Next,
            Command::PreviousConflict => Conflict::Previous,
            _ => Conflict::Compare,
        };
        let line = self.panes[self.focus].view().caret.0;
        self.act_on(replica, id, Action::Git(Press::Conflict { line, how }))
    }

    /// Every commit that changed document `id`, to pick one.
    pub(in crate::state::window) fn file_history(
        &mut self,
        replica: &Replica,
        id: u64,
    ) -> Vec<Out> {
        self.open_git_list(replica, id, Press::History)
    }

    fn open_git_list(&mut self, replica: &Replica, id: u64, press: Press) -> Vec<Out> {
        let out = self.act_on(replica, id, Action::Git(press));
        self.palette.open = Some(Open {
            git: Some(List {
                serial: self.serial,
                ..List::default()
            }),
            ..Open::default()
        });
        out
    }

    /// The answer to the list asked for; anything else in its place puts the list away.
    pub(super) fn take_git_list(&mut self, replica: &Replica, applied: &Applied) {
        let Some(open) = self.palette.open.as_mut() else {
            return;
        };
        let Some(asked) = open.git.as_ref().filter(|_| !open.turns) else {
            return;
        };
        if applied.snapshot {
            self.palette.close();
            return;
        }
        if !open.items.is_empty() || replica.through < asked.serial {
            return;
        }
        let answer = applied.git.as_ref();
        let Some(list) = answer.filter(|list| list.serial == asked.serial) else {
            self.palette.close();
            return;
        };
        for (index, row) in list.rows.iter().enumerate() {
            if row.apart {
                open.items.push(Entry::Gap);
            }
            open.items.push(Entry::Git(index));
        }
        open.git = Some(list.clone());
        open.filter();
    }

    /// What Enter does in the list, None where another list is open.
    pub(super) fn pick_git(&mut self, replica: &Replica) -> Option<Vec<Out>> {
        let open = self.palette.open.as_ref()?;
        let list = open.git.as_ref()?.serial;
        let Some(Entry::Git(index)) = open.current() else {
            return Some(Vec::new());
        };
        self.palette.close();
        let index = index as u32;
        Some(self.act_on(replica, SHELL, Action::Git(Press::Pick { list, index })))
    }
}
