//! The Project setup page: a harness set up in a tab of its own, as Settings is, in place of
//! the terminal's questions. An existing project first picks between an agent that reads it
//! and the questions; a new one answers them (the outcome, then the team); and every way ends
//! on the Review, where the harness is shown in words and any part of it changes in place,
//! through the same `harness_setup::apply` the terminal's numbered changes use.
//!
//! Laid out once by a pen that either draws or only notes where its controls are, so what's
//! pressed is what was drawn there, as Compass's page is.

use std::path::{Path, PathBuf};

use crate::field::TextBox;
use crate::harness::Proposal;
use crate::harness_setup::{self as setup, LeadIssue};
use cellix_components::setup_page as draw;
#[cfg(test)]
pub use cellix_components::setup_page::guess_colour;
pub use cellix_components::setup_page::{Laid, Look, most, reveal, sentence};
use cellix_render::{Grid, Rect};
use cellix_wire::setup as wire;
pub use cellix_wire::setup::{
    AgentState, Ask, Deliverable, Doing, Field, Hit, KINDS, Kind, LEADS, Manage, PlanShown,
    Reported, Step, Work,
};

/// Where what the Review shows came from.
#[derive(Debug)]
pub enum Origin {
    /// Answers given here, not saved yet.
    New,
    /// The workspace's saved draft, as it was read: changes are saved over only it.
    Saved(Proposal),
    /// An agent's proposal, and the draft that was saved when it was offered, if any.
    Offered { saved: Option<Proposal> },
    /// Approved as it's saved: shown, not changed here.
    Approved,
}

/// A role Manage harness's Team can open: the harness's own, then the project's.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TeamRole {
    /// Its file's name without `.md`, which a pick is kept by.
    pub stem: String,
    pub name: String,
    /// Its stages in the approved workflow, or what it says it does.
    pub does: String,
    /// The project lead, opened as the approved harness's lead through the broker, in the
    /// agent that leads: moving the lead is what changes that.
    pub lead: bool,
    /// What it opens in: `claude` or `codex`; None where neither is installed.
    pub agent: Option<&'static str>,
    pub ticked: bool,
    /// Open in a tab of the side pane already.
    pub running: bool,
    /// What its tab is doing, while it's open: "free", "working" or "needs you".
    pub word: &'static str,
    /// Every agent here that is this role, by its name, oldest first, when there's more than
    /// one: Give picks the last (#198).
    pub open: Vec<String>,
    /// The one agent that is this role, by its tab's name, as the person knows it (#198).
    pub called: Option<String>,
    /// An agent here other than the lead could be linked to it, which Link an agent… offers
    /// while nobody is this role (#198).
    pub linkable: bool,
    /// One of the approved harness's own roles, which open once the lead has started.
    pub harness: bool,
    /// What the agent it opens in is told first: the role's file.
    pub prompt: String,
}

/// What a project's folder says of itself, as setup reads it: the paths it found and why it
/// suggests a kind of work.
#[derive(Clone, Debug, Default)]
pub struct Seen {
    pub paths: Vec<String>,
    pub hints: Vec<String>,
}

impl Seen {
    /// Reads `root` as the terminal's setup does (`harness::assessment::assess`), and the
    /// tests and CI the Harness Architect reads too.
    pub fn read(root: &Path) -> (Self, Vec<Kind>, Deliverable) {
        let report = crate::harness::assessment::assess(root);
        let mut kinds = Vec::new();
        let mut deliverable = Deliverable::Experiments;
        let mut hints = Vec::new();
        for suggestion in &report.inferred_modules {
            hints.push(suggestion.reason.to_string());
            match suggestion.module {
                "publication" => {
                    kinds.push(Kind::Science);
                    deliverable = Deliverable::Publication;
                }
                "ui" => kinds.push(Kind::Ui),
                "science" => kinds.push(Kind::Science),
                "engineering" => kinds.push(Kind::Engineering),
                _ => {}
            }
        }
        if kinds.is_empty() {
            kinds.push(Kind::Engineering);
        }
        let mut paths: Vec<String> = report
            .observed_paths
            .iter()
            .map(|p| p.to_string())
            .collect();
        for extra in ["tests", ".github/workflows", ".gitlab-ci.yml", "test"] {
            if root.join(extra).exists() {
                paths.push(extra.to_string());
            }
        }
        (Self { paths, hints }, kinds, deliverable)
    }
}
/// The page.
pub struct Page {
    pub root: PathBuf,
    /// The project's name: its folder's.
    pub name: String,
    pub step: Step,
    /// Answers to the questions.
    pub objective: TextBox,
    pub kinds: Vec<Kind>,
    pub deliverable: Deliverable,
    pub criteria: Vec<String>,
    pub lead: Option<&'static str>,
    /// The workflow picked, or None for the one the kinds call for.
    pub workflow: Option<&'static str>,
    /// What the Review shows and changes.
    pub proposal: Option<Proposal>,
    pub origin: Origin,
    /// An agent's reasons for its choices, as `harness_setup::reason` reads them.
    pub reasons: Option<serde_json::Value>,
    /// The box a criterion is typed into, while it's open.
    pub criterion: Option<TextBox>,
    /// The Review's objective, while it's being edited.
    pub editing: Option<TextBox>,
    pub start_lead: bool,
    /// The control with the keyboard.
    pub focus: Option<Hit>,
    /// Rows of the page scrolled past its top.
    pub top: u16,
    /// What the last thing done came to, and whether it's a problem.
    pub note: Option<(String, bool)>,
    /// Why the workspace's recorded approval can't be used, where it can't: shown above the
    /// note while the page is open, so a refused approval isn't taken for none (#163).
    pub refused: Option<String>,
    /// Whether the refusal is one setting the record aside answers: a record that can't be
    /// matched to its folder (`harness_revisions::unmatched`).
    pub set_aside: bool,
    /// When the foot asked to set the approval aside, by the app's clock: its Set aside is
    /// taken only once it has stood there `DIALOG_ARM`, as other answers that lose something.
    pub asked_at: Option<std::time::Instant>,
    /// How many clicks in a row the press now being used is (1 for a key): the second of a
    /// double click never sets an approval aside, wherever it lands.
    pub clicks: u8,
    /// The Harness Architect's session while it reads, by its serial.
    pub scanning: Option<u64>,
    /// The agent a scan starts: None where neither Claude Code nor Codex is installed.
    pub scanner: Option<&'static str>,
    pub seen: Seen,
    /// What starting the lead came to, once the broker answers.
    pub lead_start: Option<std::sync::mpsc::Receiver<Result<String, LeadIssue>>>,
    /// The roles Team opens once the lead has started, and none if it doesn't: a reviewer
    /// with no lead to give it work sat waiting on nothing (the person, 13 December 2026).
    pub after_lead: Vec<TeamRole>,
    /// What Team's last press came to, under its button, where it was pressed.
    pub team_note: Option<(String, bool)>,
    /// What To assign's last press came to, under its rows, where it was pressed: said at
    /// the page's top, a refusal went unseen and Assign read as doing nothing (the person, 13
    /// December 2026).
    pub work_note: Option<(String, bool)>,
    /// Whether Team's last start of the lead failed, for the state to say so.
    pub lead_failed: bool,
    /// Why it failed, in the person's words, for Now to say beside Retry.
    pub lead_why: Option<LeadIssue>,
    /// Harness settings unfolded: Pause, who leads, the agents it can use, replace or remove.
    pub settings_open: bool,
    /// The lead is started once the move the foot asks about is made: Now's "Start in …
    /// instead".
    pub start_after_move: bool,
    /// The lead told of work given out, and its answer to come.
    pub telling: Option<(String, std::sync::mpsc::Receiver<String>)>,
    /// Manage harness's view of the approved harness.
    pub manage: Option<Manage>,
    /// When Manage harness last read it, to see work the lead pins as it pins it.
    pub manage_read: Option<std::time::Instant>,
    /// The change Manage harness is asking about, and the reason being typed for it.
    pub ask: Option<Ask>,
    pub reason: TextBox,
    /// The roles Team can open, and the agents it offers them, installed, of Claude Code and
    /// Codex.
    pub team: Vec<TeamRole>,
    pub team_agents: Vec<&'static str>,
    /// An approved plan's steps given out to the roles (`app::fan_out`).
    pub plan: Option<PlanShown>,
    /// How the roles work on the work Assign gives out: as subagents or as a team.
    pub give_as: crate::fanout::Mode,
}

impl Page {
    /// A page for `root`, on the questions, or for an existing project on its first screen.
    pub fn new(root: &Path, adopt: bool) -> Self {
        let (seen, kinds, deliverable) = Seen::read(root);
        Self {
            root: root.to_path_buf(),
            name: crate::compass_view::folder_name(root),
            step: if adopt { Step::Choose } else { Step::Outcome },
            objective: TextBox::new(""),
            kinds,
            deliverable,
            criteria: Vec::new(),
            lead: None,
            workflow: None,
            proposal: None,
            origin: Origin::New,
            reasons: None,
            criterion: None,
            editing: None,
            start_lead: true,
            focus: (!adopt).then_some(Hit::Field(Field::Objective)),
            top: 0,
            note: None,
            refused: None,
            set_aside: false,
            asked_at: None,
            clicks: 1,
            scanning: None,
            scanner: None,
            seen,
            lead_start: None,
            after_lead: Vec::new(),
            team_note: None,
            work_note: None,
            telling: None,
            lead_failed: false,
            lead_why: None,
            settings_open: false,
            start_after_move: false,
            manage_read: None,
            manage: None,
            ask: None,
            reason: TextBox::new(""),
            team: Vec::new(),
            team_agents: Vec::new(),
            plan: None,
            give_as: crate::fanout::Mode::default(),
        }
    }

    /// The page on Manage harness, for the approved harness as `manage` reads it.
    pub fn managing(root: &Path, manage: Manage) -> Self {
        let mut page = Self::new(root, false);
        page.step = Step::Manage;
        page.focus = None;
        page.manage = Some(manage);
        page
    }

    /// The page on the Review of `proposal`, which came from `origin`.
    pub fn reviewing(root: &Path, proposal: Proposal, origin: Origin) -> Self {
        let mut page = Self::new(root, false);
        page.answers_from(&proposal);
        page.proposal = Some(proposal);
        page.origin = origin;
        page.step = Step::Review;
        page.focus = None;
        page
    }

    /// Whether the Review only shows: an approved harness changes in Manage harness.
    pub fn read_only(&self) -> bool {
        matches!(self.origin, Origin::Approved)
    }

    /// The kinds of work the answers ask for, as the catalog names them.
    pub fn asked_kinds(&self) -> Vec<&'static str> {
        let mut out: Vec<&'static str> = KINDS
            .iter()
            .filter(|(kind, _, _)| self.kinds.contains(kind))
            .map(|(_, _, id)| *id)
            .collect();
        if self.kinds.contains(&Kind::Science) {
            match self.deliverable {
                Deliverable::Experiments => {}
                Deliverable::Publication => out.push("publication"),
                Deliverable::Production => out.push("production"),
                Deliverable::Both => out.extend(["publication", "production"]),
            }
        }
        out
    }

    /// The answers as a proposal shows them, so the questions open on what the Review had.
    pub fn answers_from(&mut self, proposal: &Proposal) {
        self.objective = TextBox::new(&proposal.contract.objective);
        self.criteria = proposal.contract.acceptance_criteria.clone();
        let kinds = setup::kinds(proposal);
        let has = |id: &str| kinds.iter().any(|k| k == id);
        self.kinds = KINDS
            .iter()
            .filter(|(_, _, id)| has(id))
            .map(|(kind, _, _)| *kind)
            .collect();
        self.deliverable = match (has("publication"), has("production")) {
            (true, true) => Deliverable::Both,
            (true, false) => Deliverable::Publication,
            (false, true) => Deliverable::Production,
            (false, false) => Deliverable::Experiments,
        };
        self.lead = LEADS
            .iter()
            .find(|(id, _)| *id == proposal.strategy.preferred_lead.as_deref())
            .and_then(|(id, _)| *id);
        self.workflow = setup::WORKFLOWS
            .iter()
            .find(|(id, _)| *id == setup::workflow_id(proposal))
            .map(|(id, _)| *id);
    }

    /// The workflow the Team step shows as picked: the person's, or the one the kinds call
    /// for.
    pub fn workflow_shown(&self) -> &'static str {
        self.workflow.unwrap_or_else(|| self.workflow_recommended())
    }

    /// The workflow the kinds of work call for.
    pub fn workflow_recommended(&self) -> &'static str {
        let kinds = self.asked_kinds();
        crate::harness::preview("x", &kinds, &[], None)
            .map(|p| crate::harness::workflow::recommended(&p))
            .unwrap_or("single-lead")
    }

    /// The Review's state, as its tag says it.
    pub fn state(&self) -> &'static str {
        match &self.origin {
            Origin::New => "Draft, not saved",
            // Approved once, by a record that can't be used now (#163).
            Origin::Saved(saved)
                if self.proposal.as_ref() == Some(saved) && self.refused.is_some() =>
            {
                "Approval can't be used"
            }
            Origin::Saved(saved) if self.proposal.as_ref() == Some(saved) => {
                "Draft saved, not approved"
            }
            Origin::Saved(_) => "Changes not saved",
            Origin::Offered { .. } => "Proposed by Harness Architect",
            Origin::Approved => "Approved",
        }
    }

    /// The text box with the keyboard, if one has it.
    pub fn field_mut(&mut self) -> Option<&mut TextBox> {
        match self.focus.as_ref()?.field()? {
            Field::Objective if self.step == Step::Review => self.editing.as_mut(),
            Field::Objective => Some(&mut self.objective),
            Field::Criterion => self.criterion.as_mut(),
            Field::Reason => Some(&mut self.reason),
        }
    }
}

impl Page {
    /// The frame renderer and the state client receive the same description.
    /// No role prompts, raw approval records, launch handles or clocks travel with it.
    pub fn shown(&self) -> wire::Shown {
        let home = crate::settings::home();
        let folder = match home.as_deref().and_then(|h| self.root.strip_prefix(h).ok()) {
            Some(rest) => format!("~/{}", rest.display()),
            None => self.root.display().to_string(),
        };
        let origin = match self.origin {
            Origin::New => wire::Origin::New,
            Origin::Saved(_) => wire::Origin::Saved,
            Origin::Offered { .. } => wire::Origin::Offered,
            Origin::Approved => wire::Origin::Approved,
        };
        let proposal = self.proposal.as_ref().map(|p| {
            let roles = setup::roles(p)
                .into_iter()
                .map(|id| {
                    let agent = if id == "lead" {
                        p.strategy
                            .preferred_lead
                            .clone()
                            .unwrap_or_else(|| "recommended".into())
                    } else {
                        setup::role_agent(p, &id).unwrap_or_default()
                    };
                    wire::ReviewRole {
                        name: setup::role_title(&id),
                        work: setup::role_work(p, &id),
                        agent,
                        id,
                    }
                })
                .collect();
            let reasons = ["objective", "criteria", "kind", "workflow", "lead"]
                .into_iter()
                .filter_map(|k| setup::reason(self.reasons.as_ref(), k).map(|v| (k.to_string(), v)))
                .collect();
            wire::Review {
                objective: p.contract.objective.clone(),
                criteria: p.contract.acceptance_criteria.clone(),
                kinds: setup::kinds(p),
                workflow: setup::workflow_id(p).to_string(),
                workflow_name: setup::workflow_name(p),
                lead: p.strategy.preferred_lead.clone(),
                roles,
                checks: setup::checks(p),
                reasons,
            }
        });
        let (recommended, workflow, stages) = match self.step {
            Step::Team | Step::Review => {
                let recommended = self.workflow_recommended();
                let workflow = self.workflow.unwrap_or(recommended);
                let stages = if self.step == Step::Team {
                    crate::harness::preview("x", &self.asked_kinds(), &[], None)
                        .and_then(|mut p| {
                            crate::harness::workflow::select(&mut p, workflow)
                                .map(|()| setup::stages(&p))
                        })
                        .unwrap_or_default()
                } else {
                    self.proposal
                        .as_ref()
                        .map(setup::stages)
                        .unwrap_or_default()
                };
                (recommended.to_string(), workflow.to_string(), stages)
            }
            _ => Default::default(),
        };
        wire::Shown {
            folder,
            name: self.name.clone(),
            step: self.step,
            origin,
            state: self.state().to_string(),
            objective: self.objective.text().to_string(),
            kinds: self.kinds.clone(),
            deliverable: self.deliverable,
            criteria: self.criteria.clone(),
            lead: self.lead.map(str::to_owned),
            workflow,
            recommended,
            stages,
            proposal,
            criterion: self.criterion.as_ref().map(|t| t.text().to_string()),
            editing: self.editing.as_ref().map(|t| t.text().to_string()),
            start_lead: self.start_lead,
            focus: self.focus.clone(),
            note: self.note.clone(),
            refused: self.refused.clone(),
            set_aside: self.set_aside,
            scanning: self.scanning.is_some(),
            scanner: self.scanner.is_some(),
            seen: wire::Seen {
                docs: self.seen.paths.iter().any(|path| {
                    cellix_review::compass::PLAN_FILES
                        .iter()
                        .chain(["docs", "DECISIONS.md", "PROGRESS.md"].iter())
                        .any(|name| path == name || path.starts_with(&format!("{name}/")))
                }),
                paths: self.seen.paths.clone(),
                hints: self.seen.hints.clone(),
            },
            starting: self.lead_start.is_some(),
            team_note: self.team_note.clone(),
            work_note: self.work_note.clone(),
            lead_failed: self.lead_failed,
            lead_why: self.lead_why.clone(),
            settings_open: self.settings_open,
            manage: self.manage.clone(),
            ask: self.ask.clone(),
            reason: self.reason.text().to_string(),
            team: self
                .team
                .iter()
                .map(|role| wire::Role {
                    stem: role.stem.clone(),
                    name: role.name.clone(),
                    does: role.does.clone(),
                    lead: role.lead,
                    agent: role.agent.map(str::to_owned),
                    ticked: role.ticked,
                    running: role.running,
                    word: role.word.to_string(),
                    open: role.open.clone(),
                    called: role.called.clone(),
                    linkable: role.linkable,
                    harness: role.harness,
                })
                .collect(),
            team_agents: self.team_agents.iter().map(|s| s.to_string()).collect(),
            plan: self.plan.clone(),
            give_as: self.give_as,
        }
    }

    fn display<'a>(&'a self, shown: &'a wire::Shown) -> draw::Page<'a> {
        draw::Page {
            shown,
            objective: &self.objective,
            editing: self.editing.as_ref(),
            criterion: self.criterion.as_ref(),
            reason: &self.reason,
            focus: self.focus.clone(),
            top: self.top,
        }
    }
}

pub fn lay(grid: Option<&mut Grid>, area: Rect, page: &Page, look: &Look) -> Laid {
    draw::lay(grid, area, &page.display(&page.shown()), look)
}

pub fn press_field(page: &Page, field: Field, rect: Rect, x: f32, look: &Look) -> Option<usize> {
    draw::press_field(&page.display(&page.shown()), field, rect, x, look)
}
