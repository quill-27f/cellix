//! What a state window (#115 step 4) reads of the workspace's tree and its questions, and
//! the commands, discards and answers it sends. Nothing here draws: each window draws these
//! itself from what it is sent.

use super::view::ViewId;
use super::*;
use cellix_wire::state::{Button, ObjectId};

/// Who asked the workspace's question: a fresh id for each question asked, the window that
/// asked it, and the file in front of that window then, at its revision.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Raised {
    pub id: ObjectId,
    pub view: ViewId,
    pub target: Option<(ObjectId, u64)>,
}

/// A question as a state window is sent it: its id, its words, and each answer's label and
/// whether it throws work away.
pub(crate) struct Asked {
    pub id: ObjectId,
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
            id: self.raised.as_ref()?.id,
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

    /// Answers question `id` with its button at `index`, as a press on that button in the
    /// window that asked it does: a Don't Save closes the file that window was closing, not
    /// the one in front of the window answering. An answer to a question no longer asked,
    /// or that would throw away what was typed in its file since it was asked, is refused.
    pub(crate) fn state_answer(&mut self, id: ObjectId, index: u32) -> Result<(), String> {
        let raised = (self.raised)
            .filter(|r| r.id == id && self.asking.is_some())
            .ok_or("That question was answered")?;
        let index = index as usize;
        let count = self.asking.as_ref().map_or(0, |c| c.buttons.len());
        if index >= count {
            return Err("That question has no such answer".into());
        }
        self.with_view(raised.view, |app| app.answer_raised(raised, index))
    }

    fn answer_raised(&mut self, raised: Raised, index: usize) -> Result<(), String> {
        let choice = (self.asking.as_ref())
            .and_then(|c| c.buttons.get(index))
            .map(|(_, choice)| choice.clone())
            .ok_or("That question was answered")?;
        // The window that asked has its file in front still, as its dialog keeps it, unless
        // that window went: then nothing but Cancel is safe to run in another's place.
        if let Some((object, revision)) = raised.target
            && !matches!(choice, Choice::Cancel)
        {
            let front = self.editors.get(self.active());
            let name = front.map(Editor::title).unwrap_or_default();
            if front.is_none_or(|e| e.object != object) {
                return Err("The window that asked this has closed: ask again".into());
            }
            let destroys = matches!(choice, Choice::Discard(_) | Choice::Reload);
            if destroys && front.is_some_and(|e| e.buffer.revision() != revision) {
                return Err(format!("{name} changed since this was asked: decide again"));
            }
        }
        self.asking = None;
        self.raised = None;
        self.choose(choice);
        Ok(())
    }

    /// Runs a palette command named by its id on document `target`, as it runs with that
    /// file in front: this view's pane shows it for that moment only, so the command acts
    /// on the file the window named, never on whatever the server's panes show. The shell
    /// (`SHELL`) takes no command yet: each comes with the surface that sends it, tested.
    pub(crate) fn state_command(&mut self, target: ObjectId, id: &str) -> Result<(), String> {
        let command = cellix_components::commands::by_id(id)
            .ok_or_else(|| format!("This workspace doesn't know the command {id}"))?;
        let title = (cellix_components::commands::COMMANDS.iter())
            .find(|(_, c)| *c == command)
            .map_or(id, |(title, _)| title);
        if target == cellix_wire::state::SHELL {
            return Err(format!("{title} works on a file: send it to the file"));
        }
        let index = self.state_index(target).ok_or("That file was closed")?;
        let focus = self.view.focus.min(self.panes.len().saturating_sub(1));
        let was = (self.panes.get(focus).and_then(|i| self.editors.get(*i))).map(|e| e.object);
        let Some(slot) = self.panes.get_mut(focus) else {
            return Err("No pane to run it in".into());
        };
        *slot = index;
        let result = if self.can_run(command) {
            self.run(command);
            Ok(())
        } else {
            Err(format!("{title} can't run here now"))
        };
        // The pane shows what it showed, found again by its object, since the command may
        // have opened or closed files.
        let back = was.and_then(|object| self.editors.iter().position(|e| e.object == object));
        if let (Some(back), Some(slot)) = (back, self.panes.get_mut(focus)) {
            *slot = back;
        }
        let last = self.editors.len().saturating_sub(1);
        for pane in &mut self.panes {
            *pane = (*pane).min(last);
        }
        result
    }

    /// Closes a document without saving it, as Don't Save does, where it is still at the
    /// `revision` the window decided at: what another window typed since isn't thrown away
    /// unseen, and the window asks again.
    pub(crate) fn state_discard(&mut self, id: ObjectId, revision: u64) -> Result<(), String> {
        let index =
            (self.editors.iter().position(|e| e.object == id)).ok_or("That file was closed")?;
        let editor = &self.editors[index];
        if editor.buffer.revision() != revision {
            return Err(format!(
                "{} changed since you chose Don't Save: decide again",
                editor.title()
            ));
        }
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
