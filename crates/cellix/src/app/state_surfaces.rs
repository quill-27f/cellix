//! What a state window (#115 step 4) reads of the workspace's tree and its questions, and
//! the commands, discards and answers it sends. Nothing here draws: each window draws these
//! itself from what it is sent.

use super::*;
use cellix_wire::state::{Button, ObjectId};

/// A question as a state window is sent it: its id, its words, and each answer's label and
/// whether it throws work away.
pub(crate) struct Asked {
    pub id: ObjectId,
    pub title: String,
    pub detail: String,
    pub buttons: Vec<Button>,
    /// The button the frame window's dialog starts at, which Enter answers with.
    pub default: u32,
    /// The answer Esc gives, the first that loses and allows nothing, if any.
    pub cancel: Option<u32>,
}

/// How long a window had shown the question when it read an answer.
pub(crate) enum Stood {
    /// By the window's own clock, as it said (1.35).
    Window(std::time::Duration),
    /// Since the server told the window of it, by the workspace's clock: a window before
    /// 1.35 says nothing. None if it never was told.
    SentAt(Option<std::time::Instant>),
}

/// Why an answer that loses work is refused before the question has stood long enough.
pub(crate) const TOO_SOON: &str = "That came before the question was shown: answer it again";

impl App {
    /// Git's letter for a path, as the tree last saw it.
    pub(crate) fn state_letter(&self, path: &Path) -> Option<char> {
        self.explorer.status.get(path).copied()
    }

    /// Has git's status say `letter` of a file, as a look at the disk brings it.
    #[cfg(test)]
    pub(crate) fn git_says_for_test(&mut self, name: &str, letter: char) {
        let path = self.workspace.root().join(name);
        self.explorer.status.insert(path, letter);
        self.explorer.marked += 1;
    }

    /// How often git's letters have changed (`Explorer::marked`).
    pub(crate) fn state_letters(&self) -> u64 {
        self.explorer.marked
    }

    /// The question the workspace is asking every window, if any.
    pub(crate) fn state_question(&self) -> Option<Asked> {
        let confirm = self.asking.as_ref()?;
        let raised = self.raised.as_ref()?;
        let cancel = (confirm.buttons.iter()).position(|(_, choice)| choice.is_safe());
        // Where it started as it was asked, never a window's moving pick; and never on what
        // can't be taken back (`Choice::loses_work`): there Enter's is the safe answer, or the
        // first that loses nothing (claude-review on ad94bb84).
        let loses = |at: usize| (confirm.buttons.get(at)).is_some_and(|(_, c)| c.loses_work());
        let default = match raised.start {
            start if loses(start) => cancel
                .or_else(|| (0..confirm.buttons.len()).find(|at| !loses(*at)))
                .unwrap_or(start),
            start => start,
        };
        Some(Asked {
            id: raised.id,
            title: confirm.title.clone(),
            detail: confirm.detail.clone(),
            buttons: (confirm.buttons.iter())
                .map(|(label, choice)| Button {
                    label: label.to_string(),
                    // As the dialog colours them: what throws work away for good.
                    destructive: choice.destroys(),
                    // What can't be taken back waits for the question to have stood 300 ms.
                    waits: choice.loses_work(),
                })
                .collect(),
            default: default as u32,
            cancel: cancel.map(|at| at as u32),
        })
    }

    /// Answers question `id` with its button at `index`, through the one way every answer
    /// goes (`App::answer`). An answer to a question no longer asked is refused, and so is
    /// one that loses work from a window that hadn't shown the question `DIALOG_ARM` when it
    /// read the key or press, as a frame window's is (#149): a key typed for what was there
    /// before never answers it.
    pub(crate) fn state_answer(
        &mut self,
        id: ObjectId,
        index: u32,
        stood: Stood,
    ) -> Result<(), String> {
        (self.raised.as_ref())
            .filter(|r| r.id == id && self.asking.is_some())
            .ok_or("That question was answered")?;
        let loses = (self.asking.as_ref())
            .and_then(|confirm| confirm.buttons.get(index as usize))
            .is_some_and(|(_, choice)| choice.loses_work());
        if loses && !self.dialog_arm.is_zero() {
            let stood = match stood {
                Stood::Window(stood) => stood,
                Stood::SentAt(sent) => sent.map_or(std::time::Duration::ZERO, |sent| {
                    self.clock.now().saturating_duration_since(sent)
                }),
            };
            if stood < self.dialog_arm {
                return Err(TOO_SOON.into());
            }
        }
        self.answer(index as usize)
    }

    /// The workspace's clock now, which a state window's question is timed by when the
    /// window doesn't say (`Stood::SentAt`).
    pub(crate) fn state_clock(&self) -> std::time::Instant {
        self.clock.now()
    }

    /// Runs a palette command named by its id on document `target`, as it runs with that
    /// file in front: this view's pane shows it for that moment only, so the command acts
    /// on the file the window named, never on whatever the server's panes show. The shell
    /// (`SHELL`) takes what works on the workspace (`commands::on_workspace`: the agents and
    /// the terminal), whether a file is open or not.
    /// One sent at a `revision` the file has moved past is refused, as an undo then would
    /// undo another writer's edit.
    pub(crate) fn state_command(
        &mut self,
        target: ObjectId,
        id: &str,
        revision: u64,
    ) -> Result<(), String> {
        let command = cellix_components::commands::by_id(id)
            .ok_or_else(|| format!("This workspace doesn't know the command {id}"))?;
        let title = (cellix_components::commands::COMMANDS.iter())
            .find(|(_, c)| *c == command)
            .map_or(id, |(title, _)| title);
        // A proposal is answered on its page (`Press::DecideAll`), by a window that has shown
        // it: asked for without one, the page opens to be read.
        if matches!(command, Command::AcceptProposal | Command::RejectProposal)
            && target == cellix_wire::state::SHELL
        {
            self.drop_left_changes();
            if self.review.waiting().is_none() {
                return Err("No proposed change is waiting".into());
            }
            self.state_open_review();
            return Ok(());
        }
        self.window_may_run(command, target != cellix_wire::state::SHELL)?;
        // Close Tab closes what's in front in that window, so its page before any file.
        if command == Command::CloseTab && self.state_front().is_some() {
            return self.state_close_front();
        }
        // Review opens in this window, whatever the workspace's own shows and whatever the
        // window aimed it at: it never toggles, so asking twice doesn't close it, and it
        // answers no proposal.
        if cellix_components::commands::on_review(command) {
            self.state_open_review();
            return Ok(());
        }
        if command == Command::ShowBrowser {
            return self.state_show_browser(target);
        }
        if target == cellix_wire::state::SHELL {
            // The agents and the terminal work on the workspace, with no file open as well,
            // and Settings opens in the window.
            if !cellix_components::commands::on_workspace(command)
                && !cellix_components::commands::on_window(command)
                && !cellix_components::commands::on_machine(command)
                && !cellix_components::commands::says(command)
                && command != Command::UndoTurn
            {
                return Err(format!("{title} works on a file: send it to the file"));
            }
            return self.in_front(None, |app| {
                if app.can_run(command) {
                    app.as_let_through(|app| app.run_here(command));
                    Ok(())
                } else {
                    Err(cant_run(command, title))
                }
            });
        }
        if command == Command::ComparePlanVersions {
            let path = self.state_buffer(target).and_then(|b| b.path());
            let path = path.ok_or("Save the file first")?.to_path_buf();
            self.compare_plan_with(Some(&path), None);
            if let Some(id) = (self.editors.get(self.active())).map(|e| e.object)
                && id != target
            {
                self.view.brought = (self.view.brought.0 + 1, id, None);
            }
            return Ok(());
        }
        let index = self.state_index(target).ok_or("That file was closed")?;
        // An older window sends the workspace's commands to the file in front.
        if !cellix_components::commands::on_workspace(command)
            && !cellix_components::commands::on_window(command)
            && !cellix_components::commands::on_review(command)
        {
            self.state_in_view(index)?;
        }
        if self.editors[index].buffer.revision() != revision {
            let name = self.editors[index].title();
            return Err(format!("{name} changed before {title} came: send it again"));
        }
        if self.panes.is_empty() {
            return Err("No pane to run it in".into());
        }
        self.in_front(Some(index), |app| {
            if app.can_run(command) {
                app.as_let_through(|app| app.run(command));
                Ok(())
            } else {
                Err(cant_run(command, title))
            }
        })
    }

    /// Presses `button` of a stopped program's card, which `card` is as the window was sent it.
    /// What comes back takes its place, in front of that window alone.
    pub(crate) fn state_revive(
        &mut self,
        id: ObjectId,
        card: &cellix_wire::state::program::Stopped,
        button: &str,
    ) -> Result<(), String> {
        let gone = "That was already brought back or closed";
        let index = (self.dock.sessions.iter().position(|s| s.object == id)).ok_or(gone)?;
        let session = &self.dock.sessions[index];
        let (_, _, choices) = self.stopped_choices(session).ok_or(gone)?;
        if self.stopped_words(session).as_ref() != Some(card) {
            return Err("What it says changed. Read it before choosing".into());
        }
        let (_, choice) = (choices.into_iter().find(|(label, _)| *label == button))
            .ok_or("It has no such button")?;
        self.in_front(None, |app| match choice {
            Revive::All => {
                app.revive(choice);
                // The one whose card was pressed stays in front, of all that came back.
                let back = app.dock.sessions.iter().position(|s| s.was == Some(id));
                if let Some(index) = back {
                    app.show_state_program(index);
                }
            }
            Revive::Browser(_) | Revive::CloseAll => app.revive(choice),
            _ => _ = app.revive_at(index, choice),
        });
        Ok(())
    }

    /// The browser there is, or a new one, in the window that asked alone. It opens the page of
    /// that window's file, never what this process's own caret stands on.
    /// Opens the link at byte `at` of `file`, or the file as a page, as Open in Browser does
    /// with its caret there.
    pub(crate) fn state_open_in_browser(
        &mut self,
        file: ObjectId,
        revision: u64,
        at: u64,
    ) -> Result<(), String> {
        let index = self.state_index(file).ok_or("That file was closed")?;
        let editor = &self.editors[index];
        if editor.buffer.revision() != revision {
            return Err(format!("{} changed: try again", editor.title()));
        }
        let rope = editor.buffer.rope();
        let head = rope.byte_to_char(rope.len_bytes().min(at as usize));
        let page = match Self::link_in(rope, head) {
            Some(link) => Some(link),
            None => self.browser_page(index)?,
        };
        let page = page.ok_or(NOTHING_TO_OPEN)?;
        if self.view.native_browser
            && self.settings.browser.is_none()
            && is_web_address(Path::new(&page))
        {
            self.view.page_request = Some((page, None));
        } else {
            self.open_page(page);
        }
        Ok(())
    }

    fn state_show_browser(&mut self, file: ObjectId) -> Result<(), String> {
        let live = (self.dock.sessions.iter()).position(|s| s.browser && !s.exited);
        if let Some(index) = live {
            self.show_state_program(index);
            return Ok(());
        }
        let page = match self.failed_browser_target() {
            Some(target) => Some(target),
            None => match self.state_index(file) {
                Some(index) => self.browser_page(index)?,
                None => None,
            },
        };
        if self.view.native_browser && self.settings.browser.is_none() {
            let page = page.filter(|url| is_web_address(Path::new(url)));
            let page = page.unwrap_or_else(|| "about:blank".into());
            self.view.page_request = Some((page, None));
            return Ok(());
        }
        if self.pane_browser().is_none() {
            // This window can't show one: the page opens in the person's own.
            let page = page.ok_or("There's no browser that can run in the pane here")?;
            self.open_page(page);
            return Ok(());
        }
        self.launch_browser_tab(&page.unwrap_or_else(|| "about:blank".into()));
        Ok(())
    }

    /// Closes a document without saving it, as Don't Save does, where it is still at the
    /// `revision` the window decided at: what another window typed since isn't thrown away
    /// unseen, and the window asks again.
    pub(super) fn state_discard(&mut self, id: ObjectId, revision: u64) -> Result<(), String> {
        let index =
            (self.editors.iter().position(|e| e.object == id)).ok_or("That file was closed")?;
        let editor = &self.editors[index];
        if editor.buffer.revision() != revision {
            return Err(format!(
                "{} changed since you chose Don't Save: decide again",
                editor.title()
            ));
        }
        self.state_in_view(index)?;
        let cleared = self.clear_to_discard(index)?;
        let Some(closed) = cleared.and_then(|cleared| self.take_tab(cleared)) else {
            return Ok(());
        };
        if let Some(plan) = &self.plan
            && closed.buffer.path() == Some(plan.path.as_path())
        {
            self.let_plan_go();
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

    /// A window's Discard of document `id`, as it was at `revision`. One with nothing unsaved
    /// closes, as Close does. One with changes is thrown away only as the answer to the
    /// question put to this window about that file at that revision: this gives the question
    /// and its Don't Save, to answer as any question is (`state_answer`). With no such
    /// question it's refused, and nothing is lost.
    pub(crate) fn state_discard_request(
        &mut self,
        id: ObjectId,
        revision: u64,
    ) -> Result<Option<(ObjectId, u32)>, String> {
        let index = self.state_index(id).ok_or("That file was closed")?;
        let editor = &self.editors[index];
        let title = editor.title();
        if editor.buffer.revision() != revision {
            return Err(format!(
                "{title} changed since you chose Don't Save: decide again"
            ));
        }
        if !editor.buffer.is_dirty() {
            return self.state_discard(id, revision).map(|()| None);
        }
        let raised = (self.raised.as_ref())
            .filter(|r| r.view == self.views.current && r.target == Some((id, revision)));
        let button = (self.asking.as_ref()).and_then(|confirm| {
            let mut choices = confirm.buttons.iter().map(|(_, choice)| choice);
            choices.position(|choice| matches!(choice, Choice::Discard(Leaving::CloseTab)))
        });
        match (raised, button) {
            (Some(raised), Some(button)) => Ok(Some((raised.id, button as u32))),
            _ => Err(format!(
                "{title} has unsaved changes: close it, and choose when you're asked"
            )),
        }
    }
}

/// Why `command` can't run now, with what to do first where that's known.
fn cant_run(command: Command, title: &str) -> String {
    match command {
        Command::OpenTranscript => super::NO_TRANSCRIPT.into(),
        _ => format!("{title} can't run here now"),
    }
}
