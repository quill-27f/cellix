//! An operator grants one configured local MCP client access to its assigned
//! work. The workspace stores an opaque digest. Its bearer stays in a
//! private machine-local file outside the repository.
use super::{History, Workspace, bounded, invalid, no_follow, record_file, scheduler, update};
use cellix_review::harness::providers::check_id;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use std::fs::File;
use std::io::{self, Read, Write};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    Lead,
    Worker,
    Both,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Scope {
    pub id: String,
    pub participant: String,
    pub provider: String,
    pub role: Role,
    pub capabilities: Vec<String>,
    pub worktree: PathBuf,
    device: u64,
    inode: u64,
    pub approved_revision: String,
}

impl Scope {
    /// Its checkout, and the device and inode it had when the grant was reviewed.
    pub(super) fn checkout(&self) -> (&Path, (u64, u64)) {
        (&self.worktree, (self.device, self.inode))
    }

    fn check(&self) -> io::Result<()> {
        for id in [&self.id, &self.provider] {
            check_id(id).map_err(invalid)?;
        }
        if !cellix_review::todos::external::valid_name(&self.participant) {
            return Err(invalid("give a scoped MCP participant name"));
        }
        if self.capabilities.len() > 32
            || self.capabilities.iter().collect::<BTreeSet<_>>().len() != self.capabilities.len()
        {
            return Err(invalid("give up to 32 distinct declared capabilities"));
        }
        for id in &self.capabilities {
            check_id(id).map_err(invalid)?;
        }
        if !self.worktree.is_absolute() {
            return Err(invalid("expected a canonical external checkout"));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Grant {
    pub scope: Scope,
    /// Unique, non-secret digest of a random grant generation.
    pub generation: String,
    pub issued_at: u64,
    pub revoked_at: Option<u64>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct StoredKey {
    id: String,
    scope_sha256: String,
    secret: String,
}

/// A capability read once when the operator-configured stdio server starts.
/// It cannot be supplied or changed by MCP tools or repository metadata.
pub struct Credential {
    id: String,
    generation: String,
}

fn scope_digest(scope: &Scope) -> io::Result<String> {
    Ok(format!("{:x}", Sha256::digest(serde_json::to_vec(scope)?)))
}

fn path_for(workspace: &Workspace, id: &str) -> io::Result<PathBuf> {
    key_path(&record_file(workspace, false)?, id)
}

fn key_path(record: &Path, id: &str) -> io::Result<PathBuf> {
    let prefix = record
        .file_stem()
        .and_then(|p| p.to_str())
        .ok_or_else(|| invalid("invalid local workspace identity"))?;
    Ok(record.with_file_name(format!(
        "{prefix}.worker-{:x}.key",
        Sha256::digest(id.as_bytes())
    )))
}

fn read_key(path: &Path) -> io::Result<StoredKey> {
    let file = no_follow(path)?;
    let meta = file.metadata()?;
    // SAFETY: geteuid has no preconditions or side effects.
    if meta.uid() != unsafe { libc::geteuid() } || meta.mode() & 0o077 != 0 || meta.nlink() != 1 {
        return Err(invalid(
            "external credential must be a private, single-link file owned by this account",
        ));
    }
    let bytes = bounded(file, 2048)?;
    let key: StoredKey =
        serde_json::from_slice(&bytes).map_err(|_| invalid("invalid external credential file"))?;
    if key.secret.len() != 64 || !key.secret.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(invalid("invalid external credential file"));
    }
    Ok(key)
}

fn generation(workspace: &Workspace, key: &StoredKey) -> io::Result<String> {
    // Bind to the canonical workspace and its filesystem identity as well as
    // the grant scope. A copied bearer from a different workspace cannot work.
    let mut hash = Sha256::new();
    hash.update(b"cellix-external-worker-v1\0");
    hash.update(serde_json::to_vec(&(
        workspace,
        &key.id,
        &key.scope_sha256,
        &key.secret,
    ))?);
    Ok(format!("{:x}", hash.finalize()))
}

fn install_key(path: &Path, scope: &Scope) -> io::Result<StoredKey> {
    let digest = scope_digest(scope)?;
    match read_key(path) {
        Ok(key) if key.id == scope.id && key.scope_sha256 == digest => return Ok(key),
        Ok(_) => {
            return Err(invalid(
                "credential identifier already has a different scope",
            ));
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(e),
    }
    let mut bytes = [0u8; 32];
    File::open("/dev/urandom")?.read_exact(&mut bytes)?;
    let secret = bytes.iter().map(|b| format!("{b:02x}")).collect::<String>();
    let key = StoredKey {
        id: scope.id.clone(),
        scope_sha256: digest,
        secret,
    };
    let parent = path
        .parent()
        .ok_or_else(|| invalid("missing private credential directory"))?;
    let mut temp = tempfile::NamedTempFile::new_in(parent)?;
    temp.write_all(&serde_json::to_vec(&key)?)?;
    temp.as_file().sync_all()?;
    temp.persist_noclobber(path).map_err(|e| e.error)?;
    File::open(parent)?.sync_all()?;
    Ok(key)
}

pub fn prepare(
    root: &Path,
    id: &str,
    participant: &str,
    provider: &str,
    role: Role,
    mut capabilities: Vec<String>,
    worktree: &Path,
) -> io::Result<Scope> {
    let history = History::read(root)?;
    let checkout = Workspace::open(worktree)?;
    capabilities.sort();
    scheduler::check_registered(&history.workspace.path, &[&checkout.path])?;
    let scope = Scope {
        id: id.into(),
        participant: participant.into(),
        provider: provider.into(),
        role,
        capabilities,
        worktree: checkout.path,
        device: checkout.device,
        inode: checkout.inode,
        approved_revision: history
            .head()
            .ok_or_else(|| invalid("approve the workspace harness before granting worker access"))?
            .into(),
    };
    scope.check()?;
    Ok(scope)
}

/// A successfully installed secret without a committed history entry grants
/// nothing. A retry of the same reviewed scope can adopt its private file.
pub fn issue(root: &Path, scope: Scope) -> io::Result<PathBuf> {
    let mut installed = None;
    update(root, |history| {
        scope.check()?;
        let path = path_for(&history.workspace, &scope.id)?;
        if let Some(prior) = history.worker_grants.get(&scope.id) {
            // A retry after a restart prepares its scope with the checkout's device now: it's
            // the same scope where only the device differs and the record proves the checkout
            // the one recorded. An inode doesn't change across a restart: another is another
            // folder.
            let same = prior.scope == scope || {
                let mut recorded = scope.clone();
                recorded.device = prior.scope.device;
                recorded == prior.scope
                    && Workspace::seen(&scope.worktree).is_ok_and(|(current, seen)| {
                        current.path == scope.worktree
                            && history.is_folder(prior.scope.checkout().1, &seen).is_ok()
                    })
            };
            if !same || prior.revoked_at.is_some() {
                return Err(invalid(
                    "use a new grant ID after revocation or a scope change",
                ));
            }
            let key = read_key(&path)?;
            if generation(&history.workspace, &key)? != prior.generation {
                return Err(invalid("external credential file changed"));
            }
            installed = Some(path);
            return Ok(false);
        }
        if history.head() != Some(scope.approved_revision.as_str()) {
            return Err(invalid("approved revision changed during grant review"));
        }
        let (current, seen) = Workspace::seen(&scope.worktree)?;
        if current.path != scope.worktree || history.is_folder(scope.checkout().1, &seen).is_err() {
            return Err(invalid("external checkout changed during grant review"));
        }
        scheduler::check_registered(&history.workspace.path, &[&scope.worktree])?;
        if history.worker_grants.len() >= 256 {
            return Err(invalid("workspace external grant history limit reached"));
        }
        let key = install_key(&path, &scope)?;
        let grant = Grant {
            generation: generation(&history.workspace, &key)?,
            scope: scope.clone(),
            issued_at: cellix_review::todos::now(),
            revoked_at: None,
        };
        history.worker_grants.insert(scope.id.clone(), grant);
        history.schema_version = history.schema_version.max(10);
        installed = Some(path);
        Ok(true)
    })?;
    installed.ok_or_else(|| invalid("external credential was not installed"))
}

pub fn revoke(root: &Path, id: &str) -> io::Result<()> {
    update(root, |history| {
        let grant = history
            .worker_grants
            .get_mut(id)
            .ok_or_else(|| invalid("unknown external grant"))?;
        if grant.revoked_at.is_some() {
            return Ok(false);
        }
        grant.revoked_at = Some(cellix_review::todos::now());
        Ok(true)
    })
}

pub fn load(root: &Path, path: &Path) -> io::Result<Credential> {
    let history = History::read(root)?;
    // Select only a private file already issued for this exact workspace.
    let record = record_file(&history.workspace, false)?;
    let stored = history
        .worker_grants
        .values()
        .find_map(|grant| {
            key_path(&record, &grant.scope.id)
                .ok()
                .filter(|expected| expected == path)
                .map(|p| (grant, p))
        })
        .ok_or_else(|| invalid("no grant for this credential path in the selected workspace"))?;
    let (grant, path) = stored;
    let key = read_key(&path)?;
    let credential = Credential {
        id: key.id.clone(),
        generation: generation(&history.workspace, &key)?,
    };
    if key.id != grant.scope.id {
        return Err(invalid("invalid external credential"));
    }
    credential.grant(&history)?;
    Ok(credential)
}

impl Credential {
    pub(super) fn grant<'a>(&self, history: &'a History) -> io::Result<&'a Grant> {
        let grant = history
            .worker_grants
            .get(&self.id)
            .filter(|grant| grant.revoked_at.is_none() && grant.generation == self.generation)
            .ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "external worker grant is unavailable",
                )
            })?;
        let (current, seen) = Workspace::seen(&grant.scope.worktree)?;
        if current.path != grant.scope.worktree {
            return Err(invalid(
                "external checkout changed; operator reconciliation required",
            ));
        }
        history
            .is_folder(grant.scope.checkout().1, &seen)
            .map_err(|mismatch| match mismatch {
                super::folders::Mismatch::Replaced => {
                    invalid("external checkout changed; operator reconciliation required")
                }
                disk => disk.error(
                    "the external grant's checkout",
                    "revoke the grant and issue it again",
                ),
            })?;
        Ok(grant)
    }
}

pub(super) fn validate(history: &History) -> io::Result<()> {
    if history.worker_grants.len() > 256 {
        return Err(invalid("invalid external grant history"));
    }
    for (id, grant) in &history.worker_grants {
        grant.scope.check()?;
        history.revision(&grant.scope.approved_revision)?;
        if id != &grant.scope.id
            || grant.generation.len() != 64
            || !grant.generation.bytes().all(|b| b.is_ascii_hexdigit())
        {
            return Err(invalid("inconsistent external grant identity"));
        }
    }
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Reference {
    pub id: String,
    pub generation: String,
}

impl Reference {
    pub(super) fn current<'a>(&self, record: &'a History) -> io::Result<&'a Grant> {
        record
            .worker_grants
            .get(&self.id)
            .filter(|grant| grant.revoked_at.is_none() && grant.generation == self.generation)
            .ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "external participant was revoked or replaced",
                )
            })
    }
}
impl Grant {
    pub(super) fn session(&self) -> scheduler::Session {
        scheduler::Session::granted(self, self.scope.device, self.scope.inode)
    }
}

impl Credential {
    pub fn participant(&self, root: &Path) -> io::Result<String> {
        Ok(self.grant(&History::read(root)?)?.scope.participant.clone())
    }
    pub fn work(&self, root: &Path, request: Request) -> io::Result<serde_json::Value> {
        match request {
            Request::Inbox {} => {
                let history = History::read(root)?;
                let actor = self.grant(&history)?.session();
                scheduler::inbox_from(&history, &actor)
            }
            Request::Status { task, attempt } => {
                super::check_task_id(&task)?;
                let history = History::read(root)?;
                let actor = self.grant(&history)?.session();
                let binding = history
                    .bindings
                    .get(&task)
                    .into_iter()
                    .flatten()
                    .find(|b| b.attempt == attempt && (b.worker == actor || b.leader == actor))
                    .ok_or_else(denied_assignment)?;
                Ok(
                    serde_json::json!({"task":binding.task,"revision":binding.revision,"attempt":attempt,
                    "delivery":binding.state,"worker_report":binding.worker_report,"report_source":binding.worker_report.as_ref().map(|_|"assigned_worker"),
                    "acceptance_revalidated":false,
                    "last_recorded_task_acceptance_at":history.outcomes.get(&task).and_then(|entries|entries.last()).map(|r|r.accepted_at)}),
                )
            }
            Request::Step {
                action,
                task,
                attempt,
                report,
            } => {
                super::check_task_id(&task)?;
                scheduler::act_as(root, &task, attempt, action, report, |history| {
                    let actor = self.grant(history)?.session();
                    let allowed = history.binding(&task).is_some_and(|binding| {
                        if action == scheduler::Action::Delegate {
                            binding.leader == actor
                        } else {
                            binding.worker == actor
                        }
                    });
                    if !allowed {
                        return Err(denied_assignment());
                    }
                    Ok(actor)
                })
            }
        }
    }
}

fn denied_assignment() -> io::Error {
    io::Error::new(
        io::ErrorKind::PermissionDenied,
        "no assignment in this grant scope",
    )
}

#[derive(Deserialize)]
#[serde(tag = "operation", rename_all = "snake_case", deny_unknown_fields)]
pub enum Request {
    Inbox {},
    Status {
        task: String,
        attempt: u32,
    },
    Step {
        action: scheduler::Action,
        task: String,
        attempt: u32,
        #[serde(default)]
        report: Option<scheduler::WorkerReport>,
    },
}

pub fn list(root: &Path) -> io::Result<serde_json::Value> {
    let history = History::read(root)?;
    Ok(serde_json::json!(history.worker_grants.values().map(|g|serde_json::json!({"scope":g.scope,"issued_at":g.issued_at,"revoked_at":g.revoked_at})).collect::<Vec<_>>()))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A grant retried with its checkout's inode another is another folder's scope, whatever
    /// the record says of the device: refused, and the grant kept as issued.
    #[test]
    fn a_grant_retried_with_another_inode_is_refused() {
        let (_home, _dir, root) = super::super::folders::tests::approved();
        let scope = prepare(
            &root,
            "helper",
            "helper",
            "codex",
            Role::Worker,
            vec![],
            &root,
        )
        .unwrap();
        issue(&root, scope.clone()).unwrap();
        for (device, inode) in [(0, 1), (7, 1)] {
            super::super::folders::tests::restart(device);
            let mut other = prepare(
                &root,
                "helper",
                "helper",
                "codex",
                Role::Worker,
                vec![],
                &root,
            )
            .unwrap();
            other.inode += inode;
            let refused = issue(&root, other).unwrap_err().to_string();
            assert!(refused.contains("scope change"), "{device}: {refused}");
        }
        super::super::folders::tests::no_restart();
        let history = History::read(&root).unwrap();
        assert_eq!(history.worker_grants["helper"].scope, scope);
    }
}
