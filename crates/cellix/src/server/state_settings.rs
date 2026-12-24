//! Settings on the state route (1.37): a window that reads it is sent the Settings page open
//! in it, whole, first in its snapshot and again whenever it changed, and `Gone(SETTINGS)`
//! once it's put away. Its presses that change something act on `SETTINGS`. Each window has
//! its own page, as each view has, so this is read under the window's view.

use cellix_wire::settings::Shown;
use cellix_wire::state::{Change, Object, SETTINGS};

use crate::App;

/// What a state window was sent of its Settings page.
#[derive(Debug, Default)]
pub(crate) struct SettingsLink {
    on: bool,
    sent: Option<Shown>,
    /// The window closed the page it was sent, and hasn't been sent anything of it since.
    closed: bool,
}

impl SettingsLink {
    pub fn new(on: bool) -> Self {
        Self {
            on,
            ..Self::default()
        }
    }

    pub fn on(&self) -> bool {
        self.on
    }

    /// Whether the window has been sent a page that's still open.
    pub fn shown(&self) -> bool {
        self.sent.is_some()
    }

    /// The window closed the page itself: one opened since is sent whole, though it's as the
    /// last one was.
    pub fn close(&mut self) {
        self.closed |= self.sent.take().is_some();
    }

    /// The page, whole, for a snapshot, where it's open.
    pub fn object(&mut self, app: &App) -> Option<Object> {
        if !self.on {
            return None;
        }
        self.closed = false;
        self.sent = app.state_settings();
        self.sent
            .clone()
            .map(|shown| Object::Settings(Box::new(shown)))
    }

    /// The page, whole, when it changed since it was last sent, or that it went.
    pub fn change(&mut self, app: &App) -> Option<Change> {
        if !self.on {
            return None;
        }
        let now = app.state_settings();
        if !std::mem::take(&mut self.closed) && now == self.sent {
            return None;
        }
        self.sent = now.clone();
        Some(match now {
            Some(shown) => Change::Settings(Box::new(shown)),
            None => Change::Gone(SETTINGS),
        })
    }
}
