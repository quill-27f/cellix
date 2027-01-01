//! Match each browser reply with its requesting socket and window. Never
//! let another view, a late answer or an old connection complete a new call.
use super::{App, Sender};
use cellix_wire::browser::{Action, Task};
use std::time::{Duration, Instant};

#[cfg(unix)]
pub(super) mod terminal;

#[cfg(not(unix))]
impl App {
    pub(super) fn poll_terminal_action(&mut self) -> bool {
        false
    }
    pub(super) fn browser_status(&self) -> Option<&str> {
        None
    }
    pub(crate) fn state_browsing(&self) -> Option<cellix_wire::state::Browsing> {
        None
    }
    pub(crate) fn state_press_browsing(&mut self, _clear: bool) {}
}

#[derive(Default)]
pub(super) struct Calls {
    pub(super) outgoing: Option<Task>,
    waiting: Option<Pending>,
    serial: u64,
}

struct Pending {
    id: u64,
    deadline: Instant,
    reply: Sender<String>,
}

fn answer(reply: Sender<String>, result: Result<String, String>) {
    let _ = reply
        .send(serde_json::to_string(&result).unwrap_or_else(|_| "error: Invalid response".into()));
}

impl App {
    pub(super) fn browser_action(&mut self, json: &str, deadline: Instant, reply: Sender<String>) {
        let refuse = |reply, why: &str| answer(reply, Err(why.to_owned()));
        let Ok(action) = serde_json::from_str::<Action>(json) else {
            return refuse(reply, "Unknown browser operation");
        };
        if let Err(why) = action.validate() {
            return refuse(reply, why);
        }
        if self.view.browser_taken {
            return refuse(reply, "The person has taken over the browser");
        }
        // An older Desktop can't read these inputs and would never answer: say so now rather
        // than leave the caller waiting for the request to expire.
        if self.view.native_browser
            && !self.view.browser_checks
            && matches!(
                &action.verb,
                cellix_wire::browser::Verb::Computer {
                    input: cellix_wire::browser::computer::Input::Emulate { .. }
                        | cellix_wire::browser::computer::Input::Capture { .. }
                }
            )
        {
            return refuse(reply, "Update Desktop to check pages at other sizes");
        }
        if self.view.native_browser
            && !self.view.browser_audits
            && matches!(
                &action.verb,
                cellix_wire::browser::Verb::Computer {
                    input: cellix_wire::browser::computer::Input::Audit { .. }
                }
            )
        {
            return refuse(reply, "Update Desktop to audit pages");
        }
        let now = Instant::now();
        if deadline.saturating_duration_since(now) < Duration::from_secs(52) {
            return refuse(reply, "The browser request expired");
        }
        if self
            .view
            .browser_calls
            .waiting
            .as_ref()
            .is_some_and(|pending| pending.deadline > now)
        {
            return refuse(reply, "Another browser request is waiting");
        }
        if self.settings.browser.is_some()
            && (self.view.native_browser || self.pane_browser().is_none())
        {
            return refuse(
                reply,
                "The configured external browser does not support Cellix actions",
            );
        }
        let driver = self
            .dock
            .agent_session()
            .map(|session| session.name.clone())
            .or_else(|| self.agents.outside())
            .unwrap_or_else(|| "An agent".to_owned());
        let calls = &mut self.view.browser_calls;
        calls.serial += 1;
        let task = Task {
            id: calls.serial,
            driver,
            action,
        };
        if !self.view.native_browser {
            #[cfg(unix)]
            return self.terminal_action(task, deadline, reply);
            #[cfg(not(unix))]
            return refuse(
                reply,
                "Browser actions need Desktop on macOS or terminal-browser on Unix",
            );
        }
        if !self.view.browser_computer
            && matches!(
                task.action.verb,
                cellix_wire::browser::Verb::Computer { .. }
            )
        {
            return refuse(reply, "Update Desktop to support browser input");
        }
        if !self.view.browser_actions {
            return refuse(reply, "Update Desktop to support browser actions");
        }
        calls.waiting = Some(Pending {
            id: task.id,
            deadline,
            reply,
        });
        calls.outgoing = Some(task);
    }

    pub(crate) fn browser_answer(&mut self, id: u64, result: Result<String, String>) {
        let calls = &mut self.view.browser_calls;
        if calls
            .waiting
            .as_ref()
            .is_some_and(|waiting| waiting.id == id)
            && let Some(pending) = calls.waiting.take()
            && pending.deadline > Instant::now()
        {
            let result = if self.view.browser_taken {
                Err("The person took over the browser".into())
            } else if result
                .as_ref()
                .map_or_else(|error| error.len() > 4096, |value| value.len() > 12 << 20)
            {
                Err("Browser response too large".into())
            } else {
                result
            };
            answer(pending.reply, result);
        }
    }
}
