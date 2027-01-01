//! The Project setup page in the window: opened by Harness: Set up project, Workspace: Adopt
//! harness and an agent's `cellix harness offer`, with a tab of its own as Settings has, its
//! keys and presses, and what its buttons do. What it shows is `crate::setup_page`'s.

use super::*;
use crate::harness_setup::{self as setup, Change};
use crate::setup_page::{
    self as page_view, Ask, Deliverable, Field, Hit as SetupHit, Kind as WorkKind, Look, Origin,
    Page as SetupPage, Step,
};

/// What the page's tab says, and on Manage harness.
const TAB_NAME: &str = "Project setup";
const MANAGE_TAB: &str = "Manage harness";
/// The built-in role that reads a project and proposes a harness for it.
const ARCHITECT: &str = "Harness Architect";

/// That the lead didn't start, or that it may have, ended by `rest`.
fn not_started(issue: &setup::LeadIssue, rest: &str) -> String {
    let said = if issue.unsure {
        "The lead may be running"
    } else {
        "The lead didn't start"
    };
    format!("{said}{rest}")
}

impl App {
    /// Opens the page: the Review of the workspace's saved harness where it has one (only to
    /// read where it's approved as saved), and otherwise the questions, which an existing
    /// project reaches by its first screen, to scan with an agent or answer them.
    pub(super) fn open_setup_page(&mut self, adopt: bool) {
        if self.view.behalf.is_some() {
            self.with_state_setup(|app| app.open_setup_here(adopt));
        } else {
            self.open_setup_here(adopt);
        }
    }

    fn open_setup_here(&mut self, adopt: bool) {
        self.settings_page = None;
        if self.view.behalf.is_none() {
            self.compass_page = None;
        }
        self.leave_review(super::Until::Page);
        if self.setup_page.is_some() {
            return;
        }
        let root = self.workspace.root().to_path_buf();
        let file = crate::harness::path(&root);
        let mut page = match crate::harness::read_file(&file) {
            Ok(saved) => {
                #[cfg(unix)]
                let approved = setup::approved_as_saved(&root, &saved);
                #[cfg(not(unix))]
                let approved: Option<String> = None;
                match approved {
                    Some(_) => SetupPage::reviewing(&root, saved, Origin::Approved),
                    None => {
                        let shown = setup::copy(&saved);
                        SetupPage::reviewing(&root, shown, Origin::Saved(saved))
                    }
                }
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => SetupPage::new(&root, adopt),
            Err(error) => {
                self.say(format!(
                    "{} isn't a harness Cellix accepts ({error}). Fix it or move it away, then set up again",
                    crate::harness::FILE_NAME
                ));
                return;
            }
        };
        page.scanner = self.harness_scanner();
        #[cfg(unix)]
        {
            page.refused = crate::harness_revisions::refusal(&root);
            page.set_aside = page.refused.is_some()
                && matches!(crate::harness_revisions::unmatched(&root), Ok(Some(_)));
            // The only way on has the keyboard: Enter there only asks, and the question's
            // Cancel has it then.
            if page.set_aside && page.step == Step::Review {
                page.focus = Some(SetupHit::SetAside);
            }
        }
        // The first screen opens on the way recommended, ringed, so Enter takes it.
        if page.step == Step::Choose {
            page.focus = Some(if page.scanner.is_some() {
                SetupHit::Scan
            } else {
                SetupHit::Answer
            });
        }
        self.setup_page = Some(page);
    }

    /// Opens Manage harness: the approved harness as it runs, with what changes it, on the
    /// page in place of the terminal's `cellix harness manage`. Says why where there's none.
    pub(super) fn open_manage_page(&mut self) {
        if self.view.behalf.is_some() {
            self.with_state_setup(Self::open_manage_here);
        } else {
            self.open_manage_here();
        }
    }

    fn open_manage_here(&mut self) {
        #[cfg(unix)]
        {
            let root = self.workspace.root().to_path_buf();
            match crate::harness_revisions::manage::read(&root) {
                Ok(manage) => {
                    self.settings_page = None;
                    if self.view.behalf.is_none() {
                        self.compass_page = None;
                    }
                    self.leave_review(super::Until::Page);
                    let mut page = SetupPage::managing(&root, manage);
                    // Approval or an earlier press in Manage already started the
                    // grant. Keep its one receiver and any roles waiting for it.
                    if let Some(previous) = &mut self.setup_page
                        && previous.root == root
                        && (previous.lead_start.is_some() || previous.lead_failed)
                    {
                        let revision = if previous.read_only() {
                            previous
                                .proposal
                                .as_ref()
                                .and_then(|p| setup::approved_as_saved(&root, p))
                        } else {
                            previous.manage.as_ref().map(|m| m.revision.clone())
                        };
                        if revision.as_deref() == page.manage.as_ref().map(|m| m.revision.as_str())
                        {
                            page.lead_start = previous.lead_start.take();
                            page.after_lead = std::mem::take(&mut previous.after_lead);
                            page.team_note = previous.team_note.take();
                            page.lead_failed = previous.lead_failed;
                            page.lead_why = previous.lead_why.take();
                        }
                    }
                    self.setup_page = Some(page);
                    self.read_team();
                }
                Err(why) => self.say(why),
            }
        }
        #[cfg(not(unix))]
        self.say("Manage harness needs Unix, as the harness's broker does");
    }

    /// What the page's tab says: Manage harness, or Project setup.
    fn setup_tab_name(&self) -> &'static str {
        match self.setup_page.as_ref().map(|p| p.step) {
            Some(Step::Manage) => MANAGE_TAB,
            _ => TAB_NAME,
        }
    }

    /// Asks in Manage harness's foot about a change, the box for why with the keyboard.
    fn ask_manage(&mut self, ask: Ask) {
        if let Some(page) = &mut self.setup_page {
            page.ask = Some(ask);
            page.start_after_move = false;
            page.reason.clear();
            page.note = None;
            page.focus = Some(SetupHit::Field(Field::Reason));
        }
    }

    /// Sets aside the recorded approval that can't be matched to its folder, as
    /// `cellix harness set-aside` does, through the one function both use; then the Review
    /// approves again. A refusal, as while a worker may still run, is said, and the question
    /// stays.
    fn confirm_set_aside(&mut self) {
        let now = self.clock.now();
        let arm = self.dialog_arm;
        let Some(page) = &mut self.setup_page else {
            return;
        };
        // A press too soon after the question, or the second click of a double click whose
        // first asked it, is taken for one meant for the button that was there.
        let stood = page
            .asked_at
            .is_some_and(|at| now.saturating_duration_since(at) >= arm);
        if page.clicks > 1 || !stood {
            page.note = Some((
                "Not set aside: it takes a press of its own once it's asked. Press Set aside again.".into(),
                true,
            ));
            return;
        }
        #[cfg(unix)]
        let done = crate::harness_revisions::set_aside(&page.root).map_err(|e| e.to_string());
        #[cfg(not(unix))]
        let done: Result<std::path::PathBuf, String> = Err("Approval records need Unix".into());
        match done {
            Ok(_) => {
                page.ask = None;
                page.refused = None;
                page.set_aside = false;
                page.focus = Some(SetupHit::Approve);
                page.note = Some((
                    "The old approval is set aside, kept with removed harnesses. Approve the harness again.".into(),
                    false,
                ));
            }
            Err(why) => page.note = Some((format!("Not set aside: {why}."), true)),
        }
    }

    /// Makes the change the foot asked about, with the reason typed, and reads the harness
    /// again; a refusal is said, and the question stays to try again or cancel.
    fn confirm_manage(&mut self) {
        let Some(page) = &mut self.setup_page else {
            return;
        };
        if page.ask == Some(Ask::SetAside) {
            self.confirm_set_aside();
            return;
        }
        let (Some(ask), Some(manage)) = (page.ask.clone(), page.manage.clone()) else {
            return;
        };
        if let Ask::Assign {
            work,
            leader,
            worker,
            tabs,
        } = &ask
        {
            self.assign_work(work, (leader, worker), tabs);
            self.reveal_work_note();
            return;
        }
        // What a refusal says of the lead, where it's that it may be running.
        #[cfg_attr(not(unix), allow(unused_mut))]
        let mut unsure: Option<setup::LeadIssue> = None;
        #[cfg(unix)]
        let done = if page.start_after_move {
            // Moved to be started there: not where that start would be refused.
            use crate::harness_revisions::{lead_start, manage as managing};
            let reason = page.reason.text();
            let moved = lead_start::Move::begin(&page.root)
                .map_err(|e| e.to_string())
                .and_then(|to| {
                    managing::record_if(&page.root, &manage, &ask, reason, |h| to.may(h))
                });
            moved.map_err(|why| {
                let leads = manage.lead.as_deref();
                let cli = leads.and_then(crate::ask::Cli::from_setting);
                let (said, issue) =
                    lead_start::unmoved(&why, cli.unwrap_or(crate::ask::Cli::Claude));
                unsure = issue;
                said
            })
        } else {
            crate::harness_revisions::manage::record(&page.root, &manage, &ask, page.reason.text())
        };
        #[cfg(not(unix))]
        let done: Result<String, String> = {
            let _ = (&ask, &manage);
            Err("Manage harness needs Unix".into())
        };
        match done {
            Ok(said) if ask == Ask::StartOver => {
                // The harness is off: setup's first screen, to read the project with an agent
                // or answer the questions, saying what was taken away.
                self.setup_page = None;
                self.open_setup_here(true);
                if let Some(page) = &mut self.setup_page {
                    page.note = Some((said, false));
                }
            }
            Ok(said) if ask == Ask::Remove => {
                self.setup_page = None;
                self.say(said);
            }
            Ok(said) => {
                #[cfg(unix)]
                if let Ok(read) = crate::harness_revisions::manage::read(&page.root) {
                    page.manage = Some(read);
                }
                page.ask = None;
                page.reason.clear();
                page.focus = None;
                page.note = Some((said, false));
                page.top = 0;
                let start = std::mem::take(&mut page.start_after_move);
                // Moving the lead moves what Team opens it in.
                self.read_team();
                if start {
                    self.open_team();
                }
            }
            Err(why) => {
                page.note = Some((why, true));
                page.focus = Some(SetupHit::Field(Field::Reason));
                if let Some(issue) = unsure {
                    let said = format!("{} {}", not_started(&issue, "."), issue.why);
                    page.team_note = Some((said, true));
                    page.lead_failed = true;
                    page.lead_why = Some(issue);
                }
                return;
            }
        }
        self.refresh_roles();
    }

    /// Brings the lead's tab to the front, as Now's Go to its tab does.
    fn show_lead_tab(&mut self) {
        let Some(page) = &self.setup_page else {
            return;
        };
        let Some(lead) = page.team.iter().find(|r| r.lead) else {
            return;
        };
        let Some(index) = self.role_tab(&lead.stem.clone(), true) else {
            return;
        };
        self.show_role_session(index);
    }

    /// Brings the session at `index` to the front of the side pane: what Open on a role's row
    /// does for a role that's open, a helper without a tab of its own among them.
    pub(super) fn show_role_session(&mut self, index: usize) {
        if self.show_state_program(index) {
            return;
        }
        self.dock.open = true;
        self.dock.active = Some(index);
        self.dock.front = Front::Session;
        self.dock.agents_tab = false;
        self.dock.focused = true;
    }

    /// Asks in the foot about giving `task` out, to the sessions here that would take it: the
    /// lead's tab, and for a stage of its own `role`'s tab where one is named, else the tab
    /// Team opened for its role, else one of the role's preferred agents, else any other agent
    /// not marked unavailable. Says what to open first where there's none. Every Give that goes
    /// through the harness comes here.
    pub(super) fn give_out(&mut self, task: &str, role: Option<&str>) {
        let Some(page) = &self.setup_page else {
            return;
        };
        let Some(manage) = &page.manage else {
            return;
        };
        let Some(work) = manage.work.iter().find(|w| w.task == task).cloned() else {
            let said = "That to-do can't go out through the harness now: it's out already, or \
                        its stage isn't ready."
                .to_string();
            if let Some(page) = &mut self.setup_page {
                page.work_note = Some((said, true));
            }
            return;
        };
        // Work that waits on another isn't given out before it (in adpilot #2 went out
        // before the #1 it needed, 13 December 2026).
        if !work.after.is_empty() {
            let this = work
                .number
                .map_or_else(|| "This".to_string(), |n| format!("#{n}"));
            let said = format!(
                "{this} waits on {}, not done yet. Give that first, or tell the lead in its tab.",
                work.after.join(" and ")
            );
            if let Some(page) = &mut self.setup_page {
                page.work_note = Some((said, true));
            }
            return;
        }
        if !manage.lead_recorded {
            let said =
                "Start the lead first: starting it records who leads, who gives the work out.";
            if let Some(page) = &mut self.setup_page {
                page.work_note = Some((said.into(), true));
            }
            return;
        }
        let live = |s: &&crate::dock::Session| !s.exited && s.member.is_some();
        let kind = |s: &crate::dock::Session| s.member.as_ref().map(|m| m.kind.clone());
        let lead = manage.lead.clone();
        // The broker's lead first, then one opened by hand from the lead's role.
        let lead_stem = page.team.iter().find(|r| r.lead).map(|r| r.stem.clone());
        let from_role = |s: &crate::dock::Session| {
            (self.agents.team_tabs.iter())
                .any(|(stem, serial, _)| Some(stem) == lead_stem.as_ref() && *serial == s.serial())
        };
        let leader = (self.dock.sessions.iter().filter(live))
            .filter(|s| lead.is_some() && kind(s) == lead)
            .max_by_key(|s| {
                (
                    s.called().is_some_and(|n| n.starts_with("harness-lead-")),
                    from_role(s),
                )
            })
            .and_then(|s| s.called().map(str::to_string));
        let Some(leader) = leader else {
            let lead = lead.as_deref().map_or("the lead", setup::agent_name);
            let said = format!("Start the lead first: {lead}, with Start the lead above.");
            if let Some(page) = &mut self.setup_page {
                page.work_note = Some((said, true));
            }
            return;
        };
        // A role named in Give's menu takes it in its own tab.
        let named = role.map(|stem| {
            self.role_tab(stem, false)
                .and_then(|i| self.dock.sessions[i].called().map(str::to_string))
                .ok_or_else(|| crate::roles::title(stem))
        });
        let worker = if let Some(named) = named {
            match named {
                Ok(name) => name,
                Err(title) => {
                    let said = format!("Open the {title} first, in Team, then give it out.");
                    if let Some(page) = &mut self.setup_page {
                        page.work_note = Some((said, true));
                    }
                    return;
                }
            }
        } else if work.separate {
            let unavailable: Vec<&str> = (manage.agents.iter())
                .filter(|a| a.available == Some(false))
                .map(|a| a.id.as_str())
                .collect();
            let others: Vec<&crate::dock::Session> = (self.dock.sessions.iter().filter(live))
                .filter(|s| s.called() != Some(leader.as_str()))
                .filter(|s| kind(s).is_some_and(|k| !unavailable.contains(&k.as_str())))
                .collect();
            let opened = |s: &&&crate::dock::Session| {
                (self.agents.team_tabs.iter()).any(|(stem, serial, _)| {
                    Some(stem) == work.role.as_ref() && *serial == s.serial()
                })
            };
            let preferred =
                |s: &&&crate::dock::Session| kind(s).is_some_and(|k| work.preferred.contains(&k));
            let picked = (others.iter().find(opened))
                .or_else(|| others.iter().find(preferred))
                .or_else(|| others.first());
            match picked.and_then(|s| s.called()) {
                Some(name) => name.to_string(),
                None => {
                    let role = work
                        .role
                        .as_deref()
                        .map_or("its role".into(), crate::roles::title);
                    let said = format!("Open the {role} first, in Team, then give it out.");
                    if let Some(page) = &mut self.setup_page {
                        page.work_note = Some((said, true));
                    }
                    return;
                }
            }
        } else {
            leader.clone()
        };
        let tabs = (self.tab_as_known(&leader), self.tab_as_known(&worker));
        if let Some(page) = &mut self.setup_page {
            page.ask = Some(Ask::Assign {
                work: Box::new(work),
                leader,
                worker,
                tabs,
            });
            // Each piece of work runs as subagents unless the person picks a team for it.
            page.give_as = crate::fanout::Mode::default();
            page.work_note = None;
            page.focus = Some(SetupHit::Confirm);
        }
    }

    /// Scrolls To assign's note into view, as little as does: below the page's last row in a
    /// short window, a refusal went unseen and Assign read as doing nothing.
    fn reveal_work_note(&mut self) {
        let Some(laid) = self.setup_laid() else {
            return;
        };
        let (Some((from, to)), Some(page)) = (laid.noted, &mut self.setup_page) else {
            return;
        };
        let shown = laid.shown.max(1);
        if to + 1 > page.top + shown {
            page.top = (to + 1).saturating_sub(shown).min(from);
        }
        page.top = page.top.min(from).min(page_view::most(&laid));
    }

    /// The tab named `called`, as the person knows it: the lead's (the broker's
    /// `harness-lead-` one, or one Team opened from the lead's role) "the Project lead tab", one
    /// Team opened for another role by that role's name, any other by its own.
    fn tab_as_known(&self, called: &str) -> String {
        let session = (self.dock.sessions.iter()).find(|s| s.called() == Some(called));
        let role = session.and_then(|s| {
            let (stem, _, _) =
                (self.agents.team_tabs.iter()).find(|(_, serial, _)| *serial == s.serial())?;
            let page = self.setup_page.as_ref()?;
            page.team.iter().find(|r| r.stem == *stem)
        });
        match role {
            _ if called.starts_with("harness-lead-") => "the Project lead tab".into(),
            Some(role) => format!("the {} tab", role.name),
            None => format!("the {called} tab"),
        }
    }

    /// Gives the work out with the sessions the foot named, if they're still here; says what
    /// came of it and reads the harness again.
    fn assign_work(
        &mut self,
        work: &crate::setup_page::Work,
        (leader, worker): (&str, &str),
        (lead_tab, work_tab): &(String, String),
    ) {
        let find = |name: &str| {
            (self.dock.sessions.iter()).find(|s| !s.exited && s.called() == Some(name))
        };
        let root = self.workspace.root().to_path_buf();
        #[cfg(unix)]
        let done = match (find(leader), find(worker)) {
            (Some(a), Some(b)) => crate::harness_revisions::manage::assign(
                &root,
                work,
                (a, b),
                (lead_tab.as_str(), work_tab.as_str()),
            ),
            _ => Err("Not assigned: a session it named has gone. Assign it again.".into()),
        };
        #[cfg(not(unix))]
        let done: Result<String, String> = {
            let _ = (work, leader, worker, &find, &root, lead_tab, work_tab);
            Err("Assigning work needs Unix, as the harness's broker does".into())
        };
        let Some(page) = &mut self.setup_page else {
            return;
        };
        match done {
            Ok(said) => {
                #[cfg(unix)]
                if let Ok(read) = crate::harness_revisions::manage::read(&root) {
                    page.manage = Some(read);
                }
                page.ask = None;
                page.focus = None;
                page.work_note = Some((said, false));
                self.tell_assigned(work, (leader, worker), work_tab);
            }
            // The question goes: what it came to is said where it was pressed.
            Err(why) => {
                page.ask = None;
                page.focus = None;
                page.work_note = Some((why, true));
            }
        }
    }

    /// Tells the session that takes the work, as a message from Cellix, what it is, what
    /// done looks like and the pace, so it starts on it now rather than the next time it
    /// happens to look (`manage::assigned_note`). Work for a role's own session goes to it
    /// directly: until 17 December 2026 the lead was told to read its inbox and hand it on,
    /// three steps where the message is one. What came of telling it is heard in
    /// `poll_setup` and said under To assign: a message waits while the person types in that
    /// tab, and one that waited past its time was dropped unseen, so assigned work sat in an
    /// inbox nobody looked at (13 December 2026).
    fn tell_assigned(
        &mut self,
        work: &crate::setup_page::Work,
        (leader, worker): (&str, &str),
        work_tab: &str,
    ) {
        #[cfg(unix)]
        let note =
            crate::harness_revisions::manage::assigned_note(self.workspace.root(), &work.task);
        #[cfg(not(unix))]
        let note: Option<String> = None;
        let mut text = note.unwrap_or_else(|| {
            format!("The person assigned you “{}”, in the harness.", work.title)
        });
        // How the roles work on it, as the person chose in the question.
        let mode = self
            .setup_page
            .as_ref()
            .map(|p| p.give_as)
            .unwrap_or_default();
        text.push_str("\n\n");
        text.push_str(&self.assigned_how(mode, (leader, worker)));
        let (reply, heard) = std::sync::mpsc::channel();
        let asked = cellix_agent::team::Asked {
            from: cellix_agent::team::Caller::default(),
            call: cellix_agent::team::Call::Send {
                name: worker.to_string(),
                text: cellix_agent::team::note(&text),
                wait: false,
                force: false,
                // Long enough for the person to finish what they're typing in its tab.
                timeout: 600,
            },
        };
        self.agent_call(asked, reply);
        if let Some(page) = &mut self.setup_page {
            page.telling = Some((work_tab.to_string(), heard));
        }
    }

    /// What the session given work is told of how the roles work on it, as the person chose:
    /// as subagents, a part handed on reports only to whoever handed it; as a team, the roles
    /// open here message each other by name.
    pub(super) fn assigned_how(
        &self,
        mode: crate::fanout::Mode,
        (leader, worker): (&str, &str),
    ) -> String {
        use crate::fanout::Mode;
        match mode {
            Mode::Subagents if leader == worker => "If you hand parts of it on, the person chose \
                 subagents for it: each reports only to you and doesn't message the others."
                .to_string(),
            Mode::Subagents => format!(
                "The person chose subagents for it: tell {leader} when it's done, with `cellix \
                 agent send {leader} \"…\"`, and don't message the other roles."
            ),
            Mode::Team => {
                let mut others: Vec<String> = Vec::new();
                if leader != worker {
                    others.push(leader.to_string());
                }
                for (_, serial, _) in &self.agents.team_tabs {
                    let session =
                        (self.dock.sessions.iter()).find(|s| s.serial() == *serial && !s.exited);
                    if let Some(name) = session.and_then(|s| s.called())
                        && name != worker
                        && !others.iter().any(|o| o == name)
                    {
                        others.push(name.to_string());
                    }
                }
                let team = if others.is_empty() {
                    "the roles you start".to_string()
                } else {
                    others.join(", ")
                };
                format!(
                    "The person chose a team for it: you and {team} message each other directly \
                     with `cellix agent send NAME \"…\"` where your work meets; tell each one you \
                     hand a part to who else is on it."
                )
            }
        }
    }

    /// Hears whether the tab given work was told of it: says so under To assign, or, where it
    /// wasn't, that the work is in its inbox and to tell it in its tab. True when it
    /// heard.
    fn hear_told(&mut self) -> bool {
        use cellix_agent::team::{Answer, code};
        let Some(page) = &mut self.setup_page else {
            return false;
        };
        let Some((leader, heard)) = &page.telling else {
            return false;
        };
        let answer = match heard.try_recv() {
            Ok(line) => serde_json::from_str::<Answer>(&line).unwrap_or_else(|_| Answer {
                code: code::FAILED,
                out: serde_json::Value::Null,
                error: "its answer couldn't be read".into(),
            }),
            Err(std::sync::mpsc::TryRecvError::Empty) => return false,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => Answer {
                code: code::FAILED,
                out: serde_json::Value::Null,
                error: "nothing answered".into(),
            },
        };
        let leader = leader.clone();
        page.telling = None;
        let said = page
            .work_note
            .take()
            .map(|(said, _)| said)
            .unwrap_or_default();
        // A short line either way, with nothing the person can't act on (the team's reason
        // names Cellix's own session names).
        page.work_note = Some(if answer.code == code::OK {
            (format!("{said} Told it to start."), false)
        } else {
            let said = said.trim_end_matches('.');
            (
                format!("{said}, but couldn't tell it to start. Tell it in {leader}."),
                true,
            )
        });
        true
    }

    /// Reads Manage harness's Team: the approved workflow's roles, the lead first, then the
    /// project's and the person's own, each with the agent it opens in, keeping what was
    /// ticked and picked. A stage run by the lead's own helpers isn't a tab, so isn't here.
    fn read_team(&mut self) {
        use crate::setup_page::TeamRole;
        let Some(page) = &self.setup_page else {
            return;
        };
        let root = page.root.clone();
        let lead = page.manage.as_ref().and_then(|m| m.lead.clone());
        let before = page.team.clone();
        self.agents.look_for_agents(
            &self.settings.agents,
            &self.settings.disabled_agents,
            &self.side_path(),
        );
        let installed: Vec<&'static str> = ["claude", "codex"]
            .into_iter()
            .filter(|p| {
                (self.agents.installed_agents().iter()).any(|o| !o.custom && o.program == *p)
            })
            .collect();
        let offered = |word: Option<&str>| {
            let cli = crate::ask::Cli::from_setting(word?)?;
            installed.iter().copied().find(|p| *p == cli.program())
        };
        let lead_agent = offered(lead.as_deref());
        let home = if cfg!(test) {
            None
        } else {
            crate::settings::home()
        };
        let found = crate::roles::find(&root, home.as_deref());
        #[cfg(unix)]
        let history = crate::harness_revisions::History::read(&root).ok();
        #[cfg(unix)]
        let approved: Option<(String, &crate::harness::Proposal)> =
            history.as_ref().and_then(|h| {
                let id = h.head()?;
                Some((id.to_string(), &h.revision(id).ok()?.proposal))
            });
        let mut team: Vec<TeamRole> = Vec::new();
        // The harness's roles, from their files in .cellix/roles, or as approval writes them
        // where a file has gone.
        #[cfg(unix)]
        if let Some((revision, proposal)) = &approved {
            use crate::harness::workflow::Execution;
            let written =
                crate::harness_revisions::roles::files(proposal, revision, lead.as_deref());
            let workflow = proposal.strategy.workflow.as_ref();
            for (stem, text) in written {
                let role = workflow.and_then(|w| w.roles.iter().find(|r| r.id == stem));
                if role.is_some_and(|r| r.execution == Execution::NativeDelegate) {
                    continue;
                }
                let is_lead = role.is_none_or(|r| r.execution == Execution::Lead);
                let file = found.iter().find(|r| r.stem == stem && r.file.is_some());
                let parsed = file.cloned().unwrap_or_else(|| {
                    crate::roles::Role::parse(&stem, &text, crate::roles::Source::Project)
                });
                let does = match workflow {
                    Some(w) => {
                        let stages: Vec<&str> = (w.stages.iter())
                            .filter(|s| s.role == stem)
                            .map(|s| s.id.as_str())
                            .collect();
                        stages.join(", ")
                    }
                    None => "leads the approved harness".into(),
                };
                team.push(TeamRole {
                    stem: stem.clone(),
                    name: if is_lead {
                        "Project lead".into()
                    } else {
                        parsed.name.clone()
                    },
                    does,
                    lead: is_lead,
                    agent: None,
                    ticked: true,
                    running: false,
                    word: "",
                    open: Vec::new(),
                    called: None,
                    linkable: false,
                    harness: true,
                    // A file approval wrote before work started from a prompt is told the
                    // new words: its reviewer refused the lead's review as not assigned.
                    prompt: crate::harness_revisions::roles::prompt_first(
                        &parsed.prompt,
                        is_lead,
                        proposal,
                        revision,
                    ),
                });
            }
            // The lead first.
            team.sort_by_key(|role| !role.lead);
        }
        // Then the others a person can start, but for the one that sets a harness up.
        for role in &found {
            if role.name == ARCHITECT
                || team
                    .iter()
                    .any(|t| t.stem == role.stem || t.name.eq_ignore_ascii_case(&role.name))
            {
                continue;
            }
            team.push(TeamRole {
                stem: role.stem.clone(),
                name: role.name.clone(),
                does: role.description.clone(),
                lead: false,
                agent: None,
                ticked: false,
                running: false,
                word: "",
                open: Vec::new(),
                called: None,
                linkable: false,
                harness: false,
                prompt: role.prompt.clone(),
            });
        }
        let found_agents: Vec<(String, Option<String>)> = found
            .iter()
            .map(|r| (r.stem.clone(), r.agent.clone()))
            .collect();
        for role in &mut team {
            let kept = before.iter().find(|b| b.stem == role.stem);
            role.agent = if role.lead {
                lead_agent
            } else {
                let picked = self
                    .settings
                    .team_agents
                    .get(&role.stem)
                    .map(String::as_str);
                let file = found_agents
                    .iter()
                    .find(|(stem, _)| *stem == role.stem)
                    .and_then(|(_, agent)| agent.as_deref());
                kept.and_then(|k| k.agent)
                    .or_else(|| offered(picked))
                    .or_else(|| offered(file))
                    .or(lead_agent)
                    .or_else(|| installed.first().copied())
            };
            if let Some(kept) = kept {
                role.ticked = kept.ticked;
            }
        }
        if let Some(page) = &mut self.setup_page {
            page.team = team;
            page.team_agents = installed;
        }
        self.see_team_running();
    }

    /// Marks the roles open in a tab already: the lead by the broker's name for its tab, the
    /// others by the tabs Team opened, each with what its tab is doing. True when that
    /// changed.
    fn see_team_running(&mut self) -> bool {
        let Some(page) = &self.setup_page else {
            return false;
        };
        let found: Vec<Option<usize>> = (page.team.iter())
            .map(|role| self.role_tab(&role.stem, role.lead))
            .collect();
        // Where more than one agent is a role, each by name, so the page says which Give picks.
        let names: Vec<Vec<String>> = (page.team.iter())
            .map(|role| match role.lead {
                true => Vec::new(),
                false => (self.role_sessions(&role.stem).into_iter())
                    .map(|i| self.session_shown(i))
                    .collect(),
            })
            .collect();
        // Whether Link an agent… has anyone to offer: the same agents for every role.
        let linkable = !self.link_candidates().is_empty();
        let sessions = &self.dock.sessions;
        let tabs = &self.agents.team_tabs;
        let Some(page) = &mut self.setup_page else {
            return false;
        };
        let mut changed = false;
        for ((role, index), mut names) in page.team.iter_mut().zip(found).zip(names) {
            // The one agent that is it by name; two or more, each, as Give picks the last.
            let called = (names.len() == 1).then(|| names.remove(0));
            if names != role.open || called != role.called || linkable != role.linkable {
                role.open = names;
                role.called = called;
                role.linkable = linkable;
                changed = true;
            }
            let running = index.is_some();
            let word = index.map_or("", |i| {
                let session = &sessions[i];
                let word = tab_word(session);
                // Between assignment and its first hook the terminal can still
                // say idle. A role holding a plan step is already occupied.
                if word == "free"
                    && let Some(name) = session.called()
                    && self
                        .fanout
                        .runs
                        .iter()
                        .any(|out| out.run.holders().iter().any(|(_, role)| role.name == name))
                {
                    "working"
                } else {
                    word
                }
            });
            if running != role.running || word != role.word {
                role.running = running;
                role.word = word;
                changed = true;
            }
            if running
                && !role.lead
                && let Some((_, _, agent)) = tabs.iter().rev().find(|(stem, serial, _)| {
                    *stem == role.stem && sessions.iter().any(|s| s.serial() == *serial)
                })
            {
                role.agent = Some(agent);
            } else if !role.lead
                && let Some(kind) = index.and_then(|i| sessions[i].member.as_ref())
                && let Some(agent) = ["claude", "codex", "gemini"]
                    .into_iter()
                    .find(|a| *a == kind.kind)
            {
                // One an agent started is shown in the agent it runs.
                role.agent = Some(agent);
            }
        }
        changed
    }

    /// The tab a role of the harness is open in: the lead's as the broker opens it, or one the
    /// person opened from its role; another role's, the last Team opened for it.
    pub(super) fn role_tab(&self, stem: &str, lead: bool) -> Option<usize> {
        let sessions = &self.dock.sessions;
        let harness_lead = |s: &crate::dock::Session| {
            !s.exited && s.called().is_some_and(|id| id.starts_with("harness-lead-"))
        };
        if lead && let Some(index) = sessions.iter().position(harness_lead) {
            return Some(index);
        }
        if lead {
            // The lead is the broker's, or one the person opened from its role: never one an
            // agent named the lead's role, which `cellix agent run` refuses (#198).
            let tabs = &self.agents.team_tabs;
            return tabs.iter().rev().find_map(|(at, serial, _)| {
                (at == stem)
                    .then(|| (sessions.iter()).position(|s| s.serial() == *serial && !s.exited))
                    .flatten()
            });
        }
        self.role_sessions(stem).last().copied()
    }

    /// The session at `index` as the person knows it, its tab's name, never the name Cellix
    /// gave it for agents to reach it by: what Team, Link an agent… and Give say.
    fn session_shown(&self, index: usize) -> String {
        self.dock.session_label(index)
    }

    /// The role of the harness the session at `index` is, by its file's name: as its start or
    /// a link since named it, or as Team opened it.
    fn role_of_session(&self, index: usize) -> Option<String> {
        let session = &self.dock.sessions[index];
        if let Some(role) = session.member.as_ref().and_then(|m| m.role.clone()) {
            return Some(role);
        }
        let tabs = &self.agents.team_tabs;
        (tabs.iter().rev())
            .find(|(_, serial, _)| *serial == session.serial())
            .map(|(stem, _, _)| stem.clone())
    }

    /// The agents here Link an agent… offers, in the order of their tabs: each running agent
    /// but the lead, which is no other role. One that's another role is offered too, and
    /// moves: a role is only a label (#198). Terminals aren't agents, and ended ones do nothing.
    pub(super) fn link_candidates(&self) -> Vec<usize> {
        let lead = (self.setup_page.as_ref())
            .and_then(|page| page.team.iter().find(|role| role.lead))
            .and_then(|role| self.role_tab(&role.stem, true));
        let sessions = &self.dock.sessions;
        (0..sessions.len())
            .filter(|i| {
                let s = &sessions[*i];
                !s.exited
                    && Some(*i) != lead
                    && s.member.is_some()
                    && !s.called().is_some_and(|id| id.starts_with("harness-lead-"))
            })
            .collect()
    }

    /// Link an agent…'s menu, for the role `stem`: each agent it offers by its tab's name, with what it's doing and who started it, or the role it is now.
    pub(super) fn role_link_items(&self, stem: &str) -> Vec<crate::menu::Item> {
        let names: Vec<(String, String)> = (self.setup_page.as_ref())
            .map(|page| {
                (page.team.iter())
                    .map(|role| (role.stem.clone(), role.name.clone()))
                    .collect()
            })
            .unwrap_or_default();
        let name_of = |stem: &str| {
            (names.iter())
                .find(|(s, _)| s == stem)
                .map_or_else(|| stem.to_string(), |(_, name)| name.clone())
        };
        let mut items = vec![crate::menu::Item::heading(format!(
            "Link to {}",
            name_of(stem)
        ))];
        for index in self.link_candidates() {
            let session = &self.dock.sessions[index];
            let Some(member) = session.member.as_ref() else {
                continue;
            };
            let word = match tab_word(session) {
                "" => "free",
                word => word,
            };
            let whose = match self.role_of_session(index) {
                Some(role) if role != stem => format!("now the {}", name_of(&role)),
                _ => match &member.parent {
                    // Its parent as the person knows it, while it's here.
                    Some(parent) => match self.member_index(parent) {
                        Some(at) => format!("started by {}", self.session_shown(at)),
                        None => format!("started by {parent}"),
                    },
                    None => "started by you".to_string(),
                },
            };
            let (icon, colour) = crate::agents::mark(&member.kind, &self.view.theme);
            items.push(
                crate::menu::Item::new(
                    self.session_shown(index),
                    crate::menu::Action::LinkRole(stem.to_string(), session.serial()),
                )
                .icon(icon, colour)
                .detail(format!("{word} · {whose}")),
            );
        }
        items
    }

    /// Makes the agent in the tab `serial` the role `stem`, moving it from any other, as
    /// `cellix agent role` does, kept with its host so it outlasts a restart; and says so
    /// under Team. A label, never a right (#198).
    pub(crate) fn link_role(&mut self, stem: &str, serial: u64) {
        let index = (self.dock.sessions.iter()).position(|s| s.serial() == serial && !s.exited);
        let said = match index {
            None => ("That agent has ended.".to_string(), true),
            Some(index) => {
                let before = self.role_of_session(index);
                self.set_session_role(index, Some(stem)).map_or_else(
                    |e| (e, true),
                    |name| {
                        let role = self.role_name(stem);
                        let said = match before.filter(|b| b != stem) {
                            Some(b) => {
                                format!("{name} is the {role} now, not the {}.", self.role_name(&b))
                            }
                            None => format!("{name} is the {role} now."),
                        };
                        (
                            format!(
                                "{said} A role is only a label: it gives {name} no new rights."
                            ),
                            false,
                        )
                    },
                )
            }
        };
        self.say_team(said);
    }

    /// Unlink on a role's row: the one agent that is `stem` no longer is; it runs on.
    fn unlink_role(&mut self, stem: &str) {
        let found = self.role_sessions(stem);
        let said = match found.as_slice() {
            [index] => {
                let index = *index;
                self.set_session_role(index, None).map_or_else(
                    |e| (e, true),
                    |name| {
                        (
                            format!("{name} isn't the {} now.", self.role_name(stem)),
                            false,
                        )
                    },
                )
            }
            _ => return,
        };
        self.say_team(said);
    }

    /// Names the session at `index` the role `role`, or none: with its host, where its later
    /// Cellix reads it, and out of Team's own tabs. Gives its tab's name.
    fn set_session_role(&mut self, index: usize, role: Option<&str>) -> Result<String, String> {
        let shown = self.session_shown(index);
        let serial = self.dock.sessions[index].serial();
        // By the name agents reach it by, as `cellix agent role` names it; one with none is
        // only Team's own tab.
        if let Some(called) = self.dock.sessions[index].called().map(str::to_string) {
            let root = self.workspace.root().to_path_buf();
            let answer = crate::team_core::set_role(
                &mut self.dock.sessions,
                &root,
                &called,
                role.map(str::to_string),
            );
            if answer.code != cellix_agent::team::code::OK {
                return Err(answer.error);
            }
        }
        self.agents.team_tabs.retain(|(_, s, _)| *s != serial);
        Ok(shown)
    }

    /// The role `stem`'s name as Team shows it.
    fn role_name(&self, stem: &str) -> String {
        (self.setup_page.as_ref())
            .and_then(|page| page.team.iter().find(|role| role.stem == stem))
            .map_or_else(|| stem.to_string(), |role| role.name.clone())
    }

    /// Says what a press on Team came to, under it.
    fn say_team(&mut self, said: (String, bool)) {
        if let Some(page) = &mut self.setup_page {
            page.team_note = Some(said);
        }
        self.see_team_running();
    }

    /// Every session here that is the harness's role `stem`, oldest first: those its start
    /// or a link since named that role, whoever started them, helpers with no tab among them,
    /// and those Team opened for it. A label for the page and Give, never a right (#198).
    pub(super) fn role_sessions(&self, stem: &str) -> Vec<usize> {
        let sessions = &self.dock.sessions;
        let tabs = &self.agents.team_tabs;
        let mut found: Vec<usize> = (0..sessions.len())
            .filter(|i| {
                let s = &sessions[*i];
                !s.exited
                    && ((s.member.as_ref()).is_some_and(|m| m.role.as_deref() == Some(stem))
                        || tabs
                            .iter()
                            .any(|(at, serial, _)| at == stem && *serial == s.serial()))
            })
            .collect();
        found.sort_by_key(|i| sessions[*i].serial());
        found
    }

    /// Picks the agent a role opens in, kept for every session on the machine.
    /// What the agent called `name` is told of its pace on the harness work it holds: the
    /// person's choice and the time gone (`manage::pace_for`), at most every quarter of an
    /// hour, so a long stretch of work hears it now and then and costs little; nothing
    /// otherwise.
    pub(super) fn pace_for(&mut self, name: &str) -> String {
        const EVERY_MS: u64 = 15 * 60_000;
        let now = cellix_review::todos::now();
        if (self.pace_told.get(name)).is_some_and(|told| now.saturating_sub(*told) < EVERY_MS) {
            return String::new();
        }
        #[cfg(unix)]
        let told = crate::harness_revisions::manage::pace_for(self.workspace.root(), name, now);
        #[cfg(not(unix))]
        let told: Option<String> = None;
        let Some(told) = told else {
            return String::new();
        };
        self.pace_told.insert(name.to_string(), now);
        told
    }

    /// Makes a change to the approved harness that asks nothing first (a pace, a report
    /// cleared), then reads the page again; one refused says why where the page's notes go.
    fn change_harness(
        &mut self,
        change: impl FnOnce(&std::path::Path, &crate::setup_page::Manage) -> std::io::Result<()>,
    ) {
        let Some(page) = &mut self.setup_page else {
            return;
        };
        let Some(manage) = page.manage.clone() else {
            return;
        };
        let root = page.root.clone();
        #[cfg(unix)]
        match change(&root, &manage) {
            Ok(()) => {
                if let Ok(read) = crate::harness_revisions::manage::read(&root) {
                    page.manage = Some(read);
                }
            }
            Err(why) => page.note = Some((format!("Not changed: {why}."), true)),
        }
        #[cfg(not(unix))]
        let _ = (change, manage, root);
    }

    fn pick_team_agent(&mut self, stem: String, agent: &'static str) {
        if let Some(page) = &mut self.setup_page
            && let Some(role) = page.team.iter_mut().find(|r| r.stem == stem)
        {
            role.agent = Some(agent);
        }
        self.settings.team_agents.insert(stem, agent.to_string());
        self.refresh_roles();
        let picks = serde_json::json!(self.settings.team_agents);
        let _ = self.store_setting("team_agents", picks);
    }

    /// Opens every role ticked that isn't open yet: the lead as the approved harness's lead,
    /// through the broker as Approve starts it, and the others in tabs of the side pane with
    /// their files' words. With the lead among them it starts first, and the others open only
    /// once it has: a reviewer opened beside a lead that didn't start waited on work nobody
    /// could give it (the person, 13 December 2026). Says what it opened, under the button.
    /// The work is still the person's to assign.
    fn open_team(&mut self) {
        let Some(page) = &mut self.setup_page else {
            return;
        };
        if page.lead_start.is_some() {
            page.team_note = Some(("The lead is still starting.".into(), false));
            return;
        }
        let root = page.root.clone();
        let revision = page.manage.as_ref().map(|m| m.revision.clone());
        let picked: Vec<_> = (page.team.iter())
            .filter(|r| r.ticked && !r.running)
            .cloned()
            .collect();
        let lead = picked.iter().find(|r| r.lead).and_then(|role| {
            let cli = role.agent.and_then(crate::ask::Cli::from_setting)?;
            Some((revision.clone()?, cli))
        });
        // A lead whose agent isn't installed is said to be missing with the others.
        let others: Vec<_> = (picked.into_iter())
            .filter(|r| !r.lead || r.agent.is_none())
            .collect();
        #[cfg(unix)]
        if let Some((revision, cli)) = lead {
            let said = format!(
                "Starting {} as the lead…{}",
                setup::agent_name(cli.program()),
                if others.is_empty() {
                    ""
                } else {
                    " The other roles open once it has started."
                }
            );
            let (send, heard) = crate::wake::channel();
            #[cfg(test)]
            let home = crate::settings::TEST_HOME.with(|h| h.borrow().clone());
            std::thread::spawn(move || {
                #[cfg(test)]
                crate::settings::TEST_HOME.with(|h| *h.borrow_mut() = home);
                use crate::harness_revisions::lead_start;
                // A lead that ended is opened again, and a start whose check never finished is
                // started over; one still open is left as it is.
                let restart = lead_start::inspect(&root).ok().is_some_and(|v| {
                    v["launch"]["termination_confirmed"].as_bool() == Some(true)
                        || v["launch"]["state"].as_str() == Some("checking")
                });
                let started = lead_start::request(&root, &revision, cli, restart);
                let _ =
                    send.send(started.map_err(|e| {
                        crate::harness_revisions::lead_start::issue(&e.to_string(), cli)
                    }));
            });
            page.lead_start = Some(heard);
            page.after_lead = others;
            page.team_note = Some((said, false));
            return;
        }
        #[cfg(not(unix))]
        let _ = (lead, &root);
        self.open_roles(others, String::new());
    }

    /// Opens `roles` in tabs of the side pane with their files' words, and says under Team's
    /// button what it opened, after `before`.
    fn open_roles(&mut self, roles: Vec<crate::setup_page::TeamRole>, before: String) {
        let mut opened = Vec::new();
        let mut missing = Vec::new();
        for role in roles {
            let Some(program) = role.agent else {
                missing.push(role.name.clone());
                continue;
            };
            let count = self.dock.sessions.len();
            self.start_role(program, &role.prompt);
            if self.dock.sessions.len() > count
                && let Some(session) = self.dock.sessions.last_mut()
            {
                self.agents
                    .team_tabs
                    .push((role.stem.clone(), session.serial(), program));
                // One of the approved harness's roles is kept beside its host, as a link is:
                // Team's own list was all that knew it, so the folder's broker listed the
                // agent as no role, and a Cellix after a restart forgot it was (#198).
                if role.harness && !role.lead {
                    if let Some(socket) = session.socket() {
                        let _ = crate::hold::set_role(socket, Some(&role.stem));
                    }
                    if let Some(member) = &mut session.member {
                        member.role = Some(role.stem.clone());
                    }
                }
                opened.push(format!("{} in {}", role.name, setup::agent_name(program)));
            }
        }
        let mut said = before;
        if !opened.is_empty() {
            said.push_str(&format!(" Opened {}.", opened.join(", ")));
        }
        if !missing.is_empty() {
            said.push_str(&format!(
                " Install Claude Code or Codex to open {}.",
                missing.join(", ")
            ));
        }
        self.see_team_running();
        if let Some(page) = &mut self.setup_page {
            let said = said.trim();
            page.team_note = (!said.is_empty()).then(|| (said.to_string(), !missing.is_empty()));
        }
    }

    /// The agent the Harness Architect runs on here: Claude Code, else Codex, where one is
    /// installed.
    fn harness_scanner(&mut self) -> Option<&'static str> {
        self.agents.look_for_agents(
            &self.settings.agents,
            &self.settings.disabled_agents,
            &self.side_path(),
        );
        let installed = self.agents.installed_agents();
        ["claude", "codex"]
            .into_iter()
            .find(|program| installed.iter().any(|o| !o.custom && o.program == *program))
    }

    /// A harness an agent proposed, opened on the page's Review with the agent's reasons, for
    /// the person to change, save and approve: only a file inside this workspace. Says what
    /// came of it.
    pub(super) fn offer_harness(&mut self, path: &std::path::Path) -> String {
        let root = self.workspace.root().to_path_buf();
        let Ok(file) = dunce::canonicalize(path) else {
            return format!("error: no proposal at {}", path.display());
        };
        let here = dunce::canonicalize(&root).unwrap_or(root.clone());
        if !file.starts_with(&here) || !file.is_file() {
            return "error: the proposal must be a file in this workspace".into();
        }
        let proposal = match crate::harness::read_file(&file) {
            Ok(proposal) => proposal,
            Err(e) => return format!("error: that isn't a proposal Cellix accepts: {e}"),
        };
        let saved = match crate::harness::read_file(&crate::harness::path(&root)) {
            Ok(saved) => Some(saved),
            Err(e) if e.kind() == io::ErrorKind::NotFound => None,
            Err(e) => {
                return format!(
                    "error: the saved {} can't be read: {e}",
                    crate::harness::FILE_NAME
                );
            }
        };
        let mut page = SetupPage::reviewing(&root, proposal, Origin::Offered { saved });
        page.reasons = setup::reasons_beside(&file);
        page.scanner = self.harness_scanner();
        // The offer names a workspace, not a window. Prefer the one running the
        // scan. An offer typed in a terminal goes to the window using that program.
        let scans = self.views_where(|view| {
            view.state_setup
                .as_ref()
                .is_some_and(|p| p.scanning.is_some())
        });
        let frame_scan = self
            .setup_page
            .as_ref()
            .is_some_and(|p| p.scanning.is_some());
        if scans.len() + usize::from(frame_scan) > 1 {
            return "error: more than one project scan is running. Offer the proposal again with only one scan open".into();
        }
        let target = scans
            .first()
            .copied()
            .or(self.views.programs_by)
            .unwrap_or(self.sizing_view());
        let opened = "Opened the proposal in Cellix's Project setup, for the person to review";
        if !frame_scan && self.views_where(|view| view.draws_setup).contains(&target) {
            return self.with_view(target, |app| {
                if app
                    .view
                    .state_setup
                    .as_ref()
                    .is_some_and(|p| p.scanning.is_none())
                {
                    return "error: close the current setup draft before opening another proposal"
                        .into();
                }
                app.view.state_setup = Some(page);
                app.settings_page = None;
                opened.into()
            });
        }
        self.setup_page = Some(page);
        self.settings_page = None;
        self.compass_page = None;
        self.leave_review(super::Until::Page);
        opened.into()
    }

    fn setup_look(&self) -> Look<'_> {
        Look {
            hover: self.view.hover,
            theme: &self.view.theme,
            measure: &*self.view.measure,
        }
    }

    /// Where everything on the page is, as it's drawn.
    pub(crate) fn setup_laid(&self) -> Option<page_view::Laid> {
        let page = self.setup_page.as_ref()?;
        Some(page_view::lay(
            None,
            self.sheet_area(),
            page,
            &self.setup_look(),
        ))
    }

    pub(super) fn draw_setup_page(&self, grid: &mut Grid) -> bool {
        let Some(page) = &self.setup_page else {
            return false;
        };
        self.draw_page_tab(grid, self.setup_tab_name(), Icon::Layers);
        page_view::lay(Some(grid), self.sheet_area(), page, &self.setup_look());
        true
    }

    /// Where the page's tab's × is.
    fn setup_tab_close(&self) -> Rect {
        let area = self.tabs_area();
        let wide = self
            .view
            .measure
            .width(self.setup_tab_name(), Font::default());
        let width = self.tab_columns(wide).min(area.w);
        let end = area.x + width;
        Rect::new(end.saturating_sub(3), area.y, 3, 1)
    }

    /// A press, the wheel or the pointer over the page or its tab. True when it was the page's.
    pub(super) fn setup_mouse(&mut self, mouse: MouseEvent) -> bool {
        if self.setup_page.is_none() || !self.main_area().contains(mouse.x, mouse.y) {
            return false;
        }
        let on_tabs = self.tabs_area().contains(mouse.x, mouse.y);
        match mouse.kind {
            MouseKind::Middle if on_tabs => self.setup_page = None,
            MouseKind::Left if on_tabs => {
                if self.setup_tab_close().contains(mouse.x, mouse.y) {
                    self.setup_page = None;
                }
            }
            MouseKind::Left => {
                let Some(laid) = self.setup_laid() else {
                    return true;
                };
                let Some(hit) = laid.at(mouse.x, mouse.y) else {
                    return true;
                };
                if let Some(field) = hit.field() {
                    let rect = laid.rect(&hit).unwrap_or_default();
                    let at = {
                        let page = self.setup_page.as_ref().unwrap();
                        page_view::press_field(page, field, rect, mouse.fine_x, &self.setup_look())
                    };
                    let page = self.setup_page.as_mut().unwrap();
                    page.focus = Some(hit);
                    if let (Some(at), Some(text)) = (at, page.field_mut()) {
                        text.set_caret(at);
                    }
                    return true;
                }
                let clicks = self.count_click(mouse.x, mouse.y);
                if let Some(page) = &mut self.setup_page {
                    page.focus = None;
                    page.clicks = clicks;
                }
                self.use_setup_hit(hit);
                if let Some(page) = &mut self.setup_page {
                    page.clicks = 1;
                }
            }
            MouseKind::ScrollUp | MouseKind::ScrollDown => {
                let delta = if mouse.kind == MouseKind::ScrollUp {
                    -self.view.wheel_lines
                } else {
                    self.view.wheel_lines
                };
                self.scroll_setup(delta);
            }
            _ => {}
        }
        true
    }

    fn scroll_setup(&mut self, delta: isize) {
        let Some(laid) = self.setup_laid() else {
            return;
        };
        let most = page_view::most(&laid);
        if let Some(page) = &mut self.setup_page {
            page.top = (page.top as isize + delta).clamp(0, most as isize) as u16;
        }
    }

    /// Keeps the page scrolled within its rows, and the control with the keyboard in view.
    fn settle_setup(&mut self) {
        let Some(laid) = self.setup_laid() else {
            return;
        };
        let most = page_view::most(&laid);
        if let Some(page) = &mut self.setup_page {
            page.top = page.top.min(most);
            if let Some(focus) = page.focus.clone() {
                page.top = page_view::reveal(&laid, page.top, &focus).min(most);
            }
        }
    }

    /// Moves the keyboard to the next control, or the one before.
    fn step_setup(&mut self, delta: isize) {
        let Some(laid) = self.setup_laid() else {
            return;
        };
        let stops = laid.stops();
        if stops.is_empty() {
            return;
        }
        let Some(page) = &mut self.setup_page else {
            return;
        };
        let at = page
            .focus
            .as_ref()
            .and_then(|f| stops.iter().position(|s| s == f));
        let next = match at {
            Some(at) => (at as isize + delta).rem_euclid(stops.len() as isize) as usize,
            None if delta > 0 => 0,
            None => stops.len() - 1,
        };
        page.focus = Some(stops[next].clone());
        self.settle_setup();
    }

    /// Keys while the page is in front: Tab and Shift+Tab go between its controls, Enter and
    /// Space press the one with the keyboard, typing goes to a box that has it, Escape closes
    /// a box opened to add or edit and otherwise the page. True when the page took the key.
    pub(super) fn setup_key(&mut self, key: KeyEvent) -> bool {
        if !self.nothing_over() || self.setup_page.is_none() {
            return false;
        }
        let in_field = self
            .setup_page
            .as_ref()
            .and_then(|p| p.focus.as_ref())
            .and_then(SetupHit::field);
        if let Some(field) = in_field {
            match key.key {
                Key::Enter => {
                    self.setup_enter(field);
                    self.settle_setup();
                    return true;
                }
                Key::Esc => {
                    self.setup_escape();
                    return true;
                }
                Key::Tab => {
                    self.step_setup(1);
                    return true;
                }
                Key::BackTab => {
                    self.step_setup(-1);
                    return true;
                }
                _ => {}
            }
            let takes = !key.mods.ctrl && !key.mods.alt || crate::field::takes_word(key);
            let taken = takes
                && self
                    .setup_page
                    .as_mut()
                    .and_then(|p| p.field_mut())
                    .is_some_and(|text| text.line_key(key));
            if taken {
                return true;
            }
            if matches!(key.key, Key::Up | Key::Down) && !key.mods.ctrl {
                self.step_setup(if key.key == Key::Up { -1 } else { 1 });
                return true;
            }
            return false;
        }
        if key.mods.ctrl || key.mods.alt {
            return false;
        }
        let rows = self.sheet_area().h.saturating_sub(4) as isize;
        match key.key {
            Key::Esc => self.setup_escape(),
            Key::Tab | Key::Down | Key::Right => self.step_setup(1),
            Key::BackTab | Key::Up | Key::Left => self.step_setup(-1),
            Key::PageDown => self.scroll_setup(rows),
            Key::PageUp => self.scroll_setup(-rows),
            Key::Enter | Key::Char(' ') => {
                let focus = self.setup_page.as_ref().and_then(|p| p.focus.clone());
                match focus {
                    Some(hit) => self.use_setup_hit(hit),
                    // Enter goes on, on the questions.
                    None if key.key == Key::Enter => {
                        let step = self.setup_page.as_ref().map(|p| p.step);
                        if matches!(step, Some(Step::Outcome | Step::Team)) {
                            self.use_setup_hit(SetupHit::Next);
                        }
                    }
                    None => {}
                }
            }
            // Typing that isn't in a box goes nowhere behind the page.
            Key::Char(_) => {}
            _ => return false,
        }
        true
    }

    /// A paste, into the box with the keyboard: its first line. True when the page took it.
    pub(super) fn setup_paste(&mut self, text: &str) -> bool {
        let Some(page) = &mut self.setup_page else {
            return false;
        };
        if let Some(field) = page.field_mut() {
            field.insert(text.lines().next().unwrap_or_default());
        }
        true
    }

    /// Escape: a box opened to add or edit closes; otherwise the page does, writing nothing.
    fn setup_escape(&mut self) {
        let Some(page) = &mut self.setup_page else {
            return;
        };
        if page.ask.is_some() {
            page.ask = None;
            page.reason.clear();
            page.focus = None;
        } else if page.criterion.is_some() {
            page.criterion = None;
            page.focus = Some(SetupHit::AddCriterion);
        } else if page.editing.is_some() {
            page.editing = None;
            page.focus = Some(SetupHit::EditObjective);
        } else {
            self.setup_page = None;
        }
    }

    /// Enter in a box: the objective goes on to the team, a criterion is added, an edited
    /// objective is kept.
    fn setup_enter(&mut self, field: Field) {
        let Some(page) = &mut self.setup_page else {
            return;
        };
        match (field, page.step) {
            (Field::Objective, Step::Review) => {
                let typed = page.editing.take().map(|t| t.text().to_string());
                page.focus = Some(SetupHit::EditObjective);
                if let Some(typed) = typed {
                    self.change_setup(Change::Objective(typed));
                }
            }
            (Field::Objective, _) => self.use_setup_hit(SetupHit::Next),
            // Its box answers Manage's questions; setting an approval aside takes its button.
            (Field::Reason, _) if page.ask != Some(Ask::SetAside) => self.confirm_manage(),
            (Field::Reason, _) => {}
            (Field::Criterion, step) => {
                let typed = page
                    .criterion
                    .as_ref()
                    .map(|t| t.text().trim().to_string())
                    .unwrap_or_default();
                if typed.is_empty() {
                    page.criterion = None;
                    page.focus = Some(SetupHit::AddCriterion);
                    return;
                }
                if let Some(text) = &mut page.criterion {
                    text.clear();
                }
                if step == Step::Review {
                    self.change_setup(Change::AddCriterion(typed));
                } else {
                    page.criteria.push(typed);
                    page.note = None;
                }
            }
        }
    }

    /// Makes a change on the Review, as the terminal's numbered changes do, and says what came
    /// of it.
    fn change_setup(&mut self, change: Change) {
        let Some(page) = &mut self.setup_page else {
            return;
        };
        let Some(proposal) = &mut page.proposal else {
            return;
        };
        page.note = Some(match setup::apply(proposal, change) {
            Ok(said) => (said, false),
            Err(why) => (why, true),
        });
    }

    /// What a press on the page does.
    fn use_setup_hit(&mut self, hit: SetupHit) {
        let now = self.clock.now();
        let Some(page) = &mut self.setup_page else {
            return;
        };
        match hit {
            SetupHit::Scan => {
                if page.scanner.is_none() {
                    page.note = Some((
                        "Install Claude Code or Codex for an agent to read the project, or answer the questions".into(),
                        true,
                    ));
                } else if page.scanning.is_none() {
                    self.scan_with_architect();
                }
            }
            SetupHit::ScanAgain => self.scan_with_architect(),
            SetupHit::Answer => {
                page.step = Step::Outcome;
                page.focus = Some(SetupHit::Field(Field::Objective));
                page.top = 0;
            }
            SetupHit::Step(step) => self.go_to_setup_step(step),
            SetupHit::Field(_) => page.focus = Some(hit),
            SetupHit::Kind(kind) => self.toggle_setup_kind(kind),
            SetupHit::Deliverable(deliverable) => self.pick_setup_deliverable(deliverable),
            SetupHit::RemoveCriterion(at) => {
                if page.step == Step::Review {
                    self.change_setup(Change::RemoveCriterion(at));
                } else if at < page.criteria.len() {
                    page.criteria.remove(at);
                }
                if let Some(page) = &mut self.setup_page {
                    // The keyboard stays on the list: on the one that took its place, or on
                    // adding one.
                    let left = match page.step {
                        Step::Review => page
                            .proposal
                            .as_ref()
                            .map_or(0, |p| p.contract.acceptance_criteria.len()),
                        _ => page.criteria.len(),
                    };
                    if page.focus.is_some() {
                        page.focus = Some(if at < left {
                            SetupHit::RemoveCriterion(at)
                        } else {
                            SetupHit::AddCriterion
                        });
                    }
                }
            }
            SetupHit::AddCriterion => {
                page.criterion = Some(crate::field::TextBox::new(""));
                page.focus = Some(SetupHit::Field(Field::Criterion));
            }
            SetupHit::Lead(lead) => {
                if page.step == Step::Review {
                    self.change_setup(Change::Lead(lead));
                } else {
                    page.lead = page_view::LEADS
                        .iter()
                        .find_map(|(id, _)| (*id == lead.as_deref()).then_some(*id))
                        .flatten();
                }
            }
            SetupHit::Workflow(id) => {
                if page.step == Step::Review {
                    self.change_setup(Change::Workflow(id.to_string()));
                } else {
                    page.workflow = setup::WORKFLOWS
                        .iter()
                        .find_map(|(known, _)| (*known == id).then_some(*known));
                }
            }
            SetupHit::RoleAgent(role, agent) => self.change_setup(Change::RoleAgent {
                role,
                agent: agent.to_string(),
            }),
            SetupHit::EditObjective => {
                let objective = page
                    .proposal
                    .as_ref()
                    .map(|p| p.contract.objective.clone())
                    .unwrap_or_default();
                page.editing = Some(crate::field::TextBox::new(objective));
                page.focus = Some(SetupHit::Field(Field::Objective));
            }
            SetupHit::StartLead => page.start_lead = !page.start_lead,
            SetupHit::Next => self.setup_next(),
            SetupHit::Back => {
                let back = match page.step {
                    Step::Review => Step::Team,
                    _ => Step::Outcome,
                };
                self.go_to_setup_step(back);
            }
            SetupHit::Cancel | SetupHit::Close => self.setup_page = None,
            SetupHit::SaveDraft => {
                let said = self.save_setup();
                if let Some(page) = &mut self.setup_page {
                    page.note = Some(match said {
                        Ok(said) => (said, false),
                        Err(why) => (why, true),
                    });
                }
            }
            SetupHit::Approve => self.approve_setup(),
            SetupHit::Manage => self.open_manage_here(),
            SetupHit::Pause => self.ask_manage(Ask::Pause),
            SetupHit::Resume => self.ask_manage(Ask::Resume),
            SetupHit::MoveLead(to) => self.ask_manage(Ask::Lead(to)),
            SetupHit::Available(id, on) => self.ask_manage(Ask::Available(id, on)),
            SetupHit::TeamAgent(stem, agent) => {
                if let Some(id) = page.team_agents.iter().copied().find(|id| *id == agent) {
                    self.pick_team_agent(stem, id);
                }
            }
            SetupHit::OpenTeam => self.open_team(),
            SetupHit::LeadHelp(help) => match help {
                setup::LeadHelp::Terminal => self.run_here(Command::NewTerminal),
                setup::LeadHelp::Settings => self.run_here(Command::OpenSettings),
                setup::LeadHelp::Agents => {
                    self.dock.open = true;
                    self.refresh_agents();
                    self.dock.show_list();
                }
            },
            SetupHit::Assign(task) | SetupHit::GiveNext(task) => {
                self.give_out(&task, None);
                self.reveal_work_note();
            }
            SetupHit::GiveMenu(task) => {
                let at = self
                    .setup_laid()
                    .and_then(|laid| laid.rect(&SetupHit::GiveMenu(task.clone())))
                    .map_or(
                        (self.view.pointer.0 as u16, self.view.pointer.1 as u16 + 1),
                        |rect| (rect.x, rect.y + 1),
                    );
                self.show_give_menu(at, crate::give::Giving::Todo(task));
            }
            SetupHit::GoToLead => self.show_lead_tab(),
            SetupHit::StartIn(to) => {
                // The lead moves as Who leads moves it, asked with its reason, said for the
                // person; once it's made, the lead starts there.
                let from = page.manage.as_ref().and_then(|m| m.lead.clone());
                self.ask_manage(Ask::Lead(to));
                if let Some(page) = &mut self.setup_page {
                    let from = from.as_deref().map_or("The lead", setup::agent_name);
                    page.reason = crate::field::TextBox::new(format!("{from} didn't start"));
                    page.start_after_move = true;
                }
            }
            SetupHit::LinkRole(stem) => {
                let items = self.role_link_items(&stem);
                // Under its button and ending where it ends, so it stays on the page: from its
                // left, it ran over the side pane (the ui-expert's review of #198).
                let wide = crate::menu::Menu::width(&items, &*self.view.measure);
                let at = self
                    .setup_laid()
                    .and_then(|laid| laid.rect(&SetupHit::LinkRole(stem.clone())))
                    .map_or(
                        (self.view.pointer.0 as u16, self.view.pointer.1 as u16 + 1),
                        |rect| (rect.right().saturating_sub(wide), rect.y + 1),
                    );
                self.show_menu(at, items);
            }
            SetupHit::UnlinkRole(stem) => self.unlink_role(&stem),
            SetupHit::OpenRole(stem) => {
                let role = page.team.iter().find(|r| r.stem == stem).cloned();
                // A role open already is shown, whoever started it; one that isn't, opened.
                if let Some(index) = role.as_ref().and_then(|r| self.role_tab(&r.stem, r.lead)) {
                    self.show_role_session(index);
                } else if let Some(role) = role {
                    self.open_roles(vec![role], String::new());
                }
            }
            SetupHit::Settings => page.settings_open = !page.settings_open,
            #[cfg(unix)]
            SetupHit::ClearProblem(id) => {
                self.change_harness(|root, _| crate::harness_revisions::problems::clear(root, id))
            }
            #[cfg(unix)]
            SetupHit::Fast(fast) => self.change_harness(move |root, m| {
                use crate::harness_revisions::pace::{self, Mode, Pace};
                let mode = if fast { Mode::Fast } else { Mode::Thorough };
                pace::set(
                    root,
                    Pace {
                        mode,
                        limit_minutes: m.limit,
                    },
                )
            }),
            #[cfg(unix)]
            SetupHit::Limit(limit) => self.change_harness(move |root, m| {
                use crate::harness_revisions::pace::{self, Mode, Pace};
                let mode = if m.fast { Mode::Fast } else { Mode::Thorough };
                pace::set(
                    root,
                    Pace {
                        mode,
                        limit_minutes: limit,
                    },
                )
            }),
            #[cfg(not(unix))]
            SetupHit::ClearProblem(_) | SetupHit::Fast(_) | SetupHit::Limit(_) => {}
            // The question's button keeps the keyboard, so Enter still gives the work out.
            SetupHit::GiveAs(mode) => {
                page.give_as = mode;
                page.focus = Some(SetupHit::Confirm);
            }
            SetupHit::StartOver => self.ask_manage(Ask::StartOver),
            SetupHit::RemoveHarness => self.ask_manage(Ask::Remove),
            // Asked in the foot, its Cancel with the keyboard: a press confirms, and no
            // letter does (#163).
            SetupHit::SetAside => {
                page.ask = Some(Ask::SetAside);
                page.asked_at = Some(now);
                page.note = None;
                page.focus = Some(SetupHit::CancelAsk);
            }
            SetupHit::CancelAsk => {
                page.ask = None;
                page.start_after_move = false;
                page.reason.clear();
                page.focus = None;
            }
            SetupHit::Confirm => self.confirm_manage(),
            SetupHit::OpenReview => {
                self.setup_page = None;
                self.open_setup_here(false);
            }
        }
        self.settle_setup();
    }

    /// Goes to a step of a new project's: the questions keep what the Review had changed.
    fn go_to_setup_step(&mut self, step: Step) {
        let Some(page) = &mut self.setup_page else {
            return;
        };
        if !matches!(page.origin, Origin::New) || step == page.step {
            return;
        }
        if step == Step::Review {
            // Reached as Next reaches it: through the team.
            if page.step == Step::Outcome {
                self.setup_next();
            }
            self.setup_next();
            return;
        }
        if page.step == Step::Review
            && let Some(proposal) = page.proposal.take()
        {
            page.answers_from(&proposal);
            page.proposal = Some(proposal);
        }
        page.step = step;
        page.note = None;
        page.top = 0;
        page.criterion = None;
        page.focus = (step == Step::Outcome).then_some(SetupHit::Field(Field::Objective));
    }

    /// Next: the outcome needs its objective; the team makes the proposal the Review shows,
    /// keeping a role's agent the Review had picked.
    fn setup_next(&mut self) {
        let Some(page) = &mut self.setup_page else {
            return;
        };
        match page.step {
            Step::Outcome => {
                if page.objective.text().trim().is_empty() {
                    page.note = Some(("Say what the project should deliver first.".into(), true));
                    page.focus = Some(SetupHit::Field(Field::Objective));
                    return;
                }
                if let Some(typed) = page.criterion.take() {
                    let typed = typed.text().trim().to_string();
                    if !typed.is_empty() {
                        page.criteria.push(typed);
                    }
                }
                page.step = Step::Team;
                page.note = None;
                page.focus = None;
                page.top = 0;
            }
            Step::Team => {
                let kinds = page.asked_kinds();
                let criteria: Vec<&str> = page.criteria.iter().map(String::as_str).collect();
                let workflow = page.workflow_shown();
                match setup::build(
                    page.objective.text().trim(),
                    &kinds,
                    &criteria,
                    page.lead,
                    Some(workflow),
                ) {
                    Ok(mut proposal) => {
                        if let Some(before) = &page.proposal {
                            for id in setup::roles(before).into_iter().skip(1) {
                                if let Some(agent) = setup::role_agent(before, &id) {
                                    let _ = setup::apply(
                                        &mut proposal,
                                        Change::RoleAgent { role: id, agent },
                                    );
                                }
                            }
                        }
                        page.proposal = Some(proposal);
                        page.step = Step::Review;
                        page.note = None;
                        page.focus = None;
                        page.top = 0;
                    }
                    Err(why) => page.note = Some((why, true)),
                }
            }
            _ => {}
        }
    }

    /// A kind of work turned on or off: on the questions, among the answers; on the Review,
    /// as a change to the proposal, which brings what a kind needs with it.
    fn toggle_setup_kind(&mut self, kind: WorkKind) {
        let Some(page) = &mut self.setup_page else {
            return;
        };
        if page.step != Step::Review {
            if let Some(at) = page.kinds.iter().position(|k| *k == kind) {
                if page.kinds.len() == 1 {
                    page.note = Some(("Pick at least one kind of work.".into(), true));
                    return;
                }
                page.kinds.remove(at);
            } else {
                page.kinds.push(kind);
            }
            page.note = None;
            return;
        }
        let Some(proposal) = &page.proposal else {
            return;
        };
        let mut kinds = setup::kinds(proposal);
        let id = page_view::KINDS
            .iter()
            .find(|(k, _, _)| *k == kind)
            .map_or("engineering", |(_, _, id)| *id);
        if let Some(at) = kinds.iter().position(|k| k == id) {
            kinds.remove(at);
            if kind == WorkKind::Science {
                kinds.retain(|k| k != "publication" && k != "production");
            }
        } else {
            kinds.push(id.to_string());
        }
        // What another kind needs stays: the catalog brings it back.
        if kind == WorkKind::Engineering && kinds.iter().any(|k| k == "ui" || k == "production") {
            page.note = Some((
                "UI and production work need Engineering, so it stays.".into(),
                true,
            ));
            return;
        }
        self.change_setup(Change::Kinds(kinds));
    }

    fn pick_setup_deliverable(&mut self, deliverable: Deliverable) {
        let Some(page) = &mut self.setup_page else {
            return;
        };
        if page.step != Step::Review {
            page.deliverable = deliverable;
            return;
        }
        let Some(proposal) = &page.proposal else {
            return;
        };
        let mut kinds: Vec<String> = setup::kinds(proposal)
            .into_iter()
            .filter(|k| k != "publication" && k != "production")
            .collect();
        // Production work brings Engineering with it; going back to experiments alone keeps
        // the Engineering the person had only where they'd picked it.
        match deliverable {
            Deliverable::Experiments => {}
            Deliverable::Publication => kinds.push("publication".into()),
            Deliverable::Production => kinds.push("production".into()),
            Deliverable::Both => kinds.extend(["publication".into(), "production".into()]),
        }
        self.change_setup(Change::Kinds(kinds));
    }

    /// Starts the Harness Architect in the side pane, as the +'s Roles start a role: it reads
    /// the project and offers its proposal back with `cellix harness offer`, which opens on the
    /// Review. The page says it's reading meanwhile, and can be left.
    fn scan_with_architect(&mut self) {
        let Some(program) = self.setup_page.as_ref().and_then(|p| p.scanner) else {
            return;
        };
        let home = if cfg!(test) {
            None
        } else {
            crate::settings::home()
        };
        let roles = crate::roles::find(self.workspace.root(), home.as_deref());
        let Some(role) = roles.into_iter().find(|r| r.name == ARCHITECT) else {
            self.say("The Harness Architect role isn't there to start");
            return;
        };
        let before = self.dock.sessions.len();
        self.start_role(program, &role.prompt);
        let started = (self.dock.sessions.len() > before)
            .then(|| self.dock.sessions.last().map(|s| s.serial()))
            .flatten();
        if let Some(page) = &mut self.setup_page {
            if started.is_some() {
                page.scanning = started;
                page.step = Step::Choose;
                page.note = None;
                page.top = 0;
            } else {
                page.note = Some(("The Harness Architect couldn't be started.".into(), true));
            }
        }
    }

    /// Saves what the Review shows as the workspace's draft: a new one, or over the draft it
    /// was read from, only while that's still what's saved. Says what came of it.
    fn save_setup(&mut self) -> Result<String, String> {
        use crate::harness::{FILE_NAME, replace, save};
        let Some(page) = &mut self.setup_page else {
            return Err(String::new());
        };
        let Some(proposal) = &page.proposal else {
            return Err("There's nothing to save yet.".into());
        };
        let root = page.root.clone();
        let fresh = |proposal: &crate::harness::Proposal| match save(&root, proposal) {
            Ok(true) => Ok(format!("Saved {FILE_NAME}.")),
            Ok(false) => Ok(format!("{FILE_NAME} already holds this harness.")),
            Err(e) => Err(format!("{FILE_NAME} wasn't saved: {e}.")),
        };
        let said = match &page.origin {
            Origin::New | Origin::Offered { saved: None } => fresh(proposal)?,
            Origin::Saved(before)
            | Origin::Offered {
                saved: Some(before),
            } => {
                if before == proposal {
                    format!("{FILE_NAME} already holds this harness.")
                } else {
                    replace(&root, before, proposal)
                        .map_err(|e| format!("{FILE_NAME} wasn't saved: {e}."))?;
                    format!("Saved the changes to {FILE_NAME}.")
                }
            }
            Origin::Approved => return Ok(String::new()),
        };
        page.origin = Origin::Saved(setup::copy(proposal));
        Ok(said)
    }

    /// Approve: saved first, then approved as `cellix harness approve` approves it, tracked in
    /// Compass; with Start the lead on, the lead opens as setup's `start claude` opens it.
    fn approve_setup(&mut self) {
        if let Err(why) = self.save_setup() {
            if let Some(page) = &mut self.setup_page {
                page.note = Some((why, true));
            }
            return;
        }
        #[cfg(unix)]
        {
            let installed: Vec<String> = self
                .agents
                .installed_agents()
                .iter()
                .filter(|o| !o.custom)
                .map(|o| o.program.clone())
                .collect();
            let Some(page) = &mut self.setup_page else {
                return;
            };
            let Some(proposal) = &page.proposal else {
                return;
            };
            let root = page.root.clone();
            let approved = crate::harness_revisions::History::read(&root)
                .map_err(|e| e.to_string())
                .and_then(|history| setup::activate(&root, &history, setup::copy(proposal)));
            let revision = match approved {
                Ok(revision) => revision,
                Err(why) => {
                    page.note = Some((format!("Not approved: {why}."), true));
                    return;
                }
            };
            let lead = proposal.strategy.preferred_lead.clone().or_else(|| {
                ["claude", "codex"]
                    .into_iter()
                    .find(|p| installed.iter().any(|i| i == p))
                    .map(str::to_string)
            });
            page.origin = Origin::Approved;
            page.focus = None;
            let mut said = format!("Approved. Compass tracks {}.", page.name);
            // Its roles, as every approval writes them: what's there already is kept.
            match crate::harness_revisions::roles::write(&root, &revision) {
                Ok(written) if !written.is_empty() => {
                    let names: Vec<String> = written
                        .iter()
                        .filter_map(|path| path.file_name())
                        .map(|name| name.to_string_lossy().into_owned())
                        .collect();
                    said.push_str(&format!(
                        " Its roles are in .cellix/roles: {}.",
                        names.join(", ")
                    ));
                }
                Ok(_) => {}
                Err(e) => said.push_str(&format!(" Its roles weren't written: {e}.")),
            }
            if page.start_lead {
                match lead.as_deref().and_then(crate::ask::Cli::from_setting) {
                    Some(cli) => {
                        said.push_str(&format!(
                            " Starting {} as the lead…",
                            setup::agent_name(cli.program())
                        ));
                        let (send, heard) = crate::wake::channel();
                        #[cfg(test)]
                        let home = crate::settings::TEST_HOME.with(|h| h.borrow().clone());
                        std::thread::spawn(move || {
                            #[cfg(test)]
                            crate::settings::TEST_HOME.with(|h| *h.borrow_mut() = home);
                            let started = crate::harness_revisions::lead_start::request(
                                &root, &revision, cli, false,
                            );
                            let _ = send.send(started.map_err(|e| {
                                crate::harness_revisions::lead_start::at_approval(
                                    &e.to_string(),
                                    cli,
                                )
                            }));
                        });
                        page.lead_start = Some(heard);
                    }
                    None => {
                        said.push_str(" Neither Claude Code nor Codex is installed to lead it.")
                    }
                }
            }
            page.note = Some((said, false));
            self.refresh_roles();
        }
        #[cfg(not(unix))]
        if let Some(page) = &mut self.setup_page {
            page.note = Some(("Approving a harness needs macOS or Linux.".into(), true));
        }
    }

    /// Reads the harness again every couple of seconds while Manage harness is open and asks
    /// nothing, so work the lead pins shows in To assign as it pins it. True when it changed.
    #[cfg(unix)]
    fn reread_manage(&mut self) -> bool {
        const EVERY: std::time::Duration = std::time::Duration::from_secs(2);
        let Some(page) = &mut self.setup_page else {
            return false;
        };
        if page.step != Step::Manage || page.ask.is_some() || page.manage.is_none() {
            return false;
        }
        let now = std::time::Instant::now();
        if page.manage_read.is_some_and(|at| now - at < EVERY) {
            return false;
        }
        let first = page.manage_read.is_none();
        page.manage_read = Some(now);
        if first {
            return false;
        }
        match crate::harness_revisions::manage::read(&page.root) {
            Ok(read) if page.manage.as_ref() != Some(&read) => {
                page.manage = Some(read);
                true
            }
            _ => false,
        }
    }

    /// Hears how starting the lead went, and whether the Harness Architect stopped without
    /// proposing anything.
    pub(super) fn poll_setup(&mut self) -> bool {
        let Some(page) = &mut self.setup_page else {
            return false;
        };
        let mut changed = false;
        if let Some(heard) = &page.lead_start
            && let Ok(started) = heard.try_recv()
        {
            page.lead_start = None;
            let after = std::mem::take(&mut page.after_lead);
            match (started, page.step == Step::Manage) {
                (Ok(said), false) => {
                    page.note = Some((format!("Approved. {}", said.trim()), false));
                }
                (Err(issue), false) => {
                    page.lead_failed = true;
                    page.note = Some((format!("{} {}", not_started(&issue, "."), issue.why), true));
                    page.lead_why = Some(issue);
                }
                // Team's press: the roles held for the lead open now it has started.
                (Ok(_), true) => {
                    page.lead_failed = false;
                    page.lead_why = None;
                    self.open_roles(after, "Started the lead.".into());
                }
                (Err(issue), true) => {
                    page.lead_failed = true;
                    let held = if after.is_empty() {
                        String::new()
                    } else {
                        let names: Vec<&str> = after.iter().map(|r| r.name.as_str()).collect();
                        format!(", so {} wasn't opened.", names.join(", "))
                    };
                    let held = if held.is_empty() { ".".into() } else { held };
                    let said = format!("{} {}", not_started(&issue, &held), issue.why);
                    page.team_note = Some((said, true));
                    page.lead_why = Some(issue);
                }
            }
            changed = true;
        }
        let Some(page) = &mut self.setup_page else {
            return changed;
        };
        if page.step == Step::Manage && self.see_team_running() {
            changed = true;
        }
        if self.hear_told() {
            changed = true;
        }
        #[cfg(unix)]
        if self.reread_manage() {
            self.read_team();
            self.refresh_roles();
            changed = true;
        }
        let Some(page) = &mut self.setup_page else {
            return changed;
        };
        if let Some(serial) = page.scanning {
            let running = self
                .dock
                .sessions
                .iter()
                .any(|s| s.serial() == serial && !s.exited);
            if !running {
                page.scanning = None;
                if page.step == Step::Choose {
                    page.note = Some((
                        "The Harness Architect stopped without proposing a harness.".into(),
                        true,
                    ));
                }
                changed = true;
            }
        }
        changed
    }
}

/// What a tab is doing, in a word, as Manage harness's Team and Give's menu say it: free while
/// it waits for work, working, or needs you while it asks something.
pub(super) fn tab_word(session: &crate::dock::Session) -> &'static str {
    match session.mark() {
        Some(crate::dock::TabMark::Working) => "working",
        Some(crate::dock::TabMark::NeedsYou { .. }) => "needs you",
        _ => "free",
    }
}

impl App {
    /// Lend the existing setup controller this window's page for one synchronous operation.
    /// The receivers, pending questions and draft return to the same view afterwards.
    fn with_state_setup<R>(&mut self, run: impl FnOnce(&mut App) -> R) -> R {
        std::mem::swap(&mut self.setup_page, &mut self.view.state_setup);
        let result = run(self);
        std::mem::swap(&mut self.setup_page, &mut self.view.state_setup);
        result
    }

    /// Opens the Team in the state window acted for, and gives the to-do out there.
    #[cfg(unix)]
    pub(super) fn give_on_state_page(&mut self, id: &str, role: Option<&str>) {
        self.with_state_setup(|app| {
            app.open_manage_here();
            app.give_out(id, role);
        });
    }

    pub(super) fn poll_state_setup(&mut self) -> bool {
        let mut changed = false;
        for id in self.views_where(|view| view.state_setup.is_some()) {
            self.with_view(id, |app| {
                let old = app.view.behalf.replace(Behalf {
                    setup: true,
                    ..Default::default()
                });
                changed |= app.with_state_setup(|app| app.poll_setup() | app.refresh_plan_steps());
                app.view.behalf = old;
            });
        }
        changed
    }

    pub(crate) fn state_setup(&self) -> Option<cellix_wire::setup::Shown> {
        self.view.state_setup.as_ref().map(SetupPage::shown)
    }

    fn setup_menu_items(&mut self, hit: &SetupHit) -> Vec<crate::menu::Item> {
        match hit {
            SetupHit::GiveMenu(task) => {
                self.agents.look_for_agents(
                    &self.settings.agents,
                    &self.settings.disabled_agents,
                    &self.side_path(),
                );
                self.give_items(&crate::give::Giving::Todo(task.clone()))
            }
            SetupHit::LinkRole(stem) => self.role_link_items(stem),
            _ => Vec::new(),
        }
    }

    pub(crate) fn state_setup_press(
        &mut self,
        press: cellix_wire::setup::Press,
        picked: Option<crate::menu::Action>,
    ) -> Result<Option<(SetupHit, Vec<crate::menu::Item>)>, String> {
        use cellix_wire::setup::Gesture;
        if self.state_front() != Some(Over::Setup) || self.settings_page.is_some() {
            return Err("Project setup is no longer in front".into());
        }
        self.with_state_setup(|app| {
            let Some(laid) = app.setup_laid() else {
                return Err("Project setup closed".into());
            };
            let stops = laid.stops();
            let missing = "That control isn't available on this setup page";
            let page = app.setup_page.as_mut().unwrap();
            let available = |hit: &SetupHit| {
                stops.contains(hit)
                    && (page.ask.is_none()
                        || matches!(
                            hit,
                            SetupHit::Confirm
                                | SetupHit::CancelAsk
                                | SetupHit::Field(Field::Reason)
                                | SetupHit::GiveAs(_)
                        ))
            };
            match &press.gesture {
                Gesture::Press(hit) if !available(hit) => return Err(missing.into()),
                Gesture::Enter(field) if !available(&SetupHit::Field(*field)) => {
                    return Err(missing.into());
                }
                Gesture::Choose { from, .. } if !available(from) || picked.is_none() => {
                    return Err(missing.into());
                }
                Gesture::Press(SetupHit::LeadHelp(setup::LeadHelp::Agents)) => {
                    return Err("Open the agents list in a frame window".into());
                }
                _ => {}
            }
            if press.edits.len() > 3
                || press.edits.iter().any(|(field, text)| {
                    !available(&SetupHit::Field(*field)) || text.contains(['\n', '\r'])
                })
            {
                return Err(missing.into());
            }
            for (field, text) in press.edits {
                page.focus = Some(SetupHit::Field(field));
                page.field_mut().ok_or(missing)?.set(text);
            }
            page.focus = None;
            match press.gesture {
                Gesture::Press(hit @ (SetupHit::GiveMenu(_) | SetupHit::LinkRole(_))) => {
                    let items = app.setup_menu_items(&hit);
                    return Ok(Some((hit, items)));
                }
                Gesture::Choose { from, .. } => {
                    let action = picked.ok_or(missing)?;
                    if !app
                        .setup_menu_items(&from)
                        .iter()
                        .any(|item| item.action.as_ref() == Some(&action))
                    {
                        return Err("The agents changed. Open the menu again".into());
                    }
                    app.menu_action(action);
                }
                Gesture::Press(hit) => app.use_setup_hit(hit),
                Gesture::Escape => app.setup_escape(),
                Gesture::Enter(field) => {
                    page.focus = Some(SetupHit::Field(field));
                    app.setup_enter(field);
                    app.settle_setup();
                }
            }
            Ok(None)
        })
    }

    pub(crate) fn state_setup_close(&mut self) {
        self.view.state_setup = None;
    }
}
