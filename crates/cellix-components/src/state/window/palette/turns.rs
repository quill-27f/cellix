//! Every turn of a big chat: reading them all, and finding words in any of them, for the
//! transcript's page in front. The server does either while the window goes on, and Esc
//! stops it.

use super::{Entry, Open, Out, Replica, Window};
use crate::state::replica::Applied;
use crate::state::window::go_to_line::Prompt;
use crate::state::window::{Input, Key};
use cellix_input::Command;
use cellix_wire::state::{Action, SHELL};
use cellix_wire::turns::{Press, SINCE};

impl Window {
    /// Whether the server is reading or searching a chat's turns for this window.
    pub fn reading_turns(&self) -> bool {
        self.reading_turns
    }

    pub(super) fn turns_command(
        &mut self,
        replica: &Replica,
        command: Command,
    ) -> Option<Vec<Out>> {
        if replica.minor < SINCE {
            return None;
        }
        let why = match command {
            Command::ShowAllTurns => {
                "Show All Turns reads a big chat's page. Open an agent's transcript first"
            }
            Command::FindAllTurns => {
                "Find in All Turns searches a big chat's transcript. Open one first"
            }
            _ => return None,
        };
        let Some(id) = self.file() else {
            self.said = Some(why.into());
            return Some(Vec::new());
        };
        if command == Command::FindAllTurns {
            self.prompt = Some((Prompt::Turns(id), Default::default()));
            return Some(Vec::new());
        }
        Some(self.act_on(replica, id, Action::Turns(Press::All)))
    }

    /// Esc stops a read under way, before it means anything else.
    pub(in crate::state::window) fn stop_turns(
        &mut self,
        replica: &Replica,
        input: &Input,
    ) -> Option<Vec<Out>> {
        if !self.reading_turns || !matches!(input, Input::Key { key: Key::Esc, .. }) {
            return None;
        }
        // Once: a second Esc is for what's on the screen.
        self.reading_turns = false;
        Some(self.act_on(replica, SHELL, Action::Turns(Press::Stop)))
    }

    pub(in crate::state::window) fn take_turns(&mut self, applied: &Applied) {
        if applied.snapshot {
            self.reading_turns = false;
        }
        let Some(told) = &applied.turns else {
            return;
        };
        self.reading_turns = told.running;
        if let Some(list) = &told.list {
            let mut open = Open {
                items: (0..list.rows.len()).map(Entry::Git).collect(),
                git: Some(list.clone()),
                turns: true,
                ..Open::default()
            };
            open.filter();
            self.palette.open = Some(open);
        }
    }

    pub(super) fn pick_turn(&mut self, replica: &Replica) -> Option<Vec<Out>> {
        let open = self.palette.open.as_ref().filter(|open| open.turns)?;
        let list = open.git.as_ref()?.serial;
        let Some(Entry::Git(index)) = open.current() else {
            return Some(Vec::new());
        };
        self.palette.close();
        let index = index as u32;
        self.mark_jump(replica);
        Some(self.act_on(replica, SHELL, Action::Turns(Press::Pick { list, index })))
    }
}
