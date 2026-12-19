//! Machine-local approval records for one canonical workspace. These are reviewed
//! inputs to the broker; they never authorize a process, payment or acceptance.
pub mod evaluation;
pub mod leadership;
mod leaf_completion;
pub mod manage;

pub mod external;
pub mod outcomes;
pub mod pace;
pub mod problems;
pub mod reviews;
pub mod roles;
pub mod run_control;
pub mod scheduler;
pub mod stages;
use crate::harness::{self, Proposal};
use cellix_review::todos::{self, Item};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

pub mod lead_start;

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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub strategy_from: Option<String>,
    pub proposal: Proposal,
}

#[derive(Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Pin {
    pub revision: String,
    pub outcome: String,
    pub description: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    task_criteria: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    task_dependencies: Vec<String>,
    journal_bytes: usize,
    journal_sha256: String,
}

impl Pin {
    /// What the pinned to-do must meet to be done, as it was described when pinned.
    pub fn criteria(&self) -> &[String] {
        &self.task_criteria
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct History {
    schema_version: u16,
    workspace: Workspace,
    pub revisions: Vec<Revision>,
    pub pins: BTreeMap<String, Pin>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    stage_links: BTreeMap<String, stages::Link>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    coordination: Vec<leadership::Receipt>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub reviews: BTreeMap<String, reviews::Review>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub outcomes: BTreeMap<String, Vec<outcomes::Outcome>>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    bindings: BTreeMap<String, Vec<scheduler::Binding>>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    worker_grants: BTreeMap<String, external::Grant>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    run_control: Vec<run_control::Change>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    lead_starts: BTreeMap<String, lead_start::Receipt>,
    /// What agents reported wrong with their task or setup, for the person (schema 13).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    problems: Vec<problems::Problem>,
    /// How the person wants work paced: fast or thorough, and a time limit (schema 13).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pace: Option<pace::Pace>,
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
    strategy_from: Option<&str>,
) -> io::Result<String> {
    let mut value = match strategy_from {
        Some(source) => serde_json::to_value((2, root, previous, proposal, source))?,
        None => serde_json::to_value((1, root, previous, proposal))?,
    };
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
    let home = crate::settings::home()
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
        stage_links: BTreeMap::new(),
        coordination: Vec::new(),
        reviews: BTreeMap::new(),
        outcomes: BTreeMap::new(),
        bindings: BTreeMap::new(),
        worker_grants: BTreeMap::new(),
        run_control: Vec::new(),
        lead_starts: BTreeMap::new(),
        problems: Vec::new(),
        pace: None,
    }
}

/// A lightweight change indicator for the background Compass worker. The
/// projection itself always uses the fully validated record.
pub fn stamp(root: &Path) -> Option<(std::time::SystemTime, u64)> {
    let workspace = Workspace::open(root).ok()?;
    // Distinguish an unavailable/untrusted record from one never created.
    // The full read verifies ownership and permissions before exposing a receipt.
    let unavailable = Some((std::time::UNIX_EPOCH, u64::MAX));
    let meta = match record_file(&workspace, false).and_then(fs::symlink_metadata) {
        Ok(meta) if meta.is_file() => meta,
        Ok(_) => return unavailable,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return None,
        Err(_) => return unavailable,
    };
    // ctime changes on chmod/chown and content replacement, even when mtime
    // and length have been preserved. It is an invalidator, not an event date.
    let seconds = u64::try_from(meta.ctime()).ok()?;
    let nanos = u32::try_from(meta.ctime_nsec()).ok()?;
    let changed = std::time::UNIX_EPOCH.checked_add(std::time::Duration::new(seconds, nanos))?;
    Some((changed, meta.len()))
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
        if !matches!(history.schema_version, 1..=13)
            || history.schema_version < 13
                && (!history.problems.is_empty() || history.pace.is_some())
            || history.schema_version < 10 && !history.worker_grants.is_empty()
            || history.schema_version < 8 && !history.lead_starts.is_empty()
            || history.schema_version < 9 && !history.stage_links.is_empty()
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
        let mut seen = BTreeMap::new();
        let mut previous_contract = None;
        for revision in &history.revisions {
            if let Some(source) = &revision.strategy_from
                && (history.schema_version < 5
                    || seen.get(source.as_str()).copied() != Some(&revision.proposal.strategy)
                    || previous_contract != Some(&revision.proposal.contract))
            {
                return Err(invalid("invalid restored strategy or changed contract"));
            }
            seen.insert(revision.id.as_str(), &revision.proposal.strategy);
            previous_contract = Some(&revision.proposal.contract);
            harness::parse(&serde_json::to_vec(&revision.proposal)?).map_err(invalid)?;
            if revision_id(
                &workspace,
                previous,
                &revision.proposal,
                revision.strategy_from.as_deref(),
            )? != revision.id
            {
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
        stages::validate(&history)?;
        external::validate(&history)?;
        scheduler::validate(&history)?;
        run_control::validate(&history)?;
        problems::validate(&history)?;
        lead_start::validate(&history)?;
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

/// What a removed record is kept as: when and why it was taken off, and the record itself.
#[derive(Serialize)]
struct Removed<'a> {
    removed_at_unix_ms: u64,
    reason: &'a str,
    record: &'a History,
}

/// Takes the workspace's approved harness off, only while `head` is still its approved
/// revision: the record is kept aside, with `reason`, in `removed/` beside the records, and
/// the workspace then has no approved harness, as one never set up has none. Gives where it's
/// kept.
pub fn remove(root: &Path, head: &str, reason: &str) -> io::Result<PathBuf> {
    let workspace = Workspace::open(root)?;
    let path = record_file(&workspace, false)?;
    crate::integrations::with_settings_lock(&path, || {
        let record = History::read(root)?;
        if record.workspace != workspace {
            return Err(invalid("workspace changed during removal"));
        }
        if record.head() != Some(head) {
            return Err(invalid("the approved revision changed; read it again"));
        }
        let folder = path.parent().unwrap().join("removed");
        owned_directory(&folder, true)?;
        let at = cellix_review::todos::now();
        let stem = path.file_stem().unwrap().to_string_lossy();
        let kept = folder.join(format!("{stem}-{at}.json"));
        let bytes = serde_json::to_vec(&Removed {
            removed_at_unix_ms: at,
            reason,
            record: &record,
        })?;
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&kept)?;
        file.write_all(&bytes)?;
        file.sync_all()?;
        File::open(&folder)?.sync_all()?;
        fs::remove_file(&path)?;
        File::open(path.parent().unwrap())?.sync_all()?;
        Ok(kept)
    })
}

/// What the Agents tab says of a workspace's approved harness.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Summary {
    /// The approved strategy's workflow, by its id; None for a single lead.
    pub workflow: Option<String>,
    /// Whether new delivery is paused.
    pub paused: bool,
    /// The role file that follows the logical lead.
    pub lead_stem: Option<String>,
    /// The logical lead's provider: the one recorded, or the one proposed.
    pub lead: Option<String>,
    /// The approved revision's id.
    pub revision: String,
}

/// The approved harness at its head revision, or None where nothing is approved or its
/// record can't be read.
pub fn summary(root: &Path) -> Option<Summary> {
    let history = History::read(root).ok()?;
    let approved = history.revisions.last()?;
    let strategy = &approved.proposal.strategy;
    let recorded = leadership::status(history.coordination()).lead;
    Some(Summary {
        workflow: strategy.workflow.as_ref().map(|w| w.id.clone()),
        paused: history.ensure_running().is_err(),
        lead_stem: match &strategy.workflow {
            None => Some(roles::LEAD.to_string()),
            Some(workflow) => workflow
                .roles
                .iter()
                .find(|r| r.execution == crate::harness::workflow::Execution::Lead)
                .map(|r| r.id.clone()),
        },
        lead: recorded
            .map(str::to_owned)
            .or_else(|| strategy.preferred_lead.clone()),
        revision: approved.id.clone(),
    })
}

/// Re-check exactly what the user saw, including the previously active head.
pub fn approve(root: &Path, expected: &History, proposal: Proposal) -> io::Result<String> {
    let mut id = String::new();
    update(root, |record| {
        if record.workspace != expected.workspace {
            return Err(invalid("the workspace changed during review"));
        }
        let current = harness::read_file(&harness::path(&record.workspace.path))?;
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
        id = revision_id(&record.workspace, record.head(), &proposal, None)?;
        record.revisions.push(Revision {
            strategy_from: None,
            id: id.clone(),
            proposal,
        });
        Ok(true)
    })?;
    Ok(id)
}

/// Reconstruct only the earlier execution strategy. The active contract supplies
/// the requirements and resource boundary and the usual parser checks compatibility.
pub fn restoration(history: &History, target: &str) -> io::Result<Proposal> {
    let current = history
        .revisions
        .last()
        .ok_or_else(|| invalid("no active project contract"))?;
    let previous = history.revision(target)?;
    let mut data = serde_json::to_value(&current.proposal)?;
    data["strategy"] = serde_json::to_value(&previous.proposal.strategy)?;
    harness::parse(&serde_json::to_vec(&data)?).map_err(invalid)
}

#[derive(Clone, Copy)]
pub enum StrategySource<'a> {
    Revision(&'a str),
    Candidate(&'a Path),
}

impl StrategySource<'_> {
    pub fn preview(self, history: &History) -> io::Result<Proposal> {
        match self {
            Self::Revision(target) => restoration(history, target),
            Self::Candidate(path) => {
                let current = history
                    .revisions
                    .last()
                    .ok_or_else(|| invalid("no active project contract"))?;
                let candidate = harness::read_file(path)?;
                if candidate.contract != current.proposal.contract {
                    return Err(invalid(
                        "a strategy candidate must retain the full active contract",
                    ));
                }
                Ok(candidate)
            }
        }
    }
}

pub fn select_strategy(
    root: &Path,
    expected: &History,
    source: StrategySource<'_>,
    shown: Proposal,
) -> io::Result<String> {
    let mut id = String::new();
    update(root, |record| {
        if record.workspace != expected.workspace {
            return Err(invalid("workspace changed during review"));
        }
        let current = record
            .revisions
            .last()
            .ok_or_else(|| invalid("no active project contract"))?;
        let restored = match source {
            StrategySource::Revision(target) => Some(target),
            StrategySource::Candidate(_) => None,
        };
        let proposal = source.preview(record)?;
        if proposal != shown {
            return Err(invalid("the proposed strategy changed during review"));
        }
        if expected.head() != Some(current.id.as_str()) {
            if current.strategy_from.as_deref() == restored
                && current.proposal == shown
                && record.revisions.iter().rev().nth(1).map(|r| r.id.as_str()) == expected.head()
            {
                id = current.id.clone();
                return Ok(false);
            }
            return Err(invalid("the active revision changed during review"));
        }
        if current.proposal == proposal {
            id = current.id.clone();
            return Ok(false);
        }
        id = revision_id(&record.workspace, record.head(), &proposal, restored)?;
        record.revisions.push(Revision {
            id: id.clone(),
            strategy_from: restored.map(str::to_owned),
            proposal,
        });
        if restored.is_some() {
            record.schema_version = record.schema_version.max(5);
        }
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
    read_work_log(open_work_log(root, None)?)
}

/// Open a fixed leaf under the workspace's .cellix directory. Anchor both components
/// to directory descriptors so a rename or symlink cannot redirect a read.
fn local_file(root: &Path, leaf: &std::ffi::CStr) -> io::Result<File> {
    use std::os::fd::{AsRawFd, FromRawFd};
    let project = File::open(root)?;
    // SAFETY: only static, single-component names are opened; successful descriptors
    // are owned by one File.
    let open = |parent: &File, name: &std::ffi::CStr, flags| {
        let fd = unsafe {
            libc::openat(
                parent.as_raw_fd(),
                name.as_ptr(),
                libc::O_CLOEXEC | libc::O_NOFOLLOW | libc::O_NONBLOCK | flags,
            )
        };
        if fd < 0 {
            Err(io::Error::last_os_error())
        } else {
            Ok(unsafe { File::from_raw_fd(fd) })
        }
    };
    let folder = open(&project, c".cellix", libc::O_DIRECTORY)?;
    open(&folder, leaf, 0)
}

fn open_work_log(root: &Path, expected: Option<&Workspace>) -> io::Result<File> {
    use std::os::fd::{AsRawFd, FromRawFd};
    let project = File::open(root)?;
    let dir = project.metadata()?;
    if expected
        .is_some_and(|workspace| workspace.device != dir.dev() || workspace.inode != dir.ino())
    {
        return Err(invalid("workspace changed before To-do completion"));
    }
    // SAFETY: only static, single-component names are opened; successful descriptors
    // are owned by one File. Pin the directory descriptor before opening the log.
    let open = |parent: &File, name: &std::ffi::CStr, flags| {
        let fd = unsafe {
            libc::openat(
                parent.as_raw_fd(),
                name.as_ptr(),
                libc::O_CLOEXEC | libc::O_NOFOLLOW | libc::O_NONBLOCK | flags,
            )
        };
        if fd < 0 {
            Err(io::Error::last_os_error())
        } else {
            Ok(unsafe { File::from_raw_fd(fd) })
        }
    };
    let folder = open(&project, c".cellix", libc::O_RDONLY | libc::O_DIRECTORY)?;
    let access = if expected.is_some() {
        libc::O_RDWR | libc::O_APPEND
    } else {
        libc::O_RDONLY
    };
    let file = open(&folder, c"todos.jsonl", access)?;
    let meta = file.metadata()?;
    if expected.is_some() {
        let dir = folder.metadata()?;
        // SAFETY: geteuid has no preconditions.
        let uid = unsafe { libc::geteuid() };
        if !meta.is_file()
            || meta.uid() != uid
            || dir.uid() != uid
            || meta.mode() & 0o022 != 0
            || dir.mode() & 0o022 != 0
        {
            return Err(invalid(
                "To-do completion requires a locally owned protected log",
            ));
        }
    }
    if meta.nlink() != 1 {
        return Err(invalid(
            "expected a workspace-local To-do log with one link",
        ));
    }
    Ok(file)
}

fn read_work_log(file: File) -> io::Result<WorkLog> {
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
    pin_work(root, key, revision, None, &[])
}

/// Pins work that waits on other to-dos, by their numbers or ids: it can't be given out until
/// each is accepted, and To assign says so ("after #1"). In adpilot the lead said #2 needed #1
/// only in words, and #2 went out first (13 December 2026).
pub fn pin_after(root: &Path, key: &str, revision: &str, after: &[&str]) -> io::Result<String> {
    pin_work(root, key, revision, None, after)
}

/// Attach the exact recommendation the operator requested to its existing To-do.
/// The journal and approval record have separate locks. A retry resolves the same
/// To-do and snapshot, including after an interruption between those writes.
pub(crate) fn pin_recommendation(
    root: &Path,
    revision: &str,
    recommendation: &cellix_review::compass::brief::Recommendation,
) -> io::Result<String> {
    let id = format!("brief-{}", recommendation.id);
    pin_work(root, &id, revision, Some(recommendation), &[])
}

fn pin_work(
    root: &Path,
    key: &str,
    revision: &str,
    recommendation: Option<&cellix_review::compass::brief::Recommendation>,
    after: &[&str],
) -> io::Result<String> {
    if key.trim_start_matches('#').trim().is_empty() {
        return Err(invalid("give a To-do number or ID"));
    }
    let list = work_log(root)?;
    let chosen =
        todos::find(&list.items, key).ok_or_else(|| invalid("no unique matching To-do"))?;
    let mut waits_on = Vec::new();
    for key in after {
        let item = todos::find(&list.items, key)
            .ok_or_else(|| invalid(format!("no unique To-do matches {key}")))?;
        if item.id == chosen.id {
            return Err(invalid("a To-do can't wait on itself"));
        }
        if !waits_on.contains(&item.id) {
            waits_on.push(item.id.clone());
        }
    }
    if let Some(rec) = recommendation {
        if chosen.id != key
            || chosen.source != "compass-brief"
            || chosen.text != rec.title
            || chosen.description != rec.work_description()
        {
            return Err(invalid(
                "the linked To-do differs from the requested recommendation",
            ));
        }
        if rec.acceptance.is_empty()
            || rec.acceptance.len() > 32
            || rec.acceptance.iter().any(|text| {
                text.trim().is_empty() || text.len() > 1024 || text.chars().any(char::is_control)
            })
            || rec.dependencies.len() > 8
        {
            return Err(invalid("invalid recommendation criteria or dependencies"));
        }
        for dependency in &rec.dependencies {
            check_task_id(dependency)?;
            if dependency == key {
                return Err(invalid("the recommendation depends on itself"));
            }
        }
    }
    let proposed = Pin {
        revision: revision.to_owned(),
        outcome: chosen.text.clone(),
        description: chosen.description.clone(),
        task_criteria: recommendation
            .map(|r| r.acceptance.clone())
            .unwrap_or_default(),
        task_dependencies: recommendation.map_or(waits_on, |r| r.dependencies.clone()),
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
                if recommendation.is_some()
                    && (pin.task_criteria != proposed.task_criteria
                        || pin.task_dependencies != proposed.task_dependencies)
                {
                    return Err(invalid(
                        "an earlier pin has different recommendation criteria",
                    ));
                }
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
    if stages::eligible(root, &record, id).is_err() {
        blockers.push("workflow_stage_not_ready");
    }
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
    /// The to-dos, by id, this work waits on: each accepted before it's given out.
    pub fn waits_on(&self) -> &[String] {
        &self.task_dependencies
    }

    /// Who has taken pinned to-do `item` from the harness since it was pinned, where it isn't
    /// `worker`: nobody when its owner is the person, `worker`, or still the one it had when
    /// it was pinned. That one is who made it (`cellix todo add` names the agent that runs
    /// it), and pinning gave it to the harness, whose bindings say who has it from then on.
    pub fn taken_by<'a>(&self, log: &WorkLog, item: &'a Item, worker: &str) -> Option<&'a str> {
        let owner = item.owner.as_str();
        if owner.is_empty() || owner == todos::YOU || owner == worker {
            return None;
        }
        let pinned = log.bytes.get(..self.journal_bytes).and_then(|prefix| {
            let since = prefix
                .split(|b| *b == b'\n')
                .filter(|l| !l.is_empty())
                .count();
            let (items, _) = todos::replay(log.events.get(..since)?);
            items.into_iter().find(|i| i.id == item.id).map(|i| i.owner)
        });
        (pinned.as_deref() != Some(owner)).then_some(owner)
    }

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
        let mut position = since;
        for batch in later.split_inclusive(can_remove) {
            todos::apply_to_at(&mut items, &mut next, batch, position);
            position += batch.len();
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
