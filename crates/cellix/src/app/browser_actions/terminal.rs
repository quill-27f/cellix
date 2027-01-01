//! The side pane owns one terminal-browser. Its control socket selects
//! a tab, and page operations go to that tab's own document.
use super::{App, Task, answer};
use crate::app::{Choice, Confirm};
use crate::dock::Front;
use cellix_components::cdp::{Scope, SiteGrant};
use cellix_wire::browser::{Verb, site};
use std::path::PathBuf;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
    mpsc::{self, Receiver, Sender},
};
use std::time::{Duration, Instant};

mod page;
pub(crate) use page::clear_emulation;
#[cfg(test)]
pub(crate) use page::{emulation_summary, pretend_emulating};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Decision {
    Deny,
    /// Not asked, as another question was up: no button gives it (`QUESTION_UP`).
    Busy,
    Once,
    Always,
    Project,
    Resume,
    Reset,
}

impl Driver {
    #[cfg(test)]
    pub(crate) fn pretend_driving(&mut self) {
        self.pretend_saying("Claude Code is driving · Take over");
    }

    /// An agent's action under way, the bar saying `status`.
    #[cfg(test)]
    pub(crate) fn pretend_saying(&mut self, status: &str) {
        self.status = status.into();
        self.running = Some(Job {
            pane: 0,
            notices: std::sync::mpsc::channel().1,
            permission: None,
            previous: String::new(),
            cancelled: Arc::new(AtomicBool::new(false)),
            reply: std::sync::mpsc::channel().0,
            deadline: Instant::now() + std::time::Duration::from_secs(60),
        });
    }

    /// What the bar says while a tab emulates something for a check.
    pub(crate) fn note_emulation(&mut self, port: Option<u16>, what: &str) {
        self.emulating = if what.is_empty() {
            String::new()
        } else {
            format!("Emulating {what} · Clear")
        };
        self.emulating_port = port;
    }
}

#[derive(Default)]
pub(crate) struct Driver {
    running: Option<Job>,
    stopped: bool,
    status: String,
    /// What the tab is emulating for a check, shown on the bar until it is cleared.
    emulating: String,
    /// The browser those tabs belong to; a Clear touches only it.
    emulating_port: Option<u16>,
    once: Vec<Document>,
}

struct Job {
    pane: u64,
    notices: Receiver<Notice>,
    permission: Option<Sender<Decision>>,
    previous: String,
    cancelled: Arc<AtomicBool>,
    reply: Sender<String>,
    deadline: Instant,
}

impl Drop for Job {
    fn drop(&mut self) {
        self.cancelled.store(true, Ordering::Release);
    }
}

use cellix_components::cdp::Document;

enum Notice {
    Ask(String, bool, Sender<Decision>),
    Driving(String),
    /// What the browser's tabs are emulating now, once an action has finished with them.
    Emulating(Option<u16>, String),
    Done(Result<String, String>, Vec<Document>),
}

struct Work {
    pane: u64,
    pid: u32,
    program: PathBuf,
    socket: PathBuf,
    grants: Option<PathBuf>,
    project: PathBuf,
    once: Vec<Document>,
    task: Task,
    events: crate::wake::Sender<Notice>,
    cancelled: Arc<AtomicBool>,
    deadline: Instant,
}

impl Work {
    fn driver(&self) -> String {
        self.task
            .driver
            .chars()
            .filter(|c| !c.is_control())
            .take(32)
            .collect()
    }

    fn check(&self) -> Result<(), String> {
        if self.cancelled.load(Ordering::Acquire) || Instant::now() >= self.deadline {
            Err("Browser action cancelled or timed out".into())
        } else {
            Ok(())
        }
    }

    fn approve(&self, origin: &str, doc: Option<&Document>) -> Result<bool, String> {
        self.check()?;
        let grant = SiteGrant::new(self.grants.as_deref(), &self.project, origin);
        if grant.allowed() {
            return Ok(false);
        }
        if doc.is_some_and(|d| self.once.contains(d)) {
            return Ok(true);
        }
        let (choice, reply) = mpsc::channel();
        let reason = format!(
            "{origin}\n{} wants to {}. Agents with access can read and interact with the page. Only you should sign in. “Allow once” lasts until the page changes. “Always allow” saves access to this site on this machine.",
            self.driver(),
            self.task.action.verb.description().to_ascii_lowercase()
        );
        self.events
            .send(Notice::Ask(reason, grant.project_available(), choice))
            .map_err(|_| "Browser closed")?;
        let decision = reply
            .recv_timeout(self.deadline.saturating_duration_since(Instant::now()))
            .map_err(|_| "Site access was not approved in time")?;
        self.check()?;
        match decision {
            Decision::Once => Ok(true),
            Decision::Project | Decision::Always => {
                let scope = if matches!(decision, Decision::Project) {
                    Scope::Project
                } else {
                    Scope::Profile
                };
                grant.save(scope)?;
                Ok(false)
            }
            Decision::Busy => Err(cellix_wire::browser::QUESTION_UP.into()),
            _ => Err("The person declined site access. Do not retry".into()),
        }
    }

    fn driving(&self) -> Result<(), String> {
        self.check()?;
        self.events
            .send(Notice::Driving(format!(
                "{} is driving this page · {} · Take over",
                self.driver(),
                self.task.action.verb.description()
            )))
            .map_err(|_| "The browser closed".into())
    }
}

fn grants() -> Option<PathBuf> {
    crate::settings::home().map(|root| root.join(".config/cellix/browser-sites"))
}

impl App {
    pub(super) fn terminal_action(&mut self, task: Task, deadline: Instant, reply: Sender<String>) {
        let fail = |why: &str| answer(reply.clone(), Err(why.into()));
        if self.terminal_driver.stopped {
            return fail("The person took over the browser");
        }
        if self.terminal_driver.running.is_some() {
            return fail("Another browser request is waiting");
        }
        let current = |app: &App| {
            app.dock
                .sessions
                .iter()
                .position(|s| s.browser && !s.exited)
        };
        if current(self).is_none() {
            if task.action.verb == Verb::Tabs {
                return answer(reply, Ok("[]".into()));
            }
            if !matches!(task.action.verb, Verb::Open { .. }) {
                return fail("Open a browser tab first");
            }
            if !self.open_in_pane("about:blank") {
                return fail(
                    "The side pane needs terminal-browser and a terminal that shows pictures. See Settings › Integrations",
                );
            }
        }
        let Some(index) = current(self) else {
            return fail("The browser exited");
        };
        let session = &self.dock.sessions[index];
        let Some(pid) = session.program_pid() else {
            return fail("Could not identify the browser process");
        };
        let Some(program) = self
            .pane_browser()
            .and_then(|args| self.machine.executable(&args[0]))
        else {
            return fail("Could not locate terminal-browser");
        };
        let Some(socket) = self.browser_socket.as_ref().map(|l| l.path().to_owned()) else {
            return fail("This workspace does not own the browser socket");
        };
        let pane = session.serial();
        let previous = self.terminal_driver.status.clone();
        if task.action.verb != Verb::Tabs && previous.is_empty() {
            self.terminal_driver.status = "Connecting to the browser · Cancel".into();
        }
        if task.action.verb != Verb::Tabs {
            self.dock.active = Some(index);
            self.dock.open = true;
            self.dock.front = Front::Session;
        }
        let (events, notices) = crate::wake::channel();
        let cancelled = Arc::new(AtomicBool::new(false));
        let deadline = deadline.min(Instant::now() + Duration::from_secs(50));
        let mut work = Work {
            task,
            events,
            deadline,
            pid,
            pane,
            socket,
            program,
            grants: grants(),
            project: self.workspace.root().to_path_buf(),
            once: self.terminal_driver.once.clone(),
            cancelled: cancelled.clone(),
        };
        self.terminal_driver.running = Some(Job {
            pane,
            reply,
            notices,
            cancelled,
            permission: None,
            previous,
            deadline,
        });
        std::thread::spawn(move || {
            let result = work.execute();
            let _ = work.events.send(Notice::Done(result, work.once));
        });
    }

    pub(crate) fn browser_question(&mut self, decision: Decision) {
        match decision {
            Decision::Resume => {
                self.terminal_driver.stopped = false;
                self.terminal_driver.status.clear();
                self.say("Browser control returned to agents");
            }
            Decision::Reset => {
                self.terminal_driver.once.clear();
                let ok = grants().is_some_and(|dir| match std::fs::remove_dir_all(dir) {
                    Ok(()) => true,
                    Err(e) => e.kind() == std::io::ErrorKind::NotFound,
                });
                self.terminal_driver.status = if ok {
                    "Approvals cleared · Site access".into()
                } else {
                    "Could not reset browser access · Site access".into()
                };
            }
            _ => {
                if let Some(job) = self.terminal_driver.running.as_mut()
                    && let Some(sender) = job.permission.take()
                {
                    let _ = sender.send(decision);
                }
            }
        }
    }

    /// A press on the emulation words of the bar clears that browser's tabs, and only them.
    pub(crate) fn clear_terminal_emulation(&mut self) -> bool {
        let state = &mut self.terminal_driver;
        if state.emulating.is_empty() {
            return false;
        }
        state.emulating.clear();
        clear_emulation(state.emulating_port.take());
        // An action under way keeps its own connection until it ends, so it is not cut short.
        self.say(if self.terminal_driver.running.is_some() {
            "Emulation cleared; the agent's action in progress ends first"
        } else {
            "Emulation cleared"
        });
        true
    }

    /// How many cells of the bar's end are the emulation's words, where a press clears.
    pub(crate) fn terminal_emulation_cells(&self) -> usize {
        self.terminal_driver.emulating.chars().count()
    }

    pub(crate) fn take_terminal_browser(&mut self) -> bool {
        if self.terminal_driver.stopped {
            self.put_question(Confirm {
                title: "You control the browser".into(),
                detail: "Return control or clear saved site approvals on this machine.".into(),
                buttons: vec![
                    ("Let agent drive", Choice::Browser(Decision::Resume)),
                    ("Keep control", Choice::Cancel),
                    ("Reset access", Choice::Browser(Decision::Reset)),
                ],
                selected: 1,
            });
            return true;
        }
        if self.terminal_driver.status.is_empty() && self.terminal_driver.running.is_none() {
            return false;
        }
        if let Some(job) = self.terminal_driver.running.take() {
            answer(
                job.reply.clone(),
                Err("The person took over the browser".into()),
            );
        }
        self.terminal_driver.stopped = true;
        self.terminal_driver.status = "You control this page · Site access".into();
        true
    }

    pub(crate) fn browser_status(&self) -> Option<String> {
        let front =
            self.dock.showing(Front::Session) && self.dock.session().is_some_and(|s| s.browser);
        self.browser_line(front)
    }

    /// The same for a state window, which knows itself what its side pane has in front.
    pub(crate) fn state_browsing(&self) -> Option<cellix_wire::state::Browsing> {
        Some(cellix_wire::state::Browsing {
            words: self.browser_line(true)?,
            running: self.terminal_driver.running.is_some()
                || !self.terminal_driver.emulating.is_empty(),
            emulating: self.terminal_emulation_cells() as u16,
        })
    }

    /// Its press: the emulation cleared, or the browser taken over.
    pub(crate) fn state_press_browsing(&mut self, clear: bool) {
        if !clear || !self.clear_terminal_emulation() {
            self.take_terminal_browser();
        }
    }

    fn browser_line(&self, front: bool) -> Option<String> {
        let state = &self.terminal_driver;
        if state
            .running
            .as_ref()
            .is_some_and(|job| job.permission.is_some())
        {
            return Some("Waiting for site approval".into());
        }
        let status = (!state.status.is_empty() && (state.running.is_some() || front))
            .then_some(state.status.as_str());
        // The emulation has its own words after the status, and its own press.
        match (status, state.emulating.is_empty()) {
            (Some(status), false) => Some(format!("{status} · {}", state.emulating)),
            (Some(status), true) => Some(status.into()),
            (None, false) => Some(state.emulating.clone()),
            (None, true) => None,
        }
    }

    /// Asks for site access as an agent's browser action does, with a job that takes the
    /// answer and nothing else: the decision the question's answer sends.
    #[cfg(test)]
    pub(crate) fn ask_for_site_access(&mut self, project: bool) -> Receiver<Decision> {
        let (_, notices) = mpsc::channel();
        let (reply, _) = mpsc::channel();
        let (permission, decided) = mpsc::channel();
        self.terminal_driver.running = Some(Job {
            pane: 0,
            reply,
            notices,
            cancelled: Arc::new(AtomicBool::new(false)),
            permission: Some(permission),
            previous: String::new(),
            deadline: Instant::now() + Duration::from_secs(600),
        });
        let detail = "https://example.com\nAn agent wants to click. “Allow once” lasts until the page changes. “Always allow” saves access to this site on this machine.";
        self.put_question(site_question(detail.into(), project));
        decided
    }

    /// An agent's browser action asking for a site's access, as the poll takes its notice: the
    /// decision it's answered.
    #[cfg(test)]
    pub(crate) fn site_notice(&mut self) -> Receiver<Decision> {
        let (_, notices) = mpsc::channel();
        let (reply, _) = mpsc::channel();
        self.terminal_driver.running = Some(Job {
            pane: 0,
            reply,
            notices,
            cancelled: Arc::new(AtomicBool::new(false)),
            permission: None,
            previous: String::new(),
            deadline: Instant::now() + Duration::from_secs(600),
        });
        let (sender, decided) = mpsc::channel();
        let detail = "https://example.com\nAn agent wants to click.";
        self.site_asked(detail.into(), false, sender);
        decided
    }

    pub(crate) fn poll_terminal_action(&mut self) -> bool {
        let state = &mut self.terminal_driver;
        if state.running.is_none() {
            if !state.stopped
                && (!state.status.is_empty()
                    || !state.once.is_empty()
                    || !state.emulating.is_empty())
                && !self.dock.sessions.iter().any(|s| s.browser && !s.exited)
            {
                // Its tabs are gone with it: nothing of theirs is kept.
                clear_emulation(state.emulating_port);
                *state = Driver::default();
                return true;
            }
            return false;
        }
        let job = state.running.as_mut().unwrap();
        let end = if !self
            .dock
            .sessions
            .iter()
            .any(|s| s.browser && !s.exited && s.serial() == job.pane)
        {
            Some("The browser closed")
        } else if Instant::now() >= job.deadline {
            Some("The browser action timed out")
        } else {
            None
        };
        let notice = if let Some(reason) = end {
            Notice::Done(Err(reason.into()), state.once.clone())
        } else {
            match job.notices.try_recv() {
                Ok(event) => event,
                Err(mpsc::TryRecvError::Empty) => return false,
                Err(_) => Notice::Done(Err("Browser stopped".into()), state.once.clone()),
            }
        };
        match notice {
            Notice::Ask(detail, project, sender) => self.site_asked(detail, project, sender),
            Notice::Driving(status) => state.status = status,
            Notice::Emulating(port, what) => state.note_emulation(port, &what),
            Notice::Done(result, once) => {
                if job.permission.is_some()
                    && self.asking.as_ref().is_some_and(|a| {
                        matches!(
                            a.buttons.first(),
                            Some((_, Choice::Browser(Decision::Once)))
                        )
                    })
                {
                    self.asking = None;
                }
                if result.is_err() {
                    state.status = std::mem::take(&mut job.previous);
                }
                state.once = once;
                answer(job.reply.clone(), result);
                state.running = None;
            }
        }
        true
    }

    /// An agent's browser action asks for a site's access: asked of the person, unless another
    /// question is up or the window can't show it whole.
    fn site_asked(&mut self, detail: String, project: bool, sender: Sender<Decision>) {
        if self.asking.is_some() {
            // Not asked, and not declined: the agent is told to try again, and the
            // person that it asked (`put_question`).
            let _ = sender.send(Decision::Busy);
            self.say_unasked(
                "An agent asked for a site's access while a question was up: not \
                 asked, and it was told to try again"
                    .into(),
            );
        } else {
            let question = site_question(detail, project);
            // Never ask for a decision on a cut-off origin.
            if self.confirm_area(&question).h > self.view.size.1 || self.view.size.0 < 44 {
                let _ = sender.send(Decision::Deny);
                self.say("Widen the window to review site access");
            } else {
                self.terminal_driver.running.as_mut().unwrap().permission = Some(sender);
                self.put_question(question);
            }
        }
    }
}

/// The question an agent's browser action asks before it acts on a site: Allow once, Don't
/// allow, which is picked, and Always allow, with Allow for this project where the
/// workspace can keep a grant of its own.
fn site_question(detail: String, project: bool) -> Confirm {
    let mut question = Confirm {
        title: "Allow browser access?".into(),
        detail,
        buttons: vec![
            ("Allow once", Choice::Browser(Decision::Once)),
            ("Don’t allow", Choice::Browser(Decision::Deny)),
            ("Always allow", Choice::Browser(Decision::Always)),
        ],
        selected: 1,
    };
    if project {
        question.buttons.insert(
            2,
            ("Allow for this project", Choice::Browser(Decision::Project)),
        );
        question
            .detail
            .push_str(" Project access saves this site and port for this workspace until reset.");
    }
    question
}
