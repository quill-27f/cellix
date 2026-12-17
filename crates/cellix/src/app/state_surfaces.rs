//! What a state window (#115 step 4) reads of the workspace's tree and its questions, and
//! the commands, discards and answers it sends. Nothing here draws: each window draws these
//! itself from what it is sent.

use super::*;
use cellix_wire::state::{Button, ObjectId};

/// A question as a state window is sent it: its words, and each answer's label and whether
/// it throws work away.
pub(crate) struct Asked {
    pub title: String,
    pub detail: String,
    pub buttons: Vec<Button>,
}

impl App {
    /// Git's letter for a path, as the tree last saw it.
    pub(crate) fn state_letter(&self, path: &Path) -> Option<char> {
        self.explorer.status.get(path).copied()
    }

    /// The question the workspace is asking every window, if any.
    pub(crate) fn state_question(&self) -> Option<Asked> {
        let confirm = self.asking.as_ref()?;
        Some(Asked {
            title: confirm.title.clone(),
            detail: confirm.detail.clone(),
            buttons: (confirm.buttons.iter())
                .map(|(label, choice)| Button {
                    label: label.to_string(),
                    // As the dialog colours them: what throws work away for good.
                    destructive: matches!(
                        choice,
                        Choice::Worktree(
                            WorktreeChoice::Discard(_) | WorktreeChoice::RemoveAnyway(_)
                        )
                    ),
                })
                .collect(),
        })
    }

    /// Answers the workspace's question with its button at `index`, as a press on that
    /// button in a window does.
    pub(crate) fn state_answer(&mut self, index: u32) -> Result<(), String> {
        let confirm = self.asking.take().ok_or("That question was answered")?;
        let Some((_, choice)) = confirm.buttons.get(index as usize) else {
            self.asking = Some(confirm);
            return Err("That question has no such answer".into());
        };
        let choice = choice.clone();
        self.choose(choice);
        Ok(())
    }

    /// Runs a palette command named by its id on the state route, where it can run here.
    pub(crate) fn state_command(&mut self, id: &str) -> Result<(), String> {
        let command = cellix_components::commands::by_id(id)
            .ok_or_else(|| format!("This workspace doesn't know the command {id}"))?;
        if !self.can_run(command) {
            let title = (cellix_components::commands::COMMANDS.iter())
                .find(|(_, c)| *c == command)
                .map_or(id, |(title, _)| title);
            return Err(format!("{title} can't run here now"));
        }
        self.run(command);
        Ok(())
    }

    /// Closes a document without saving it, as Don't Save does.
    pub(crate) fn state_discard(&mut self, id: ObjectId) -> Result<(), String> {
        let index =
            (self.editors.iter().position(|e| e.object == id)).ok_or("That file was closed")?;
        let closed = self.editors.remove(index);
        if let Some(plan) = &self.plan
            && closed.buffer.path() == Some(plan.path.as_path())
        {
            self.plan = None;
        }
        let last = self.editors.len().saturating_sub(1);
        for pane in &mut self.panes {
            if *pane > index {
                *pane -= 1;
            }
            *pane = (*pane).min(last);
        }
        Ok(())
    }
}
