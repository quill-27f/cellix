//! Pause new work at the existing scheduler authority. Previously delivered work
//! keeps its ownership so that its worker can acknowledge or reconcile delivery.
use super::{History, invalid, update};
use cellix_review::harness::providers::check_id;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::io;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Change {
    pub id: String,
    pub revision: String,
    pub reason: String,
    /// An exact pause request ID permits resuming that particular interruption.
    pub resumes: Option<String>,
    pub recorded_at_unix_s: u64,
}

fn check(id: &str, reason: &str) -> io::Result<()> {
    check_id(id).map_err(invalid)?;
    if reason.trim().is_empty() || reason.len() > 1024 || reason.chars().any(char::is_control) {
        return Err(invalid("give a plain-text reason of up to 1024 bytes"));
    }
    Ok(())
}

impl History {
    pub fn pause_record(&self) -> Option<&Change> {
        self.run_control
            .last()
            .filter(|change| change.resumes.is_none())
    }
    pub fn ensure_running(&self) -> io::Result<()> {
        if let Some(pause) = self.pause_record() {
            return Err(invalid(format!(
                "harness paused by {}: {}",
                pause.id, pause.reason
            )));
        }
        Ok(())
    }
}

pub(super) fn validate(history: &History) -> io::Result<()> {
    let mut ids = BTreeSet::new();
    let mut paused = None;
    for change in &history.run_control {
        check(&change.id, &change.reason)?;
        history.revision(&change.revision)?;
        if !ids.insert(&change.id) || paused != change.resumes.as_deref() {
            return Err(invalid("inconsistent pause and resume history"));
        }
        paused = if paused.is_some() {
            None
        } else {
            Some(change.id.as_str())
        };
    }
    Ok(())
}

pub fn inspect(root: &Path) -> io::Result<serde_json::Value> {
    let history = History::read(root)?;
    Ok(serde_json::json!({
        "workspace":history.workspace.path,
        "approved_revision":history.head(),
        "active_pause":history.pause_record(),
        "history":history.run_control,
    }))
}

pub fn record(root: &Path, id: &str, reason: &str, resumes: Option<&str>) -> io::Result<()> {
    check(id, reason)?;
    if let Some(pause) = resumes {
        check_id(pause).map_err(invalid)?;
    }
    update(root, |history| {
        if let Some(prior) = history.run_control.iter().find(|r| r.id == id) {
            if prior.reason == reason && prior.resumes.as_deref() == resumes {
                return Ok(false);
            }
            return Err(invalid(
                "request ID already identifies a different control change",
            ));
        }
        let current = history.pause_record().map(|p| p.id.as_str());
        if current != resumes {
            return Err(invalid(
                "pause state changed; inspect it with cellix harness control",
            ));
        }
        let revision = history
            .head()
            .ok_or_else(|| invalid("approve a project harness first"))?
            .to_owned();
        history.run_control.push(Change {
            id: id.to_owned(),
            revision,
            reason: reason.to_owned(),
            resumes: resumes.map(str::to_owned),
            recorded_at_unix_s: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_err(io::Error::other)?
                .as_secs(),
        });
        history.schema_version = history.schema_version.max(6);
        Ok(true)
    })
}
