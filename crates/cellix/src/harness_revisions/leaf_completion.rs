//! Mirror an implementation report into its existing native leaf To-do.
//! The durable plan is written first. A retry finds the original conditional
//! journal entry or checks the exact prefix the worker actually reported.
use super::{
    History, MAX_RECORD, Workspace, invalid, open_work_log, read_work_log, scheduler, update,
    work_log,
};
use cellix_review::todos::{self, Event};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs::File;
use std::io::{self, Write};
use std::os::unix::fs::MetadataExt;
use std::path::Path;

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(tag = "target", rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum Intent {
    Leaf {
        operation: String,
        expected_events: usize,
        journal_sha256: String,
        journal_bytes: usize,
        number: u64,
    },
    Unchanged {
        reason: String,
    },
}

fn key(workspace: &Workspace, binding: &scheduler::Binding) -> io::Result<String> {
    let mut hash = Sha256::new();
    hash.update(b"cellix-finish-leaf-v1\0");
    hash.update(serde_json::to_vec(&(
        workspace,
        &binding.revision,
        &binding.task,
        binding.attempt,
    ))?);
    Ok(format!("{:x}", hash.finalize()))
}

pub(super) fn plan(
    root: &Path,
    history: &History,
    binding: &scheduler::Binding,
) -> io::Result<Intent> {
    let unchanged = |reason: &str| {
        Ok(Intent::Unchanged {
            reason: reason.into(),
        })
    };
    let Ok(log) = work_log(root) else {
        return unchanged("todo_history_unavailable");
    };
    let pin = history
        .pins
        .get(&binding.task)
        .ok_or_else(|| invalid("missing work pin"))?;
    if let Some(reason) = pin.work_blocker(&log, &binding.task) {
        return unchanged(reason);
    }
    if log
        .items
        .iter()
        .any(|i| i.parent.as_deref() == Some(&binding.task))
    {
        return unchanged("group_has_children");
    }
    let item = log
        .items
        .iter()
        .find(|i| i.id == binding.task)
        .ok_or_else(|| invalid("missing work item"))?;
    if !item.owner.is_empty() && item.owner != todos::YOU && item.owner != binding.worker.name {
        return unchanged("todo_owner_changed");
    }
    Ok(Intent::Leaf {
        operation: key(&history.workspace, binding)?,
        expected_events: log.events.len(),
        journal_bytes: log.bytes.len(),
        journal_sha256: format!("{:x}", Sha256::digest(log.bytes)),
        number: item.number,
    })
}

fn current_log(workspace: &Workspace, written: &File) -> io::Result<File> {
    let current = open_work_log(&workspace.path, Some(workspace))?;
    let old = written.metadata()?;
    let new = current.metadata()?;
    if old.dev() != new.dev() || old.ino() != new.ino() {
        return Err(invalid(
            "workspace To-do journal was replaced during completion",
        ));
    }
    Ok(current)
}

impl Intent {
    pub(super) fn validate(
        &self,
        workspace: &Workspace,
        binding: &scheduler::Binding,
    ) -> io::Result<()> {
        match self {
            Self::Leaf {
                operation,
                journal_sha256,
                number,
                expected_events,
                journal_bytes,
            } if *operation == key(workspace, binding)?
                && *number > 0
                && *journal_bytes <= MAX_RECORD
                && *expected_events <= *journal_bytes
                && journal_sha256.len() == 64
                && journal_sha256.bytes().all(|b| b.is_ascii_hexdigit()) =>
            {
                Ok(())
            }
            Self::Unchanged { reason }
                if !reason.is_empty()
                    && reason.len() <= 64
                    && reason.bytes().all(|b| b.is_ascii_lowercase() || b == b'_') =>
            {
                Ok(())
            }
            _ => Err(invalid("invalid native To-do completion intent")),
        }
    }

    fn apply(&self, workspace: &Workspace, task: &str) -> io::Result<String> {
        let (operation, expected_events, journal_sha256, journal_bytes, number) = match self {
            Self::Unchanged { reason } => return Ok(reason.clone()),
            Self::Leaf {
                operation,
                expected_events,
                journal_sha256,
                journal_bytes,
                number,
            } => (
                operation,
                expected_events,
                journal_sha256,
                journal_bytes,
                number,
            ),
        };
        let mut file = open_work_log(&workspace.path, Some(workspace))?;
        let _held = Held::acquire(file.try_clone()?)?;
        let log = read_work_log(file.try_clone()?)?;
        let matches_prefix = |log: &super::WorkLog| {
            log.bytes
                .get(..*journal_bytes)
                .is_some_and(|prefix| format!("{:x}", Sha256::digest(prefix)) == *journal_sha256)
        };
        let observed = |log: &super::WorkLog| {
            let (index, event) = log.events.iter().enumerate().find(|(_, e)|matches!(e,Event::FinishLeaf{id,operation:prior,..} if id==task && prior==operation))?;
            let applied = index == *expected_events
                && matches_prefix(log)
                && matches!(event,Event::FinishLeaf{expected_events:stamped,number:n,..} if stamped==expected_events && n==number);
            Some(if applied {
                "leaf_completion_recorded"
            } else {
                "journal_changed_after_report"
            })
        };
        if let Some(status) = observed(&log) {
            return Ok(status.into());
        }
        if log.events.len() != *expected_events
            || log.bytes.len() != *journal_bytes
            || !matches_prefix(&log)
        {
            return Ok("journal_changed_after_report".into());
        }
        let event = Event::FinishLeaf {
            at: todos::now(),
            id: task.into(),
            operation: operation.clone(),
            expected_events: *expected_events,
            number: *number,
        };
        let mut bytes = serde_json::to_vec(&event)?;
        bytes.push(b'\n');
        if log.bytes.len() + bytes.len() > MAX_RECORD {
            return Err(invalid("To-do history size limit reached"));
        }
        drop(log);
        file.write_all(&bytes)?;
        file.sync_data()?;
        let recorded = read_work_log(current_log(workspace, &file)?)?;
        // Native appenders can add an item while the report is being written.
        // Every reader honors the conditional event's position in either order.
        Ok(observed(&recorded)
            .unwrap_or("journal_changed_after_report")
            .into())
    }
}

/// A released attempt must never close a newer task. Hold the existing workspace
/// authority lock for that check and the short conditional append.
pub fn synchronize(root: &Path, task: &str, attempt: u32) -> io::Result<String> {
    let mut status = String::new();
    update(root, |history| {
        let binding = history
            .binding(task)
            .filter(|b| b.attempt == attempt && b.state == scheduler::State::Reported)
            .ok_or_else(|| invalid("select the current reported attempt"))?;
        status = match &binding.todo_completion {
            Some(intent) => intent.apply(&history.workspace, task)?,
            None => "no_completion_intent".into(),
        };
        Ok(false)
    })?;
    Ok(status)
}

/// The journal's lock, released explicitly when it's dropped: a process another thread forks
/// between our open and its exec holds a copy of the descriptor, and an flock belongs to the
/// open file, so closing ours alone could leave the next finish blocked until that child
/// execs. A finish that meets the lock held waits a moment for it.
struct Held(File);

impl Held {
    fn acquire(file: File) -> io::Result<Self> {
        let until = std::time::Instant::now() + std::time::Duration::from_millis(250);
        loop {
            match file.try_lock() {
                Ok(()) => return Ok(Self(file)),
                Err(std::fs::TryLockError::WouldBlock) if std::time::Instant::now() < until => {
                    std::thread::sleep(std::time::Duration::from_millis(10));
                }
                Err(std::fs::TryLockError::WouldBlock) => {
                    return Err(io::Error::other(
                        "The workspace's To-do log is busy. Try again.",
                    ));
                }
                Err(std::fs::TryLockError::Error(error)) => return Err(error),
            }
        }
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn conditional_leaf_completion_recovers_without_reclosing_reopened_or_changed_work() {
        let project = tempfile::tempdir().unwrap();
        let root = project.path();
        let identity = Workspace::open(root).unwrap();
        let task = todos::add(root, "Measure the baseline", "you", "you", None, "").unwrap();
        let intent = || {
            let log = work_log(root).unwrap();
            Intent::Leaf {
                operation: "fixture".into(),
                expected_events: log.events.len(),
                journal_bytes: log.bytes.len(),
                journal_sha256: format!("{:x}", Sha256::digest(log.bytes)),
                number: log.items[0].number,
            }
        };
        let approved = intent();
        // Intent survived but the process died before append.
        assert_eq!(
            approved.apply(&identity, &task).unwrap(),
            "leaf_completion_recorded"
        );
        assert_eq!(todos::list(root)[0].state, todos::State::Done);
        todos::set(root, &task, todos::State::Doing).unwrap();
        // Append survived but its acknowledgement was lost.
        assert_eq!(
            approved.apply(&identity, &task).unwrap(),
            "leaf_completion_recorded"
        );
        let log = work_log(root).unwrap();
        assert_eq!(log.items[0].state, todos::State::Doing);
        assert_eq!(
            log.events
                .iter()
                .filter(|e| matches!(e, Event::FinishLeaf { .. }))
                .count(),
            1
        );
        let mut stale = intent();
        if let Intent::Leaf { operation, .. } = &mut stale {
            *operation = "later".into()
        }
        todos::edit(root, &task, "Changed scope").unwrap();
        assert_eq!(
            stale.apply(&identity, &task).unwrap(),
            "journal_changed_after_report"
        );
        assert_eq!(todos::list(root)[0].state, todos::State::Doing);

        // A writer inserted an edit between a read and an atomic append.
        let log = work_log(root).unwrap();
        let mut items = log.items.clone();
        let mut next = items[0].number + 1;
        let old_count = log.events.len();
        let conditional = Event::FinishLeaf {
            at: 0,
            id: task.clone(),
            operation: "raced".into(),
            expected_events: old_count,
            number: items[0].number,
        };
        todos::edit(root, &task, "New goal").unwrap();
        todos::record(root, &conditional).unwrap();
        let events = todos::load(root);
        todos::apply_to_at(&mut items, &mut next, &events[old_count..], old_count);
        assert_eq!(items, todos::list(root));
        assert_eq!(items[0].state, todos::State::Doing);
        let child = todos::add(root, "Independent child", "you", "you", Some(&task), "").unwrap();
        let grouped = Event::FinishLeaf {
            at: 0,
            id: task.clone(),
            operation: "grouped".into(),
            expected_events: todos::load(root).len(),
            number: items[0].number,
        };
        todos::record(root, &grouped).unwrap();
        let items = todos::list(root);
        assert_eq!(
            todos::find(&items, &child).unwrap().state,
            todos::State::Todo
        );
        assert_eq!(
            todos::find(&items, &task).unwrap().state,
            todos::State::Doing
        );
        let old = open_work_log(root, Some(&identity)).unwrap();
        let log_path = root.join(".cellix/todos.jsonl");
        let retired = root.join("retired-log");
        std::fs::rename(&log_path, &retired).unwrap();
        std::fs::copy(&retired, &log_path).unwrap();
        assert!(current_log(&identity, &old).is_err());
    }
}
