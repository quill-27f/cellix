//! Setup's review of a proposal before it's saved, shared by the terminal's `harness setup`
//! and the Project setup page: the harness in plain words, not its JSON,
//! and numbered changes to any part of it. Shared by a new project's answers, a draft saved
//! earlier and a proposal an agent wrote (`setup --from`).

use crate::harness::Proposal;
use crate::harness::workflow::{Execution, StageOutcome};

/// Where the person can resolve a blocked start on this machine.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LeadHelp {
    Terminal,
    Agents,
    Settings,
}

impl LeadHelp {
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Terminal => "Open terminal",
            Self::Agents => "Open Agents",
            Self::Settings => "Open Settings",
        }
    }
}

pub struct LeadIssue {
    pub why: String,
    pub help: Option<LeadHelp>,
    /// It can't be told whether a lead runs: it's not said to have failed.
    pub unsure: bool,
}

/// What a person picks among, in the order shown.
pub const WORKFLOWS: [(&str, &str); 3] = [
    ("single-lead", "Single lead"),
    ("independent-review", "Lead + reviewer"),
    ("native-design", "Lead + designer"),
];

/// The workflow's name as a person reads it.
pub fn workflow_name(proposal: &Proposal) -> String {
    let id = proposal
        .strategy
        .workflow
        .as_ref()
        .map_or("single-lead", |w| w.id.as_str());
    WORKFLOWS
        .iter()
        .find(|(known, _)| *known == id)
        .map_or_else(|| id.to_string(), |(_, name)| (*name).to_string())
}

/// A role's id as a title: `reviewer` is "Reviewer", `lead` the "Project lead".
pub fn role_title(id: &str) -> String {
    if id == "lead" {
        return "Project lead".into();
    }
    let mut chars = id.chars();
    chars.next().map_or_else(String::new, |first| {
        first
            .to_uppercase()
            .chain(chars)
            .collect::<String>()
            .replace('-', " ")
    })
}

/// The provider a role runs on, as the proposal says: the lead's own preference, a role's
/// first preferred provider, or the lead's when it names none.
pub fn role_provider(proposal: &Proposal, id: &str) -> String {
    let lead = proposal
        .strategy
        .preferred_lead
        .clone()
        .unwrap_or_else(|| "recommended".into());
    if id == "lead" {
        return lead;
    }
    proposal
        .strategy
        .workflow
        .as_ref()
        .and_then(|w| w.roles.iter().find(|r| r.id == id))
        .and_then(|r| r.preferred_providers.first().cloned())
        .unwrap_or_else(|| format!("same as the lead ({lead})"))
}

/// The roles a proposal works with: the lead, then each other role of its workflow.
pub fn roles(proposal: &Proposal) -> Vec<String> {
    let mut ids = vec!["lead".to_string()];
    if let Some(flow) = &proposal.strategy.workflow {
        ids.extend(
            flow.roles
                .iter()
                .filter(|r| r.execution != Execution::Lead)
                .map(|r| r.id.clone()),
        );
    }
    ids
}

/// The proposal in plain words, in short lines a narrow side pane shows whole.
/// `reasons` are an agent's, one sentence a choice (`objective`, `criteria`, `kind`,
/// `workflow`, `lead`), shown under what they're for: a proposal from the Harness Architect
/// says why it chose each thing, and what it guessed.
pub fn summary(
    name: &str,
    proposal: &Proposal,
    state: &str,
    reasons: Option<&serde_json::Value>,
) -> String {
    let contract = &proposal.contract;
    let why = |out: &mut Vec<String>, key: &str| {
        if let Some(reason) = reasons.and_then(|r| r[key].as_str())
            && !reason.trim().is_empty()
        {
            let reason: String = reason
                .chars()
                .filter(|c| !c.is_control())
                .take(240)
                .collect();
            out.push(format!("             why: {}", reason.trim()));
        }
    };
    let mut out = vec![
        format!("The harness for {name}"),
        state.to_string(),
        String::new(),
    ];
    out.push("What counts as done".into());
    out.push(format!("  Objective  {}", contract.objective));
    why(&mut out, "objective");
    if contract.acceptance_criteria.is_empty() {
        out.push("  Criteria   none of your own yet".into());
    }
    for (index, criterion) in contract.acceptance_criteria.iter().enumerate() {
        let label = if index == 0 { "Criteria" } else { "" };
        out.push(format!("  {label:<9}  {}. {criterion}", index + 1));
    }
    why(&mut out, "criteria");
    let kinds: Vec<&str> = contract.modules.iter().map(|m| m.id.as_str()).collect();
    out.push(format!("  Kind       {}", kinds.join(", ")));
    why(&mut out, "kind");
    out.push(format!(
        "  Checks     {} from the kinds of work",
        contract.required_gates.len()
    ));
    out.push(String::new());
    out.push("How the agents work".into());
    out.push(format!("  Workflow   {}", workflow_name(proposal)));
    if let Some(flow) = &proposal.strategy.workflow {
        for stage in &flow.stages {
            let again = if stage.max_attempts > 1 {
                format!(", {} times at most", stage.max_attempts)
            } else {
                String::new()
            };
            out.push(format!(
                "             {} · {}{again}",
                role_title(&stage.role),
                stage.id.replace('-', " ")
            ));
        }
        // Said in words, as the review stage is what this workflow adds.
        if let Some(stage) = flow.stages.iter().find(|stage| {
            stage
                .when
                .as_ref()
                .is_some_and(|c| c.outcome == StageOutcome::Reported)
                && flow
                    .roles
                    .iter()
                    .any(|r| r.id == stage.role && r.execution == Execution::SeparateSession)
        }) {
            out.push(format!(
                "             A separate {} can inspect reported work.",
                stage.role
            ));
        }
    }
    why(&mut out, "workflow");
    out.push(String::new());
    out.push("Roles it adds to this project".into());
    for id in roles(proposal) {
        out.push(format!(
            "  {:<13}{}",
            role_title(&id),
            role_provider(proposal, &id)
        ));
        if id == "lead" {
            why(&mut out, "lead");
        }
    }
    out.join("\n")
}

/// The numbered changes, on lines of their own.
pub const CHANGES: &str = "To change something, type its number:
  1 objective   2 criteria   3 kind of work
  4 lead        5 workflow   6 a role's agent";

/// Whether a proposal carries imported modules, which a change of kind would drop.
fn has_extensions(proposal: &Proposal) -> bool {
    serde_json::to_value(&proposal.contract)
        .ok()
        .is_some_and(|c| c.get("extensions").is_some())
}

/// The proposal must still be one Cellix accepts after a change.
fn checked(proposal: &Proposal) -> Result<(), String> {
    let bytes = serde_json::to_vec(proposal).map_err(|e| e.to_string())?;
    crate::harness::parse(&bytes).map(|_| ())
}

/// A copy of a proposal, which keeps no `Clone` of its own: what it is as JSON, read back.
pub fn copy(proposal: &Proposal) -> Proposal {
    let bytes = serde_json::to_vec(proposal).expect("a proposal is JSON");
    serde_json::from_slice(&bytes).expect("a proposal reads back")
}

/// A role's agent when it names none of its own: the lead's.
pub const AS_LEAD: &str = "lead";

/// What a person does about an approval record that can't be matched to its folder. Here, not
/// in `harness_revisions`, which is built only on unix: the harness page says it on every system,
/// and Windows didn't compile with it there.
pub(crate) const SET_ASIDE: &str = "`cellix harness set-aside` keeps the old record aside, then approve the \
                         harness again";

/// The kinds of work a person picks among, as the catalog names them.
pub const KINDS: [&str; 5] = ["engineering", "ui", "science", "publication", "production"];

/// One change to a proposal, as the terminal's numbered changes and the Project setup page
/// both make them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Change {
    Objective(String),
    AddCriterion(String),
    /// The criterion at this place, from 0.
    RemoveCriterion(usize),
    /// The kinds of work asked for; what they need comes with them.
    Kinds(Vec<String>),
    /// `claude` or `codex`, or None for Cellix to recommend one.
    Lead(Option<String>),
    /// One of `WORKFLOWS`' ids.
    Workflow(String),
    /// A role other than the lead, and its agent: `claude` or `codex`, or `AS_LEAD` for the
    /// lead's own, which is what a role that names none runs on.
    RoleAgent {
        role: String,
        agent: String,
    },
}

/// Makes `change`, and keeps the proposal one Cellix accepts: a change that would leave it
/// invalid is undone. Ok says what changed; Err says why nothing did.
pub fn apply(proposal: &mut Proposal, change: Change) -> Result<String, String> {
    let before = copy(proposal);
    let said = match change {
        Change::Objective(objective) => {
            let objective = objective.trim().to_string();
            if objective.is_empty() {
                return Err("An objective needs words.".into());
            }
            proposal.contract.objective = objective;
            "Objective changed.".to_string()
        }
        Change::AddCriterion(criterion) => {
            let criterion = criterion.trim().to_string();
            if criterion.is_empty() {
                return Err("A criterion needs words.".into());
            }
            proposal.contract.acceptance_criteria.push(criterion);
            "Criterion added.".to_string()
        }
        Change::RemoveCriterion(at) => {
            let criteria = &mut proposal.contract.acceptance_criteria;
            if at >= criteria.len() {
                return Err(format!("There's no criterion {}.", at + 1));
            }
            criteria.remove(at);
            format!("Criterion {} removed.", at + 1)
        }
        Change::Kinds(kinds) => {
            if has_extensions(proposal) {
                return Err("This proposal carries imported modules. Change its kinds with cellix harness preview --catalog.".into());
            }
            if kinds.is_empty() {
                return Err("Pick at least one kind of work.".into());
            }
            if let Some(unknown) = kinds.iter().find(|k| !KINDS.contains(&k.as_str())) {
                return Err(format!("{unknown:?} isn't a kind of work."));
            }
            let kinds: Vec<&str> = kinds.iter().map(String::as_str).collect();
            let criteria: Vec<&str> = proposal
                .contract
                .acceptance_criteria
                .iter()
                .map(String::as_str)
                .collect();
            let mut rebuilt = crate::harness::preview(
                &proposal.contract.objective,
                &kinds,
                &criteria,
                proposal.strategy.preferred_lead.as_deref(),
            )?;
            rebuilt.strategy.fallback_leads = proposal.strategy.fallback_leads.clone();
            rebuilt.strategy.workflow = proposal.strategy.workflow.take();
            if let Some(flow) = rebuilt.strategy.workflow.clone() {
                crate::harness::workflow::select(&mut rebuilt, &flow.id)?;
                rebuilt.strategy.workflow = Some(flow);
            }
            *proposal = rebuilt;
            "Kinds of work changed.".to_string()
        }
        Change::Lead(lead) => {
            match lead.as_deref() {
                None => proposal.strategy.preferred_lead = None,
                Some("claude" | "codex") => proposal.strategy.preferred_lead = lead,
                Some(other) => return Err(format!("{other:?} isn't a lead Cellix can start.")),
            }
            "Lead changed.".to_string()
        }
        Change::Workflow(id) => {
            crate::harness::workflow::select(proposal, &id)?;
            "Workflow changed.".to_string()
        }
        Change::RoleAgent { role, agent } => {
            if !matches!(agent.as_str(), "claude" | "codex" | AS_LEAD) {
                return Err(format!("{agent:?} isn't an agent a role can run on."));
            }
            let Some(found) = proposal
                .strategy
                .workflow
                .as_mut()
                .and_then(|w| w.roles.iter_mut().find(|r| r.id == role))
                .filter(|r| r.execution != Execution::Lead)
            else {
                return Err(format!("This harness has no {} role.", role_title(&role)));
            };
            found.preferred_providers = if agent == AS_LEAD {
                Vec::new()
            } else {
                vec![agent]
            };
            format!("{} changed.", role_title(&role))
        }
    };
    if let Err(why) = checked(proposal) {
        *proposal = before;
        return Err(format!("That change wasn't kept: {why}"));
    }
    Ok(said)
}

/// One numbered change, asking what it needs with `ask`. A change that leaves the proposal
/// invalid is undone and says why. Returns what to say after it.
pub fn change(
    proposal: &mut Proposal,
    choice: &str,
    ask: &mut dyn FnMut(&str) -> Result<String, String>,
) -> Result<String, String> {
    let made = match choice {
        "1" => {
            let objective = ask("New objective, in one sentence:")?;
            if objective.is_empty() {
                return Ok("Objective kept.".into());
            }
            Change::Objective(objective)
        }
        "2" => {
            let answer = ask(
                "Type a criterion to add it, or the number of one to remove it.\nPress Enter to keep them.",
            )?;
            if answer.is_empty() {
                return Ok("Criteria kept.".into());
            }
            match answer.parse::<usize>() {
                Ok(n) if n >= 1 => Change::RemoveCriterion(n - 1),
                Ok(n) => return Ok(format!("There's no criterion {n}.")),
                Err(_) => Change::AddCriterion(answer),
            }
        }
        "3" => {
            if has_extensions(proposal) {
                return Ok("This proposal carries imported modules. Change its kinds with cellix harness preview --catalog.".into());
            }
            let answer = ask(
                "Kinds of work: engineering, ui, science, and for science publication or production.\nSeparate them with spaces.",
            )?;
            let kinds: Vec<String> = answer
                .split(|c: char| c == ',' || c.is_whitespace())
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .collect();
            if kinds.is_empty() {
                return Ok("Kinds kept.".into());
            }
            Change::Kinds(kinds)
        }
        "4" => {
            let answer = ask("Lead: claude, codex, or recommended.")?;
            match answer.as_str() {
                "" => return Ok("Lead kept.".into()),
                "recommended" => Change::Lead(None),
                other => Change::Lead(Some(other.to_string())),
            }
        }
        "5" => {
            let names: Vec<String> = WORKFLOWS
                .iter()
                .enumerate()
                .map(|(i, (_, name))| format!("  {} {name}", i + 1))
                .collect();
            let answer = ask(&format!("Workflow:\n{}", names.join("\n")))?;
            let Some((id, _)) = answer
                .parse::<usize>()
                .ok()
                .and_then(|n| n.checked_sub(1))
                .and_then(|n| WORKFLOWS.get(n))
            else {
                return Ok("Workflow kept.".into());
            };
            Change::Workflow((*id).to_string())
        }
        "6" => {
            let ids: Vec<String> = roles(proposal).into_iter().skip(1).collect();
            if ids.is_empty() {
                return Ok(
                    "A single lead has no other roles. Its agent is the lead: change it with 4."
                        .into(),
                );
            }
            let list: Vec<String> = ids
                .iter()
                .enumerate()
                .map(|(i, id)| format!("  {} {}", i + 1, role_title(id)))
                .collect();
            let pick = ask(&format!("Which role?\n{}", list.join("\n")))?;
            let Some(id) = pick
                .parse::<usize>()
                .ok()
                .and_then(|n| n.checked_sub(1))
                .and_then(|n| ids.get(n))
            else {
                return Ok("Roles kept.".into());
            };
            let agent = ask("Its agent: claude or codex.")?;
            if !matches!(agent.as_str(), "claude" | "codex") {
                return Ok("Roles kept.".into());
            }
            Change::RoleAgent {
                role: id.clone(),
                agent,
            }
        }
        other => return Ok(format!("{other:?} isn't one of the changes.")),
    };
    Ok(apply(proposal, made).unwrap_or_else(|why| why))
}

/// A new proposal from setup's answers: the objective, the kinds of work, the person's own
/// criteria, the lead (None to recommend one) and the workflow (None for the one the kinds
/// call for).
pub fn build(
    objective: &str,
    kinds: &[&str],
    criteria: &[&str],
    lead: Option<&str>,
    workflow: Option<&str>,
) -> Result<Proposal, String> {
    let mut proposal = crate::harness::preview(objective, kinds, criteria, lead)?;
    let id = workflow.unwrap_or_else(|| crate::harness::workflow::recommended(&proposal));
    crate::harness::workflow::select(&mut proposal, id)?;
    Ok(proposal)
}

/// The kinds of work a proposal has, as the catalog names them, prerequisites included.
pub fn kinds(proposal: &Proposal) -> Vec<String> {
    proposal
        .contract
        .modules
        .iter()
        .map(|m| m.id.clone())
        .collect()
}

/// The workflow's id: `single-lead` where the proposal has none.
pub fn workflow_id(proposal: &Proposal) -> &str {
    proposal
        .strategy
        .workflow
        .as_ref()
        .map_or("single-lead", |w| w.id.as_str())
}

/// A kind of work as a person reads it.
pub fn kind_name(id: &str) -> &str {
    match id {
        "engineering" => "Engineering",
        "ui" => "UI",
        "science" => "Science",
        "publication" => "Publication",
        "production" => "Production",
        other => other,
    }
}

/// The built-in checks, each in a few words, with the kind of work it comes from. A check a
/// catalog of the project's own adds is its own words, under no kind.
const CHECKS: [(&str, &str, &str); 10] = [
    (
        "Exercise the changed behavior against its acceptance criteria and retain the validation results.",
        "The change checked against the criteria",
        "engineering",
    ),
    (
        "Run the application and capture the affected user journey at each required layout.",
        "Each journey rendered and looked at",
        "ui",
    ),
    (
        "Record keyboard interaction and accessibility check results.",
        "Keyboard and accessibility checked",
        "ui",
    ),
    (
        "Record the hypothesis, baseline and evaluation protocol before inspecting final test results.",
        "Hypothesis and baseline set before the results",
        "science",
    ),
    (
        "Link the executed experiment and its data, configuration, results and limitations.",
        "Each experiment linked with its data",
        "science",
    ),
    (
        "Record independent scientific and reproducibility findings.",
        "Results checked independently",
        "science",
    ),
    (
        "Link manuscript claims to verified citations, derivations or executed experiments.",
        "Every claim backed by a source or a run",
        "publication",
    ),
    (
        "Record an independent review of the manuscript and its limitations.",
        "The paper reviewed independently",
        "publication",
    ),
    (
        "Measure quality, latency, throughput, memory and cost at the agreed target scale.",
        "Quality, speed and cost measured at scale",
        "production",
    ),
    (
        "Validate integration, monitoring, rollout and rollback against the operational requirements.",
        "Rollout, monitoring and rollback checked",
        "production",
    ),
];

/// The checks before acceptance, in a few words each, with what adds them: a kind of work, or
/// the workflow, whose reviewer is a check of its own.
pub fn checks(proposal: &Proposal) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = proposal
        .contract
        .required_gates
        .iter()
        .map(
            |gate| match CHECKS.iter().find(|(full, _, _)| full == gate) {
                Some((_, short, kind)) => (short.to_string(), kind_name(kind).to_string()),
                None => (gate.clone(), String::new()),
            },
        )
        .collect();
    if workflow_id(proposal) == "independent-review" {
        out.push((
            "A reviewer who didn't write it agrees".into(),
            "Workflow".into(),
        ));
    }
    out
}

/// What a stage has its role do, in a word or two: "implements", "checks".
fn stage_words(id: &str) -> String {
    match id {
        "implement" => "implements".into(),
        "review" => "checks".into(),
        "remediate" => "fixes".into(),
        "scope" => "scopes".into(),
        "prototype" => "prototypes".into(),
        "prepare-checks" => "prepares checks".into(),
        "validate-journey" => "tries the journey".into(),
        other => other.replace('-', " "),
    }
}

/// How many times at most, in words.
fn times(n: u8) -> String {
    match n {
        2 => "twice at most".into(),
        n => format!("{n} times at most"),
    }
}

/// The workflow's stages in order, each as its role and what it does there: what the Review
/// draws as tags and arrows. A single lead does the work and checks it itself.
pub fn stages(proposal: &Proposal) -> Vec<(String, String)> {
    let Some(flow) = &proposal.strategy.workflow else {
        return vec![("Lead".into(), "does the work and checks it".into())];
    };
    flow.stages
        .iter()
        .map(|stage| {
            let role = if stage.role == "lead" {
                "Lead".to_string()
            } else {
                role_title(&stage.role)
            };
            let mut words = stage_words(&stage.id);
            if stage.max_attempts > 1 {
                words = format!("{words}, {}", times(stage.max_attempts));
            }
            (role, words)
        })
        .collect()
}

/// What a role does, in a few words: the lead "plans, implements, fixes"; a reviewer "checks
/// reported work".
pub fn role_work(proposal: &Proposal, id: &str) -> String {
    let Some(flow) = &proposal.strategy.workflow else {
        return "plans, does and checks the work".into();
    };
    let mut words: Vec<String> = Vec::new();
    for stage in flow.stages.iter().filter(|s| s.role == id) {
        let said = match stage.id.as_str() {
            "review" => "checks reported work".to_string(),
            other => stage_words(other),
        };
        if !words.contains(&said) {
            words.push(said);
        }
    }
    if id == "lead" && !words.iter().any(|w| w == "scopes") {
        words.insert(0, "plans".into());
    }
    words.join(", ")
}

/// An agent's program as a person reads it.
pub fn agent_name(program: &str) -> &str {
    match program {
        "claude" => "Claude Code",
        "codex" => "Codex",
        "recommended" => "Recommended",
        other => other,
    }
}

/// The agent a role other than the lead runs on, when the proposal names one.
pub fn role_agent(proposal: &Proposal, id: &str) -> Option<String> {
    proposal
        .strategy
        .workflow
        .as_ref()
        .and_then(|w| w.roles.iter().find(|r| r.id == id))
        .and_then(|r| r.preferred_providers.first().cloned())
}

/// A proposer's reasons, kept beside its proposal as `<name>.reasons.json`, when it left
/// any: a JSON object of a short sentence for each choice.
pub fn reasons_beside(file: &std::path::Path) -> Option<serde_json::Value> {
    let stem = file.file_stem()?.to_string_lossy().into_owned();
    let bytes = std::fs::read(file.with_file_name(format!("{stem}.reasons.json"))).ok()?;
    if bytes.len() > 16 * 1024 {
        return None;
    }
    serde_json::from_slice::<serde_json::Value>(&bytes)
        .ok()
        .filter(serde_json::Value::is_object)
}

/// A reason as it's shown: one line of plain words, cut at 240 letters. None for none.
pub fn reason(reasons: Option<&serde_json::Value>, key: &str) -> Option<String> {
    let reason = reasons?.get(key)?.as_str()?;
    let reason: String = reason
        .chars()
        .filter(|c| !c.is_control())
        .take(240)
        .collect();
    let reason = reason.trim().to_string();
    (!reason.is_empty()).then_some(reason)
}

/// Whether a reason is a guess the proposer marked as one.
pub fn is_guess(reason: &str) -> bool {
    reason
        .get(..8)
        .is_some_and(|start| start.eq_ignore_ascii_case("a guess:"))
}

/// Tracks the saved harness in Compass, a research project as research. `reviewed`, when
/// given, is what the person saw, which the saved file must still be.
pub fn track_saved(root: &std::path::Path, reviewed: Option<&Proposal>) -> Result<(), String> {
    let proposal = crate::harness::read_file(&crate::harness::path(root))
        .map_err(|e| format!("could not read saved proposal: {e}"))?;
    if reviewed.is_some_and(|seen| seen != &proposal) {
        return Err("the saved proposal changed during setup; reopen it before tracking".into());
    }
    let scientific = proposal.contract.modules.iter().any(|m| m.id == "science");
    crate::compass::track_harness(root, scientific).map_err(|e| e.to_string())
}

/// Approves the saved harness, as setup's `activate` and `cellix harness approve` do: tracked
/// in Compass first, as tracking can finish on its own and an approval repeated is safe, then
/// recorded as a revision. Gives the revision.
#[cfg(unix)]
pub fn activate(
    root: &std::path::Path,
    history: &crate::harness_revisions::History,
    proposal: Proposal,
) -> Result<String, String> {
    track_saved(root, Some(&proposal))?;
    crate::harness_revisions::approve(root, history, proposal).map_err(|e| e.to_string())
}

/// The revision a workspace approved, when the saved proposal is exactly it.
#[cfg(unix)]
pub fn approved_as_saved(root: &std::path::Path, current: &Proposal) -> Option<String> {
    let history = crate::harness_revisions::History::read(root).ok()?;
    let id = history.head()?;
    let revision = history.revision(id).ok()?;
    (revision.proposal == *current).then(|| id.to_string())
}
