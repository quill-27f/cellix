//! Give, in the window (to-do #58): what a press on a split button's words gives a to-do to,
//! what its ▾ offers, and the giving itself, in one place for every surface that hands out
//! work: the To-dos list, the to-do dialog, Manage harness's To assign and a Compass Brief's
//! recommendation. An agent's tab is sent the to-do as its prompt, a new agent starts with it
//! as its first, and the harness gives it out through Manage harness, which asks first as To
//! assign always has.

use super::*;
use crate::give::{GiveTo, Giving};
use cellix_review::todos as store;

/// One row of the ▾'s menu: who, their mark, whether their tab is free, and the giving.
pub(super) struct GiverRow {
    label: String,
    icon: (Icon, Rgb),
    note: Option<&'static str>,
    to: GiveTo,
}

/// What a split button's words say and give to with one press.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct GiveDefault {
    pub to: GiveTo,
    pub label: String,
    pub icon: Option<(Icon, Rgb)>,
}

/// A Brief's recommendation given before Compass has made it a to-do: given once it has, in
/// the window it was asked in, as what that opens is that window's.
pub(super) struct PendingGive {
    id: String,
    to: GiveTo,
    asked: std::time::Instant,
    view: super::view::ViewId,
    behalf: Option<super::Behalf>,
}

impl App {
    /// The agent Give gives to where no harness runs, by its program and name: the Default
    /// agent where it's installed, else the kind of agent in the side pane, else the first
    /// installed.
    fn default_giver(&self) -> Option<(String, String)> {
        // Agents only: a terminal takes no to-do.
        let installed: Vec<&crate::agents::Offered> = (self.agents.installed_agents().iter())
            .filter(|o| o.program != crate::agents::SHELL.1 && o.name != crate::agents::SHELL.0)
            .collect();
        let setting = self.settings.ask_agent.as_deref().filter(|s| *s != "auto");
        let named = setting.and_then(|set| {
            let program = crate::ask::Cli::from_setting(set).map(|cli| cli.program());
            installed.iter().copied().find(|o| {
                (o.custom && o.name == set) || (!o.custom && Some(o.program.as_str()) == program)
            })
        });
        let pane = self
            .dock
            .agent_session()
            .and_then(|session| installed.iter().copied().find(|o| o.name == session.name));
        let first = installed.first().copied();
        named
            .or(pane)
            .or(first)
            .map(|o| (o.program.clone(), o.name.clone()))
    }

    /// Whether the approved harness's lead runs here, so Give goes through it by default.
    pub(super) fn harness_lead_open(&self) -> bool {
        let broker = self.dock.sessions.iter().any(|s| {
            !s.exited
                && s.called()
                    .is_some_and(|name| name.starts_with("harness-lead-"))
        });
        let team = self.setup_page.as_ref().is_some_and(|page| {
            page.manage.is_some() && page.team.iter().any(|role| role.lead && role.running)
        });
        broker || team
    }

    /// What one press of Give does where it isn't Manage harness's To assign: to the lead
    /// with the harness running, else to the default agent, its free tab where one is open
    /// and a new one where not. None where no agent is installed.
    pub(crate) fn give_default(&self) -> Option<GiveDefault> {
        if cfg!(unix) && self.harness_lead_open() {
            return Some(GiveDefault {
                to: GiveTo::Lead,
                label: "Give to the lead".into(),
                icon: Some((Icon::Harness, self.view.theme.text.fg)),
            });
        }
        let (program, name) = self.default_giver()?;
        let free = self.dock.sessions.iter().find(|s| {
            s.agent() && !s.exited && s.name == name && super::setup_ui::tab_word(s) == "free"
        });
        let to = free.map_or_else(|| GiveTo::New(program.clone()), |s| GiveTo::Tab(s.serial()));
        let like = (self.agents.installed_agents().iter())
            .find(|o| o.program == program)
            .map_or(program.clone(), |o| crate::agents::like_of(o).to_string());
        Some(GiveDefault {
            to,
            label: format!("Give to {name}"),
            icon: Some(crate::agents::mark(&like, &self.view.theme)),
        })
    }

    /// Keeps what the To-dos list's and the Brief's Give say up to date with the agents and the
    /// harness; true when it changed.
    pub(super) fn refresh_give(&mut self) -> bool {
        let label = self.give_default().map(|default| crate::todos::GiveLabel {
            label: default.label,
            icon: default.icon,
        });
        let brief = label.as_ref().map(|l| (l.label.clone(), l.icon));
        let mut changed = false;
        if self.todos.give != label {
            self.todos.give = label;
            changed = true;
        }
        if let Some(page) = &mut self.compass_page
            && page.brief.give != brief
        {
            page.brief.give = brief;
            changed = true;
        }
        changed
    }

    /// Who the ▾'s menu offers, in headed groups: each agent's open tab, with whether it's
    /// free; a new one of each agent installed; and, with a harness approved, its lead, which
    /// picks the role, and each role of its own with whether its tab is free. The menu here and
    /// a state window's (`state_givers`) are both made from it.
    pub(super) fn givers(&self) -> Vec<(&'static str, Vec<GiverRow>)> {
        let theme = &self.view.theme;
        let mut groups = Vec::new();
        let tabs: Vec<GiverRow> = (0..self.dock.sessions.len())
            .filter(|i| {
                let s = &self.dock.sessions[*i];
                s.agent() && !s.exited && !s.browser
            })
            .map(|index| {
                let session = &self.dock.sessions[index];
                let icon = session.icon();
                GiverRow {
                    label: self.dock.session_label(index),
                    icon: (icon, crate::dock::icon_colour(icon, theme)),
                    note: Some(super::setup_ui::tab_word(session)),
                    to: GiveTo::Tab(session.serial()),
                }
            })
            .collect();
        if !tabs.is_empty() {
            groups.push(("Open tabs", tabs));
        }
        // Agents only: a terminal takes no to-do.
        let installed: Vec<GiverRow> = (self.agents.installed_agents().iter())
            .filter(|o| o.program != crate::agents::SHELL.1 && o.name != crate::agents::SHELL.0)
            .map(|offered| GiverRow {
                label: offered.name.clone(),
                icon: crate::agents::mark(crate::agents::like_of(offered), theme),
                note: None,
                to: GiveTo::New(offered.program.clone()),
            })
            .collect();
        if !installed.is_empty() {
            groups.push(("New", installed));
        }
        // A recorded approval that can't be used is still offered, so choosing it says why
        // rather than the harness going from the menu unexplained (#163).
        #[cfg(unix)]
        if crate::harness_revisions::refusal(self.workspace.root()).is_some() {
            groups.push((
                "Harness",
                vec![GiverRow {
                    label: "The lead".into(),
                    icon: (Icon::Harness, theme.text.fg),
                    note: Some("can't be used"),
                    to: GiveTo::Lead,
                }],
            ));
        }
        #[cfg(unix)]
        if let Some(roles) = self.harness_roles() {
            let mut rows = vec![GiverRow {
                label: "The lead".into(),
                icon: (Icon::Harness, theme.text.fg),
                note: Some("picks the role"),
                to: GiveTo::Lead,
            }];
            for (stem, name, program) in roles {
                let word = self.role_tab(&stem, false).map_or("not open", |i| {
                    super::setup_ui::tab_word(&self.dock.sessions[i])
                });
                rows.push(GiverRow {
                    label: name,
                    icon: crate::agents::mark(program, theme),
                    note: Some(word),
                    to: GiveTo::Role(stem),
                });
            }
            groups.push(("Harness", rows));
        }
        groups
    }

    /// The ▾'s menu, of `givers`; with no one to give to, the way to set an agent up.
    pub(super) fn give_items(&self, giving: &Giving) -> Vec<MenuItem> {
        let mut items = Vec::new();
        for (heading, rows) in self.givers() {
            items.push(MenuItem::heading(heading));
            for row in rows {
                let mut item = MenuItem::new(row.label, MenuAction::Give(giving.clone(), row.to))
                    .icon(row.icon.0, row.icon.1);
                if let Some(note) = row.note {
                    item = item.note(note);
                }
                items.push(item);
            }
        }
        if items.is_empty() {
            items.push(MenuItem::new("Set Up an Agent…", MenuAction::SetUpAgents));
        }
        items
    }

    pub(crate) fn state_give_target(to: cellix_wire::compass::GiveTo) -> Result<GiveTo, String> {
        Ok(match to {
            cellix_wire::compass::GiveTo::Tab(serial) => GiveTo::Tab(serial),
            cellix_wire::compass::GiveTo::New(program) => GiveTo::New(program),
            cellix_wire::compass::GiveTo::Lead => GiveTo::Lead,
            cellix_wire::compass::GiveTo::Role(stem) => GiveTo::Role(stem),
            cellix_wire::compass::GiveTo::Unknown(_) => {
                return Err("Not something this server does".into());
            }
        })
    }

    /// Who a state window's Compass offers Give to (1.40): the one press of its words, and its
    /// ▾'s menu, as this window's own.
    pub(crate) fn state_givers(&self) -> cellix_wire::compass::Givers {
        let wire = |to: GiveTo| match to {
            GiveTo::Tab(serial) => cellix_wire::compass::GiveTo::Tab(serial),
            GiveTo::New(program) => cellix_wire::compass::GiveTo::New(program),
            GiveTo::Lead => cellix_wire::compass::GiveTo::Lead,
            GiveTo::Role(stem) => cellix_wire::compass::GiveTo::Role(stem),
        };
        let default = self.give_default().map(|d| cellix_wire::compass::Giver {
            label: d.label,
            icon: d.icon.map(|(icon, _)| icon),
            note: None,
            to: wire(d.to),
        });
        let groups = (self.givers().into_iter())
            .map(|(heading, rows)| {
                let rows = (rows.into_iter())
                    .map(|row| cellix_wire::compass::Giver {
                        label: row.label,
                        icon: Some(row.icon.0),
                        note: row.note.map(str::to_string),
                        to: wire(row.to),
                    })
                    .collect();
                (heading.to_string(), rows)
            })
            .collect();
        cellix_wire::compass::Givers { default, groups }
    }

    /// The approved harness's roles that take work in sessions of their own, by their file's
    /// name, their name and the agent they'd open in; None where no harness is approved.
    #[cfg(unix)]
    fn harness_roles(&self) -> Option<Vec<(String, String, &'static str)>> {
        let roles = crate::harness_revisions::roles::session_roles(self.workspace.root())?;
        let roles = (roles.roles.into_iter())
            .map(|r| (r.stem, r.title, r.program))
            .collect();
        Some(roles)
    }

    /// Opens the ▾'s menu under `at`, for `giving`.
    pub(super) fn show_give_menu(&mut self, at: (u16, u16), giving: Giving) {
        self.agents.look_for_agents(
            &self.settings.agents,
            &self.settings.disabled_agents,
            &self.side_path(),
        );
        let items = self.give_items(&giving);
        self.show_menu(at, items);
    }

    /// Gives `giving` to `to`, and says what came of it: in Manage harness's To assign when
    /// it's there, else on the status bar. The one place every surface's Give comes to.
    pub(crate) fn give(&mut self, giving: Giving, to: GiveTo) {
        match self.give_now(giving, to) {
            Ok(Some(said)) => {
                self.say_given(said, false);
            }
            Ok(None) => {}
            Err(why) => self.say_given(why, true),
        }
    }

    /// What Give came to, where it was pressed: under To assign on Manage harness, else on
    /// the status bar.
    pub(super) fn say_given(&mut self, said: String, problem: bool) {
        let quiet = self.nothing_over();
        match &mut self.setup_page {
            Some(page) if page.manage.is_some() && quiet => {
                page.work_note = Some((said, problem));
            }
            _ => self.say(said),
        }
    }

    /// The giving, without the saying: a to-do from a recommendation first where that's what's
    /// given, then to an agent's tab, a new agent, or the harness.
    pub(super) fn give_now(
        &mut self,
        giving: Giving,
        to: GiveTo,
    ) -> Result<Option<String>, String> {
        let id = match giving {
            Giving::Todo(id) => id,
            Giving::Brief(project, rec) => match self.brief_todo(&project, &rec)? {
                Some(id) => id,
                // Compass makes it a to-do; it's given once it's there.
                None => {
                    let id = format!("brief-{rec}");
                    self.pending_give = Some(PendingGive {
                        id,
                        to,
                        asked: std::time::Instant::now(),
                        view: self.views.current,
                        behalf: self.view.behalf,
                    });
                    return Ok(None);
                }
            },
        };
        match to {
            GiveTo::Lead => self.give_in_harness(&id, None).map(|()| None),
            GiveTo::Role(stem) => self.give_in_harness(&id, Some(&stem)).map(|()| None),
            GiveTo::Tab(_) | GiveTo::New(_) => self.give_to_agent(&id, to).map(Some),
        }
    }

    /// Gives what was waiting for its recommendation to become a to-do, once it has; says so
    /// where Compass didn't make it in time. True when something was given or said.
    pub(super) fn poll_pending_give(&mut self) -> bool {
        let Some(PendingGive { id, asked, .. }) = &self.pending_give else {
            return false;
        };
        let root = self.workspace.root().to_path_buf();
        if store::list(&root).iter().any(|item| item.id == *id) {
            if let Some(pending) = self.pending_give.take() {
                // In the window it was asked in, as what it opens is that one's.
                self.with_view(pending.view, |app| {
                    let old = std::mem::replace(&mut app.view.behalf, pending.behalf);
                    app.give(Giving::Todo(pending.id), pending.to);
                    app.view.behalf = old;
                });
            }
            return true;
        }
        if asked.elapsed() > std::time::Duration::from_secs(30) {
            self.pending_give = None;
            self.say("Compass didn't make the recommendation a to-do; nothing was given");
            return true;
        }
        false
    }

    /// The to-do a Compass recommendation becomes as it's given, `brief-<id>`, where it's
    /// made already; else Compass is asked to make it, as Add as a to-do does, and None.
    fn brief_todo(&mut self, project: &Path, rec: &str) -> Result<Option<String>, String> {
        let same =
            dunce::canonicalize(self.workspace.root()).ok() == dunce::canonicalize(project).ok();
        if !same {
            return Err(format!(
                "Open {} as a workspace to give its work to an agent.",
                project.display()
            ));
        }
        let id = format!("brief-{rec}");
        let root = self.workspace.root().to_path_buf();
        if store::list(&root).iter().any(|item| item.id == id) {
            return Ok(Some(id));
        }
        let recommendation = (self.compass.briefs.get(project))
            .and_then(|brief| brief.recommendations.iter().find(|r| r.id == rec).cloned())
            .ok_or("That recommendation changed. Refresh the Brief.")?;
        self.compass
            .apply_brief(
                project.to_path_buf(),
                vec![recommendation],
                cellix_review::brief_actions::Action::Request,
            )
            .map_err(|e| e.to_string())?;
        Ok(None)
    }

    /// Gives a to-do through the approved harness: pinned to its revision where it isn't, then
    /// asked about in Manage harness's foot, which opens on it, as To assign's press asks:
    /// to the session the harness would pick, or to `role`'s tab.
    fn give_in_harness(&mut self, id: &str, role: Option<&str>) -> Result<(), String> {
        #[cfg(unix)]
        {
            let root = self.workspace.root().to_path_buf();
            if let Some(why) = crate::harness_revisions::refusal(&root) {
                return Err(format!(
                    "Not given to the harness: this workspace's approval can't be used: {why}."
                ));
            }
            let summary = crate::harness_revisions::summary(&root)
                .ok_or("This workspace has no approved harness to give it to.")?;
            let history =
                crate::harness_revisions::History::read(&root).map_err(|e| e.to_string())?;
            let pinned = history
                .pins
                .get(id)
                .is_some_and(|pin| pin.revision == summary.revision);
            if !pinned {
                crate::harness_revisions::pin(&root, id, &summary.revision)
                    .map_err(|e| format!("Not given to the harness: {e}."))?;
            }
            self.view.overlay = Overlay::None;
            let managing = self
                .setup_page
                .as_ref()
                .is_some_and(|page| page.step == crate::setup_page::Step::Manage);
            if managing {
                if let (Some(page), Ok(read)) = (
                    &mut self.setup_page,
                    crate::harness_revisions::manage::read(&root),
                ) {
                    page.manage = Some(read);
                }
            } else if self.view.behalf.is_some() {
                // On the state window's own page, which says what came of it.
                self.give_on_state_page(id, role);
                return Ok(());
            } else {
                self.open_manage_page();
            }
            self.give_out(id, role);
            Ok(())
        }
        #[cfg(not(unix))]
        {
            let _ = (id, role);
            Err("Giving work to a harness needs Unix, as the harness's broker does".into())
        }
    }

    /// Gives a to-do to an agent's open tab, or a new agent, as its prompt: its number, title
    /// and description. It's marked in progress with that agent as its owner.
    fn give_to_agent(&mut self, id: &str, to: GiveTo) -> Result<String, String> {
        let root = self.workspace.root().to_path_buf();
        let item = store::list(&root)
            .into_iter()
            .find(|item| item.id == id)
            .ok_or("That to-do was removed.")?;
        self.send_task_to_agent(&item, to)
    }

    /// The state window has already checked or saved this version. Use
    /// those words even if a hook appends another edit before dispatch.
    pub(crate) fn give_checked_task(
        &mut self,
        id: String,
        to: GiveTo,
        reviewed: Option<(String, String)>,
    ) -> Result<Option<String>, String> {
        let item = self
            .todos
            .items
            .iter()
            .find(|item| item.id == id)
            .ok_or("That to-do was removed.")?;
        // An external writer can also edit between the preflight check
        // and the reload at the end of Save. Compare the actual prompt.
        if let Some((title, description)) = reviewed
            && (item.text.trim() != title.trim() || item.description.trim() != description.trim())
        {
            return Err("The words changed during save. Review the to-do before giving it.".into());
        }
        match to {
            GiveTo::Lead | GiveTo::Role(_) => self.give_now(Giving::Todo(id), to),
            GiveTo::Tab(_) | GiveTo::New(_) => {
                let item = item.clone();
                self.send_task_to_agent(&item, to).map(Some)
            }
        }
    }

    fn send_task_to_agent(&mut self, item: &store::Item, to: GiveTo) -> Result<String, String> {
        let root = self.workspace.root().to_path_buf();
        let id = item.id.as_str();
        let prompt = give_prompt(item);
        let owner = match to {
            GiveTo::Tab(serial) => {
                let index = (self.dock.sessions.iter())
                    .position(|s| s.serial() == serial && !s.exited)
                    .ok_or("That tab has closed.")?;
                let name = self.dock.session_label(index);
                match self.dock.sessions[index].called().map(str::to_string) {
                    Some(called) => {
                        let (reply, _heard) = std::sync::mpsc::channel();
                        let asked = cellix_agent::team::Asked {
                            from: cellix_agent::team::Caller::default(),
                            call: cellix_agent::team::Call::Send {
                                name: called,
                                text: prompt,
                                wait: false,
                                force: false,
                                // Long enough for the person to finish what they're typing.
                                timeout: 600,
                            },
                        };
                        self.agent_call(asked, reply);
                    }
                    None => {
                        let sent = self.dock.sessions[index].send_line(&prompt);
                        sent.map_err(|why| why.said(&name))?;
                    }
                }
                name
            }
            GiveTo::New(program) => {
                let count = self.dock.sessions.len();
                self.start_role(&program, &prompt);
                if self.dock.sessions.len() == count {
                    return Err(format!(
                        "Couldn't start {}",
                        crate::agents::display_name(&program)
                    ));
                }
                self.dock.session_label(self.dock.sessions.len() - 1)
            }
            GiveTo::Lead | GiveTo::Role(_) => return Err("Not an agent's tab".into()),
        };
        store::own(&root, id, &owner)
            .and_then(|()| store::set(&root, id, store::State::Doing))
            .map_err(|e| format!("Gave it to {owner}, but couldn't mark it: {e}"))?;
        self.todos.reload(&root);
        Ok(format!(
            "Gave {} to {owner}.",
            crate::todos::number_label(item.number)
        ))
    }
}

/// What an agent is told as it's given a to-do: its number and title, what it's about, and
/// how to say it's done.
pub(crate) fn give_prompt(item: &store::Item) -> String {
    let mut text = format!("To-do #{}: {}", item.number, item.text.trim());
    let about = item.description.trim();
    if !about.is_empty() {
        text.push_str("\n\n");
        text.push_str(about);
    }
    text.push_str(&format!(
        "\n\nWhen it's done, mark it with `cellix todo set {} done`.",
        item.number
    ));
    text
}
