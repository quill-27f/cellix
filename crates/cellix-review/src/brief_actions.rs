//! Human decisions on Compass recommendations use the same project journal and To-dos
//! as the rest of Compass. Creating a work request grants no execution permissions.
use crate::compass::{self, Line, Tracked, Tracking, brief::Recommendation};
use crate::todos::{self, Item};
use serde::Serialize;
use std::collections::BTreeMap;
use std::fs::{self, OpenOptions};
use std::io;
use std::path::Path;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Request,
    Defer,
    Ignore,
    Restore,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    Deferred,
    Ignored,
    AwaitingApproval,
    Scheduled,
    Accepted,
    InProgress,
    AwaitingValidation,
    Blocked,
}

const SOURCE: &str = "compass-brief";

/// How long Not now (Defer) keeps a recommendation out of the Brief: it then comes back on
/// its own. Not useful (Ignore) keeps it out until its evidence changes, which gives it a
/// new id, so the two aren't the same press under two names.
pub const DEFER_DAYS: u64 = 7;

pub(crate) fn project_states(lines: &[Line], items: &[Item]) -> BTreeMap<String, State> {
    let now = crate::todos::now();
    let mut states = BTreeMap::new();
    for line in lines {
        let state = match line.kind.as_str() {
            "brief_defer" if now.saturating_sub(line.at) >= DEFER_DAYS * 86_400_000 => {
                states.remove(&line.id);
                continue;
            }
            "brief_defer" => State::Deferred,
            "brief_ignore" => State::Ignored,
            "brief_request" => State::Blocked, // Resolves to its To-do state below.
            "brief_restore" => {
                states.remove(&line.id);
                continue;
            }
            _ => continue,
        };
        states.insert(line.id.clone(), state);
    }
    for item in items.iter().filter(|item| item.source == SOURCE) {
        if let Some(id) = item.id.strip_prefix("brief-") {
            let state = match item.effective {
                todos::State::Todo => State::AwaitingApproval,
                todos::State::Doing => State::InProgress,
                todos::State::Done => State::AwaitingValidation,
            };
            states.insert(id.to_owned(), state);
        }
    }
    states
}

pub fn apply(root: &Path, rec: &Recommendation, action: Action) -> io::Result<String> {
    let mut result = apply_many(root, std::slice::from_ref(rec), action)?;
    Ok(result.remove(0))
}

pub fn apply_many(root: &Path, recs: &[Recommendation], action: Action) -> io::Result<Vec<String>> {
    apply_many_with(root, recs, action, compass::read)
}

pub fn apply_many_with(
    root: &Path,
    recs: &[Recommendation],
    action: Action,
    read: fn(&Tracked, u64) -> compass::Project,
) -> io::Result<Vec<String>> {
    let tracking = Tracking::load();
    let tracked = tracking
        .tracked
        .iter()
        .find(|t| t.folder == root)
        .ok_or_else(|| io::Error::other("This workspace is no longer tracked by Compass."))?;
    apply_snapshot(tracked, recs, action, read)
}

/// Explicitly unlock on scope exit. A concurrently forked process can keep an
/// inherited descriptor alive briefly even after this thread closes its copy.
struct JournalLock(fs::File);

impl JournalLock {
    fn acquire(file: fs::File) -> io::Result<Self> {
        let until = std::time::Instant::now() + std::time::Duration::from_millis(250);
        loop {
            match file.try_lock() {
                Ok(()) => return Ok(Self(file)),
                Err(fs::TryLockError::WouldBlock) if std::time::Instant::now() < until => {
                    std::thread::sleep(std::time::Duration::from_millis(10));
                }
                Err(fs::TryLockError::WouldBlock) => {
                    return Err(io::Error::other(
                        "Compass is updating this workspace. Try again.",
                    ));
                }
                Err(fs::TryLockError::Error(error)) => return Err(error),
            }
        }
    }
}

impl Drop for JournalLock {
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}

#[cfg(test)]
fn apply_in(tracked: &Tracked, recs: &[Recommendation], action: Action) -> io::Result<Vec<String>> {
    apply_snapshot(tracked, recs, action, compass::read)
}

fn apply_snapshot(
    tracked: &Tracked,
    recs: &[Recommendation],
    action: Action,
    read: fn(&Tracked, u64) -> compass::Project,
) -> io::Result<Vec<String>> {
    if recs.is_empty() || recs.len() > 5 {
        return Err(io::Error::other(
            "Select one to five current recommendations.",
        ));
    }
    let root = &tracked.folder;
    let folder = root.join(".cellix");
    if let Err(e) = fs::create_dir(&folder)
        && e.kind() != io::ErrorKind::AlreadyExists
    {
        return Err(e);
    }
    if !fs::symlink_metadata(&folder)?.is_dir() {
        return Err(io::Error::other(
            "The workspace metadata directory must be a local directory.",
        ));
    }
    for name in [".gitignore", "compass.jsonl", "todos.jsonl"] {
        match fs::symlink_metadata(folder.join(name)) {
            Ok(meta) if !meta.is_file() => {
                return Err(io::Error::other(
                    "Workspace metadata must be regular files.",
                ));
            }
            Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
            _ => {}
        }
    }
    // Serialize only Brief writers, across processes. An abrupt exit releases the lock.
    let mut options = OpenOptions::new();
    options.create(true).append(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    let _guard = JournalLock::acquire(options.open(compass::log_file(root))?)?;
    let project = read(tracked, todos::now());
    let fresh = compass::brief::read(&project);
    let mut unique = std::collections::BTreeSet::new();
    for rec in recs {
        if !unique.insert(&rec.id) || !fresh.recommendations.contains(rec) {
            return Err(io::Error::other(
                "The recommendation has changed. Refresh the Brief before acting.",
            ));
        }
        let current = project.brief_states.get(&rec.id);
        match (action, current) {
            (Action::Request, Some(State::Ignored | State::Deferred)) => {
                return Err(io::Error::other(
                    "Restore the recommendation before requesting work.",
                ));
            }
            (Action::Request, Some(State::Blocked)) => {
                return Err(io::Error::other(
                    "The linked work item was removed. Review its history before requesting further work.",
                ));
            }
            (
                Action::Defer | Action::Ignore | Action::Restore,
                Some(
                    State::AwaitingApproval
                    | State::Scheduled
                    | State::Accepted
                    | State::AwaitingValidation
                    | State::InProgress
                    | State::Blocked,
                ),
            ) => return Err(io::Error::other("Manage the linked work item in To-dos.")),
            _ => {}
        }
    }
    let items = todos::list(root);
    let lines = compass::load(root);
    let mut results = Vec::new();
    for rec in recs {
        match write_one(root, rec, action, &items, &lines) {
            Ok(message) => results.push(message),
            Err(error) => {
                return Err(io::Error::other(format!(
                    "{} of {} recommendations recorded. Could not finish {}: {error}. Refresh to inspect linked work before retrying.",
                    results.len(),
                    recs.len(),
                    rec.title
                )));
            }
        }
    }
    Ok(results)
}

impl Recommendation {
    pub fn work_description(&self) -> String {
        let mut description = format!(
            "{}\n\nExpected benefit\n{}\n\nAcceptance criteria\n{}\n\nEvidence\n{}",
            self.reason,
            self.benefit,
            self.acceptance.join("\n"),
            self.evidence.join("\n")
        );
        if !self.dependencies.is_empty() {
            description.push_str(&format!(
                "\n\nDependencies\n{}",
                self.dependencies.join("\n")
            ));
        }
        description
    }
}

fn write_one(
    root: &Path,
    rec: &Recommendation,
    action: Action,
    items: &[Item],
    lines: &[Line],
) -> io::Result<String> {
    let (kind, message) = match action {
        Action::Defer => ("brief_defer", "Deferred".into()),
        Action::Ignore => ("brief_ignore", "Ignored".into()),
        Action::Restore => ("brief_restore", "Restored".into()),
        Action::Request => {
            let id = format!("brief-{}", rec.id);
            if let Some(item) = items.iter().find(|item| item.id == id) {
                if item.source != SOURCE {
                    return Err(io::Error::other(
                        "A different work item already has this identifier.",
                    ));
                }
            } else {
                let description = rec.work_description();
                todos::add_as(
                    root,
                    &id,
                    todos::New {
                        text: &rec.title,
                        description: &description,
                        owner: compass::YOU,
                        source: SOURCE,
                        priority: todos::Priority::parse(&rec.priority)
                            .unwrap_or(todos::Priority::Medium),
                        ..Default::default()
                    },
                )?;
            }
            ("brief_request", format!("Linked To-do {id}"))
        }
    };
    // A crash between To-do creation and journaling is repaired on retry by its stable ID.
    if lines
        .iter()
        .rev()
        .find(|l| l.id == rec.id && l.kind.starts_with("brief_"))
        .is_none_or(|last| last.kind != kind)
    {
        compass::record(
            root,
            &Line {
                kind: kind.into(),
                id: rec.id.clone(),
                by: compass::YOU.into(),
                at: todos::now(),
                ..Default::default()
            },
        )?;
    }
    Ok(message)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::compass::{Kind, NewNote, NoteKind};

    #[test]
    fn a_brief_write_unlocks_when_another_descriptor_survives_it() {
        let temp = tempfile::NamedTempFile::new().unwrap();
        let held = temp.reopen().unwrap();
        let inherited = held.try_clone().unwrap();
        let guard = JournalLock::acquire(held).unwrap();
        assert!(matches!(
            temp.as_file().try_lock(),
            Err(fs::TryLockError::WouldBlock)
        ));
        drop(guard);
        temp.as_file().try_lock().unwrap();
        drop(inherited);
    }

    #[test]
    fn brief_decisions_survive_rereads_and_requests_link_one_reviewable_todo() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let project = Tracked::new(root, Kind::Product);
        let id = compass::note(
            root,
            NoteKind::Decision,
            NewNote {
                title: "Switch the export format".into(),
                by: "reviewer".into(),
                ..Default::default()
            },
        )
        .unwrap();
        let read = || compass::read(&project, todos::now());
        let rec = compass::brief::read(&read()).recommendations.remove(0);
        let act = |action| apply_in(&project, std::slice::from_ref(&rec), action);
        act(Action::Defer).unwrap();
        assert_eq!(read().brief_states[&rec.id], State::Deferred);
        act(Action::Ignore).unwrap();
        assert_eq!(read().brief_states[&rec.id], State::Ignored);
        assert!(act(Action::Request).is_err());
        assert!(todos::list(root).is_empty());
        act(Action::Restore).unwrap();
        assert!(!read().brief_states.contains_key(&rec.id));
        act(Action::Request).unwrap();
        act(Action::Request).unwrap();
        let items = todos::list(root);
        assert_eq!(items.len(), 1);
        assert!(items[0].description.contains(&rec.acceptance[0]));
        assert_eq!(read().brief_states[&rec.id], State::AwaitingApproval);
        todos::set(root, &items[0].id, todos::State::Done).unwrap();
        assert_eq!(read().brief_states[&rec.id], State::AwaitingValidation);
        todos::remove(root, &items[0].id).unwrap();
        assert_eq!(read().brief_states[&rec.id], State::Blocked);
        assert!(act(Action::Request).is_err());
        compass::confirm(root, &id).unwrap();
        assert!(act(Action::Ignore).is_err());
        assert!(todos::list(root).is_empty());
    }

    /// Not now keeps a recommendation out for `DEFER_DAYS`, then it's back by itself; Not
    /// useful keeps it out until its evidence changes.
    #[test]
    fn not_now_comes_back_after_a_week_and_not_useful_stays_out() {
        let line = |kind: &str, id: &str, days_ago: u64| Line {
            kind: kind.into(),
            at: todos::now() - days_ago * 86_400_000,
            id: id.into(),
            ..Default::default()
        };
        let lines = [
            line("brief_defer", "recent", 2),
            line("brief_defer", "old", DEFER_DAYS + 1),
            line("brief_ignore", "ignored", 400),
        ];
        let states = project_states(&lines, &[]);
        assert_eq!(states.get("recent"), Some(&State::Deferred));
        assert_eq!(states.get("old"), None, "back after {DEFER_DAYS} days");
        assert_eq!(states.get("ignored"), Some(&State::Ignored));
    }
}
