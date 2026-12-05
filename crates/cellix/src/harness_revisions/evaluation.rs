//! An operator can inspect strategy effectiveness using the existing immutable
//! records. The figures describe work pinned to one revision.
use super::{History, invalid, reviews::Verdict};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};
use std::io;

#[derive(Debug, Default, Serialize)]
pub struct ReviewTotals {
    pub assigned: usize,
    pub reviewed: usize,
    pub changes_requested: usize,
    pub inconclusive: usize,
    pub outstanding: usize,
    pub cancelled: usize,
}

#[derive(Debug, Serialize)]
pub struct OutcomeSummary<'a> {
    pub task: &'a str,
    pub first_acceptance_at_ms: u64,
    pub approvals: usize,
    /// Elapsed time since the earliest observed review assignment, when known.
    pub first_review_to_acceptance_ms: Option<u64>,
    pub artifacts: Vec<&'a str>,
}

#[derive(Debug, Serialize)]
pub struct Recommendation<'a> {
    pub gate: &'a str,
    pub action: &'static str,
    pub rationale: String,
    pub affected_tasks: usize,
    pub reviews: Vec<&'a str>,
}

#[derive(Debug, Serialize)]
pub struct Evaluation<'a> {
    pub revision: &'a str,
    pub configuration: &'a crate::harness::Strategy,
    pub pinned_tasks: usize,
    pub workloads_with_recorded_acceptance: usize,
    pub reviews: ReviewTotals,
    pub outcomes: Vec<OutcomeSummary<'a>>,
    pub recommendations: Vec<Recommendation<'a>>,
    pub paid_cost_per_accepted_outcome: Option<f64>,
    pub cost_evidence: &'static str,
    pub evidence_scope: &'static str,
}

pub fn evaluate<'a>(history: &'a History, id: &str) -> io::Result<Evaluation<'a>> {
    let revision = history.revision(id)?;
    let mut reviews = ReviewTotals::default();
    let mut started = BTreeMap::new();
    let mut affected: BTreeMap<&str, BTreeMap<&str, Vec<&str>>> = BTreeMap::new();
    for (key, review) in history.reviews.iter().filter(|(_, r)| r.revision == id) {
        reviews.assigned += 1;
        if review.cancelled {
            reviews.cancelled += 1;
            continue;
        }
        started
            .entry(review.task.as_str())
            .and_modify(|at: &mut u64| *at = (*at).min(review.assigned_at))
            .or_insert(review.assigned_at);
        match review.result.as_ref().map(|r| &r.verdict) {
            None => reviews.outstanding += 1,
            Some(Verdict::Reviewed) => reviews.reviewed += 1,
            Some(Verdict::Inconclusive) => reviews.inconclusive += 1,
            Some(Verdict::ChangesRequested) => {
                reviews.changes_requested += 1;
                for gate in &review.gates {
                    affected
                        .entry(gate)
                        .or_default()
                        .entry(&review.task)
                        .or_default()
                        .push(key);
                }
            }
        }
    }

    let mut outcomes = Vec::new();
    let mut pinned = 0;
    for (task, _) in history.pins.iter().filter(|(_, p)| p.revision == id) {
        pinned += 1;
        if let Some(decisions) = history.outcomes.get(task) {
            let first = decisions
                .first()
                .ok_or_else(|| invalid("missing outcome receipt"))?;
            let latest = decisions.last().expect("nonempty receipt history");
            outcomes.push(OutcomeSummary {
                task,
                first_acceptance_at_ms: first.accepted_at,
                approvals: decisions.len(),
                first_review_to_acceptance_ms: started
                    .get(task.as_str())
                    .and_then(|at| first.accepted_at.checked_sub(*at)),
                artifacts: latest
                    .evidence
                    .artifacts
                    .keys()
                    .map(String::as_str)
                    .collect(),
            });
        }
    }
    outcomes.sort_by_key(|r| (std::cmp::Reverse(r.first_acceptance_at_ms), r.task));
    let mut recommendations = Vec::new();
    for (gate, tasks) in affected {
        if tasks.len() < 2 {
            continue;
        }
        let keys: BTreeSet<_> = tasks.values().flatten().copied().collect();
        let count = tasks.len();
        let rationale = format!(
            "Reviewers requested changes on {count} separate pinned work items at this gate. \
             Test an earlier check on comparable work and retain independent acceptance."
        );
        recommendations.push(Recommendation {
            gate,
            action: "Evaluate an earlier check for this gate",
            rationale,
            affected_tasks: count,
            reviews: keys.into_iter().collect(),
        });
    }
    recommendations.sort_by_key(|r| (std::cmp::Reverse(r.affected_tasks), r.gate));
    recommendations.truncate(3);
    Ok(Evaluation {
        revision: &revision.id,
        configuration: &revision.proposal.strategy,
        pinned_tasks: pinned,
        workloads_with_recorded_acceptance: outcomes.len(),
        reviews,
        outcomes,
        recommendations,
        paid_cost_per_accepted_outcome: None,
        cost_evidence: "No attributable provider charge record.",
        evidence_scope: "Historical operator decisions and assigned review findings for this revision. Task mix and elapsed provider execution time are unmeasured.",
    })
}
