//! Read through the workspace-bound approval store. Compass never writes a receipt.
use cellix_review::compass::HarnessReport;
#[cfg(unix)]
use cellix_review::compass::runtime::*;
use cellix_review::harness::Proposal;
use std::{io, path::Path, time::SystemTime};

pub(super) fn stamp(root: &Path) -> Option<(SystemTime, u64)> {
    #[cfg(unix)]
    {
        crate::harness_revisions::stamp(root)
    }
    #[cfg(not(unix))]
    {
        let _ = root;
        None
    }
}

#[cfg(not(unix))]
pub(super) fn read(_: &Path, _: &io::Result<Proposal>) -> Option<HarnessReport> {
    None
}

#[cfg(unix)]
pub(super) fn read(root: &Path, draft: &io::Result<Proposal>) -> Option<HarnessReport> {
    use crate::harness_revisions::reviews::Verdict;
    use crate::harness_revisions::{
        History,
        leadership::{Action, Availability},
    };
    use sha2::{Digest, Sha256};

    let history = match History::read(root) {
        Ok(history) => history,
        Err(_) => return Some(HarnessReport::ApprovalUnavailable),
    };
    let approved = history.revisions.last()?;
    let draft = match draft {
        Ok(proposal) if proposal == &approved.proposal => Draft::Matches,
        Ok(_) => Draft::Changed,
        Err(e) if e.kind() == io::ErrorKind::NotFound => Draft::Missing,
        Err(_) => Draft::Unreadable,
    };
    let receipts = history.coordination();
    let state = crate::harness_revisions::leadership::status(receipts);
    let status_name = |status| match status {
        Availability::Available => "available",
        Availability::Unavailable => "unavailable",
        Availability::Unknown => "unknown",
    };
    let availability = state
        .availability
        .iter()
        .map(|(provider, status)| ((*provider).to_owned(), status_name(*status).to_owned()))
        .collect();
    const RECENT: usize = 8;
    let mut events = Vec::new();
    for receipt in &receipts[receipts.len().saturating_sub(RECENT)..] {
        let (request, at) = receipt.recorded_request();
        let change = match &request.action {
            Action::Incident { provider, failure } => {
                use crate::harness_revisions::leadership::Incident;
                let failure = match failure {
                    Incident::SubscriptionExhausted => "subscription_exhausted",
                    Incident::ProviderOutage => "provider_outage",
                    Incident::AuthenticationFailure => "authentication_failure",
                    Incident::RateLimit => "rate_limit",
                    Incident::ModelLimit => "model_limit",
                    Incident::AgentCrash => "agent_crash",
                    Incident::NetworkFailure => "network_failure",
                    Incident::UnknownExecution => "unknown_execution",
                };
                CoordinationChange::Incident {
                    provider: provider.clone(),
                    failure: failure.to_owned(),
                    automatic_successor: receipt.automatic_successor().map(str::to_owned),
                }
            }
            Action::Transfer { provider } => CoordinationChange::Transfer {
                provider: provider.clone(),
            },
            Action::Availability { provider, status } => CoordinationChange::Availability {
                provider: provider.clone(),
                status: status_name(*status).to_owned(),
            },
        };
        events.push(Coordination {
            sequence: request.expected_sequence + 1,
            request: request.request_id.clone(),
            revision: request.approved_revision.clone(),
            recorded_at: at.saturating_mul(1000),
            change,
            reason: request.reason.clone(),
        });
    }
    let mut decisions: Vec<_> = history
        .outcomes
        .iter()
        .flat_map(|(id, records)| records.iter().map(move |record| (id, record)))
        .collect();
    let count = decisions.len();
    decisions.sort_by_key(|(id, record)| (record.accepted_at, *id));
    let recent_outcomes = decisions
        .into_iter()
        .rev()
        .take(RECENT)
        .map(|(id, receipt)| {
            let evidence = &receipt.evidence;
            let reviews = evidence
                .findings
                .iter()
                .map(|(key, review)| {
                    let verdict = match review.verdict {
                        Verdict::Reviewed => "reviewed",
                        Verdict::ChangesRequested => "changes_requested",
                        Verdict::Inconclusive => "inconclusive",
                    };
                    (
                        key.clone(),
                        Review {
                            reviewer: review.reviewer.clone(),
                            finding: review.finding.clone(),
                            verdict: verdict.into(),
                            path: review.evidence.path.clone(),
                            sha256: review.evidence.sha256.clone(),
                        },
                    )
                })
                .collect();
            Outcome {
                task: id.clone(),
                title: history
                    .pins
                    .get(id)
                    .map(|pin| pin.outcome.clone())
                    .unwrap_or_else(|| id.clone()),
                revision: evidence.checklist.revision.clone(),
                accepted_at: receipt.accepted_at,
                artifacts: evidence.artifacts.clone(),
                run_sources: evidence.run_sources.clone(),
                reviews,
            }
        })
        .collect();
    use crate::harness_revisions::scheduler::State as Delivery;
    use cellix_review::brief_actions::State;
    let mut recommendation_states = std::collections::BTreeMap::new();
    for task in history.pins.keys() {
        let Some(id) = task.strip_prefix("brief-") else {
            continue;
        };
        let delivery = history.binding(task).map(|bound| bound.state);
        let state = match delivery {
            Some(Delivery::Bound | Delivery::Delegated) => State::Scheduled,
            Some(Delivery::Offered | Delivery::Acknowledged) => State::InProgress,
            _ if history.outcomes.contains_key(task) => State::Accepted,
            Some(Delivery::Reported) => State::AwaitingValidation,
            _ => continue,
        };
        recommendation_states.insert(id.to_owned(), state);
    }
    let Ok(evaluation) = crate::harness_revisions::evaluation::evaluate(&history, &approved.id)
    else {
        return Some(HarnessReport::ApprovalUnavailable);
    };
    let recurring_finding = evaluation.recommendations.first().map(|signal| {
        let mut tasks = std::collections::BTreeSet::new();
        let examples = signal
            .reviews
            .iter()
            .filter_map(|&key| {
                let review = history.reviews.get(key)?;
                tasks
                    .insert(&review.task)
                    .then(|| (key.to_owned(), review.evidence.path.clone()))
            })
            .take(3)
            .collect();
        RecurringFinding {
            gate: signal.gate.to_owned(),
            tasks: signal.affected_tasks,
            examples,
        }
    });
    let contract = &approved.proposal.contract;
    Some(HarnessReport::Approved {
        objective: contract.objective.clone(),
        modules: contract.modules.iter().map(|m| m.id.clone()).collect(),
        acceptance_criteria: contract.acceptance_criteria.clone(),
        required_gates: contract.required_gates.clone(),
        runtime: Box::new(Approved {
            revision: approved.id.clone(),
            record_digest: format!(
                "{:x}",
                Sha256::digest(serde_json::to_vec(&history).expect("serializable approval record"))
            ),
            draft,
            lead: state.lead.map(str::to_owned),
            provider_availability: availability,
            coordination_count: receipts.len(),
            recent_coordination: events,
            recommendation_states,
            recurring_finding,
            outcome_count: count,
            recent_outcomes,
        }),
    })
}
