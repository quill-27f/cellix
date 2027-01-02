//! The corner's offer to install something, for a state window.
use cellix_wire::offer::{Answer, Offer};
use cellix_wire::state::ObjectId;

use std::path::Path;

use super::{App, Feature, LINGER_TITLE, LINGER_WORDS, Linger, Support, user_name};

/// The card for a notebook whose Python has no Jupyter.
const INSTALL_JUPYTER: &str = "Install Jupyter?";

impl App {
    /// What there is to offer: first that agents here would stop at logout, then the browser's,
    /// then each open file's.
    pub(crate) fn state_offers(&self) -> Vec<Offer> {
        let linger = matches!(self.linger, Linger::Offered).then(|| Offer {
            file: 0,
            title: LINGER_TITLE.into(),
            words: format!(
                "{LINGER_WORDS} It runs: `{}`",
                crate::linger::command(&user_name())
            ),
            buttons: vec![
                "Turn On".into(),
                cellix_wire::offer::COPY_COMMAND.into(),
                "Not Now".into(),
            ],
            busy: None,
        });
        let browser =
            self.browser_offer && Feature::BrowserInstall.support(self.client()) == Support::Shared;
        let jupyter = (self.editors.iter()).filter_map(|editor| {
            let path = editor.buffer.path()?;
            let (_, install) = self.jupyter_offers.iter().find(|(file, _)| file == path)?;
            Some(Offer {
                file: editor.object,
                title: INSTALL_JUPYTER.into(),
                words: format!(
                    "Running cells needs it. Install runs `{}` in the side pane.",
                    self.said_command(install)
                ),
                buttons: vec!["Install".into(), "Not Now".into()],
                busy: None,
            })
        });
        (linger.into_iter())
            .chain(browser.then(|| self.browser_offer_words()))
            .chain(jupyter)
            .chain((0..self.editors.len()).filter_map(|index| self.language_offer_words(index)))
            .collect()
    }

    /// `argv` as a line to read: the project's own program by its path in the project.
    fn said_command(&self, argv: &[String]) -> String {
        let plain = |word: &str| {
            (word.chars()).all(|c| c.is_alphanumeric() || "-_./=:+,@%".contains(c))
                && !word.is_empty()
        };
        let words = argv.iter().map(|word| {
            let inside = Path::new(word).strip_prefix(self.workspace.root());
            let word = inside.map_or(word.clone(), |path| path.display().to_string());
            if plain(&word) {
                word
            } else {
                crate::handoff::quote(&word)
            }
        });
        words.collect::<Vec<_>>().join(" ")
    }

    /// The person's answer, to the card as it was shown to them.
    pub(crate) fn state_offer_answer(
        &mut self,
        file: ObjectId,
        answer: &Answer,
    ) -> Result<(), String> {
        let stands = self.state_offers().iter().any(|offer| {
            offer.file == file
                && offer.busy.is_none()
                && offer.title == answer.title
                && offer.buttons.contains(&answer.button)
        });
        if !stands {
            return Err("That offer has changed: look at it again".into());
        }
        if answer.title == LINGER_TITLE {
            match answer.button.as_str() {
                "Turn On" => self.turn_linger_on(),
                "Not Now" => self.linger = Linger::Settled,
                _ => {}
            }
            return Ok(());
        }
        if answer.title == INSTALL_JUPYTER {
            let path = (self.editors.iter().find(|e| e.object == file))
                .and_then(|e| e.buffer.path().map(Path::to_path_buf));
            let at = self
                .jupyter_offers
                .iter()
                .position(|(offered, _)| Some(offered) == path.as_ref());
            if let Some(at) = at {
                let (_, install) = self.jupyter_offers.remove(at);
                if answer.button == "Install" {
                    let root = self.workspace.root().to_path_buf();
                    self.start_session("Install Jupyter", &install, &[], &root);
                }
            }
            return Ok(());
        }
        self.answer_offer(file, &answer.button);
        Ok(())
    }

    /// Keeps the order a window's person gave the files' tabs.
    pub(crate) fn state_move_tab(
        &mut self,
        id: ObjectId,
        before: Option<ObjectId>,
    ) -> Result<(), String> {
        let at = |id| self.editors.iter().position(|e| e.object == id);
        let from = at(id).ok_or("That file isn't open here any more")?;
        let to = before.and_then(at).unwrap_or(self.editors.len());
        self.move_editor(from, to);
        Ok(())
    }

    /// Offers to keep what runs here past logout, which `program` turns on.
    #[cfg(test)]
    pub(crate) fn linger_for_test(&mut self, program: Vec<String>) {
        self.linger = Linger::Offered;
        self.linger_command = program;
    }

    /// Runs notebooks with `runner`, and what it offers to install with `install`.
    #[cfg(test)]
    pub(crate) fn run_notebooks_with(&mut self, runner: Vec<String>) {
        self.kernel_command = Some(runner);
    }

    /// Offers `language`'s server, its install being `shell`.
    #[cfg(test)]
    pub(crate) fn offer_for_test(&mut self, language: &'static str, shell: &str) {
        self.missing_servers.insert(language, 0);
        self.server_install = Some(shell.into());
    }
}
