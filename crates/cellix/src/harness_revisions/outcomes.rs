//! Evidence attached to the person's decision on a pinned workspace To-do.
use super::{History, bounded, invalid, no_follow, reviews, update, work_log};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::path::Path;

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Criterion {
    pub requirement: String,
    pub explanation: String,
    pub artifact: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub review: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Checklist {
    pub revision: String,
    pub task: String,
    pub criteria: Vec<Criterion>,
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Assessment {
    pub work_history: String,
    pub run_sources: BTreeMap<String, BTreeMap<String, String>>,
    pub checklist: Checklist,
    pub artifacts: BTreeMap<String, String>,
    pub findings: BTreeMap<String, ReviewEvidence>,
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ReviewEvidence {
    pub verdict: reviews::Verdict,
    pub evidence: reviews::Artifact,
    pub reviewer: String,
    pub finding: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Outcome {
    pub evidence: Assessment,
    pub accepted_at: u64,
}

pub fn checklist(record: &History, task: &str) -> io::Result<Checklist> {
    let pin = record
        .pins
        .get(task)
        .ok_or_else(|| invalid("pin the To-do before accepting its outcome"))?;
    let contract = &record.revision(&pin.revision)?.proposal.contract;
    let mut requirements = BTreeSet::new();
    let criteria = std::iter::once(&pin.outcome)
        .chain(&pin.task_criteria)
        .chain(&contract.acceptance_criteria)
        .chain(&contract.required_gates)
        .filter(|s| requirements.insert(s.as_str()))
        .map(|s| Criterion {
            requirement: s.clone(),
            explanation: String::new(),
            artifact: String::new(),
            review: None,
        })
        .collect();
    Ok(Checklist {
        revision: pin.revision.clone(),
        task: task.into(),
        criteria,
    })
}

fn bounded_text(text: &str) -> bool {
    !text.trim().is_empty() && text.len() <= 1024 && !text.chars().any(char::is_control)
}

fn check_rows(record: &History, input: &Checklist) -> io::Result<()> {
    let expected = checklist(record, &input.task)?;
    if input.revision != expected.revision || input.criteria.len() != expected.criteria.len() {
        return Err(invalid("the checklist differs from the pinned contract"));
    }
    for (row, wanted) in input.criteria.iter().zip(&expected.criteria) {
        if row.requirement != wanted.requirement || !bounded_text(&row.explanation) {
            return Err(invalid(
                "each pinned criterion needs an explanation of the observed result",
            ));
        }
        reviews::check_path(&row.artifact)?;
    }
    Ok(())
}

pub(super) fn validate(record: &History) -> io::Result<()> {
    for (task, decisions) in &record.outcomes {
        if decisions.is_empty() {
            return Err(invalid("empty outcome history"));
        }
        for receipt in decisions {
            let proof = &receipt.evidence;
            check_rows(record, &proof.checklist)?;
            if &proof.checklist.task != task
                || proof.artifacts.len() > 16
                || proof.artifacts.keys().collect::<BTreeSet<_>>()
                    != proof
                        .checklist
                        .criteria
                        .iter()
                        .map(|r| &r.artifact)
                        .collect()
                || proof
                    .artifacts
                    .values()
                    .any(|digest| !reviews::digest(digest))
            {
                return Err(invalid("invalid outcome receipt"));
            }
            if !reviews::digest(&proof.work_history)
                || proof.findings != findings(record, &proof.checklist, proof.findings.keys())?
            {
                return Err(invalid(
                    "invalid work or review identity in the outcome receipt",
                ));
            }
            let contract = &record
                .revision(&proof.checklist.revision)?
                .proposal
                .contract;
            let scientific = contract.executed_run_gates();
            let runs: BTreeSet<_> = proof
                .checklist
                .criteria
                .iter()
                .filter(|r| scientific.contains(&r.requirement))
                .map(|r| &r.artifact)
                .collect();
            if proof.run_sources.keys().collect::<BTreeSet<_>>() != runs {
                return Err(invalid("missing recorded scientific provenance"));
            }
            for (file, sources) in &proof.run_sources {
                if sources.len() != 2 {
                    return Err(invalid("invalid run provenance"));
                }
                for (path, digest) in sources {
                    reviews::check_path(path)?;
                    if path == file
                        || Path::new(path).parent() != Path::new(file).parent()
                        || !reviews::digest(digest)
                    {
                        return Err(invalid("invalid referenced experiment evidence"));
                    }
                }
            }
        }
    }
    Ok(())
}

fn findings<'a>(
    record: &History,
    input: &Checklist,
    keys: impl IntoIterator<Item = &'a String>,
) -> io::Result<BTreeMap<String, ReviewEvidence>> {
    let mut findings = BTreeMap::new();
    for key in keys {
        let review = record
            .reviews
            .get(key)
            .filter(|r| r.task == input.task && r.revision == input.revision && !r.cancelled)
            .ok_or_else(|| invalid("review reference does not match the work"))?;
        let result = review
            .result
            .as_ref()
            .ok_or_else(|| invalid("missing review result"))?;
        findings.insert(
            key.clone(),
            ReviewEvidence {
                reviewer: review.reviewer.clone(),
                finding: result.finding.clone(),
                verdict: result.verdict.clone(),
                evidence: review.evidence.clone(),
            },
        );
    }
    if input
        .criteria
        .iter()
        .filter_map(|row| row.review.as_ref())
        .any(|key| !findings.contains_key(key))
    {
        return Err(invalid("missing a referenced criterion review"));
    }
    Ok(findings)
}

/// Changes to this task and its children identify the work the operator saw.
/// Routing other work, or reopening Cellix, leaves that identity stable.
fn work_identity(log: &super::WorkLog, task: &str) -> io::Result<(String, BTreeSet<String>)> {
    work_history(log, task, false)
}

/// A worker report may be followed by closing the task or its group. Reopening,
/// editing, reparenting or replacing the work still changes its scope witness.
pub(super) fn report_digest(log: &super::WorkLog, task: &str) -> io::Result<String> {
    work_history(log, task, true).map(|(history, _)| history)
}

fn work_history(
    log: &super::WorkLog,
    task: &str,
    allow_closure: bool,
) -> io::Result<(String, BTreeSet<String>)> {
    use cellix_review::todos::Event;
    use sha2::{Digest, Sha256};
    let mut subjects = BTreeSet::from([task.to_owned()]);
    let mut sources = BTreeSet::new();
    let mut actors = BTreeSet::new();
    let mut known = true;
    let mut hash = Sha256::new();
    let current = log
        .items
        .iter()
        .find(|i| i.id == task)
        .ok_or_else(|| invalid("missing work item"))?;
    let mut identify = |owner: &str, source: &str| {
        known &= !owner.trim().is_empty() && !source.trim().is_empty();
        for name in [owner, source] {
            actors.insert(name.to_ascii_lowercase());
            if let Some((_, session)) = name.split_once(':') {
                actors.insert(session.to_ascii_lowercase());
            }
        }
    };
    for item in log
        .items
        .iter()
        .filter(|i| i.id == task || i.parent.as_deref() == Some(task))
    {
        subjects.insert(item.id.clone());
        sources.insert(item.source.clone());
        identify(&item.owner, &item.source);
    }
    for event in &log.events {
        if allow_closure
            && matches!(
                event,
                Event::Set {
                    state: cellix_review::todos::State::Done,
                    ..
                } | Event::Group {
                    state: cellix_review::todos::State::Done,
                    ..
                }
            )
        {
            continue;
        }
        let relevant = match event {
            Event::Add {
                id,
                owner,
                source,
                parent,
                ..
            } if subjects.contains(id) || parent.as_deref() == Some(task) => {
                subjects.insert(id.clone());
                sources.insert(source.clone());
                identify(owner, source);
                true
            }
            Event::Group { parent, .. } => {
                subjects.contains(parent) || current.parent.as_ref() == Some(parent)
            }
            Event::Set { id, .. }
            | Event::Remove { id, .. }
            | Event::Edit { id, .. }
            | Event::Describe { id, .. } => subjects.contains(id),
            Event::Replace {
                source,
                owner,
                items,
                ..
            } => {
                let explicit = items
                    .iter()
                    .filter(|m| m.id.as_ref().is_some_and(|id| subjects.contains(id)))
                    .collect::<Vec<_>>();
                let legacy = sources.contains(source) && items.iter().any(|m| m.id.is_none());
                if !explicit.is_empty() || legacy {
                    identify(owner, source);
                    sources.insert(source.clone());
                    let update = if legacy {
                        serde_json::to_vec(&(source, owner, items))?
                    } else {
                        serde_json::to_vec(&(source, owner, explicit))?
                    };
                    hash.update((update.len() as u64).to_le_bytes());
                    hash.update(update);
                }
                false
            }
            _ => false,
        };
        if relevant {
            let bytes = serde_json::to_vec(event)?;
            hash.update((bytes.len() as u64).to_le_bytes());
            hash.update(bytes);
        }
    }
    if !known {
        actors.clear();
    }
    Ok((format!("{:x}", hash.finalize()), actors))
}

fn run_provenance(root: &Path, path: &str, bytes: &[u8]) -> io::Result<BTreeMap<String, String>> {
    use cellix_review::compass;
    let files=compass::executed_run_record(path,bytes).ok_or_else(||invalid("the experiment gate requires an explicit completion status, dataset, evaluation protocol and reported result"))?;
    let (config, bytes) = reviews::inspect_run(root, &files.config)?;
    let config_values: serde_json::Map<String, serde_json::Value> = serde_json::from_slice(&bytes)?;
    if config_values.is_empty() {
        return Err(invalid("the experiment configuration contains no inputs"));
    }
    let (trace, bytes) = reviews::inspect_run(root, &files.trace)?;
    if !compass::recorded_trace(&files.trace, &bytes) {
        return Err(invalid(
            "the experiment execution record contains no observed output",
        ));
    }
    Ok(BTreeMap::from([
        (config.path, config.sha256),
        (trace.path, trace.sha256),
    ]))
}

fn inspect(root: &Path, record: &History, input: Checklist) -> io::Result<Assessment> {
    check_rows(record, &input)?;
    let log = work_log(root)?;
    let pin = &record.pins[&input.task];
    match pin.work_blocker(&log, &input.task) {
        Some("todo_closed") => {}
        None => {
            return Err(invalid(
                "complete implementation before submitting acceptance evidence",
            ));
        }
        Some(reason) => return Err(invalid(reason)),
    }
    let (work_history, mut excluded_actors) = work_identity(&log, &input.task)?;
    if !excluded_actors.is_empty() {
        for item in log.items.iter().filter(|item| {
            item.id == input.task || item.parent.as_deref() == Some(input.task.as_str())
        }) {
            for binding in record.bindings.get(&item.id).into_iter().flatten() {
                excluded_actors.insert(binding.worker.name.to_ascii_lowercase());
                excluded_actors.insert(binding.leader.name.to_ascii_lowercase());
            }
        }
    }
    let contract = &record.revision(&input.revision)?.proposal.contract;
    let independent = contract.independent_gates();
    let scientific = contract.executed_run_gates();
    let rendered = contract.rendered_gates();
    let paths: BTreeSet<_> = input
        .criteria
        .iter()
        .map(|row| row.artifact.as_str())
        .collect();
    if paths.len() > 16 {
        return Err(invalid("at most 16 distinct evidence files per outcome"));
    }
    let mut artifacts = BTreeMap::new();
    let mut run_sources = BTreeMap::new();
    for path in paths {
        let run = input
            .criteria
            .iter()
            .any(|r| r.artifact == path && scientific.contains(&r.requirement));
        let capture = input
            .criteria
            .iter()
            .any(|r| r.artifact == path && rendered.contains(&r.requirement));
        let digest = if run && capture {
            return Err(invalid(
                "use separate artifacts for the executed run and rendered journey",
            ));
        } else if capture {
            reviews::inspect_capture(root, path)?.sha256
        } else if run {
            let (artifact, bytes) = reviews::inspect_run(root, path)?;
            run_sources.insert(path.to_owned(), run_provenance(root, path, &bytes)?);
            artifact.sha256
        } else {
            reviews::inspect(root, path, false)?.0.sha256
        };
        artifacts.insert(path.to_owned(), digest);
    }
    let keys =
        reviews::verify_coverage(record, &input, &artifacts, &independent, &excluded_actors)?;
    let findings = findings(record, &input, &keys)?;
    Ok(Assessment {
        work_history,
        run_sources,
        findings,
        checklist: input,
        artifacts,
    })
}

pub fn prepare(root: &Path, task: &str, path: &Path) -> io::Result<Assessment> {
    let input: Checklist = serde_json::from_slice(&bounded(no_follow(path)?, 64 * 1024)?)?;
    if input.task != task {
        return Err(invalid("the evidence checklist belongs to another To-do"));
    }
    inspect(root, &History::read(root)?, input)
}

pub fn accept(root: &Path, shown: Assessment) -> io::Result<()> {
    update(root, |record| {
        let checked = inspect(root, record, shown.checklist.clone())?;
        if checked != shown {
            return Err(invalid("evidence changed during acceptance"));
        }
        let task = shown.checklist.task.clone();
        let outcomes = record.outcomes.entry(task).or_default();
        if outcomes.last().is_some_and(|entry| entry.evidence == shown) {
            return Ok(false);
        }
        outcomes.push(Outcome {
            evidence: shown,
            accepted_at: cellix_review::todos::now(),
        });
        record.schema_version = record.schema_version.max(4);
        Ok(true)
    })
}

/// Used by dependency checks while holding an already validated history. An
/// unreadable or disputed proof blocks work with the underlying reason.
pub fn currently_accepted(root: &Path, record: &History, task: &str) -> io::Result<bool> {
    let Some(last) = record.outcomes.get(task).and_then(|rows| rows.last()) else {
        return Ok(false);
    };
    let checked = inspect(root, record, last.evidence.checklist.clone())?;
    Ok(checked == last.evidence)
}

pub fn status(root: &Path, task: &str) -> io::Result<serde_json::Value> {
    let record = History::read(root)?;
    let Some(last) = record.outcomes.get(task).and_then(|records| records.last()) else {
        return Ok(serde_json::json!({"task":task,"status":"unverified"}));
    };
    let (status, reason) = match inspect(root, &record, last.evidence.checklist.clone()) {
        Ok(current) if current == last.evidence => ("accepted", None),
        Ok(current) if current.work_history != last.evidence.work_history => (
            "work_changed",
            Some("the accepted task or its children changed".into()),
        ),
        Ok(_) => (
            "evidence_changed",
            Some("evidence digest changed".to_owned()),
        ),
        Err(e) => ("needs_revalidation", Some(e.to_string())),
    };
    Ok(
        serde_json::json!({"task":task,"status":status,"reason":reason,"decision":last,"provenance":"local_operator"}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use cellix_review::todos::{self, State};

    #[test]
    fn former_implementers_and_unidentified_workers_cannot_independently_review() {
        let project = tempfile::tempdir().unwrap();
        let root = project.path();
        let id = todos::add(
            root,
            "Validate the split",
            "first-worker",
            "mcp:engineer",
            None,
            "",
        )
        .unwrap();
        let list = [todos::Mirrored {
            id: Some(id.clone()),
            number: None,
            text: "Validate the split".into(),
            state: State::Doing,
            active: String::new(),
        }];
        todos::mirror(root, "mcp:engineer", "second-worker", &list, todos::now()).unwrap();
        let log = work_log(root).unwrap();
        let (_, actors) = work_identity(&log, &id).unwrap();
        for known in ["first-worker", "second-worker", "engineer"] {
            assert!(actors.contains(known));
        }
        let anonymous = todos::add(root, "Check other evidence", "", "", None, "").unwrap();
        assert!(
            work_identity(&work_log(root).unwrap(), &anonymous)
                .unwrap()
                .1
                .is_empty()
        );
    }
}
