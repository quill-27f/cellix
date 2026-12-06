//! An evidence-based reading of a Compass snapshot. No filesystem access, agent calls
//! or work scheduling occur while constructing it.
use super::{
    Event, EventKind, HarnessReport, NeedKind, Project, Research, Run, RunStatus, SectionState,
    Source, SourceKind,
};
use serde::Serialize;

pub(super) const TASK_LOG: &str = ".cellix/tasks.jsonl";

/// Only named objectives and the outcome of the latest structured test are needed
/// in the Brief. Shell commands, stdout and agent transcripts stay out of it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Engineering {
    pub(super) scope: Option<(String, String)>,
    check: Option<(u64, bool)>,
}

pub(super) fn engineering(root: &std::path::Path) -> Engineering {
    use std::io::{BufRead, BufReader, Read, Seek, SeekFrom};
    const WINDOW: u64 = 128 * 1024;
    let open = |relative: &str| {
        if let Some((parent, _)) = relative.split_once('/') {
            let metadata = std::fs::symlink_metadata(root.join(parent)).ok()?;
            if !metadata.is_dir() {
                return None;
            }
            #[cfg(windows)]
            {
                use std::os::windows::fs::MetadataExt;
                if metadata.file_attributes() & 0x400 != 0 {
                    return None;
                }
            }
        }
        crate::harness::open_regular(&root.join(relative)).ok()
    };
    let mut scope = None;
    for name in super::PLANS {
        if let Some(file) = open(name) {
            let mut in_scope = false;
            let mut fenced = false;
            for line in BufReader::new(file.take(WINDOW))
                .lines()
                .map_while(Result::ok)
            {
                let text = line.trim();
                if text.starts_with("```") || text.starts_with("~~~") {
                    fenced = !fenced;
                    continue;
                }
                if fenced {
                    continue;
                }
                if text.starts_with('#') {
                    in_scope = matches!(
                        text.trim_start_matches('#')
                            .trim()
                            .to_ascii_lowercase()
                            .as_str(),
                        "scope" | "objective" | "objectives" | "project objective"
                    );
                } else if in_scope && !text.is_empty() {
                    scope = Some((name.into(), super::plain(text)));
                    break;
                }
            }
            break;
        }
    }
    let check = (|| {
        let mut file = open(TASK_LOG)?;
        let start = file.metadata().ok()?.len().saturating_sub(WINDOW);
        file.seek(SeekFrom::Start(start)).ok()?;
        let mut buf = Vec::new();
        file.take(WINDOW).read_to_end(&mut buf).ok()?;
        let end = buf.iter().rposition(|b| *b == b'\n')?;
        let offset = if start == 0 {
            0
        } else {
            buf[..end].iter().position(|b| *b == b'\n')? + 1
        };
        buf[offset..end].rsplit(|b| *b == b'\n').find_map(|line| {
            match serde_json::from_slice::<crate::tasks::Event>(line).ok()? {
                crate::tasks::Event::Test { at, passed, .. } => Some((at, passed)),
                _ => None,
            }
        })
    })();
    Engineering { scope, check }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Brief {
    pub summary: String,
    pub findings: Vec<Finding>,
    pub comparisons: Vec<Comparison>,
    pub comparison_finding: Option<usize>,
    pub recommendations: Vec<Recommendation>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub approval_record_digest: Option<String>,
    pub latest_evidence_at: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Comparison {
    pub role: String,
    pub name: String,
    pub dataset: String,
    pub protocol: String,
    pub metric: String,
    pub value: String,
    pub evidence: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Finding {
    pub title: String,
    pub detail: String,
    pub provenance: String,
    pub source_id: Option<String>,
    pub evidence: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Recommendation {
    pub id: String,
    pub title: String,
    pub reason: String,
    pub evidence: Vec<String>,
    pub benefit: String,
    pub priority: String,
    pub effort: Option<String>,
    pub dependencies: Vec<String>,
    pub acceptance: Vec<String>,
    pub status: String,
}

impl Brief {
    fn finding(&mut self, title: &str, detail: String, provenance: &str, evidence: Vec<String>) {
        self.findings.push(Finding {
            title: title.into(),
            detail,
            provenance: provenance.into(),
            source_id: None,
            evidence,
        });
    }

    fn recommend(
        &mut self,
        id: &str,
        title: &str,
        reason: &str,
        evidence: Vec<String>,
        benefit: &str,
        acceptance: &str,
    ) {
        // Stable FNV-1a over the recommendation's subject and supporting material.
        // A different draft section or contract can therefore be considered separately.
        let mut fingerprint = 0xcbf29ce484222325u64;
        let objective = if evidence.iter().any(|e| e == crate::harness::FILE_NAME) {
            self.summary.as_str()
        } else {
            ""
        };
        for part in [id, objective, reason, acceptance]
            .into_iter()
            .chain(evidence.iter().map(String::as_str))
        {
            for byte in part.bytes().chain([0xff]) {
                fingerprint = (fingerprint ^ u64::from(byte)).wrapping_mul(0x100000001b3);
            }
        }
        self.recommendations.push(Recommendation {
            id: format!("{id}-{fingerprint:016x}"),
            title: title.into(),
            reason: reason.into(),
            evidence,
            benefit: benefit.into(),
            priority: "normal".into(),
            effort: None,
            dependencies: Vec::new(),
            acceptance: vec![acceptance.into()],
            status: "proposed".into(),
        });
    }
}

fn links(source: &Source) -> Vec<String> {
    match source.kind {
        SourceKind::Note => vec![super::LOG.into()],
        SourceKind::Todos => vec![".cellix/todos.jsonl".into()],
        SourceKind::Changelog
        | SourceKind::Decisions
        | SourceKind::Progress
        | SourceKind::Status
        | SourceKind::Plan => source
            .reference
            .split_whitespace()
            .next()
            .into_iter()
            .map(str::to_owned)
            .collect(),
        _ => Vec::new(),
    }
}

fn describe_event(brief: &mut Brief, label: &str, event: &Event) {
    let mut detail = event.title.clone();
    if !event.why.is_empty() {
        detail.push(' ');
        detail.push_str(&event.why);
    } else if !event.plain.is_empty() {
        detail.push(' ');
        detail.push_str(&event.plain);
    }
    brief.finding(
        label,
        detail,
        if event.confirmed {
            "recorded"
        } else {
            "unconfirmed"
        },
        links(&event.source),
    );
    brief.findings.last_mut().unwrap().source_id = Some(event.source.reference.clone());
}

pub fn read(project: &Project) -> Brief {
    let mut brief = Brief {
        summary: project.where_it_stands.clone(),
        latest_evidence_at: project
            .events
            .iter()
            .map(|e| e.at)
            .chain(project.last_commit)
            .chain(project.engineering.check.map(|(at, _)| at))
            .chain(
                project
                    .research
                    .iter()
                    .flat_map(|r| r.runs.iter().map(|run| run.at)),
            )
            .max(),
        ..Brief::default()
    };
    let mut publication = false;
    let mut production = false;
    let mut ui = false;
    let mut criterion = None;
    let mut authority = "Proposed";
    let approved = match &project.harness {
        Some(HarnessReport::Approved { runtime, .. }) => Some(runtime.as_ref()),
        _ => None,
    };
    if let Some(
        HarnessReport::Proposed {
            objective,
            acceptance_criteria,
            required_gates,
            modules,
        }
        | HarnessReport::Approved {
            objective,
            acceptance_criteria,
            required_gates,
            modules,
            ..
        },
    ) = &project.harness
    {
        if approved.is_some() {
            authority = "Approved";
        }
        let path = vec![crate::harness::FILE_NAME.into()];
        brief.summary = format!("{authority} objective: {objective}");
        criterion = acceptance_criteria.first();
        ui = modules.iter().any(|m| m == "ui");
        let criteria = acceptance_criteria.first().map_or_else(
            || "No project-specific acceptance criterion was specified.".into(),
            |criterion| {
                let stop = if criterion.ends_with(['.', '?', '!']) {
                    ""
                } else {
                    "."
                };
                format!("The first project-specific criterion is “{criterion}”{stop}")
            },
        );
        let gates = match required_gates.len() {
            1 => "one required gate".to_owned(),
            n => format!("{n} required gates"),
        };
        let details = if let Some(record) = approved {
            format!(
                "{} {criteria} The approved revision has {gates}.",
                record.draft.detail()
            )
        } else {
            format!("{criteria} The proposal lists {gates}. Acceptance remains unverified.")
        };
        brief.finding("Project contract", details, "recorded", path.clone());
        if let Some(record) = approved {
            brief.findings.last_mut().unwrap().source_id = Some(format!(
                "Approved revision {}",
                short_revision(&record.revision)
            ));
            describe_runtime(&mut brief, record);
            // Agents keep following the approved revision, so a draft that drifted from
            // it is a decision waiting for the operator, not only a fact to report.
            let short = short_revision(&record.revision);
            let drifted = match record.draft {
                super::runtime::Draft::Matches => None,
                super::runtime::Draft::Changed => Some((
                    format!(
                        "The saved proposal differs from approved revision {short}. Work stays on that revision until a new one is approved."
                    ),
                    vec![crate::harness::FILE_NAME.to_owned()],
                )),
                super::runtime::Draft::Missing => Some((
                    format!(
                        "The saved proposal is gone from the workspace. Work stays on approved revision {short}, which can be read with `cellix harness revision`."
                    ),
                    Vec::new(),
                )),
                super::runtime::Draft::Unreadable => Some((
                    format!(
                        "The saved proposal no longer validates. Work stays on approved revision {short} until the file is fixed or replaced."
                    ),
                    vec![crate::harness::FILE_NAME.to_owned()],
                )),
            };
            if let Some((reason, evidence)) = drifted {
                brief.recommend(
                    "review-changed-proposal",
                    "Review the changed proposal",
                    &reason,
                    evidence,
                    "Keep what agents follow in step with what you decided.",
                    "Approve the proposal as a new revision with `cellix harness approve`, or restore the approved terms.",
                );
            }
        }
        if acceptance_criteria.is_empty() {
            brief.recommend(
                "specify-criteria",
                "Define a measurable outcome",
                "The saved proposal leaves the project-specific criteria open.",
                path,
                "Give the reviewer a concrete decision to make.",
                "Record a threshold or observable outcome and how to verify it.",
            );
        }
        publication = modules.iter().any(|m| m == "publication");
        production = modules.iter().any(|m| m == "production");
    } else if matches!(project.harness, Some(HarnessReport::ApprovalUnavailable)) {
        brief.finding(
            "Harness approval",
            "The local operator record could not be verified.".into(),
            "unavailable",
            Vec::new(),
        );
    } else if matches!(project.harness, Some(HarnessReport::Unavailable)) {
        brief.finding(
            "Project contract",
            "The saved proposal could not be validated.".into(),
            "unavailable",
            vec![crate::harness::FILE_NAME.into()],
        );
    }
    if let Some((file, scope)) = &project.engineering.scope {
        brief.finding(
            "Documented scope",
            if brief.summary == *scope {
                "The plan states this objective. Its acceptance requires supporting evidence."
                    .into()
            } else {
                scope.clone()
            },
            "recorded",
            vec![file.clone()],
        );
    }
    if let Some(event) = project.events.iter().rev().find(|e| {
        matches!(
            e.kind,
            EventKind::Milestone | EventKind::Release | EventKind::Progress
        )
    }) {
        describe_event(&mut brief, "Latest recorded progress", event);
    }
    let decisions = project.events.iter().rev();
    if let Some(event) = decisions.clone().find(|e| {
        matches!(
            e.kind,
            EventKind::Decision | EventKind::Change | EventKind::Added
        )
    }) {
        describe_event(&mut brief, "Decision or change", event);
    }
    if let Some(event) = decisions.clone().find(|e| {
        matches!(
            e.kind,
            EventKind::Reversed | EventKind::Paused | EventKind::Dropped
        )
    }) {
        describe_event(&mut brief, "Deferred or reconsidered work", event);
    }
    if let Some(decision) = project.decisions.iter().rev().find(|d| d.open) {
        let detail = format!("{} remains open. {}", decision.title, decision.plain);
        let source = project.events.iter().find(|e| {
            e.source.kind == SourceKind::Decisions
                && e.source.reference.ends_with(&format!(" {}", decision.id))
        });
        if !source.is_some_and(|e| {
            brief
                .findings
                .iter()
                .any(|f| f.source_id.as_deref() == Some(&e.source.reference))
        }) {
            brief.finding(
                "Open question",
                detail,
                "recorded",
                source.map(|e| links(&e.source)).unwrap_or_default(),
            );
            brief.findings.last_mut().unwrap().source_id = Some(decision.id.clone());
        }
    }
    if let Some(event) = decisions.clone().find(|e| {
        e.confirmed
            && e.kind == EventKind::Decision
            && !brief
                .findings
                .iter()
                .any(|f| f.source_id.as_deref() == Some(e.source.reference.as_str()))
            && project
                .decisions
                .iter()
                .any(|d| !d.open && e.source.reference.ends_with(&format!(" {}", d.id)))
    }) {
        describe_event(&mut brief, "Established decision", event);
    }
    if let Some((at, passed)) = project.engineering.check {
        let outcome = if passed { "passed" } else { "failed" };
        let path = vec![TASK_LOG.into()];
        brief.finding("Validation evidence", format!("The latest structured test in the task log {outcome}. This records the outcome of that invocation. Acceptance of the broader work requires evidence against its criteria."), "recorded", path.clone());
        brief.findings.last_mut().unwrap().source_id = Some(format!("test@{at}"));
        if !passed {
            brief.recommend("recheck-failure", "Investigate the recorded test failure", &format!("The test event at {at} records a failure."), path,
                "Establish whether the current change meets the failing check.", "Record a rerun covering the failed behavior and the cause of the original failure.");
        }
    }
    if let Some(need) = project.needs_you.first() {
        let (kind, title, acceptance) = match need.kind {
            NeedKind::Decide => (
                "decision",
                "Resolve the open decision",
                "Record the decision and its rationale.",
            ),
            NeedKind::Confirm => (
                "note",
                "Review the project note",
                "Confirm, correct or dismiss the note after checking its source.",
            ),
            NeedKind::Review => (
                "catch-up",
                "Review the catch-up findings",
                "Review each proposed historical finding against its source.",
            ),
        };
        brief.recommend(
            &format!("review-{kind}-{}", need.id),
            title,
            &need.title,
            links(&need.source),
            "Resolve the uncertainty in the project's shared record.",
            acceptance,
        );
        if let Some(action) = brief.recommendations.last_mut() {
            action.priority = "high".into();
        }
    }
    if project.todos.open > 0 {
        let path = vec![".cellix/todos.jsonl".into()];
        brief.finding("Work remaining", format!("The shared list records {} open items, including {} urgent. Individual tasks still need evidence against their acceptance criteria.", project.todos.open, project.todos.urgent), "recorded", path);
    }
    if let Some(flag) = project
        .flags
        .iter()
        .find(|f| f.kind == super::FlagKind::StatusBehind)
    {
        brief.recommend(
            "reconcile-status",
            "Reconcile the status report with recent work",
            &flag.plain,
            links(&flag.source),
            "Give the next contributor an up-to-date starting point.",
            "Check subsequent changes and revise the status report with supporting references.",
        );
    }
    if let Some(research) = &project.research {
        science(&mut brief, research);
        if publication || !production && research.paper.is_some() {
            manuscript(&mut brief, research);
        }
    }
    if production {
        let mut evidence = vec![crate::harness::FILE_NAME.into()];
        let mut reason = String::new();
        if let Some(r) = &project.research {
            let recent = r
                .runs
                .iter()
                .filter(|run| run.completed())
                .max_by_key(|run| (run.finished.unwrap_or(run.at), &run.folder));
            if let Some(run) = recent {
                let metrics = run
                    .metrics
                    .keys()
                    .take(4)
                    .map(String::as_str)
                    .collect::<Vec<_>>()
                    .join(", ");
                let dataset = run.dataset.as_deref().unwrap_or("an unspecified dataset");
                reason = if metrics.is_empty() {
                    format!(
                        "The latest completed run, {}, reports no metrics.",
                        run.name
                    )
                } else {
                    format!(
                        "The latest completed run, {}, reports {metrics} on {dataset}.",
                        run.name
                    )
                };
                evidence.push(run.file.clone());
            }
        }
        if reason.is_empty() {
            reason = "The production contract requests target-scale validation.".into();
        }
        brief.finding("Production readiness", format!("{reason} The reviewed records do not establish deployment readiness. Target workload and load-test evidence are needed to judge that claim."), "inferred", evidence.clone());
        brief.recommend("verify-scale", "Review target-scale evidence", &reason, evidence,
            "Establish which production claims the measurements support.",
            "Link workload size, latency, throughput, memory, cost and rollback evidence to the agreed targets.");
    }
    if ui {
        let mut evidence = vec![crate::harness::FILE_NAME.into()];
        let reason = if let Some(event) = project
            .events
            .iter()
            .rev()
            .find(|e| matches!(e.kind, EventKind::Progress | EventKind::Release))
        {
            evidence.extend(links(&event.source));
            format!(
                "The design workflow requests rendered evidence. Latest recorded change: {}",
                event.title
            )
        } else {
            "The UI module requests a rendered journey and keyboard validation.".into()
        };
        let acceptance = criterion.map_or_else(|| "Link a capture of the affected journey and its keyboard and narrow-layout checks.".to_owned(),
            |text| format!("Check “{text}” in the rendered application and attach the journey, keyboard and narrow-layout results."));
        brief.recommend(
            "validate-journey",
            "Check the rendered user journey",
            &reason,
            evidence,
            "Let a reviewer verify what a user can actually do.",
            &acceptance,
        );
    }
    if brief.comparison_finding.is_some()
        && let Some(
            HarnessReport::Proposed { objective, .. } | HarnessReport::Approved { objective, .. },
        ) = &project.harness
        && let Some(contract) = brief.findings.first_mut()
    {
        contract.detail = format!("{authority} objective: {objective}. {}", contract.detail);
    }
    if let Some(record) = approved
        && record.draft != super::runtime::Draft::Matches
    {
        // A modified or missing portable file cannot substantiate the approved terms.
        for finding in &mut brief.findings {
            if finding
                .evidence
                .iter()
                .any(|e| e == crate::harness::FILE_NAME)
            {
                finding.evidence.retain(|e| e != crate::harness::FILE_NAME);
                finding
                    .source_id
                    .get_or_insert_with(|| record.revision.clone());
            }
        }
        // Only the recommendation about the drift itself may cite the changed file:
        // it is the one thing the file now supports.
        brief.recommendations.retain(|r| {
            r.id.starts_with("review-changed-proposal-")
                || !r.evidence.iter().any(|e| e == crate::harness::FILE_NAME)
        });
    }
    brief.recommendations.sort_by_key(|r| r.priority != "high");
    brief.recommendations.truncate(5);
    brief
}

fn describe_runtime(brief: &mut Brief, record: &super::runtime::Approved) {
    brief.approval_record_digest = Some(record.record_digest.clone());
    if let Some(event) = record.recent_coordination.last() {
        let lead = record.lead.as_deref().map_or_else(
            || "No transfer of leadership has been recorded.".to_string(),
            |p| format!("Recorded lead: {p}."),
        );
        let available: Vec<_> = record
            .provider_availability
            .iter()
            .map(|(p, state)| format!("{p} {state}"))
            .collect();
        let providers = if available.is_empty() {
            String::new()
        } else {
            format!(" Operator-reported availability: {}.", available.join(", "))
        };
        let detail = match &event.change {
            super::runtime::CoordinationChange::Transfer { .. } => format!(
                "{lead}{providers} Transfer reason: {}",
                super::sentence(&event.reason)
            ),
            _ => format!(
                "{lead}{providers} Latest report: {}. {}",
                event.change,
                super::sentence(&event.reason)
            ),
        };
        brief.finding(
            "Leadership and providers",
            detail,
            "operator recorded",
            Vec::new(),
        );
        brief.findings.last_mut().unwrap().source_id = Some(format!("Receipt {}", event.request));
        brief.latest_evidence_at = brief.latest_evidence_at.max(Some(event.recorded_at));
    }
    if let Some(signal) = &record.recurring_finding {
        // A gate is a sentence of its own: its closing stop ends ours too.
        let stop = if signal.gate.ends_with(['.', '!', '?']) {
            ""
        } else {
            "."
        };
        let detail = format!(
            "Independent reviewers requested changes on {} separate tasks at the gate “{}”{stop}",
            signal.tasks, signal.gate
        );
        let short = short_revision(&record.revision);
        let receipts = signal
            .examples
            .keys()
            .cloned()
            .collect::<Vec<_>>()
            .join(", ");
        let evidence: Vec<_> = signal
            .examples
            .values()
            .cloned()
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .collect();
        brief.finding(
            "Repeated review findings",
            detail.clone(),
            "review receipts",
            evidence.clone(),
        );
        brief.findings.last_mut().unwrap().source_id =
            Some(format!("Revision {short} · receipts {receipts}"));
        brief.recommend(
            "review-recurring-finding", "Investigate a repeated review finding",
            &format!("{detail} Review receipts on revision {short} include {receipts}."),
            evidence, "Identify a check that could reduce repeat corrections.",
            "Compare the cited findings and record whether a targeted earlier check is justified, while preserving the approved gate.",
        );
    }
    for outcome in record.recent_outcomes.iter().take(2) {
        let detail = format!(
            "The operator accepted “{}” for its pinned revision. This receipt records the evidence at acceptance. Current artifact contents require revalidation.",
            outcome.title
        );
        brief.finding(
            "Historical outcome acceptance",
            detail,
            "operator recorded",
            outcome.paths(),
        );
        brief.findings.last_mut().unwrap().source_id = Some(format!(
            "{} / {} / {}",
            outcome.task, outcome.revision, outcome.accepted_at
        ));
        brief.latest_evidence_at = brief.latest_evidence_at.max(Some(outcome.accepted_at));
    }
}

fn science(brief: &mut Brief, research: &Research) {
    let runs = &research.runs;
    if runs.is_empty() {
        let evidence = if research.reference.is_empty() {
            Vec::new()
        } else {
            vec![super::REFERENCE.into()]
        };
        let detail = if research.reference.is_empty() {
            "Compass has no local result records or published reference rows.".to_owned()
        } else {
            format!(
                "The reference table contains {} published rows. Compass has no local run results with which to compare them.",
                research.reference.len()
            )
        };
        brief.finding("Experiment evidence", detail, "unavailable", evidence);
        return;
    }
    let completed = runs.iter().filter(|r| r.completed()).count();
    let failed = runs
        .iter()
        .filter(|r| r.status == Some(RunStatus::Failed))
        .count();
    let running = runs
        .iter()
        .filter(|r| r.status == Some(RunStatus::Running))
        .count();
    let measured = runs
        .iter()
        .filter(|r| r.completed() && !r.metrics.is_empty())
        .count();
    let inferred = runs.iter().filter(|r| r.status_inferred).count();
    let declared_executed = runs
        .iter()
        .filter(|r| {
            !r.status_inferred
                && matches!(
                    r.status,
                    Some(RunStatus::Running | RunStatus::Failed | RunStatus::Finished)
                )
        })
        .count();
    let evidence: Vec<_> = runs.iter().map(|r| r.file.clone()).collect();
    brief.finding("Experiment evidence", format!("{} recorded runs. Explicit statuses indicate {declared_executed} executed. Compass lists {completed} completed, {failed} failed and {running} running, with {inferred} lifecycle states inferred from timestamps or progress. {measured} completed runs report metrics. Independent scientific validity is unverified.", runs.len()),
        "recorded", evidence);
    // Compare the latest explicitly designated, completed candidate. Alphabetical
    // order breaks timestamp ties; a metric is never selected by its performance.
    let candidate = runs
        .iter()
        .filter(|r| !r.status_inferred && r.completed() && r.role.as_deref() == Some("candidate"))
        .max_by_key(|r| (r.finished.unwrap_or(r.at), &r.folder));
    if let Some(run) = candidate {
        let latest = run.finished.unwrap_or(run.at);
        let tied = runs
            .iter()
            .filter(|r| {
                !r.status_inferred
                    && r.completed()
                    && r.role.as_deref() == Some("candidate")
                    && r.finished.unwrap_or(r.at) == latest
            })
            .collect::<Vec<_>>();
        if tied.len() > 1 {
            let evidence = tied.into_iter().map(|r| r.file.clone()).collect();
            brief.finding("Candidate selection", "Multiple completed candidates share the latest recorded time. The comparison needs an explicit choice.".into(), "unavailable", evidence);
        } else {
            compare_candidate(brief, research, run);
        }
    } else if !runs.is_empty() {
        let reference = runs.iter().max_by_key(|r| (r.at, &r.folder)).unwrap();
        brief.recommend("identify-candidate", "Identify the candidate and evaluation protocol",
            "The records contain no successfully completed run explicitly identified as the candidate.",
            vec![reference.file.clone()], "Make the next comparison traceable.",
            "Identify the candidate, its dataset, evaluation protocol and primary metric before comparing results.");
    }
}

/// Report relative differences only for metrics with a known direction and a
/// meaningful zero. Unrecognized scores, signed values, and zero denominators
/// still get their measured point estimates.
fn relative_difference(metric: &str, value: f64, baseline: f64) -> Option<String> {
    let metric = metric.to_ascii_lowercase();
    let name = match metric.split_once('@') {
        Some((metric, cutoff)) if cutoff.parse::<usize>().is_ok_and(|n| n > 0) => metric,
        None => metric.as_str(),
        _ => return None,
    };
    let ratio = match name {
        "recall" | "precision" | "accuracy" | "error_rate" | "wer" => {
            (0.0..=1.0).contains(&value) && (0.0..=1.0).contains(&baseline)
        }
        "latency_ms" | "throughput" | "throughput_qps" | "memory_bytes" | "elapsed_seconds" => {
            value >= 0.0
        }
        _ => false,
    };
    if !ratio || baseline <= 0.0 || value == baseline {
        return None;
    }
    let percent = ((value - baseline) / baseline).abs() * 100.0;
    if !percent.is_finite() {
        return None;
    }
    let magnitude = if percent < 0.1 {
        "less than 0.1%".into()
    } else {
        format!("{percent:.1}%")
    };
    Some(format!(
        "{magnitude} {}",
        if value > baseline { "higher" } else { "lower" }
    ))
}

fn compare_candidate(brief: &mut Brief, research: &Research, candidate: &Run) {
    let metric = candidate
        .primary_metric
        .as_deref()
        .filter(|s| !s.trim().is_empty());
    let measurement = metric.and_then(|m| {
        candidate
            .metrics
            .get(m)
            .copied()
            .filter(|v| v.is_finite())
            .map(|v| (m, v))
    });
    let dataset = candidate
        .dataset
        .as_deref()
        .filter(|s| !s.trim().is_empty());
    let protocol = candidate
        .evaluation_protocol
        .as_deref()
        .filter(|s| !s.trim().is_empty());
    let mut evidence = vec![candidate.file.clone()];
    let mut detail = format!("{} is the recorded candidate.", candidate.name);
    let mut comparisons = Vec::new();
    let mut ambiguous = Vec::new();
    if let (Some((metric, value)), Some(dataset), Some(protocol)) = (measurement, dataset, protocol)
    {
        detail = format!(
            "The recorded dataset is {dataset}. The comparison uses {protocol} and the candidate's declared primary metric."
        );
        let mut baseline = None;

        let row = |role: &str, name: &str, value: f64, file: &str| Comparison {
            role: role.into(),
            name: name.into(),
            dataset: dataset.into(),
            protocol: protocol.into(),
            metric: metric.into(),
            value: value.to_string(),
            evidence: file.into(),
        };
        for (role, label) in [
            ("baseline", "Local baseline"),
            ("reproduced_baseline", "Reproduced baseline"),
            ("previous_best", "Designated previous best"),
        ] {
            let peers: Vec<_> = research
                .runs
                .iter()
                .filter(|r| {
                    !r.status_inferred
                        && r.completed()
                        && r.role.as_deref() == Some(role)
                        && r.dataset == candidate.dataset
                        && r.evaluation_protocol == candidate.evaluation_protocol
                        && r.metrics.get(metric).is_some_and(|v| v.is_finite())
                })
                .collect();
            if let [peer] = peers.as_slice() {
                // Prefer a reproduced baseline, then a local baseline, to interpret the difference.
                if baseline.is_none() || role == "reproduced_baseline" {
                    baseline = Some((peer.name.as_str(), peer.metrics[metric], label));
                }
                evidence.push(peer.file.clone());
                comparisons.push(row(label, &peer.name, peer.metrics[metric], &peer.file));
            } else if peers.len() > 1 {
                ambiguous.push(label);
            }
        }
        let published: Vec<_> = research
            .reference
            .iter()
            .filter(|r| {
                !r.source.trim().is_empty()
                    && r.dataset == candidate.dataset
                    && r.evaluation_protocol == candidate.evaluation_protocol
                    && r.metrics.get(metric).is_some_and(|v| v.is_finite())
            })
            .collect();
        if let [reference] = published.as_slice() {
            detail.push_str(&format!(
                " The published comparison cites {}.",
                reference.source
            ));
            if baseline.is_none() {
                baseline = Some((
                    reference.name.as_str(),
                    reference.metrics[metric],
                    "published reference",
                ));
            }
            evidence.push(super::REFERENCE.into());
            comparisons.push(row(
                "Published reference",
                &reference.name,
                reference.metrics[metric],
                super::REFERENCE,
            ));
        } else if published.len() > 1 {
            ambiguous.push("Published reference");
        }
        if let Some((name, base, label)) = baseline {
            let comparison = relative_difference(metric, value, base).map_or_else(
                || format!("versus {base} for {name} ({})", label.to_ascii_lowercase()),
                |change| {
                    format!(
                        "{change} relative to {name}’s {base} ({})",
                        label.to_ascii_lowercase()
                    )
                },
            );
            let interval = candidate.primary_metric_ci.as_ref().filter(|ci| {
                ci.metric == metric
                    && ci.level > 0.0
                    && ci.level < 1.0
                    && ci.lower.is_finite()
                    && ci.upper.is_finite()
                    && ci.lower <= value
                    && value <= ci.upper
            });
            let uncertainty = interval.map_or_else(
                || "Uncertainty in the difference is unreported.".into(),
                |ci| format!("The candidate reports a {:.1}% confidence interval of {}–{} (uncertainty in the difference is unreported).", ci.level * 100.0, ci.lower, ci.upper)
            );
            brief.summary = format!(
                "{} reports {metric} {value} on {dataset}, {comparison}. {uncertainty}",
                candidate.name
            );
            comparisons.push(row("Candidate", &candidate.name, value, &candidate.file));
        }
    }
    if !ambiguous.is_empty() {
        detail.push_str(&format!(
            " Multiple matching records need disambiguation for {}.",
            ambiguous.join(", ")
        ));
    }
    if comparisons.is_empty() {
        detail.push_str(" A comparable reference has not been established.");
        brief.recommend("review-protocol", "Establish a comparable baseline",
            "The candidate lacks a unique completed or published comparison under the same documented protocol.",
            evidence.clone(), "Make differences in the primary metric interpretable.",
            "Verify matching dataset, evaluation protocol and primary metric and link the baseline's results or citation.");
    } else {
        detail.push_str(" The shared protocol permits comparing the reported scores. It does not isolate a cause for the difference.");
        brief.recommend("check-seed-variation", "Check variation across paired seeds",
            &format!("The recorded scores for {} lack uncertainty for the difference under the same protocol.", candidate.name),
            evidence.clone(), "Determine how reproducible the observed difference is.",
            "Define the seed set and paired analysis in advance. Confirm compute authorization before running, then report every repeat and an interval for the difference.");
        brief.comparison_finding = Some(brief.findings.len());
    }
    brief.comparisons = comparisons;
    brief.finding("Candidate and comparisons", detail, "recorded", evidence);
}

fn manuscript(brief: &mut Brief, research: &Research) {
    let Some(file) = &research.paper else {
        brief.finding("Manuscript", "The publication proposal requests a manuscript. Compass has no manuscript evidence yet.".into(),
            "unavailable", vec![crate::harness::FILE_NAME.into()]);
        return;
    };
    let written = research
        .manuscript
        .iter()
        .filter(|s| s.state() == SectionState::Written)
        .count();
    let mut detail = format!(
        "{written} of {} manuscript sections meet the recorded text-length and draft-marker checks. Scientific substantiation and peer review remain unverified.",
        research.manuscript.len()
    );
    if let Some(gap) = research.out_of_date.first() {
        detail.push(' ');
        detail.push_str(gap);
    }
    let evidence = vec![file.clone()];
    brief.finding("Manuscript", detail, "recorded", evidence.clone());
    if let Some(section) = research
        .manuscript
        .iter()
        .find(|s| s.out_of_date || s.state() != SectionState::Written)
    {
        brief.recommend("review-manuscript", "Review manuscript evidence", &format!("The section “{}” is flagged or still in draft.", section.title), vec![format!("{}:{}", section.file, section.line)],
            "Bring the argument and its evidence into agreement.", "Link the section's claims to a derivation, verified citation or completed experiment and record remaining limitations.");
    }
}

/// A revision ID as people read it: the first 12 of its 64 hex digits, as git shortens a
/// commit. The full ID stays in the JSON and the receipts.
fn short_revision(id: &str) -> &str {
    id.get(..12).unwrap_or(id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::compass::{self, Kind, NewNote, NoteKind, Tracked};
    use serde_json::json;
    use std::{fs, path::Path};

    fn run(root: &Path, id: &str, role: &str, protocol: &str, status: &str, score: f64) {
        let folder = root.join("runs").join(id);
        fs::create_dir_all(&folder).unwrap();
        fs::write(
            folder.join("results.json"),
            json!({
                "name":id, "role":role, "status":status, "dataset":"holdout-v1",
                "evaluation_protocol":protocol, "primary_metric":"accuracy",
                "metrics":{"accuracy":score}
            })
            .to_string(),
        )
        .unwrap();
    }

    #[test]
    fn scientific_brief_uses_only_compatible_results_and_separates_deliverables() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let proposal = crate::harness::preview(
            "Evaluate retrieval",
            &["production"],
            &["Meet the target scale"],
            None,
        )
        .unwrap();
        crate::harness::save(root, &proposal).unwrap();
        run(root, "A", "candidate", "protocol-v1", "done", 0.81);
        run(
            root,
            "B",
            "reproduced_baseline",
            "protocol-v1",
            "done",
            0.79,
        );
        run(
            root,
            "wrong-split",
            "previous_best",
            "protocol-v2",
            "done",
            0.99,
        );
        run(
            root,
            "crashed",
            "previous_best",
            "protocol-v1",
            "failed",
            0.98,
        );
        run(root, "pending", "baseline", "protocol-v1", "queued", 1.0);
        fs::write(
            root.join("runs/reference.json"),
            json!([{
                "name":"Published method", "source":"Table 2", "dataset":"holdout-v1",
                "evaluation_protocol":"protocol-v1","metrics":{"accuracy":0.76}
            }])
            .to_string(),
        )
        .unwrap();
        fs::create_dir(root.join("paper")).unwrap();
        fs::write(
            root.join("paper/main.tex"),
            "\\section{Method}\nTODO evidence",
        )
        .unwrap();
        let tracked = Tracked::new(root, Kind::Research);
        let mut cache = compass::Cache::new();
        let first = read(&cache.read(&tracked, 10000));
        let comparison = first
            .findings
            .iter()
            .find(|f| f.title == "Candidate and comparisons")
            .unwrap();
        assert!(
            first.summary.contains("accuracy 0.81")
                && first.summary.contains("2.5% higher relative to B’s 0.79")
        );
        assert!(
            first
                .summary
                .contains("Uncertainty in the difference is unreported")
        );
        assert!(comparison.detail.contains("Table 2") && !comparison.detail.contains("0.81"));
        assert_eq!(
            &first.findings[first.comparison_finding.unwrap()],
            comparison
        );
        assert!(
            first
                .recommendations
                .iter()
                .any(|r| r.id.starts_with("check-seed-variation-")
                    && r.acceptance[0].contains("compute authorization"))
        );
        assert_eq!(
            first
                .comparisons
                .iter()
                .map(|r| r.role.as_str())
                .collect::<Vec<_>>(),
            ["Reproduced baseline", "Published reference", "Candidate"]
        );
        assert!(first.comparisons.iter().all(|r| r.dataset == "holdout-v1"
            && r.protocol == "protocol-v1"
            && r.metric == "accuracy"));
        assert!(!comparison.detail.contains("0.99") && !comparison.detail.contains("0.98"));
        assert!(
            !comparison
                .evidence
                .iter()
                .any(|e| e.contains("wrong-split") || e.contains("crashed"))
        );
        assert!(first.findings.iter().any(|f| {
            f.detail
                .contains("4 executed. Compass lists 3 completed, 1 failed")
        }));
        assert!(
            first
                .recommendations
                .iter()
                .any(|r| r.id.starts_with("verify-scale-"))
        );
        assert!(!first.findings.iter().any(|f| f.title == "Manuscript"));
        let result = root.join("runs/A/results.json");
        let mut measured: serde_json::Value =
            serde_json::from_slice(&fs::read(&result).unwrap()).unwrap();
        measured["primary_metric_ci"] =
            json!({"metric":"accuracy", "level":0.95, "lower":0.72, "upper":0.85});
        fs::write(&result, measured.to_string()).unwrap();
        let with_interval = read(&cache.read(&tracked, 10000));
        assert!(
            with_interval
                .summary
                .contains("95.0% confidence interval of 0.72–0.85")
        );
        assert!(
            with_interval
                .summary
                .contains("uncertainty in the difference is unreported")
        );
        assert_eq!(
            relative_difference("recall@10", 0.43, 0.41).as_deref(),
            Some("4.9% higher")
        );
        assert_eq!(
            relative_difference("latency_ms", 8.0, 10.0).as_deref(),
            Some("20.0% lower")
        );
        assert!(relative_difference("temperature_c", 22.0, 11.0).is_none());
        assert!(relative_difference("accuracy", 0.5, 0.0).is_none());
        let publication =
            crate::harness::preview("Write the paper", &["publication"], &[], None).unwrap();
        fs::write(
            root.join(crate::harness::FILE_NAME),
            serde_json::to_string(&publication).unwrap(),
        )
        .unwrap();
        let second = read(&cache.read(&tracked, 10000));
        assert!(
            second
                .findings
                .iter()
                .any(|f| f.detail.contains("Proposed objective: Write the paper"))
        );
        assert!(second.findings.iter().any(|f| f.title == "Manuscript"));
        assert!(
            !second
                .recommendations
                .iter()
                .any(|r| r.id.starts_with("verify-scale-"))
        );
        let again = read(&cache.read(&tracked, 10000));
        assert_eq!(second, again);
        fs::write(
            root.join("paper/main.tex"),
            "\\section{Limitations and bias}\nTODO verify the assumptions",
        )
        .unwrap();
        let changed = read(&cache.read(&tracked, 10000));
        let manuscript_action = |b: &Brief| {
            b.recommendations
                .iter()
                .find(|r| r.id.starts_with("review-manuscript-"))
                .unwrap()
                .id
                .clone()
        };
        assert_ne!(manuscript_action(&second), manuscript_action(&changed));
    }

    #[test]
    fn engineering_brief_keeps_agent_claims_and_confirmed_decisions_distinct() {
        let dir = tempfile::tempdir().unwrap();
        let tracked = Tracked::new(dir.path(), Kind::Product);
        let id = compass::note(
            dir.path(),
            NoteKind::Paused,
            NewNote {
                title: "Defer rollout".into(),
                why: "The integration run is missing.".into(),
                by: "worker".into(),
                ..NewNote::default()
            },
        )
        .unwrap();
        fs::write(
            dir.path().join("PLAN.md"),
            "# Plan\n\n## Scope\n\nDeliver accurate receipts offline.",
        )
        .unwrap();
        let test_file = dir.path().join(TASK_LOG);
        fs::write(&test_file, "{\"kind\":\"test\",\"at\":1000,\"session\":\"developer\",\"command\":\"private command\",\"passed\":false,\"output\":\"sensitive transcript\"}\n").unwrap();
        let mut cache = compass::Cache::new();
        let first = read(&cache.read(&tracked, 10000));
        assert!(
            first
                .findings
                .iter()
                .any(|f| f.detail == "Deliver accurate receipts offline.")
        );
        let validation = first
            .findings
            .iter()
            .find(|f| f.title == "Validation evidence")
            .unwrap();
        assert_eq!(validation.source_id.as_deref(), Some("test@1000"));
        assert!(validation.detail.contains("failed"));
        assert!(
            !serde_json::to_string(&first)
                .unwrap()
                .contains("private command")
        );
        let decision = first
            .findings
            .iter()
            .find(|f| f.title == "Deferred or reconsidered work")
            .unwrap();
        assert_eq!(decision.provenance, "unconfirmed");
        assert!(decision.detail.contains("integration run"));
        assert_eq!(decision.evidence, [compass::LOG]);
        let rec = first
            .recommendations
            .iter()
            .find(|r| r.id.starts_with(&format!("review-note-{id}-")))
            .unwrap();
        assert!(!rec.acceptance.is_empty() && !rec.evidence.is_empty());
        compass::confirm(dir.path(), &id).unwrap();
        let second = read(&cache.read(&tracked, 10000));
        assert!(
            second
                .findings
                .iter()
                .any(|f| f.title == "Deferred or reconsidered work" && f.provenance == "recorded")
        );
        assert!(!second.recommendations.iter().any(|r| r.id == rec.id));
    }
}
