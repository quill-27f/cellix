//! Commands that ask for a name first: a program's tab, and the file a review is saved as.

use super::{Out, Replica, Window};
use crate::field::TextBox;
use crate::state::replica::Applied;
use crate::state::window::go_to_line::Prompt;
use cellix_input::Command;
use cellix_wire::names::{Press, SINCE};
use cellix_wire::state::{Action, SHELL};

impl Window {
    pub(super) fn name_command(&mut self, replica: &Replica, command: Command) -> Option<Vec<Out>> {
        if replica.minor < SINCE {
            return None;
        }
        match command {
            Command::RenamePaneTab => {
                let front =
                    (replica.shell.programs.iter()).find(|p| Some(p.id) == self.side.active);
                let Some((id, label)) = front.map(|p| (p.id, p.label.clone())) else {
                    self.said = Some("Start an agent or a terminal in the side pane first".into());
                    return Some(Vec::new());
                };
                self.prompt = Some((Prompt::Tab(id), TextBox::new(label)));
                Some(Vec::new())
            }
            Command::SaveReview => {
                let out = self.act_on(replica, SHELL, Action::Name(Press::Review));
                self.naming_review = Some(self.serial);
                Some(out)
            }
            _ => None,
        }
    }

    pub(super) fn take_review_name(&mut self, applied: &Applied) {
        if applied.snapshot {
            self.naming_review = None;
        }
        if let Some((serial, name)) = &applied.review_name
            && self
                .naming_review
                .take_if(|asked| *asked == *serial)
                .is_some()
            && self.prompt.is_none()
        {
            self.prompt = Some((Prompt::Review, TextBox::new(name.clone())));
        }
    }
}
