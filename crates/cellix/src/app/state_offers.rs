//! The corner's offer to install something, for a state window.
use cellix_wire::offer::{Answer, Offer};
use cellix_wire::state::ObjectId;

use super::{App, Feature, Support};

impl App {
    /// What there is to offer: the browser's first, then each open file's language's.
    pub(crate) fn state_offers(&self) -> Vec<Offer> {
        let browser =
            self.browser_offer && Feature::BrowserInstall.support(self.client()) == Support::Shared;
        (browser.then(|| self.browser_offer_words()).into_iter())
            .chain((0..self.editors.len()).filter_map(|index| self.language_offer_words(index)))
            .collect()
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

    /// Offers `language`'s server, its install being `shell`.
    #[cfg(test)]
    pub(crate) fn offer_for_test(&mut self, language: &'static str, shell: &str) {
        self.missing_servers.insert(language, 0);
        self.server_install = Some(shell.into());
    }
}
