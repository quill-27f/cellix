//! An operator assigns one pinned To-do and one verified artifact to a named
//! external reviewer. The reviewer pulls work; Cellix never launches the client.
use super::{History, invalid, outcomes, update, work_log};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::io::{self, Read};
use std::os::fd::{AsRawFd, FromRawFd};
use std::os::unix::fs::MetadataExt;
use std::path::{Component, Path};

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Artifact {
    pub path: String,
    pub sha256: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "snake_case")]
pub enum Verdict {
    Reviewed,
    ChangesRequested,
    Inconclusive,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Finding {
    pub verdict: Verdict,
    pub finding: String,
    pub evidence_sha256: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Review {
    pub task: String,
    pub revision: String,
    pub reviewer: String,
    pub evidence: Artifact,
    pub share_artifact: bool,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub gates: BTreeSet<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resolves: Option<String>,
    pub claim_id: Option<String>,
    pub cancelled: bool,
    pub assigned_at: u64,
    pub reported_at: Option<u64>,
    pub result: Option<Finding>,
}

#[derive(Serialize)]
pub struct Handoff {
    pub key: String,
    pub task: String,
    pub revision: String,
    pub objective: String,
    pub outcome: String,
    pub task_context: String,
    pub acceptance_criteria: Vec<String>,
    pub required_gates: Vec<String>,
    pub evidence: Artifact,
    pub share_artifact: bool,
    pub result: Option<Finding>,
    pub gates: BTreeSet<String>,
    pub resolves: Option<String>,
    pub previous_finding: Option<Finding>,
}

#[derive(Default)]
pub struct AssignmentOptions {
    pub share_artifact: bool,
    pub gates: BTreeSet<String>,
    pub resolves: Option<String>,
}

pub fn name(value: &str) -> bool {
    (1..=64).contains(&value.len())
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}

pub(super) fn check_path(path: &str) -> io::Result<()> {
    if path.len() > 512
        || path.is_empty()
        || path.chars().any(char::is_control)
        || path
            .split('/')
            .any(|p| p.is_empty() || p.starts_with('.') || p.contains('\\'))
    {
        return Err(invalid("select a workspace-relative evidence file"));
    }
    Ok(())
}

pub(super) fn inspect(root: &Path, path: &str, share: bool) -> io::Result<(Artifact, Vec<u8>)> {
    inspect_file(root, path, share.then_some(24 * 1024))
}

pub(super) fn inspect_capture(root: &Path, path: &str) -> io::Result<Artifact> {
    let (artifact, bytes) = inspect_file(root, path, Some(8 * 1024 * 1024))?;
    let mut image = image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format()?;
    if !matches!(
        image.format(),
        Some(image::ImageFormat::Png | image::ImageFormat::Jpeg | image::ImageFormat::WebP)
    ) {
        return Err(invalid(
            "the rendered journey needs a PNG, JPEG or WebP capture",
        ));
    }
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(8192);
    limits.max_image_height = Some(8192);
    limits.max_alloc = Some(64 * 1024 * 1024);
    image.limits(limits);
    image
        .decode()
        .map_err(|e| invalid(format!("unreadable visual capture: {e}")))?;
    Ok(artifact)
}

pub(super) fn inspect_run(root: &Path, path: &str) -> io::Result<(Artifact, Vec<u8>)> {
    inspect_file(root, path, Some(cellix_review::compass::MOST_RESULTS_BYTES))
}

/// Read the exact workspace-relative Markdown file authorized by the local launcher.
pub fn shared_document(root: &Path, path: &str) -> io::Result<(Artifact, String)> {
    let (artifact, bytes) = inspect_file(root, path, Some(8 * 1024 * 1024))?;
    let text =
        String::from_utf8(bytes).map_err(|_| invalid("expected UTF-8 project documentation"))?;
    Ok((artifact, text))
}

fn inspect_file(
    root: &Path,
    path: &str,
    capture_limit: Option<u64>,
) -> io::Result<(Artifact, Vec<u8>)> {
    check_path(path)?;
    let mut fd = File::open(root)?;
    let mut parts = Path::new(path).components().peekable();
    while let Some(part) = parts.next() {
        let Component::Normal(segment) = part else {
            return Err(invalid("invalid evidence path"));
        };
        use std::os::unix::ffi::OsStrExt;
        let name =
            std::ffi::CString::new(segment.as_bytes()).map_err(|e| invalid(e.to_string()))?;
        let directory = if parts.peek().is_some() {
            libc::O_DIRECTORY
        } else {
            0
        };
        // SAFETY: fd is live, name is a single NUL-terminated component, and
        // every successful descriptor is transferred to exactly one File.
        let next = unsafe {
            libc::openat(
                fd.as_raw_fd(),
                name.as_ptr(),
                libc::O_RDONLY | libc::O_NOFOLLOW | libc::O_CLOEXEC | libc::O_NONBLOCK | directory,
            )
        };
        if next < 0 {
            return Err(io::Error::last_os_error());
        }
        fd = unsafe { File::from_raw_fd(next) };
    }
    let metadata = fd.metadata()?;
    const MAX: u64 = 8 * 1024 * 1024;
    if !metadata.is_file() || metadata.nlink() != 1 || metadata.len() > MAX {
        return Err(invalid(
            "evidence must be a single workspace file of at most 8 MiB",
        ));
    }
    let mut hasher = Sha256::new();
    let mut bytes = Vec::new();
    let count = if let Some(limit) = capture_limit {
        if metadata.len() > limit {
            return Err(invalid(
                "artifact exceeds the size limit for this operation",
            ));
        }
        (&mut fd).take(limit + 1).read_to_end(&mut bytes)?;
        hasher.update(&bytes);
        bytes.len() as u64
    } else {
        io::copy(&mut (&mut fd).take(MAX + 1), &mut hasher)?
    };
    let after = fd.metadata()?;
    if count > MAX
        || count != metadata.len()
        || after.len() != count
        || after.nlink() != 1
        || after.modified()? != metadata.modified()?
    {
        return Err(invalid("evidence changed during inspection"));
    }
    Ok((
        Artifact {
            path: path.into(),
            sha256: format!("{:x}", hasher.finalize()),
        },
        bytes,
    ))
}

fn check_task(pin: &super::Pin, root: &Path, task: &str) -> io::Result<()> {
    // Native completion is precisely when an independent validation may be due.
    match pin.work_blocker(&work_log(root)?, task) {
        None | Some("todo_closed") => Ok(()),
        Some(reason) => Err(invalid(reason)),
    }
}

pub fn assign(
    root: &Path,
    key: &str,
    task: &str,
    reviewer: &str,
    path: &str,
    options: AssignmentOptions,
) -> io::Result<()> {
    if !name(key) || !name(reviewer) {
        return Err(invalid("choose a bounded review key and reviewer name"));
    }
    update(root, |record| {
        if let Some(old) = record.reviews.get(key) {
            if old.cancelled {
                return Err(invalid("this review was cancelled; use a new review key"));
            }
            if old.task == task
                && old.reviewer == reviewer
                && old.evidence.path == path
                && old.share_artifact == options.share_artifact
                && old.gates == options.gates
                && old.resolves == options.resolves
            {
                return Ok(false);
            }
            return Err(invalid(
                "review key already belongs to a different assignment",
            ));
        }
        let pin = record
            .pins
            .get(task)
            .ok_or_else(|| invalid("pin this To-do before assigning review"))?;
        check_task(pin, root, task)?;
        if record
            .reviews
            .values()
            .any(|r| r.task == task && r.reviewer == reviewer && !r.cancelled && r.result.is_none())
        {
            return Err(invalid(
                "this reviewer already has an open review of this task",
            ));
        }
        if record
            .reviews
            .values()
            .filter(|r| r.reviewer == reviewer && !r.cancelled && r.result.is_none())
            .count()
            >= 5
        {
            return Err(invalid("reviewer has five open assignments"));
        }
        let (evidence, _) = inspect(root, path, options.share_artifact)?;
        let assignment = Review {
            task: task.into(),
            revision: pin.revision.clone(),
            reviewer: reviewer.into(),
            evidence,
            share_artifact: options.share_artifact,
            gates: options.gates,
            resolves: options.resolves,
            claim_id: None,
            cancelled: false,
            assigned_at: cellix_review::todos::now(),
            reported_at: None,
            result: None,
        };
        check_scope(record, &assignment)?;
        record.reviews.insert(key.into(), assignment);
        record.schema_version = record.schema_version.max(3);
        Ok(true)
    })
}

pub fn assigned(root: &Path, reviewer: &str) -> io::Result<Vec<String>> {
    Ok(History::read(root)?
        .reviews
        .into_iter()
        .filter(|(_, r)| r.reviewer == reviewer && !r.cancelled && r.result.is_none())
        .map(|(id, _)| id)
        .collect())
}

fn handoff(record: &History, key: &str, actor: &str) -> io::Result<Handoff> {
    let review = record
        .reviews
        .get(key)
        .filter(|r| r.reviewer == actor)
        .ok_or_else(|| invalid("unknown review assignment"))?;
    let pin = record
        .pins
        .get(&review.task)
        .ok_or_else(|| invalid("review binding unavailable"))?;
    if pin.revision != review.revision {
        return Err(invalid("review binding changed"));
    }
    let contract = &record.revision(&pin.revision)?.proposal.contract;
    Ok(Handoff {
        key: key.into(),
        task: review.task.clone(),
        revision: pin.revision.clone(),
        objective: contract.objective.clone(),
        outcome: pin.outcome.clone(),
        task_context: pin.description.clone(),
        acceptance_criteria: contract.acceptance_criteria.clone(),
        required_gates: contract.required_gates.clone(),
        evidence: review.evidence.clone(),
        share_artifact: review.share_artifact,
        result: review.result.clone(),
        gates: review.gates.clone(),
        resolves: review.resolves.clone(),
        previous_finding: review
            .resolves
            .as_ref()
            .and_then(|id| record.reviews.get(id)?.result.clone()),
    })
}

pub fn claim(root: &Path, key: &str, reviewer: &str, claim_id: &str) -> io::Result<Handoff> {
    if !name(claim_id) {
        return Err(invalid("choose a bounded claim key"));
    }
    let mut receipt = None;
    update(root, |record| {
        let context = handoff(record, key, reviewer)?;
        let pin = &record.pins[&context.task];
        check_task(pin, root, &context.task)?;
        if inspect(root, &context.evidence.path, false)?.0 != context.evidence {
            return Err(invalid("the assigned evidence has changed"));
        }
        let review = record.reviews.get_mut(key).unwrap();
        if review.cancelled || review.claim_id.as_ref().is_some_and(|id| id != claim_id) {
            return Err(invalid("the review is cancelled or already claimed"));
        }
        let changed = review.claim_id.is_none();
        review.claim_id = Some(claim_id.into());
        receipt = Some(context);
        Ok(changed)
    })?;
    receipt.ok_or_else(|| invalid("missing review handoff"))
}

pub fn submit(
    root: &Path,
    key: &str,
    reviewer: &str,
    claim_id: &str,
    finding: Finding,
) -> io::Result<()> {
    if !valid_finding(&finding.finding) {
        return Err(invalid("supply a concise review finding"));
    }
    update(root, |record| {
        let task = handoff(record, key, reviewer)?;
        let review = record.reviews.get(key).unwrap();
        if review.cancelled || review.claim_id.as_deref() != Some(claim_id) {
            return Err(invalid("this assignment has no live matching claim"));
        }
        if let Some(existing) = &review.result {
            return if existing == &finding {
                Ok(false)
            } else {
                Err(invalid("this review already has a different result"))
            };
        }
        if finding.evidence_sha256 != task.evidence.sha256 {
            return Err(invalid(
                "claim and inspect the assigned evidence before reporting",
            ));
        }
        check_task(&record.pins[&task.task], root, &task.task)?;
        if inspect(root, &task.evidence.path, false)?.0 != task.evidence {
            return Err(invalid("the assigned evidence changed before submission"));
        }
        let review = record.reviews.get_mut(key).unwrap();
        review.result = Some(finding);
        review.reported_at = Some(cellix_review::todos::now());
        Ok(true)
    })
}

pub fn read_artifact(
    root: &Path,
    key: &str,
    reviewer: &str,
    claim_id: &str,
) -> io::Result<serde_json::Value> {
    use base64::Engine;
    let history = History::read(root)?;
    let handoff = handoff(&history, key, reviewer)?;
    let review = &history.reviews[key];
    if review.cancelled || !review.share_artifact || review.claim_id.as_deref() != Some(claim_id) {
        return Err(invalid(
            "artifact sharing requires a live matching grant and claim",
        ));
    }
    check_task(&history.pins[&handoff.task], root, &handoff.task)?;
    let (observed, bytes) = inspect(root, &handoff.evidence.path, true)?;
    if observed != handoff.evidence {
        return Err(invalid("the assigned artifact changed"));
    }
    Ok(
        serde_json::json!({"artifact":observed,"encoding":"base64","data":base64::engine::general_purpose::STANDARD.encode(bytes)}),
    )
}

pub(super) fn digest(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn check_scope(record: &History, review: &Review) -> io::Result<()> {
    if !review.gates.is_empty() {
        let checklist = outcomes::checklist(record, &review.task)?;
        if !review
            .gates
            .iter()
            .all(|gate| checklist.criteria.iter().any(|r| r.requirement == *gate))
        {
            return Err(invalid(
                "review scope must use exact criteria from the pinned contract",
            ));
        }
    }
    if let Some(key) = &review.resolves {
        let prior = record
            .reviews
            .get(key)
            .ok_or_else(|| invalid("unknown prior review"))?;
        if prior.task != review.task
            || prior.revision != review.revision
            || prior.reviewer != review.reviewer
            || prior.gates != review.gates
            || prior.evidence.path != review.evidence.path
            || prior.cancelled
        {
            return Err(invalid(
                "the prior finding belongs to a different assignment scope",
            ));
        }
        match prior.result.as_ref().map(|r| &r.verdict) {
            Some(Verdict::Inconclusive) => {}
            Some(Verdict::ChangesRequested) if prior.evidence.sha256 != review.evidence.sha256 => {}
            _ => {
                return Err(invalid(
                    "resolve a returned adverse finding; requested changes need revised evidence",
                ));
            }
        }
    }
    Ok(())
}

/// Return every finding that contributes to this decision. An adverse verdict
/// can only be cleared through a follow-up assigned after it returned.
pub(super) fn verify_coverage(
    record: &History,
    checklist: &outcomes::Checklist,
    artifacts: &BTreeMap<String, String>,
    independent: &BTreeSet<String>,
    excluded_actors: &BTreeSet<String>,
) -> io::Result<BTreeSet<String>> {
    let mut keys = BTreeSet::new();
    for row in &checklist.criteria {
        let required = independent.contains(&row.requirement);
        let Some(key) = &row.review else {
            if required {
                return Err(invalid(
                    "a separate scoped review is required for this gate",
                ));
            }
            continue;
        };
        let review = record
            .reviews
            .get(key)
            .ok_or_else(|| invalid("unknown review reference"))?;
        if review.task != checklist.task
            || review.revision != checklist.revision
            || review.cancelled
            || review.evidence.path != row.artifact
            || artifacts.get(&row.artifact) != Some(&review.evidence.sha256)
            || review
                .result
                .as_ref()
                .is_none_or(|r| r.verdict != Verdict::Reviewed)
            || ((required || !review.gates.is_empty()) && !review.gates.contains(&row.requirement))
        {
            return Err(invalid(
                "the review did not validate the current evidence for this criterion",
            ));
        }
        if required
            && (excluded_actors.is_empty()
                || excluded_actors.iter().any(|actor| {
                    let actor = actor.to_ascii_lowercase();
                    actor
                        .strip_prefix("mcp:")
                        .unwrap_or(&actor)
                        .eq_ignore_ascii_case(&review.reviewer)
                }))
        {
            return Err(invalid(
                "a separate identified reviewer must validate this criterion",
            ));
        }
        keys.insert(key.clone());
    }

    let mut adverse = BTreeSet::new();
    let mut resolved = BTreeSet::new();
    for (key, review) in &record.reviews {
        if review.task != checklist.task
            || review.revision != checklist.revision
            || review.cancelled
        {
            continue;
        }
        let Some(result) = &review.result else {
            return Err(invalid(
                "an assigned review still needs a result or cancellation",
            ));
        };
        if result.verdict != Verdict::Reviewed {
            adverse.insert(key.clone());
            continue;
        }
        if review.resolves.is_none()
            || artifacts.get(&review.evidence.path) != Some(&review.evidence.sha256)
        {
            continue;
        }
        let mut chain = BTreeSet::new();
        let mut predecessor = review.resolves.as_ref();
        while let Some(prior_key) = predecessor {
            let prior = record
                .reviews
                .get(prior_key)
                .ok_or_else(|| invalid("unknown prior review"))?;
            if !chain.insert(prior_key.clone()) {
                return Err(invalid("cyclic review resolutions"));
            }
            if prior
                .result
                .as_ref()
                .is_some_and(|r| r.verdict == Verdict::ChangesRequested)
                && prior.evidence.sha256 == review.evidence.sha256
            {
                return Err(invalid(
                    "the current evidence restores a version that required changes",
                ));
            }
            predecessor = prior.resolves.as_ref();
        }
        keys.insert(key.clone());
        resolved.extend(chain);
    }
    if !adverse.is_subset(&resolved) {
        return Err(invalid(
            "an adverse review still needs an explicitly linked positive follow-up",
        ));
    }
    keys.extend(resolved);
    Ok(keys)
}

pub(super) fn validate(record: &History) -> io::Result<()> {
    let mut open = BTreeMap::new();
    let mut verified_chains = BTreeSet::new();
    for (key, review) in &record.reviews {
        check_path(&review.evidence.path)?;
        check_scope(record, review)?;
        let mut chain = BTreeSet::new();
        let mut cursor = Some(key);
        while let Some(id) = cursor {
            if verified_chains.contains(id) {
                break;
            }
            if !chain.insert(id) {
                return Err(invalid("cyclic review resolutions"));
            }
            cursor = record
                .reviews
                .get(id)
                .ok_or_else(|| invalid("unknown prior review"))?
                .resolves
                .as_ref();
        }
        verified_chains.extend(chain);
        if !name(key)
            || !name(&review.reviewer)
            || !digest(&review.evidence.sha256)
            || review.claim_id.as_deref().is_some_and(|id| !name(id))
            || record
                .pins
                .get(&review.task)
                .is_none_or(|pin| pin.revision != review.revision)
            || review.result.is_some() != review.reported_at.is_some()
            || review.result.as_ref().is_some_and(|r| {
                review.claim_id.is_none()
                    || review.cancelled
                    || r.evidence_sha256 != review.evidence.sha256
                    || !valid_finding(&r.finding)
            })
        {
            return Err(invalid("invalid review assignment"));
        }
        if !review.cancelled && review.result.is_none() {
            let count = open.entry(&review.reviewer).or_insert(0);
            *count += 1;
            if *count > 5 {
                return Err(invalid("invalid reviewer assignment count"));
            }
        }
    }
    Ok(())
}

fn valid_finding(text: &str) -> bool {
    !text.trim().is_empty() && text.len() <= 4096 && !text.chars().any(char::is_control)
}

pub fn cancel(root: &Path, key: &str) -> io::Result<()> {
    update(root, |record| {
        let review = record
            .reviews
            .get_mut(key)
            .ok_or_else(|| invalid("unknown review"))?;
        if review.result.is_some() {
            return Err(invalid("the review was already reported"));
        }
        let changed = !review.cancelled;
        review.cancelled = true;
        Ok(changed)
    })
}
