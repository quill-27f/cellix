//! An operator assigns one pinned To-do and one verified artifact to a named
//! external reviewer. The reviewer pulls work; Cellix never launches the client.
use super::{History, invalid, update, work_log};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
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
}

pub fn name(value: &str) -> bool {
    (1..=64).contains(&value.len())
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}

fn check_path(path: &str) -> io::Result<()> {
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

fn inspect(root: &Path, path: &str, share: bool) -> io::Result<(Artifact, Vec<u8>)> {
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
    let count = if share {
        const TRANSFER: u64 = 24 * 1024;
        if metadata.len() > TRANSFER {
            return Err(invalid(
                "shared review artifact exceeds the 24 KiB inline limit",
            ));
        }
        (&mut fd).take(TRANSFER + 1).read_to_end(&mut bytes)?;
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
    share_artifact: bool,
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
                && old.share_artifact == share_artifact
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
        let (evidence, _) = inspect(root, path, share_artifact)?;
        record.reviews.insert(
            key.into(),
            Review {
                task: task.into(),
                revision: pin.revision.clone(),
                reviewer: reviewer.into(),
                evidence,
                share_artifact,
                claim_id: None,
                cancelled: false,
                assigned_at: cellix_review::todos::now(),
                reported_at: None,
                result: None,
            },
        );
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

fn digest(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

pub(super) fn validate(record: &History) -> io::Result<()> {
    let mut open = std::collections::BTreeMap::new();
    for (key, review) in &record.reviews {
        check_path(&review.evidence.path)?;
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
