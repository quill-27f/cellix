//! What stands over the files in a state window, and the one rule that follows: nothing that
//! acts on a file gets through unless that file's pane is drawn. Keys, typed and pasted text,
//! presses, commands, Find's bar, the list of suggestions and what comes late all ask
//! `Window::file` for the file they act on, and a page over the panes leaves them none, as in
//! a window with no file open (codex-review on #134's first slice, 1, 4 and 5). A new page is
//! one more arm of `Window::over`, which is what's drawn as well.

use cellix_input::Command;
use cellix_wire::state::ObjectId;

use super::{Out, Window};
use crate::commands::{on_review, on_window, on_workspace};
use crate::state::replica::Replica;

/// A page that has the panes' place, all of them, alone on the tab row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Over {
    Setup,
    /// Settings (1.37), over Compass's page if that's open too: it was opened over it.
    Settings,
    /// Compass's page (1.32).
    Compass,
    /// Review's, while the view's Review shows a file (#134).
    Review,
    /// An agent's task (1.107): a tab among the files', under the pages opened over it.
    Task,
}

impl Window {
    /// The page that stands where the files do, if one does: what's drawn there.
    pub fn over(&self) -> Option<Over> {
        if self.settings.is_some() {
            Some(Over::Settings)
        } else if self.setup.is_some() {
            Some(Over::Setup)
        } else if self.compass.is_open() {
            Some(Over::Compass)
        } else if self.review.id.is_some() {
            Some(Over::Review)
        } else if self.task.as_ref().is_some_and(|task| task.front) {
            Some(Over::Task)
        } else {
            None
        }
    }

    /// Whether a page covers the files' row too. An agent's task is a tab on it, so what else
    /// stands there stays.
    pub(super) fn covered(&self) -> bool {
        self.over().is_some_and(|over| over != Over::Task)
    }

    /// The document input may act on: the one in the pane with the keyboard, while that pane
    /// shows. None where a page stands over it.
    pub fn file(&self) -> Option<ObjectId> {
        self.active().filter(|_| self.over().is_none())
    }

    /// Closes whichever page stands over the files, for one that opens in front of it.
    pub(super) fn leave_page(&mut self, replica: &Replica) -> Vec<Out> {
        match self.over() {
            Some(Over::Compass) => self.close_compass(replica),
            Some(Over::Setup) => self.close_setup(replica),
            Some(Over::Settings) => self.close_settings(replica),
            Some(Over::Review) => self.close_review(replica),
            Some(Over::Task) | None => Vec::new(),
        }
    }

    /// What `command` does instead while a page hides the file it would act on: closing the
    /// tab closes the page, as on frames, and the rest does nothing and says why. None for one
    /// that goes on: the window's own and the workspace's, or any with no page up.
    pub(super) fn kept_from_file(
        &mut self,
        replica: &Replica,
        command: Command,
    ) -> Option<Vec<Out>> {
        let over = self.over()?;
        let of_window = matches!(
            command,
            Command::NextTab | Command::PreviousTab | Command::ShowTab(_)
        );
        if of_window || on_workspace(command) || on_window(command) || on_review(command) {
            return None;
        }
        // Unsaved edits are what's told of, as on frames: a file with none needs no word.
        if command == Command::Save {
            let tab = (self.active()).and_then(|id| replica.shell.tabs.iter().find(|t| t.id == id));
            if let Some(tab) = tab.filter(|tab| tab.dirty) {
                self.said = Some(format!("Not saved: go back to {} to save it", tab.label));
            }
            return Some(Vec::new());
        }
        let page = match over {
            Over::Settings if command == Command::CloseTab => {
                return Some(self.close_settings(replica));
            }
            Over::Compass if command == Command::CloseTab => {
                return Some(self.close_compass(replica));
            }
            Over::Review if command == Command::CloseTab => {
                return Some(self.close_review(replica));
            }
            Over::Setup if command == Command::CloseTab => return Some(self.close_setup(replica)),
            Over::Task if command == Command::CloseTab => return Some(self.close_task(replica)),
            Over::Task => "The task",
            Over::Setup => "Project setup",
            Over::Settings => "Settings",
            Over::Compass => "Compass",
            Over::Review => "Review",
        };
        self.said = Some(format!("{page} covers the file: that works on the file"));
        Some(Vec::new())
    }
}
