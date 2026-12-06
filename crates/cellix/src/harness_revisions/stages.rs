//! Stage bindings refer to the existing To-do and approval store. Stage readiness
//! is calculated from pinned outcomes and scoped review records when requested.
use super::{History, invalid, outcomes, reviews::Verdict, update};
use cellix_review::harness::workflow::{Role, StageOutcome, Workflow};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::{io, path::Path};

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Link {
    pub parent: String,
    pub stage: String,
}

fn workflow<'a>(history: &'a History, parent: &str) -> io::Result<&'a Workflow> {
    let pin = history
        .pins
        .get(parent)
        .ok_or_else(|| invalid("pin the project work package first"))?;
    history
        .revision(&pin.revision)?
        .proposal
        .strategy
        .workflow
        .as_ref()
        .ok_or_else(|| invalid("the pinned strategy uses a single lead without named stages"))
}

pub(super) fn validate(history: &History) -> io::Result<()> {
    let mut occupied = BTreeSet::new();
    for (task, link) in &history.stage_links {
        let graph = workflow(history, &link.parent)?;
        if task == &link.parent
            || history.stage_links.contains_key(&link.parent)
            || !occupied.insert((&link.parent, &link.stage))
            || history
                .pins
                .get(task)
                .is_none_or(|p| p.revision != history.pins[&link.parent].revision)
            || !graph.stages.iter().any(|s| s.id == link.stage)
        {
            return Err(invalid(
                "invalid assignment of pinned work to a workflow stage",
            ));
        }
    }
    Ok(())
}

pub fn link(root: &Path, parent: &str, stage: &str, task: &str) -> io::Result<()> {
    let proposed = Link {
        parent: parent.into(),
        stage: stage.into(),
    };
    update(root, |record| {
        if record.stage_links.get(task) == Some(&proposed) {
            return Ok(false);
        }
        if record.stage_links.contains_key(task) {
            return Err(invalid("task already belongs to a different stage"));
        }
        if record.binding(task).is_some() {
            return Err(invalid("assign a stage before binding the worker"));
        }
        record.stage_links.insert(task.into(), proposed);
        validate(record)?;
        record.schema_version = record.schema_version.max(9);
        Ok(true)
    })
}

#[derive(Debug, Serialize)]
pub struct Step<'a> {
    pub stage: &'a str,
    pub role: &'a Role,
    pub outcome: &'a str,
    pub task: Option<&'a str>,
    pub state: &'static str,
    pub source: Option<&'a str>,
    pub after: &'a [String],
    pub attempt_limit: u8,
}

#[derive(Clone, Copy)]
enum Progress<'a> {
    Observed(StageOutcome, &'a str),
    Pending,
    Skipped,
    Unknown,
}

fn observed<'a>(
    root: &Path,
    history: &'a History,
    task: &str,
    accept_report: bool,
    log: &std::cell::OnceCell<Option<super::WorkLog>>,
) -> Progress<'a> {
    let journal = || log.get_or_init(|| super::work_log(root).ok()).as_ref();
    match outcomes::currently_accepted(root, history, task) {
        Ok(true) => return Progress::Observed(StageOutcome::Completed, "operator_acceptance"),
        Err(_) => {
            let reopened = journal().is_some_and(|log| {
                history
                    .pins
                    .get(task)
                    .is_some_and(|pin| pin.work_blocker(log, task).is_none())
            });
            if !reopened {
                return Progress::Unknown;
            }
        }
        Ok(false) => {}
    }
    let findings = history
        .reviews
        .iter()
        .filter(|(_, r)| r.task == task && !r.cancelled);
    let resolved: BTreeSet<_> = findings
        .clone()
        .filter(|(_, r)| {
            r.result
                .as_ref()
                .is_some_and(|f| f.verdict == Verdict::Reviewed)
        })
        .filter_map(|(_, r)| r.resolves.as_ref())
        .collect();
    let mut blocked = None;
    for (key, r) in findings {
        if resolved.contains(key) {
            continue;
        }
        match r.result.as_ref().map(|f| &f.verdict) {
            Some(Verdict::ChangesRequested) => {
                return Progress::Observed(StageOutcome::ChangesRequested, key);
            }
            Some(Verdict::Inconclusive) => blocked = Some(key.as_str()),
            _ => {}
        }
    }
    if let Some(key) = blocked {
        return Progress::Observed(StageOutcome::Blocked, key);
    }
    if accept_report
        && let Some(binding) = history.binding(task)
        && binding.state == super::scheduler::State::Reported
        && let Some(witness) = &binding.reported_work_sha256
    {
        let matches = journal().is_some_and(|log| {
            matches!(
                history.pins[task].work_blocker(log, task),
                None | Some("todo_closed")
            ) && outcomes::report_digest(log, task).is_ok_and(|digest| &digest == witness)
        });
        return if matches {
            Progress::Observed(StageOutcome::Reported, "worker_report")
        } else {
            Progress::Unknown
        };
    }
    Progress::Pending
}

pub fn plan<'a>(root: &Path, history: &'a History, parent: &str) -> io::Result<Vec<Step<'a>>> {
    let graph = workflow(history, parent)?;
    let assigned: BTreeMap<_, _> = history
        .stage_links
        .iter()
        .filter(|(_, link)| link.parent == parent)
        .map(|(task, link)| (link.stage.as_str(), task.as_str()))
        .collect();
    // Every stage observes the same journal snapshot during this projection.
    let log = std::cell::OnceCell::new();
    let mut progress = BTreeMap::new();
    let mut steps = Vec::new();
    // Graph validation requires an acyclic set of declared dependencies. Respect
    // declaration order among peers and evaluate each stage's evidence once.
    while steps.len() < graph.stages.len() {
        let before = steps.len();
        for stage in &graph.stages {
            if progress.contains_key(stage.id.as_str())
                || stage
                    .after
                    .iter()
                    .any(|id| !progress.contains_key(id.as_str()))
            {
                continue;
            }
            let mut ready = true;
            let mut skipped = false;
            for id in &stage.after {
                let current = progress[id.as_str()];
                if let Some(condition) = stage.when.as_ref().filter(|c| c.stage == *id) {
                    match current {
                        Progress::Observed(StageOutcome::Completed, _)
                            if condition.outcome == StageOutcome::Reported => {}
                        Progress::Observed(StageOutcome::Reported, _) => {
                            ready &= condition.outcome == StageOutcome::Reported
                        }
                        Progress::Observed(result, _) => skipped |= result != condition.outcome,
                        Progress::Skipped => skipped = true,
                        _ => ready = false,
                    }
                } else {
                    ready &= matches!(
                        current,
                        Progress::Observed(StageOutcome::Completed, _) | Progress::Skipped
                    );
                }
            }
            let task = assigned.get(stage.id.as_str()).copied();
            let current = if skipped {
                Progress::Skipped
            } else if !ready {
                Progress::Pending
            } else {
                let accept_report = graph.stages.iter().any(|next| {
                    next.when
                        .as_ref()
                        .is_some_and(|c| c.stage == stage.id && c.outcome == StageOutcome::Reported)
                });
                task.map_or(Progress::Pending, |task| {
                    observed(root, history, task, accept_report, &log)
                })
            };
            let (state, source) = match current {
                Progress::Skipped => ("skipped", None),
                Progress::Unknown => ("evidence_unavailable", None),
                Progress::Pending if !ready => ("waiting_for_dependency", None),
                Progress::Pending if task.is_none() => ("awaiting_assignment", None),
                Progress::Pending => ("ready", None),
                Progress::Observed(StageOutcome::Completed, key) => ("accepted", Some(key)),
                Progress::Observed(StageOutcome::Reported, key) => ("reported", Some(key)),
                Progress::Observed(StageOutcome::ChangesRequested, key) => {
                    ("changes_requested", Some(key))
                }
                Progress::Observed(StageOutcome::Blocked, key) => ("blocked", Some(key)),
            };
            let role = graph
                .roles
                .iter()
                .find(|r| r.id == stage.role)
                .ok_or_else(|| invalid("stage has unknown role"))?;
            steps.push(Step {
                stage: &stage.id,
                role,
                outcome: &stage.outcome,
                task,
                state,
                source,
                after: &stage.after,
                attempt_limit: stage.max_attempts,
            });
            progress.insert(stage.id.as_str(), current);
        }
        if steps.len() == before {
            return Err(invalid("workflow dependencies cannot be resolved"));
        }
    }
    Ok(steps)
}

/// Ordinary tasks use their pinned contract directly. A bound stage also checks
/// its predecessors and its conditional branch before new work is offered.
pub fn eligible<'a>(root: &Path, history: &'a History, task: &str) -> io::Result<Option<Step<'a>>> {
    let Some(link) = history.stage_links.get(task) else {
        return Ok(None);
    };
    let step = plan(root, history, &link.parent)?
        .into_iter()
        .find(|s| s.task == Some(task))
        .ok_or_else(|| invalid("stage assignment missing"))?;
    if step.state != "ready" {
        return Err(invalid(format!("stage {} is {}", step.stage, step.state)));
    }
    Ok(Some(step))
}
