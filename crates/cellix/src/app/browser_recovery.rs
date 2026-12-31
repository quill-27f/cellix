//! Keep a failed browser in its pane. Retry and Desktop must use the
//! original request, even if the person moved the cursor to another link.
use super::{App, BROWSER, Offer, Revive, Session, is_web_address};
use crate::dock::BrowserFailure;
use std::path::Path;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Action {
    Install,
    Cancel,
    Retry,
    Desktop,
}

// A local preview file isn't a web address on another machine.
fn desktop_page(target: &str) -> bool {
    target == "about:blank" || is_web_address(Path::new(target))
}

impl App {
    /// Who asked for the failed page, if an agent did.
    pub(super) fn failed_browser_driver(&self) -> Option<String> {
        self.dock
            .sessions
            .iter()
            .find(|s| s.browser_failure.is_some())
            .and_then(|s| s.browser_driver.clone())
    }

    pub(super) fn failed_browser_target(&self) -> Option<String> {
        self.dock
            .sessions
            .iter()
            .find(|s| s.browser_failure.is_some())
            .and_then(|s| s.browser_target.clone())
    }

    pub(super) fn keep_browser_failure(&mut self, target: &str, failure: BrowserFailure) {
        let size = self.session_size().unwrap_or((80, 24));
        let mut session = Session::failed_browser(target, failure, size, self.cell_size());
        session.browser_driver = self.page_asker.clone();
        let index = self.dock.sessions.len();
        self.dock.sessions.push(session);
        if !self.show_state_program(index) {
            self.dock.open = true;
            self.show_started_session(BROWSER, index);
        }
    }

    pub(super) fn launch_browser_tab(&mut self, target: &str) {
        if self.browser_install.is_some() {
            self.say("The browser is still installing");
            return;
        }
        self.browser_failure = None;
        self.browser_offer = false;
        if !self.open_in_pane(target) {
            if let Some(index) = self.dock.sessions.iter().position(|s| s.browser) {
                self.dock.close(index);
            }
            self.keep_browser_failure(target, BrowserFailure::Missing);
        }
    }

    pub(super) fn browser_recovery_offer(
        &self,
        session: &Session,
    ) -> Option<(String, String, Vec<Offer>)> {
        if super::Feature::BrowserInstall.support(self.client()) != super::Support::Shared {
            return Some((
                "Browser unavailable".into(),
                "Open this page in your browser.".into(),
                vec![("Open page", Revive::Browser(Action::Retry))],
            ));
        }
        if self.browser_install.is_some() {
            return Some((
                "Installing terminal-browser…".into(),
                "You can keep working while it installs.".into(),
                vec![("Cancel", Revive::Browser(Action::Cancel))],
            ));
        }
        let missing = matches!(session.browser_failure, Some(BrowserFailure::Missing));
        let (title, detail) = match &self.browser_failure {
            Some(reason) => ("Browser installation stopped", reason.clone()),
            None if missing => ("Install terminal-browser?", session.browser_reason()?),
            None => ("Browser stopped", session.browser_reason()?),
        };
        let retry = ("Retry", Revive::Browser(Action::Retry));
        let install = ("Install", Revive::Browser(Action::Install));
        // Keep the program's own diagnostics in the scrollback. Explain
        // the actionable cases here without suggesting a reinstall for
        // another process holding a resource.
        let reason = detail.to_ascii_lowercase();
        let (detail, mut buttons) = if missing || self.browser_failure.is_some() {
            (detail, vec![install, retry])
        } else if reason.contains("unknown command") || reason.contains("unknown option") {
            (
                "This version rejected the launch command. Install the latest terminal-browser."
                    .into(),
                vec![install, retry],
            )
        } else if reason.contains("missing browser runtime")
            || (reason.contains("chromium")
                && (reason.contains("not found") || reason.contains("missing")))
        {
            (
                "The browser runtime is missing. Install terminal-browser again to restore it."
                    .into(),
                vec![install, retry],
            )
        } else if reason.contains("profile")
            && (reason.contains("locked") || reason.contains("in use"))
        {
            (
                "Close the browser using this profile, then try again.".into(),
                vec![retry],
            )
        } else if reason.contains("already in use") || reason.contains("eaddrinuse") {
            ("Try again when the port is free.".into(), vec![retry])
        } else {
            (detail, vec![retry, install])
        };
        if session.browser_target.as_deref().is_some_and(desktop_page)
            && (self.desktop_for_browser().is_some()
                || (cfg!(target_os = "macos") && !self.view.over_ssh))
        {
            buttons.push(("Open in Desktop", Revive::Browser(Action::Desktop)));
        }
        Some((title.into(), detail, buttons))
    }

    pub(super) fn recover_browser(&mut self, action: Action) {
        let Some(target) = self.failed_browser_target() else {
            return;
        };
        let asker = self.failed_browser_driver();
        match action {
            Action::Retry
                if super::Feature::BrowserPane.support(self.client()) != super::Support::Shared =>
            {
                self.asked_by(asker, |app| app.open_page(target))
            }
            Action::Retry => self.asked_by(asker, |app| app.launch_browser_tab(&target)),
            Action::Install => self.install_browser(),
            Action::Cancel => self.cancel_browser_install(),
            Action::Desktop => {
                if !desktop_page(&target) {
                    return;
                }
                let address = target;
                if let Some(view) = self.desktop_for_browser() {
                    self.with_view(view, |app| {
                        app.view.page_request = Some((address, asker));
                    });
                    self.say("Page sent to this workspace in Cellix Desktop");
                } else {
                    #[cfg(target_os = "macos")]
                    if !self.view.over_ssh && self.desktop_browser_launch.is_none() {
                        let folder = self.workspace.root().to_path_buf();
                        let (send, receive) = crate::wake::channel();
                        self.desktop_browser_launch = Some(receive);
                        self.say("Opening Cellix Desktop…");
                        std::thread::spawn(move || {
                            use std::process::{Command, Stdio};
                            let ok = Command::new("/usr/bin/open")
                                .args(["-n", "-b", "com.quill27f.cellix", "--args", "--browser"])
                                .arg(folder)
                                .arg(address)
                                .args(asker)
                                .stdin(Stdio::null())
                                .stdout(Stdio::null())
                                .stderr(Stdio::null())
                                .status()
                                .is_ok_and(|s| s.success());
                            let _ = send.send(ok);
                        });
                    }
                }
            }
        }
    }
}
