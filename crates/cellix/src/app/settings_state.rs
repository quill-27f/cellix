//! The Settings page on the state route (1.37): what a window is sent of the page open in it,
//! and the presses it sends back. Each window has its own page, as each frame window does;
//! where it stands on the page is the window's, and what a press changes is the app's.

use super::*;
use cellix_wire::settings::{List, Press, Shown};

/// What a press on a row by its place from a window before 1.43 is told: it can't say which
/// row it drew, so the server can't check it, and what to do about it.
pub(crate) const OLDER_WINDOW: &str = "This window's Cellix is older than the workspace's and \
     can't say which row it showed: update Cellix where this window runs to change it from here";

impl App {
    /// The Settings page open in this view, as a window draws it.
    pub(crate) fn state_settings(&self) -> Option<Shown> {
        let page = self.settings_page.as_ref()?;
        let values = self.with_settings_values(|values| values.owned());
        Some(page.shown(values, page.opened))
    }

    /// A press on this view's Settings page that changes something. One that names a row by
    /// its place in a list acts only where the list is as the window `painted` it: another
    /// window may have deleted a layout since, and the place would name the one after it.
    /// A window from before 1.43 can't say how it painted it, and such a press is refused (#134).
    pub(crate) fn state_settings_press(
        &mut self,
        press: &Press,
        painted: Option<u64>,
    ) -> Result<(), String> {
        if self.settings_page.is_none() {
            return Err("Settings isn't open".into());
        }
        if let Some(list) = press.list() {
            let painted = painted.ok_or(OLDER_WINDOW)?;
            self.rows_as_painted(list, painted)?;
        }
        match press {
            Press::SaveAgent { editing, runner } => {
                return self.keep_runner(*editing, runner.clone());
            }
            Press::SetAgent { key, enabled } => {
                if !crate::agents::AGENTS
                    .iter()
                    .any(|(_, program)| program == key)
                    && !self.settings.agents.iter().any(|agent| agent.name == *key)
                {
                    return Err("That agent is no longer available".into());
                }
                if self.settings.disabled_agents.contains(key) == *enabled {
                    self.use_control(Control::ToggleAgent(key.clone()));
                }
                return Ok(());
            }
            Press::UseFont(name) => {
                if name.is_empty() || name.len() > 256 || name.chars().any(char::is_control) {
                    return Err("That isn't a font's name".into());
                }
                self.pick(Some(Item::FontFamily(name.clone())));
                return Ok(());
            }
            Press::UseFontSize(pt) => {
                if !cellix_components::settings_page::FONT_SIZES.contains(pt) {
                    return Err("That size isn't in the list".into());
                }
                self.pick(Some(Item::FontSize(format!("{pt} pt"), *pt)));
                return Ok(());
            }
            Press::RecordKey { key, mods } => {
                self.recording_keys(cellix_wire::key_event(*key, *mods));
                return Ok(());
            }
            _ => {}
        }
        let control = Control::from_press(press).ok_or("Not something Settings does")?;
        self.use_control(control);
        Ok(())
    }

    /// Whether `list` is as a window `painted` it, by the list a press on it acts on: the
    /// layouts as the library on disk has them now, which another window may have changed
    /// without this page knowing. Where it isn't, the page takes the lists again, for the
    /// window to draw what's there, and the press does nothing (#134).
    pub(crate) fn rows_as_painted(&mut self, list: List, painted: u64) -> Result<(), String> {
        if self.rows_now(list) == Some(painted) {
            return Ok(());
        }
        self.refresh_layouts();
        self.refresh_settings_agents();
        let found = crate::settings_page::look(&self.machine);
        if let Some(page) = &mut self.settings_page {
            page.found = found;
        }
        Err(list.changed().into())
    }

    /// The revision of `list` as a press on it would act on it now.
    fn rows_now(&self, list: List) -> Option<u64> {
        use cellix_wire::settings as wire;
        let page = self.settings_page.as_ref()?;
        Some(match list {
            List::Layouts => wire::rows(self.layout_names().iter().map(String::as_str)),
            List::Agents => {
                let installed = self.agents.installed_agents().iter().filter(|o| o.custom);
                wire::agents(&self.settings.agents, installed.map(|o| o.name.as_str()))
            }
            List::Found => wire::rows(page.runners.iter().flat_map(|(c, l)| [c.as_str(), *l])),
            // Another window's install leaves this page's list as it was: the machine says.
            List::Servers => wire::servers(&crate::settings_page::look(&self.machine).servers),
        })
    }

    /// A press on the frame route's page, where it names a row by place: only as the page was
    /// last drawn in this view (`SettingsPage::painted`), as a state window's is.
    pub(crate) fn frame_rows_as_painted(&mut self, control: &Control) -> bool {
        let Some(list) = control.press().list() else {
            return true;
        };
        let painted = (self.settings_page.as_ref()).and_then(|page| page.painted(list));
        let checked = match painted {
            Some(painted) => self.rows_as_painted(list, painted),
            None => Err(list.changed().into()),
        };
        match checked {
            Ok(()) => true,
            Err(why) => {
                if let Some(page) = &mut self.settings_page {
                    page.note.clone_from(&why);
                }
                // Said where the row is, as a state window says the server's refusal.
                self.say(why);
                false
            }
        }
    }

    /// Puts this view's Settings page away, as its tab's close does.
    pub(crate) fn state_settings_close(&mut self) {
        self.settings_page = None;
    }
}
