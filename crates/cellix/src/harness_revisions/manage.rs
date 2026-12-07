//! Manage harness on the Project setup page: the approved harness as it runs, read from its
//! history, and each change it makes, recorded through the same pause, resume and
//! coordination records `cellix harness manage` uses, against the approved revision and the
//! coordination sequence it read. A press on the page's button, after the reason, is the
//! person's confirmation, as typing `confirm` is in the terminal.
use super::leadership::{self, Action, Availability, Request};
use super::{History, evaluation, run_control};
use crate::setup_page::{AgentState, Ask, Manage};
use std::path::Path;

/// The agents a harness is offered: Claude Code and Codex, as setup offers them as leads.
const OFFERED: [&str; 2] = ["claude", "codex"];

/// Reads the workspace's approved harness for Manage harness. Says why where there's none.
pub fn read(root: &Path) -> Result<Manage, String> {
    let history = History::read(root).map_err(|e| e.to_string())?;
    let id = history
        .head()
        .ok_or("This workspace has no approved harness yet. Set one up first.")?
        .to_string();
    let revision = history.revision(&id).map_err(|e| e.to_string())?;
    let status = leadership::status(&history.coordination);
    let strategy = &revision.proposal.strategy;
    let lead = status
        .lead
        .map(str::to_owned)
        .or_else(|| strategy.preferred_lead.clone());
    let fallback = strategy
        .fallback_leads
        .iter()
        .find(|f| Some(*f) != lead.as_ref())
        .cloned();
    // Every agent the harness names or anyone reported on, the offered ones first.
    let mut ids: Vec<String> = OFFERED.iter().map(|s| s.to_string()).collect();
    let named = lead
        .iter()
        .chain(&strategy.fallback_leads)
        .cloned()
        .chain(status.availability.keys().map(|k| k.to_string()));
    for id in named {
        if !ids.contains(&id) {
            ids.push(id);
        }
    }
    let agents = ids
        .into_iter()
        .map(|id| {
            let available = match status.availability.get(id.as_str()) {
                Some(Availability::Available) => Some(true),
                Some(Availability::Unavailable) => Some(false),
                _ => None,
            };
            let said = history.coordination.iter().rev().find_map(|receipt| {
                let (request, at) = receipt.recorded_request();
                match &request.action {
                    Action::Availability { provider, .. } | Action::Incident { provider, .. }
                        if *provider == id =>
                    {
                        Some((request.reason.clone(), at))
                    }
                    _ => None,
                }
            });
            AgentState {
                id,
                available,
                said,
            }
        })
        .collect();
    let paused = history
        .pause_record()
        .map(|p| (p.id.clone(), p.reason.clone(), p.recorded_at_unix_s));
    let last_change = history
        .run_control
        .last()
        .map(|c| (c.resumes.is_none(), c.reason.clone(), c.recorded_at_unix_s));
    let evaluation = evaluation::evaluate(&history, &id).map_err(|e| e.to_string())?;
    let r = &evaluation.reviews;
    let suggestions = evaluation
        .recommendations
        .iter()
        .map(|rec| rec.rationale.clone())
        .collect();
    let sequence = leadership::inspect(root, None)
        .ok()
        .and_then(|v| v["coordination"]["sequence"].as_u64())
        .unwrap_or_default();
    Ok(Manage {
        workflow: crate::harness_setup::workflow_name(&revision.proposal),
        revision: id.clone(),
        paused,
        last_change,
        lead,
        fallback,
        sequence,
        agents,
        reviews: [r.assigned, r.reviewed, r.changes_requested, r.outstanding],
        pinned: evaluation.pinned_tasks,
        accepted: evaluation.workloads_with_recorded_acceptance,
        cost: evaluation.paid_cost_per_accepted_outcome,
        suggestions,
    })
}

/// Records `ask` with `reason`, against what `manage` read. Says what was done.
pub fn record(root: &Path, manage: &Manage, ask: &Ask, reason: &str) -> Result<String, String> {
    let reason = reason.trim();
    if reason.is_empty() {
        return Err("Say why first: it's kept with the change.".into());
    }
    let id = format!(
        "manage-{}-{}",
        std::process::id(),
        cellix_review::todos::now()
    );
    let coordination = |action: Action| {
        leadership::record(
            root,
            Request {
                expected_sequence: manage.sequence,
                approved_revision: manage.revision.clone(),
                request_id: id.clone(),
                action,
                reason: reason.to_owned(),
            },
        )
        .map(|_| ())
        .map_err(|e| e.to_string())
    };
    let name = crate::harness_setup::agent_name;
    match ask {
        Ask::Pause => run_control::record(root, &id, reason, None)
            .map(|_| "Paused. No new work goes out until it's resumed.".to_string())
            .map_err(|e| e.to_string()),
        Ask::Resume => {
            let (pause, _, _) = manage.paused.as_ref().ok_or("It isn't paused.")?;
            run_control::record(root, &id, reason, Some(pause))
                .map(|_| "Resumed. New work goes out again.".to_string())
                .map_err(|e| e.to_string())
        }
        Ask::Lead(provider) => coordination(Action::Transfer {
            provider: provider.clone(),
        })
        .map(|_| format!("{} leads now.", name(provider))),
        Ask::Available(provider, available) => coordination(Action::Availability {
            provider: provider.clone(),
            status: if *available {
                Availability::Available
            } else {
                Availability::Unavailable
            },
        })
        .map(|_| {
            let state = if *available {
                "available"
            } else {
                "unavailable"
            };
            format!("{} is marked {state}.", name(provider))
        }),
    }
}
