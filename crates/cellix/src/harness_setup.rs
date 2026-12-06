//! Setup's review of a proposal before it's saved, shared by the terminal's `harness setup`
//! and the Project setup page: the harness in plain words, not its JSON,
//! and numbered changes to any part of it. Shared by a new project's answers, a draft saved
//! earlier and a proposal an agent wrote (`setup --from`).

use crate::harness::Proposal;
use crate::harness::workflow::{Execution, StageOutcome};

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

/// One numbered change, asking what it needs with `ask`. A change that leaves the proposal
/// invalid is undone and says why. Returns what to say after it.
pub fn change(
    proposal: &mut Proposal,
    choice: &str,
    ask: &mut dyn FnMut(&str) -> Result<String, String>,
) -> Result<String, String> {
    let before = serde_json::to_vec(proposal).map_err(|e| e.to_string())?;
    let said = match choice {
        "1" => {
            let objective = ask("New objective, in one sentence:")?;
            if objective.is_empty() {
                return Ok("Objective kept.".into());
            }
            proposal.contract.objective = objective;
            "Objective changed.".to_string()
        }
        "2" => {
            let answer = ask(
                "Type a criterion to add it, or the number of one to remove it.\nPress Enter to keep them.",
            )?;
            if answer.is_empty() {
                return Ok("Criteria kept.".into());
            }
            let criteria = &mut proposal.contract.acceptance_criteria;
            match answer.parse::<usize>() {
                Ok(n) if (1..=criteria.len()).contains(&n) => {
                    criteria.remove(n - 1);
                    format!("Criterion {n} removed.")
                }
                Ok(n) => return Ok(format!("There's no criterion {n}.")),
                Err(_) => {
                    criteria.push(answer);
                    "Criterion added.".to_string()
                }
            }
        }
        "3" => {
            if has_extensions(proposal) {
                return Ok("This proposal carries imported modules. Change its kinds with cellix harness preview --catalog.".into());
            }
            let answer = ask(
                "Kinds of work: engineering, ui, science, and for science publication or production.\nSeparate them with spaces.",
            )?;
            let kinds: Vec<&str> = answer
                .split(|c: char| c == ',' || c.is_whitespace())
                .filter(|s| !s.is_empty())
                .collect();
            if kinds.is_empty() {
                return Ok("Kinds kept.".into());
            }
            if let Some(unknown) = kinds.iter().find(|k| {
                !matches!(
                    **k,
                    "engineering" | "ui" | "science" | "publication" | "production"
                )
            }) {
                return Ok(format!("{unknown:?} isn't a kind of work."));
            }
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
        "4" => {
            let answer = ask("Lead: claude, codex, or recommended.")?;
            match answer.as_str() {
                "" => return Ok("Lead kept.".into()),
                "recommended" => proposal.strategy.preferred_lead = None,
                "claude" | "codex" => proposal.strategy.preferred_lead = Some(answer.clone()),
                other => return Ok(format!("{other:?} isn't a lead Cellix can start.")),
            }
            "Lead changed.".to_string()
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
            crate::harness::workflow::select(proposal, id)?;
            "Workflow changed.".to_string()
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
            if let Some(role) = proposal
                .strategy
                .workflow
                .as_mut()
                .and_then(|w| w.roles.iter_mut().find(|r| &r.id == id))
            {
                role.preferred_providers = vec![agent];
            }
            format!("{} changed.", role_title(id))
        }
        other => return Ok(format!("{other:?} isn't one of the changes.")),
    };
    if let Err(why) = checked(proposal) {
        *proposal = serde_json::from_slice(&before).map_err(|e| e.to_string())?;
        return Ok(format!("That change wasn't kept: {why}"));
    }
    Ok(said)
}
