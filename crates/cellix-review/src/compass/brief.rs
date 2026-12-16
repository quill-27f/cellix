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
    /// The evidence an agent's summary may cite, by id: each a short statement read from
    /// the project, carrying every number a summary may repeat. Only what changes the
    /// story is here (not to-do counts, a running run's metrics or a test's time), so the
    /// revision they make moves on meaningful evidence alone.
    pub facts: Vec<Fact>,
}

/// One citable statement of evidence.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Fact {
    pub id: String,
    pub text: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub links: Vec<String>,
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
    /// A stable name for it, from its title: what a summary cites it by.
    pub id: String,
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
            id: slug(title),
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

/// A stable id from a title: "Decisions and trade-offs" is `decisions-and-trade-offs`.
fn slug(title: &str) -> String {
    let mut out = String::new();
    for ch in title.chars() {
        if ch.is_alphanumeric() {
            out.extend(ch.to_lowercase());
        } else if !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
    }
    out.trim_end_matches('-').chars().take(60).collect()
}

/// `yyyy-mm-dd` of a time in milliseconds, in UTC.
pub fn ymd(at: u64) -> String {
    let days = (at / super::DAY) as i64;
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}")
}

/// Whether some words read as a person's sentence, fit to quote in a summary: short, and
/// not a commit subject's shorthand ("Docs(reviews): …"), ids, hashes or paths.
pub fn readable(text: &str) -> bool {
    let text = text.trim();
    if text.is_empty() || text.chars().count() > 140 {
        return false;
    }
    // A conventional commit's type and scope: `fix:`, `docs(reviews):`, `feat!:`.
    let head = text.split_whitespace().next().unwrap_or("");
    if let Some(kind) = head.strip_suffix(':') {
        let kind = kind.trim_end_matches('!');
        let kind = kind.split('(').next().unwrap_or(kind);
        if !kind.is_empty()
            && kind.chars().all(|c| c.is_ascii_alphabetic())
            && (head.contains('(') || head.chars().all(|c| !c.is_uppercase()))
        {
            return false;
        }
    }
    if text.matches(['(', ';', '—', '|']).count() > 1 {
        return false;
    }
    !text.split_whitespace().any(looks_like_id)
}

/// A hash, a long hex id or a path: evidence, not words. (`recall@10` is a metric's name.)
pub fn looks_like_id(word: &str) -> bool {
    let word = word.trim_matches(|c: char| !c.is_alphanumeric());
    let hex = word.len() >= 7
        && word.chars().all(|c| c.is_ascii_hexdigit())
        && word.chars().any(|c| c.is_ascii_digit())
        && word.chars().any(|c| c.is_ascii_alphabetic());
    let path = word.contains('/') && word.contains('.');
    hex || path || word.contains("::")
}

/// One event as a summary sentence: its title, its reason, and its day.
fn told(event: &Event) -> String {
    let mut text = super::sentence(&event.title);
    let why = if event.why.is_empty() {
        &event.plain
    } else {
        &event.why
    };
    if !why.is_empty() {
        text.push(' ');
        text.push_str(&super::sentence(why));
    }
    format!("on {}: {text}", ymd(event.at))
}

fn plural(n: usize, one: &str, many: &str) -> String {
    if n == 1 {
        format!("1 {one}")
    } else {
        format!("{n} {many}")
    }
}

/// What shipped, or how far the progress file has got: the count and the latest few in
/// plain words, not the last entry copied out.
fn shipped(brief: &mut Brief, project: &Project) {
    let events: Vec<&Event> = project
        .events
        .iter()
        .rev()
        .filter(|e| {
            matches!(
                e.kind,
                EventKind::Milestone | EventKind::Release | EventKind::Progress
            )
        })
        .collect();
    if events.is_empty() {
        return;
    }
    let mut evidence = Vec::new();
    for event in events.iter().take(3) {
        for link in links(&event.source) {
            if !evidence.contains(&link) {
                evidence.push(link);
            }
        }
    }
    let sources: Vec<&str> = events
        .iter()
        .take(3)
        .map(|e| e.source.reference.as_str())
        .collect();
    let releases = &project.releases;
    let (title, detail) = if let Some(latest) = releases.last() {
        let recent: Vec<String> = releases
            .iter()
            .rev()
            .take(3)
            .map(|r| {
                let summary = super::sentence(&r.summary);
                if readable(&summary) {
                    format!("{} ({}): {summary}", r.version, ymd(r.at))
                } else {
                    format!("{} ({}).", r.version, ymd(r.at))
                }
            })
            .collect();
        let lead = if releases.len() == 1 {
            "One release:".to_string()
        } else {
            format!(
                "{} releases, from {} to {}. The latest:",
                releases.len(),
                releases[0].version,
                latest.version
            )
        };
        ("What shipped", format!("{lead} {}", recent.join(" ")))
    } else {
        let n = events.len();
        let latest = events[0];
        let mut detail = format!(
            "{} recorded, the latest on {}.",
            plural(n, "progress entry", "progress entries"),
            ymd(latest.at)
        );
        let quoted: Vec<String> = events
            .iter()
            .take(2)
            .filter(|e| readable(&e.title))
            .map(|e| told(e))
            .collect();
        if quoted.is_empty() {
            // Entries written as commit shorthand say nothing a reader can use here: the
            // count stays in the headline and the facts, the entries in their file.
            return;
        }
        detail.push_str(" Recent, ");
        detail.push_str(&quoted.join(" And "));
        ("Progress", detail)
    };
    brief.finding(title, detail, "recorded", evidence);
    brief.findings.last_mut().unwrap().source_id = Some(sources.join(" · "));
}

/// Decisions of one family, counted, with the latest two told with their reasons.
fn grouped(brief: &mut Brief, project: &Project, title: &str, kinds: &[EventKind]) {
    let events: Vec<&Event> = project
        .events
        .iter()
        .rev()
        .filter(|e| kinds.contains(&e.kind))
        .collect();
    let Some(latest) = events.first() else {
        return;
    };
    let n = events.len();
    let lead = if kinds.contains(&EventKind::Dropped) {
        format!(
            "{} dropped, reversed or paused.",
            plural(n, "approach was", "approaches were")
        )
    } else {
        format!(
            "{} on record.",
            plural(
                n,
                "decision or change of plan is",
                "decisions and changes of plan are"
            )
        )
    };
    let mut detail = format!("{lead} The latest, {}", told(latest));
    if let Some(before) = events.get(1) {
        detail.push_str(&format!(" Before it, {}", told(before)));
    }
    let unconfirmed = events.iter().filter(|e| !e.confirmed).count();
    let provenance = match unconfirmed {
        0 => "recorded".to_string(),
        u if u == n => "unconfirmed".to_string(),
        u => format!("{u} of {n} unconfirmed"),
    };
    let mut evidence = Vec::new();
    for event in events.iter().take(2) {
        for link in links(&event.source) {
            if !evidence.contains(&link) {
                evidence.push(link);
            }
        }
    }
    let sources: Vec<&str> = events
        .iter()
        .take(2)
        .map(|e| e.source.reference.as_str())
        .collect();
    brief.finding(title, detail, &provenance, evidence);
    brief.findings.last_mut().unwrap().source_id = Some(sources.join(" · "));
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
    shipped(&mut brief, project);
    grouped(
        &mut brief,
        project,
        "Decisions and trade-offs",
        &[EventKind::Decision, EventKind::Change, EventKind::Added],
    );
    grouped(
        &mut brief,
        project,
        "Not pursued",
        &[EventKind::Reversed, EventKind::Paused, EventKind::Dropped],
    );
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
    if let Some((at, passed)) = project.engineering.check {
        let outcome = if passed { "passed" } else { "failed" };
        let path = vec![TASK_LOG.into()];
        brief.finding("Validation", format!("The latest structured test in the task log {outcome}. That is one run of the tests: accepting the broader work still needs evidence against its criteria."), "recorded", path.clone());
        brief.findings.last_mut().unwrap().source_id = Some(format!("test@{at}"));
        if !passed {
            brief.recommend("recheck-failure", "Investigate the recorded test failure", &format!("The test recorded on {} failed.", ymd(at)), path,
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
        brief.finding("Work remaining", format!("The shared list records {}, including {} urgent. Individual tasks still need evidence against their acceptance criteria.", plural(project.todos.open, "open item", "open items"), project.todos.urgent), "recorded", path);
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
    let before_science = brief.summary.clone();
    if let Some(research) = &project.research {
        science(&mut brief, research);
        standing(&mut brief, research);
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
    let comparison = (brief.summary != before_science).then(|| brief.summary.clone());
    let objective = match &project.harness {
        Some(
            HarnessReport::Proposed { objective, .. } | HarnessReport::Approved { objective, .. },
        ) => Some(format!(
            "{authority} objective: {}",
            super::sentence(objective)
        )),
        _ => None,
    };
    brief.facts = facts(project, &brief, comparison.as_deref());
    brief.summary = headline(project, objective, comparison);
    brief
}

/// Where the project stands, in a few sentences built from its evidence: its objective
/// where one is set, what it has shipped or how far its experiments have got, the
/// comparison that matters, and how much was decided. Never a commit subject or a
/// progress line copied out: those stay in the findings and their evidence.
fn headline(project: &Project, objective: Option<String>, comparison: Option<String>) -> String {
    let name = &project.name;
    let mut parts: Vec<String> = objective.into_iter().collect();
    let science_first = project
        .research
        .as_ref()
        .is_some_and(|r| !r.runs.is_empty());
    let activity_at = parts.len();
    if let Some(latest) = project.releases.last() {
        let n = project.releases.len();
        let summary = super::sentence(&latest.summary);
        let what = if readable(&summary) {
            format!(": {summary}")
        } else {
            ".".to_string()
        };
        parts.push(if n == 1 {
            format!(
                "{name} has shipped one release, {} ({}){what}",
                latest.version,
                ymd(latest.at)
            )
        } else {
            format!(
                "{name} has shipped {n} releases; the latest is {} ({}){what}",
                latest.version,
                ymd(latest.at)
            )
        });
    } else if let Some(latest) = project
        .events
        .iter()
        .rev()
        .find(|e| matches!(e.kind, EventKind::Progress | EventKind::Milestone))
    {
        let n = project
            .events
            .iter()
            .filter(|e| matches!(e.kind, EventKind::Progress | EventKind::Milestone))
            .count();
        parts.push(format!(
            "{name} has {} recorded, the latest on {}.",
            plural(n, "progress entry", "progress entries"),
            ymd(latest.at)
        ));
    } else if let Some(latest) = project.commit_times.first() {
        parts.push(format!(
            "{name} has {}, the latest on {}, and no release or progress file yet.",
            plural(project.commit_times.len(), "commit", "commits"),
            ymd(*latest)
        ));
    }
    let had_activity = parts.len() > activity_at;
    if let Some(research) = &project.research {
        let runs = &research.runs;
        if runs.is_empty() {
            if !research.reference.is_empty() {
                parts.push(format!(
                    "No local runs are recorded yet; the reference table holds {} published rows.",
                    research.reference.len()
                ));
            }
        } else {
            let completed = runs.iter().filter(|r| r.completed()).count();
            let failed = runs
                .iter()
                .filter(|r| r.status == Some(RunStatus::Failed))
                .count();
            let going = runs.iter().filter(|r| r.going()).count();
            let mut counts = vec![format!("{completed} completed")];
            if failed > 0 {
                counts.push(format!("{failed} failed"));
            }
            if going > 0 {
                counts.push(format!("{going} still running or queued"));
            }
            let last = counts.pop().unwrap_or_default();
            let counts = if counts.is_empty() {
                last
            } else {
                format!("{} and {last}", counts.join(", "))
            };
            parts.push(format!(
                "{}: {counts}.",
                plural(runs.len(), "run is recorded", "runs are recorded")
            ));
            match &comparison {
                Some(text) => parts.push(text.clone()),
                None => parts.push(
                    "No completed candidate has a comparable baseline yet, so no result is compared."
                        .into(),
                ),
            }
        }
    } else if let Some(text) = comparison {
        parts.push(text);
    }
    if science_first && had_activity && parts.len() > activity_at + 1 {
        // A research project leads with its runs: what shipped or was logged comes after.
        let mut activity = parts.remove(activity_at);
        if let Some(rest) = activity.strip_prefix(&format!("{name} has ")) {
            activity = super::sentence(rest);
        }
        if activity.starts_with(name.as_str()) && !parts[activity_at].starts_with(name.as_str()) {
            parts[activity_at] = format!("{name}: {}", parts[activity_at]);
        }
        parts.push(activity);
    }
    let kept = project
        .events
        .iter()
        .filter(|e| {
            matches!(
                e.kind,
                EventKind::Decision | EventKind::Change | EventKind::Added
            )
        })
        .count();
    let dropped = project
        .events
        .iter()
        .filter(|e| {
            matches!(
                e.kind,
                EventKind::Reversed | EventKind::Dropped | EventKind::Paused
            )
        })
        .count();
    let open = project.decisions.iter().filter(|d| d.open).count();
    let mut said = Vec::new();
    if kept > 0 {
        said.push(plural(
            kept,
            "decision or change of plan is on record",
            "decisions and changes of plan are on record",
        ));
    }
    if dropped > 0 {
        said.push(plural(
            dropped,
            "approach was dropped, reversed or paused",
            "approaches were dropped, reversed or paused",
        ));
    }
    if open > 0 {
        said.push(plural(open, "question is open", "questions are open"));
    }
    if !said.is_empty() {
        let last = said.pop().unwrap_or_default();
        let text = if said.is_empty() {
            last
        } else {
            format!("{}, and {last}", said.join(", "))
        };
        parts.push(super::sentence(&text));
    }
    let only_objective = parts.len() == 1 && project.harness.is_some();
    if parts.is_empty() || only_objective {
        // Nothing to count yet: what the record says, as the project's map has it.
        let stands = project.where_it_stands.trim();
        if !stands.is_empty() && !parts.iter().any(|p| p.contains(stands)) {
            parts.push(stands.to_string());
        }
    }
    if parts.is_empty() {
        return "Nothing recorded yet.".into();
    }
    parts.join(" ")
}

/// The citable evidence: the headline and each finding, then the records behind them (the
/// latest releases, decisions and progress, each run and published row) by stable ids. To-do
/// counts, a test's time and a running run's numbers stay out, so that routine work doesn't
/// make a summary stale.
fn facts(project: &Project, brief: &Brief, comparison: Option<&str>) -> Vec<Fact> {
    let count = |kinds: &[EventKind]| {
        project
            .events
            .iter()
            .filter(|e| kinds.contains(&e.kind))
            .count()
    };
    let mut counts = vec![
        format!(
            "{} is a {} project",
            project.name,
            match project.kind {
                super::Kind::Product => "product",
                super::Kind::Research => "research",
            }
        ),
        format!("{} releases", project.releases.len()),
        format!(
            "{} progress entries",
            count(&[EventKind::Progress, EventKind::Milestone])
        ),
        format!(
            "{} decisions and changes of plan",
            count(&[EventKind::Decision, EventKind::Change, EventKind::Added])
        ),
        format!(
            "{} approaches dropped, reversed or paused",
            count(&[EventKind::Reversed, EventKind::Dropped, EventKind::Paused])
        ),
        format!(
            "{} open questions",
            project.decisions.iter().filter(|d| d.open).count()
        ),
    ];
    if let Some(research) = &project.research {
        let runs = &research.runs;
        counts.push(format!(
            "{} runs: {} completed, {} failed, {} running or queued, {} without a status",
            runs.len(),
            runs.iter().filter(|r| r.completed()).count(),
            runs.iter()
                .filter(|r| r.status == Some(RunStatus::Failed))
                .count(),
            runs.iter().filter(|r| r.going()).count(),
            runs.iter().filter(|r| r.status.is_none()).count(),
        ));
        counts.push(format!(
            "{} published reference rows",
            research.reference.len()
        ));
    }
    let mut facts = vec![Fact {
        id: "counts".into(),
        text: format!("{}.", counts.join("; ")),
        links: Vec::new(),
    }];
    for finding in &brief.findings {
        if finding.id == "work-remaining" {
            continue;
        }
        facts.push(Fact {
            id: finding.id.clone(),
            text: format!("{}: {}", finding.title, finding.detail),
            links: finding.evidence.clone(),
        });
    }
    if !brief.comparisons.is_empty() {
        let rows: Vec<String> = brief
            .comparisons
            .iter()
            .map(|row| format!("{} {} {} = {}", row.role, row.name, row.metric, row.value))
            .collect();
        let first = &brief.comparisons[0];
        facts.push(Fact {
            id: "comparison".into(),
            text: format!(
                "On {} under {}: {}. {}",
                first.dataset,
                first.protocol,
                rows.join("; "),
                comparison.unwrap_or("")
            )
            .trim_end()
            .to_string(),
            links: brief
                .comparisons
                .iter()
                .map(|r| r.evidence.clone())
                .collect(),
        });
    }
    for release in project.releases.iter().rev().take(10) {
        let summary = super::sentence(&release.summary);
        facts.push(Fact {
            id: format!("release:{}", release.version),
            text: format!(
                "Released {} on {}. {summary}",
                release.version,
                ymd(release.at)
            )
            .trim_end()
            .to_string(),
            links: Vec::new(),
        });
    }
    let mut seen = std::collections::BTreeSet::new();
    for event in project
        .events
        .iter()
        .rev()
        .filter(|e| {
            e.kind.is_change() || matches!(e.kind, EventKind::Progress | EventKind::Milestone)
        })
        .take(40)
    {
        let id = event_id(event);
        if !seen.insert(id.clone()) {
            continue;
        }
        let mut text = format!("{}: {}", ymd(event.at), event.title);
        let why = if event.why.is_empty() {
            &event.plain
        } else {
            &event.why
        };
        if !why.is_empty() {
            text.push_str(" Why: ");
            text.push_str(why);
        }
        facts.push(Fact {
            id,
            text,
            links: links(&event.source),
        });
    }
    for decision in project.decisions.iter().filter(|d| d.open) {
        facts.push(Fact {
            id: format!("open:{}", decision.id),
            text: format!("Open question: {} {}", decision.title, decision.plain)
                .trim_end()
                .to_string(),
            links: Vec::new(),
        });
    }
    if let Some(research) = &project.research {
        let mut runs: Vec<&Run> = research.runs.iter().collect();
        runs.sort_by(|a, b| {
            (b.finished.unwrap_or(b.at), &b.folder).cmp(&(a.finished.unwrap_or(a.at), &a.folder))
        });
        for run in runs.into_iter().take(80) {
            let status = run.status.map_or("no status", |s| s.words());
            let mut text = format!("Run {}: {status}", run.name);
            for (label, value) in [
                ("role", &run.role),
                ("dataset", &run.dataset),
                ("protocol", &run.evaluation_protocol),
                ("primary metric", &run.primary_metric),
            ] {
                if let Some(value) = value {
                    text.push_str(&format!(", {label} {value}"));
                }
            }
            // A running run's numbers move every step: only final ones are evidence.
            if !run.going() && !run.metrics.is_empty() {
                let metrics: Vec<String> = run
                    .metrics
                    .iter()
                    .take(12)
                    .map(|(k, v)| format!("{k} {v}"))
                    .collect();
                text.push_str(&format!("; {}", metrics.join(", ")));
            }
            if !run.note.is_empty() && !run.going() {
                text.push_str(&format!(". Note: {}", super::sentence(&run.note)));
            }
            facts.push(Fact {
                id: format!("run:{}", run.folder),
                text,
                links: vec![run.file.clone()],
            });
        }
        for reference in research.reference.iter().take(40) {
            let metrics: Vec<String> = reference
                .metrics
                .iter()
                .map(|(k, v)| format!("{k} {v}"))
                .collect();
            facts.push(Fact {
                id: format!("published:{}", slug(&reference.name)),
                text: format!(
                    "Published{}: {} on {} under {}: {}",
                    if reference.source.is_empty() {
                        String::new()
                    } else {
                        format!(" in {}", reference.source)
                    },
                    reference.name,
                    reference.dataset.as_deref().unwrap_or("an unnamed dataset"),
                    reference
                        .evaluation_protocol
                        .as_deref()
                        .unwrap_or("an unnamed protocol"),
                    metrics.join(", ")
                ),
                links: vec![super::REFERENCE.into()],
            });
        }
    }
    facts
}

/// An event's citable id, from its source: a note's id, a decision's, a commit's.
fn event_id(event: &Event) -> String {
    let reference = event.source.reference.trim();
    let tail = reference.rsplit(' ').next().unwrap_or(reference);
    let kind = match event.source.kind {
        SourceKind::Note => return format!("note:{}", event.source.reference),
        SourceKind::Decisions => "decision",
        SourceKind::Commit => "commit",
        SourceKind::Tag => "tag",
        SourceKind::Progress | SourceKind::Status => "progress",
        SourceKind::Changelog => "changelog",
        _ => "record",
    };
    if matches!(event.source.kind, SourceKind::Progress | SourceKind::Status) {
        return format!(
            "progress:{}-{}",
            ymd(event.at),
            slug(&event.title).chars().take(24).collect::<String>()
        );
    }
    format!("{kind}:{tail}")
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
        brief.finding("Experiments", detail, "unavailable", evidence);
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
    let queued = runs
        .iter()
        .filter(|r| r.status == Some(RunStatus::Queued))
        .count();
    let unknown = runs.iter().filter(|r| r.status.is_none()).count();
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
    let mut states = vec![
        format!("{completed} completed"),
        format!("{failed} failed"),
        format!("{running} running"),
    ];
    if queued > 0 {
        states.push(format!("{queued} queued"));
    }
    if unknown > 0 {
        states.push(format!("{unknown} without a status"));
    }
    let last = states.pop().unwrap_or_default();
    let mut detail = format!(
        "{}: {} and {last}, {declared_executed} of them executed by their own records. {measured} completed runs report metrics.",
        plural(runs.len(), "recorded run", "recorded runs"),
        states.join(", ")
    );
    if inferred > 0 {
        detail.push_str(&format!(
            " {} inferred from timestamps or progress.",
            plural(inferred, "state was", "states were")
        ));
    }
    let has_candidate = runs
        .iter()
        .any(|r| !r.status_inferred && r.completed() && r.role.as_deref() == Some("candidate"));
    if !has_candidate {
        detail.push_str(" No completed run is marked as the candidate (\"role\": \"candidate\" in its results.json), so no baseline comparison is drawn.");
        if !research.reference.is_empty() {
            detail.push_str(&format!(
                " The reference table holds {} published rows to compare against once one is.",
                research.reference.len()
            ));
        }
    }
    detail.push_str(" Independent scientific validity is unverified.");
    brief.finding("Experiments", detail, "recorded", evidence);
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

/// Where the research stands against what it planned and what it competes with, from the
/// scoreboard: for each metric, dataset and protocol, whether the best run so far beats
/// production, else the best published result, else the target; a bar that moved; and what
/// the paper check says is still missing.
fn standing(brief: &mut Brief, research: &Research) {
    use super::scoreboard::Bar;
    let board = &research.scoreboard;
    if board.rows.is_empty() {
        return;
    }
    let mut said = Vec::new();
    let mut evidence = vec![super::REFERENCE.to_string()];
    for row in &board.rows {
        let lead = row
            .verdict(Bar::Production)
            .or(row.verdict(Bar::Published))
            .or(row.verdict(Bar::Target));
        if let Some(verdict) = lead {
            said.push(verdict.said.clone());
        }
        if let Some(moved) = &row.bar_moved {
            said.push(moved.clone());
        }
        evidence.extend(row.best.as_ref().map(|b| b.file.clone()));
    }
    if !research.plan.targets.is_empty() {
        evidence.push(super::scoreboard::TARGETS.into());
    }
    if let Some(check) = &research.paper_check {
        said.push(match check.verdict.strip_prefix("Not yet: ") {
            Some(missing) if !check.ready => format!("A paper still needs {missing}"),
            _ => check.verdict.clone(),
        });
    }
    if said.is_empty() {
        return;
    }
    evidence.sort();
    evidence.dedup();
    brief.finding("Scoreboard", said.join(" "), "recorded", evidence);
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
                .contains("5 recorded runs: 3 completed, 1 failed, 0 running and 1 queued, 4 of them executed")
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
            .find(|f| f.title == "Validation")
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
            .find(|f| f.title == "Not pursued")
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
                .any(|f| f.title == "Not pursued" && f.provenance == "recorded")
        );
        assert!(!second.recommendations.iter().any(|r| r.id == rec.id));
    }

    const COMMIT_SHORTHAND: &str = "Docs(reviews): Codex C106f — (A) approve first stock Beauty/Sports M-R (8 h); (B) two clean direct passes clear canary collection";

    /// Notes with the kind already in their words, as catch-ups write them.
    fn doubled_notes(root: &Path) {
        for (kind, title) in [
            (
                NoteKind::Change,
                "plan changed: the paper no longer reads the full corpus",
            ),
            (NoteKind::Dropped, "Dropped: dropped the CRDT approach"),
            (NoteKind::Decision, "Decided: keep the original baseline"),
            (NoteKind::Reversed, "Reversed the cache warm-up"),
        ] {
            let id = compass::note(
                root,
                kind,
                NewNote {
                    title: title.into(),
                    why: "The evidence called for it.".into(),
                    by: "claude".into(),
                    from: Some("3f2a91c9".into()),
                    ..NewNote::default()
                },
            )
            .unwrap();
            compass::confirm(root, &id).unwrap();
        }
    }

    /// Ids, hashes, paths and note ids are evidence: they stay out of what the person reads
    /// first (the headline and each finding's words) and out of a prefix said twice.
    fn assert_plain(brief: &Brief) {
        let body = std::iter::once(brief.summary.as_str())
            .chain(brief.findings.iter().map(|f| f.detail.as_str()));
        for text in body {
            let lower = text.to_lowercase();
            for doubled in [
                "plan changed: plan changed",
                "dropped: dropped",
                "decided: decided",
            ] {
                assert!(!lower.contains(doubled), "{doubled:?} in {text:?}");
            }
            assert!(!text.contains(".cellix/"), "{text}");
            assert!(!text.contains("3f2a91c9"), "{text}");
            assert!(!text.contains("Docs(reviews)"), "{text}");
            for finding in &brief.findings {
                if let Some(id) = &finding.source_id {
                    for part in id.split(" · ").filter(|p| p.len() > 6) {
                        assert!(!text.contains(part), "source {part:?} in {text:?}");
                    }
                }
            }
        }
    }

    /// A product's headline says where it stands from its evidence (its releases counted,
    /// the latest in plain words, decisions and what was dropped counted), not the latest
    /// release line copied out. Its decisions are grouped and told with their reasons, the
    /// kind never said twice, and a progress entry written as commit shorthand stays in the
    /// evidence.
    #[test]
    fn a_product_brief_tells_where_it_stands_and_groups_its_decisions() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::write(
            root.join("CHANGELOG.md"),
            "# Changelog\n\n## [0.3.0] - 2026-11-20\n\nPages can number their lines.\n\n\
             ## [0.2.0] - 2026-11-10\n\nSync works offline.\n\n## [0.1.0] - 2026-11-01\n\nThe first release.\n",
        )
        .unwrap();
        fs::create_dir_all(root.join("docs")).unwrap();
        fs::write(
            root.join("docs/PROGRESS.md"),
            format!("# Progress\n\n## {COMMIT_SHORTHAND} (2026-11-21)\n\nText.\n"),
        )
        .unwrap();
        doubled_notes(root);
        let tracked = Tracked::new(root, Kind::Product);
        let project = compass::Cache::new().read(&tracked, 10000);
        let brief = read(&project);
        assert_ne!(brief.summary, project.where_it_stands);
        assert!(!brief.summary.starts_with("Released"), "{}", brief.summary);
        for words in [
            "has shipped 3 releases; the latest is 0.3.0 (2026-11-20): Pages can number their lines.",
            "2 decisions and changes of plan are on record, and 2 approaches were dropped, reversed or paused.",
        ] {
            assert!(
                brief.summary.contains(words),
                "{words:?} not in {:?}",
                brief.summary
            );
        }
        let shipped = brief
            .findings
            .iter()
            .find(|f| f.title == "What shipped")
            .unwrap();
        assert!(
            shipped
                .detail
                .starts_with("3 releases, from 0.1.0 to 0.3.0."),
            "{}",
            shipped.detail
        );
        let decisions = brief
            .findings
            .iter()
            .find(|f| f.title == "Decisions and trade-offs")
            .unwrap();
        assert!(
            decisions
                .detail
                .contains("Decided: keep the original baseline.")
        );
        assert!(
            decisions
                .detail
                .contains("Plan changed: the paper no longer reads the full corpus.")
        );
        assert!(decisions.detail.contains("The evidence called for it."));
        let dropped = brief
            .findings
            .iter()
            .find(|f| f.title == "Not pursued")
            .unwrap();
        assert!(
            dropped.detail.contains("Dropped the CRDT approach."),
            "{}",
            dropped.detail
        );
        assert!(
            dropped.detail.contains("Reversed the cache warm-up."),
            "{}",
            dropped.detail
        );
        assert_eq!(
            brief
                .findings
                .iter()
                .filter(|f| f.title == "Decisions and trade-offs")
                .count(),
            1
        );
        assert_plain(&brief);
    }

    /// A science project's headline counts its runs by state and gives the comparison that
    /// holds under one protocol (candidate against the reproduced baseline, the published
    /// row apart); without a designated candidate it says why nothing is compared. Neither
    /// is the latest progress line.
    #[test]
    fn a_science_brief_counts_runs_and_compares_only_what_is_comparable() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        run(root, "cand", "candidate", "protocol-v1", "done", 0.43);
        run(
            root,
            "base",
            "reproduced_baseline",
            "protocol-v1",
            "done",
            0.41,
        );
        for n in 0..4 {
            run(
                root,
                &format!("sweep-{n}"),
                "ablation",
                "protocol-v1",
                "done",
                0.3,
            );
        }
        run(root, "oom", "ablation", "protocol-v1", "failed", 0.0);
        run(root, "nan", "ablation", "protocol-v1", "failed", 0.0);
        run(root, "live", "ablation", "protocol-v1", "running", 0.2);
        run(root, "next", "ablation", "protocol-v1", "queued", 0.0);
        fs::write(
            root.join("runs/reference.json"),
            json!([{"name":"Published method", "source":"Table 2", "dataset":"holdout-v1",
                    "evaluation_protocol":"protocol-v1","metrics":{"accuracy":0.45}}])
            .to_string(),
        )
        .unwrap();
        fs::create_dir_all(root.join("docs")).unwrap();
        fs::write(
            root.join("docs/PROGRESS.md"),
            format!("# Progress\n\n## {COMMIT_SHORTHAND} (2026-11-21)\n\nText.\n"),
        )
        .unwrap();
        doubled_notes(root);
        let tracked = Tracked::new(root, Kind::Research);
        let mut cache = compass::Cache::new();
        let brief = read(&cache.read(&tracked, 10000));
        for words in [
            "1 progress entry recorded, the latest on 2026-11-21.",
            "10 runs are recorded: 6 completed, 2 failed and 2 still running or queued.",
            "cand reports accuracy 0.43 on holdout-v1, 4.9% higher relative to base’s 0.41 (reproduced baseline).",
        ] {
            assert!(
                brief.summary.contains(words),
                "{words:?} not in {:?}",
                brief.summary
            );
        }
        assert!(
            !brief.summary.contains("0.45"),
            "the published row is shown apart"
        );
        let roles: Vec<&str> = brief.comparisons.iter().map(|r| r.role.as_str()).collect();
        assert_eq!(
            roles,
            ["Reproduced baseline", "Published reference", "Candidate"]
        );
        let experiments = brief
            .findings
            .iter()
            .find(|f| f.title == "Experiments")
            .unwrap();
        assert!(
            experiments
                .detail
                .starts_with("10 recorded runs: 6 completed, 2 failed, 1 running and 1 queued"),
            "{}",
            experiments.detail
        );
        // A progress file of commit shorthand gives no finding of its own.
        assert!(!brief.findings.iter().any(|f| f.title == "Progress"));
        assert_plain(&brief);

        // Without a designated candidate, nothing is compared, and the Brief says why.
        fs::remove_dir_all(root.join("runs/cand")).unwrap();
        let brief = read(&cache.read(&tracked, 10000));
        assert!(
            brief
                .summary
                .contains("No completed candidate has a comparable baseline yet"),
            "{}",
            brief.summary
        );
        let experiments = brief
            .findings
            .iter()
            .find(|f| f.title == "Experiments")
            .unwrap();
        assert!(
            experiments
                .detail
                .contains("No completed run is marked as the candidate")
        );
        assert!(
            experiments
                .detail
                .contains("The reference table holds 1 published rows")
        );
        assert!(brief.comparisons.is_empty());
        assert_plain(&brief);
    }
}
