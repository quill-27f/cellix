//! Machine-local approval records for one canonical workspace. These are reviewed
//! inputs to the broker; they never authorize a process, payment or acceptance.
pub mod leadership;

pub mod outcomes;
pub mod reviews;
pub mod run_control;
pub mod scheduler;
use crate::harness::{self, Proposal};
use cellix_review::todos::{self, Item};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

const MAX_RECORD: usize = 16 * 1024 * 1024;

#[derive(Debug, Serialize, Deserialize, Eq, PartialEq)]
#[serde(deny_unknown_fields)]
struct Workspace {
    path: PathBuf,
    device: u64,
    inode: u64,
}

impl Workspace {
    fn open(root: &Path) -> io::Result<Self> {
        let path = dunce::canonicalize(root)?;
        let metadata = fs::metadata(&path)?;
        if !metadata.is_dir() {
            return Err(io::Error::other("expected a workspace directory"));
        }
        Ok(Self {
            path,
            device: metadata.dev(),
            inode: metadata.ino(),
        })
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Revision {
    pub id: String,
    pub proposal: Proposal,
}

#[derive(Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Pin {
    pub revision: String,
    pub outcome: String,
    pub description: String,
    journal_bytes: usize,
    journal_sha256: String,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct History {
    schema_version: u16,
    workspace: Workspace,
    pub revisions: Vec<Revision>,
    pub pins: BTreeMap<String, Pin>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    coordination: Vec<leadership::Receipt>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub reviews: BTreeMap<String, reviews::Review>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub outcomes: BTreeMap<String, Vec<outcomes::Outcome>>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    bindings: BTreeMap<String, Vec<scheduler::Binding>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    run_control: Vec<run_control::Change>,
}

fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.into())
}

/// Stable native and externally assigned To-do IDs share the existing CLI
/// boundary. Provider registry identifiers have a separate, shorter grammar.
pub fn check_task_id(id: &str) -> io::Result<()> {
    if id.is_empty() || id.len() > 256 || id.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err(invalid("give the full stable To-do ID"));
    }
    Ok(())
}

fn revision_id(
    root: &Workspace,
    previous: Option<&str>,
    proposal: &Proposal,
) -> io::Result<String> {
    let mut value = serde_json::to_value((1, root, previous, proposal))?;
    value.sort_all_objects();
    let bytes = serde_json::to_vec(&value)?;
    Ok(format!("{:x}", Sha256::digest(bytes)))
}

fn owned_directory(path: &Path, create: bool) -> io::Result<()> {
    if create {
        let result = fs::DirBuilder::new().mode(0o700).create(path);
        if let Err(e) = result
            && e.kind() != io::ErrorKind::AlreadyExists
        {
            return Err(e);
        }
    }
    let metadata = fs::symlink_metadata(path)?;
    // SAFETY: geteuid has no preconditions or side effects.
    if !metadata.is_dir()
        || metadata.uid() != unsafe { libc::geteuid() }
        || metadata.mode() & 0o022 != 0
    {
        return Err(invalid(format!(
            "untrusted settings directory: {}",
            path.display()
        )));
    }
    Ok(())
}

fn record_file(workspace: &Workspace, create: bool) -> io::Result<PathBuf> {
    let home = std::env::var_os("HOME")
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "no user settings directory"))?;
    let home = dunce::canonicalize(home)?;
    // Versioned and deterministic across compiler releases. Unix paths may contain
    // non-UTF-8 bytes, so key their complete native representation.
    use std::os::unix::ffi::OsStrExt;
    let mut hash = Sha256::new();
    hash.update(b"cellix-harness-workspace-v1\0");
    hash.update(workspace.path.as_os_str().as_bytes());
    let name = format!("{:x}.json", hash.finalize());
    if !create {
        // A draft-only workspace needs no local state or trusted write directory.
        // Never open a record until the checks below have verified its ancestors.
        fs::symlink_metadata(home.join(".config/cellix/harness-revisions").join(&name))?;
    }
    let mut folder = home.clone();
    if folder
        .join(".config/cellix/harness-revisions")
        .starts_with(&workspace.path)
    {
        return Err(invalid("approval records must be outside the workspace"));
    }
    owned_directory(&home, false)?;
    for segment in [".config", "cellix", "harness-revisions"] {
        folder.push(segment);
        owned_directory(&folder, create)?;
    }
    Ok(folder.join(name))
}

fn bounded(mut file: File, max: usize) -> io::Result<Vec<u8>> {
    let meta = file.metadata()?;
    if !meta.is_file() || meta.len() > max as u64 {
        return Err(invalid("expected a bounded regular file"));
    }
    let mut bytes = Vec::new();
    (&mut file).take(max as u64 + 1).read_to_end(&mut bytes)?;
    if bytes.len() > max {
        return Err(invalid("record exceeds the size limit"));
    }
    Ok(bytes)
}

fn no_follow(path: &Path) -> io::Result<File> {
    OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NONBLOCK | libc::O_NOFOLLOW)
        .open(path)
}

fn empty(workspace: Workspace) -> History {
    History {
        schema_version: 1,
        workspace,
        revisions: Vec::new(),
        pins: BTreeMap::new(),
        coordination: Vec::new(),
        reviews: BTreeMap::new(),
        outcomes: BTreeMap::new(),
        bindings: BTreeMap::new(),
        run_control: Vec::new(),
    }
}

/// A lightweight change indicator for the background Compass worker. The
/// projection itself always uses the fully validated record.
pub fn stamp(root: &Path) -> Option<(std::time::SystemTime, u64)> {
    let workspace = Workspace::open(root).ok()?;
    let path = record_file(&workspace, false).ok()?;
    let meta = fs::symlink_metadata(path).ok()?;
    if !meta.is_file() {
        return None;
    }
    Some((meta.modified().ok()?, meta.len()))
}

impl History {
    pub fn coordination(&self) -> &[leadership::Receipt] {
        &self.coordination
    }

    pub fn head(&self) -> Option<&str> {
        self.revisions.last().map(|r| r.id.as_str())
    }

    pub fn revision(&self, id: &str) -> io::Result<&Revision> {
        self.revisions
            .iter()
            .find(|r| r.id == id)
            .ok_or_else(|| invalid("unknown approved revision"))
    }

    pub fn read(root: &Path) -> io::Result<Self> {
        let workspace = Workspace::open(root)?;
        let file = match record_file(&workspace, false).and_then(|path| no_follow(&path)) {
            Ok(file) => file,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(empty(workspace)),
            Err(e) => return Err(e),
        };
        let meta = file.metadata()?;
        // SAFETY: geteuid has no preconditions.
        if meta.uid() != unsafe { libc::geteuid() } || meta.mode() & 0o077 != 0 {
            return Err(invalid(
                "approval record must be owned privately by this account",
            ));
        }
        let history: Self = serde_json::from_slice(&bounded(file, MAX_RECORD)?)?;
        if !matches!(history.schema_version, 1..=4 | 6)
            || (history.schema_version < 2 && !history.coordination.is_empty())
            || (history.schema_version < 3 && !history.reviews.is_empty())
            || history.schema_version < 4 && !history.outcomes.is_empty()
            || history.schema_version < 6
                && (!history.bindings.is_empty() || !history.run_control.is_empty())
            || history.workspace != workspace
        {
            return Err(invalid(
                "approval record does not match this workspace or schema",
            ));
        }
        let mut previous = None;
        for revision in &history.revisions {
            harness::parse(&serde_json::to_vec(&revision.proposal)?).map_err(invalid)?;
            if revision_id(&workspace, previous, &revision.proposal)? != revision.id {
                return Err(invalid(
                    "approval record has an inconsistent revision history",
                ));
            }
            previous = Some(&revision.id);
        }
        let known: BTreeSet<_> = history.revisions.iter().map(|r| r.id.as_str()).collect();
        if history
            .pins
            .values()
            .any(|pin| !known.contains(pin.revision.as_str()))
        {
            return Err(invalid("a work pin references an unknown revision"));
        }
        leadership::validate(&history)?;
        reviews::validate(&history)?;
        outcomes::validate(&history)?;
        scheduler::validate(&history)?;
        run_control::validate(&history)?;
        Ok(history)
    }
}

fn update(root: &Path, edit: impl FnOnce(&mut History) -> io::Result<bool>) -> io::Result<()> {
    let workspace = Workspace::open(root)?;
    let path = record_file(&workspace, true)?;
    crate::integrations::with_settings_lock(&path, || {
        let mut record = History::read(root)?;
        if record.workspace != workspace {
            return Err(invalid("workspace changed during update"));
        }
        if !edit(&mut record)? {
            return Ok(());
        }
        let bytes = serde_json::to_vec(&record)?;
        if bytes.len() > MAX_RECORD {
            return Err(invalid("approval record exceeds 16 MiB"));
        }
        let folder = path.parent().unwrap();
        let mut next = tempfile::NamedTempFile::new_in(folder)?;
        next.write_all(&bytes)?;
        next.as_file().sync_all()?;
        next.persist(&path).map_err(|e| e.error)?;
        File::open(folder)?.sync_all()
    })
}

/// Re-check exactly what the user saw, including the previously active head.
pub fn approve(root: &Path, expected: &History, proposal: Proposal) -> io::Result<String> {
    let mut id = String::new();
    update(root, |record| {
        if record.workspace != expected.workspace {
            return Err(invalid("the workspace changed during review"));
        }
        let current = harness::read_file(&record.workspace.path.join(harness::FILE_NAME))?;
        if current != proposal {
            return Err(invalid("the proposal changed during review"));
        }
        if let Some(last) = record.revisions.last()
            && last.proposal == proposal
        {
            id = last.id.clone();
            return Ok(false);
        }
        if record.head() != expected.head() {
            return Err(invalid("the approved revision changed during review"));
        }
        id = revision_id(&record.workspace, record.head(), &proposal)?;
        record.revisions.push(Revision {
            id: id.clone(),
            proposal,
        });
        Ok(true)
    })?;
    Ok(id)
}

pub struct WorkLog {
    bytes: Vec<u8>,
    events: Vec<todos::Event>,
    pub items: Vec<Item>,
}

/// Read the same To-do event format as the workspace. A non-regular input or
/// incomplete history fails closed before pinning or computing dispatch eligibility.
pub fn work_log(root: &Path) -> io::Result<WorkLog> {
    use std::os::fd::{AsRawFd, FromRawFd};
    let project = File::open(root)?;
    // SAFETY: only static, single-component names are opened; successful descriptors
    // are owned by one File. Pin the directory descriptor before opening the log.
    let open = |parent: &File, name: &std::ffi::CStr, flags| {
        let fd = unsafe {
            libc::openat(
                parent.as_raw_fd(),
                name.as_ptr(),
                libc::O_RDONLY | libc::O_CLOEXEC | libc::O_NOFOLLOW | libc::O_NONBLOCK | flags,
            )
        };
        if fd < 0 {
            Err(io::Error::last_os_error())
        } else {
            Ok(unsafe { File::from_raw_fd(fd) })
        }
    };
    let folder = open(&project, c".cellix", libc::O_DIRECTORY)?;
    let file = open(&folder, c"todos.jsonl", 0)?;
    if file.metadata()?.nlink() != 1 {
        return Err(invalid(
            "expected a workspace-local To-do log with one link",
        ));
    }
    let bytes = bounded(file, MAX_RECORD)?;
    if !bytes.is_empty() && bytes.last() != Some(&b'\n') {
        return Err(invalid("To-do history is incomplete"));
    }
    let events = bytes
        .split(|b| *b == b'\n')
        .filter(|l| !l.is_empty())
        .map(serde_json::from_slice)
        .collect::<Result<Vec<todos::Event>, _>>()?;
    let (items, _) = todos::checked_replay(&events)?;
    Ok(WorkLog {
        bytes,
        events,
        items,
    })
}

pub fn pin(root: &Path, key: &str, revision: &str) -> io::Result<String> {
    if key.trim_start_matches('#').trim().is_empty() {
        return Err(invalid("give a To-do number or ID"));
    }
    let list = work_log(root)?;
    let chosen =
        todos::find(&list.items, key).ok_or_else(|| invalid("no unique matching To-do"))?;
    let proposed = Pin {
        revision: revision.to_owned(),
        outcome: chosen.text.clone(),
        description: chosen.description.clone(),
        journal_bytes: list.bytes.len(),
        journal_sha256: format!("{:x}", Sha256::digest(&list.bytes)),
    };
    update(root, |record| {
        let current = work_log(root)?;
        let item = current
            .items
            .iter()
            .find(|i| i.id == chosen.id)
            .ok_or_else(|| invalid("To-do disappeared before pinning"))?;
        if let Some(pin) = record.pins.get(&item.id) {
            if pin.revision == revision {
                if let Some(reason) = pin.work_blocker(&current, &item.id) {
                    return Err(invalid(reason));
                }
                return Ok(false);
            }
            return Err(invalid("work is already pinned to another revision"));
        }
        if record.head() != Some(revision) {
            return Err(invalid(
                "pinning requires the full current approved revision ID",
            ));
        }
        if let Some(reason) = proposed.work_blocker(&current, &item.id) {
            return Err(invalid(reason));
        }
        record.pins.insert(item.id.clone(), proposed);
        Ok(true)
    })?;
    Ok(chosen.id.clone())
}

#[derive(Serialize)]
pub struct Preflight {
    pub dispatch_allowed: bool,
    pub todo_id: String,
    pub revision: String,
    pub blockers: Vec<&'static str>,
}

/// There is intentionally no success branch until worker identity, isolation,
/// native account/billing, leases and approval enforcement can be attested.
pub fn preflight(root: &Path, id: &str) -> io::Result<Preflight> {
    let record = History::read(root)?;
    let pin = record
        .pins
        .get(id)
        .ok_or_else(|| invalid("no approved revision pinned to this To-do"))?;
    let mut blockers = vec![
        "worker_isolation_unverified",
        "native_account_and_billing_unverified",
    ];
    let live = work_log(root)?;
    if let Some(reason) = pin.work_blocker(&live, id) {
        blockers.push(reason);
    }
    Ok(Preflight {
        dispatch_allowed: false,
        todo_id: id.into(),
        revision: pin.revision.clone(),
        blockers,
    })
}

impl Pin {
    pub fn work_blocker(&self, log: &WorkLog, id: &str) -> Option<&'static str> {
        let Some(prefix) = log.bytes.get(..self.journal_bytes) else {
            return Some("todo_history_changed");
        };
        if format!("{:x}", Sha256::digest(prefix)) != self.journal_sha256 {
            return Some("todo_history_changed");
        }
        let item = log.items.iter().find(|i| i.id == id);
        if item.is_some() && self.journal_bytes < log.bytes.len() {
            let since = prefix
                .split(|b| *b == b'\n')
                .filter(|l| !l.is_empty())
                .count();
            if !log.continuously_present(since, id) {
                return Some("todo_recreated");
            }
        }
        match item {
            None => Some("todo_removed"),
            Some(item) if item.text != self.outcome || item.description != self.description => {
                Some("todo_changed")
            }
            Some(item) if item.effective == todos::State::Done => Some("todo_closed"),
            _ => None,
        }
    }
}

impl WorkLog {
    // All numbers in this exact event stream were validated when opening the log.
    // Ask native replay whether the ID survived every operation that can retire it.
    fn continuously_present(&self, since: usize, id: &str) -> bool {
        let can_remove = |e: &todos::Event| {
            matches!(
                e,
                todos::Event::Remove { .. }
                    | todos::Event::Number { .. }
                    | todos::Event::Clear { .. }
                    | todos::Event::Replace { .. }
            )
        };
        let later = &self.events[since..];
        if !later.iter().any(can_remove) {
            return true;
        }
        let (mut items, mut next) = todos::replay(&self.events[..since]);
        let Some(original) = items.iter().find(|i| i.id == id) else {
            return false;
        };
        let identity = (
            original.number,
            original.at,
            original.source.clone(),
            original.parent.clone(),
        );
        for batch in later.split_inclusive(can_remove) {
            todos::apply_to(&mut items, &mut next, batch);
            if !items.iter().any(|i| {
                i.id == id
                    && i.number == identity.0
                    && i.at == identity.1
                    && i.source == identity.2
                    && i.parent == identity.3
            }) {
                return false;
            }
        }
        true
    }
}
