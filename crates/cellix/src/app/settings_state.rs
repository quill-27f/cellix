//! The Settings page on the state route (1.37): what a window is sent of the page open in it,
//! and the presses it sends back. Each window has its own page, as each frame window does;
//! where it stands on the page is the window's, and what a press changes is the app's.

use super::*;
use cellix_wire::settings::{Press, Shown};

impl App {
    /// The Settings page open in this view, as a window draws it.
    pub(crate) fn state_settings(&self) -> Option<Shown> {
        let page = self.settings_page.as_ref()?;
        let values = self.with_settings_values(|values| values.owned());
        Some(page.shown(values, page.opened))
    }

    /// A press on this view's Settings page that changes something.
    pub(crate) fn state_settings_press(&mut self, press: &Press) -> Result<(), String> {
        if self.settings_page.is_none() {
            return Err("Settings isn't open".into());
        }
        let control = Control::from_press(press).ok_or("Not something Settings does")?;
        self.use_control(control);
        Ok(())
    }

    /// Puts this view's Settings page away, as its tab's close does.
    pub(crate) fn state_settings_close(&mut self) {
        self.settings_page = None;
    }
}
