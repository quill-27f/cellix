//! An operator binds existing native sessions to one pinned To-do. The broker
//! serves the handoff within an existing turn. Delivery, acknowledgement and
//! reported completion stay distinct from the project's evidence-based acceptance.
pub use super::leaf_completion::synchronize as synchronize_todo;
mod native;
pub(crate) use native::serve;
pub use native::{Request, request};

use super::{History, check_task_id, invalid, leadership, outcomes, stages, update, work_log};
use cellix_review::harness::providers::check_id;
use cellix_review::harness::workflow::Execution;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::io;
#[cfg(test)]
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Session {
    pub name: String,
    pub provider: String,
    pub worktree: PathBuf,
    /// The checkout as it was when the session was bound. A binding outlives a restart, which
    /// can change a Mac folder's device number, so the record's `folders` decides whether a
    /// folder read later is this one (#163). The socket's below need not: a restart ends the
    /// session that holds it, and with it the binding's live checks.
    worktree_device: u64,
    worktree_inode: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    socket_device: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    socket_inode: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pid: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    start: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub external_grant: Option<super::external::Reference>,
}

impl Session {
    /// Its checkout, and the device and inode it had when the session was bound.
    pub(super) fn worktree_pair(&self) -> (&Path, (u64, u64)) {
        (&self.worktree, (self.worktree_device, self.worktree_inode))
    }

    pub(super) fn granted(grant: &super::external::Grant, device: u64, inode: u64) -> Self {
        Self {
            name: grant.scope.participant.clone(),
            provider: grant.scope.provider.clone(),
            worktree: grant.scope.worktree.clone(),
            worktree_device: device,
            worktree_inode: inode,
            socket_device: None,
            socket_inode: None,
            pid: None,
            start: None,
            external_grant: Some(super::external::Reference {
                id: grant.scope.id.clone(),
                generation: grant.generation.clone(),
            }),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Constraints {
    pub dependencies: Vec<String>,
    pub required_capabilities: Vec<String>,
    pub operator_declared_capabilities: Vec<String>,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    Bound,
    Delegated,
    Offered,
    Acknowledged,
    Reported,
    Released,
}

impl State {
    pub(crate) fn active(self) -> bool {
        !matches!(self, Self::Reported | Self::Released)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Transition {
    pub state: State,
    pub at: u64,
}

/// A worker's account of implementation, kept distinct from verified evidence.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorkerReport {
    pub summary: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub artifacts: Vec<String>,
}

impl WorkerReport {
    fn check(&self) -> io::Result<()> {
        if self.summary.trim().is_empty()
            || self.summary.len() > 512
            || self.summary.chars().any(char::is_control)
            || self.artifacts.len() > 3
        {
            return Err(invalid(
                "give a plain worker summary up to 512 bytes and up to three artifact references",
            ));
        }
        for path in &self.artifacts {
            super::reviews::check_path(path)?;
            if path.len() > 256 {
                return Err(invalid("artifact references are limited to 256 bytes"));
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Binding {
    pub task: String,
    pub revision: String,
    pub attempt: u32,
    pub leader: Session,
    pub worker: Session,
    pub constraints: Constraints,
    pub state: State,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub operator_scheduled_at: Option<u64>,
    pub events: Vec<Transition>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) reported_work_sha256: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reconciliation: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worker_report: Option<WorkerReport>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) todo_completion: Option<super::leaf_completion::Intent>,
}

impl Binding {
    fn schedule_for_pull(&mut self) {
        self.transition(State::Delegated);
        self.operator_scheduled_at = self.events.last().map(|event| event.at);
    }

    fn transition(&mut self, state: State) {
        self.events.push(Transition {
            state,
            at: cellix_review::todos::now(),
        });
        self.state = state;
    }
}

impl History {
    /// Project the last recorded assignment at the same To-do ID used by Compass.
    /// A persisted generation does not establish that its process is still alive.
    pub fn binding(&self, task: &str) -> Option<&Binding> {
        self.bindings.get(task)?.last()
    }
}

pub fn for_task(root: &Path, task: &str) -> io::Result<Option<Binding>> {
    Ok(History::read(root)?.binding(task).cloned())
}

/// Explicit refresh may recheck a dependency's evidence. Compass can use the
/// cheaper History::binding projection when it already holds this snapshot.
pub fn inspect(root: &Path, task: &str) -> io::Result<Value> {
    let history = History::read(root)?;
    let Some(binding) = history.binding(task) else {
        return Ok(Value::Null);
    };
    let mut result = serde_json::to_value(binding)?;
    let blocker = matches!(binding.state, State::Bound | State::Delegated)
        .then(|| check_work(root, &history, binding).err())
        .flatten()
        .map(|error| error.to_string());
    result["blocker"] = json!(blocker);
    result["session_liveness"] = json!("not_probed");
    result["capability_source"] = json!("local_operator_declaration");
    Ok(result)
}

/// Resolve native names from the live broker and explicit grant:ID names
/// from the approved local participant registry. Mixing the two still yields
/// one assignment in the same workspace history.
pub fn sessions(root: &Path, leader: &str, worker: &str) -> io::Result<(Session, Session)> {
    let a = leader.strip_prefix("grant:");
    let b = worker.strip_prefix("grant:");
    if a.is_none() && b.is_none() {
        return native::sessions(root, leader, worker);
    }
    let history = History::read(root)?;
    let issued = |id: &str| {
        history
            .worker_grants
            .get(id)
            .filter(|g| g.revoked_at.is_none())
            .map(|g| g.session())
            .ok_or_else(|| invalid("unknown or revoked external grant"))
    };
    match (a, b) {
        (Some(id), Some(other)) => Ok((issued(id)?, issued(other)?)),
        (Some(id), None) => Ok((issued(id)?, native::sessions(root, worker, worker)?.0)),
        (None, Some(id)) => Ok((native::sessions(root, leader, leader)?.0, issued(id)?)),
        (None, None) => unreachable!(),
    }
}

fn check_bounds(task: &str, constraints: &Constraints) -> io::Result<()> {
    check_task_id(task)?;
    if constraints.dependencies.len() > 8
        || constraints
            .dependencies
            .iter()
            .collect::<BTreeSet<_>>()
            .len()
            != constraints.dependencies.len()
    {
        return Err(invalid(
            "a binding supports up to eight accepted dependencies",
        ));
    }
    for dependency in &constraints.dependencies {
        check_task_id(dependency)?;
    }
    for ids in [
        &constraints.required_capabilities,
        &constraints.operator_declared_capabilities,
    ] {
        if ids.len() > 32 || ids.iter().collect::<BTreeSet<_>>().len() != ids.len() {
            return Err(invalid("give up to 32 distinct IDs per constraint"));
        }
        for id in ids {
            check_id(id).map_err(invalid)?;
        }
    }
    if constraints.dependencies.iter().any(|id| id == task) {
        return Err(invalid("a task cannot depend on itself"));
    }
    if !constraints
        .required_capabilities
        .iter()
        .all(|cap| constraints.operator_declared_capabilities.contains(cap))
    {
        return Err(invalid(
            "a required capability is missing from the operator's worker declaration",
        ));
    }
    Ok(())
}

pub(super) fn validate(record: &History) -> io::Result<()> {
    let mut owners: Vec<(u64, u64)> = Vec::new();
    for (task, attempts) in &record.bindings {
        if attempts.is_empty() || attempts.len() > 32 {
            return Err(invalid("invalid number of native binding attempts"));
        }
        for (i, binding) in attempts.iter().enumerate() {
            let pin = record
                .pins
                .get(task)
                .ok_or_else(|| invalid("native binding has no work pin"))?;
            if binding.task != *task
                || binding.revision != pin.revision
                || binding.attempt as usize != i + 1
                || (i + 1 < attempts.len() && binding.state != State::Released)
                || (binding.state == State::Released) != binding.reconciliation.is_some()
            {
                return Err(invalid("inconsistent native binding history"));
            }
            if binding.events.first().map(|event| event.state) != Some(State::Bound)
                || binding.events.last().map(|event| event.state) != Some(binding.state)
                || binding.events.len() > 6
                || !binding.events.windows(2).all(|pair| {
                    matches!(
                        (pair[0].state, pair[1].state),
                        (State::Bound, State::Delegated)
                            | (State::Delegated, State::Offered)
                            | (State::Offered, State::Acknowledged)
                            | (State::Acknowledged, State::Reported)
                            | (
                                State::Bound
                                    | State::Delegated
                                    | State::Offered
                                    | State::Acknowledged
                                    | State::Reported,
                                State::Released
                            )
                    )
                })
            {
                return Err(invalid("inconsistent native delivery events"));
            }
            if let Some(intent) = &binding.todo_completion {
                if record.schema_version < 11
                    || !binding.events.iter().any(|e| e.state == State::Reported)
                {
                    return Err(invalid("To-do completion requires a reported attempt"));
                }
                intent.validate(&record.workspace, binding)?;
            }
            if let Some(report) = &binding.worker_report {
                report.check()?;
                if record.schema_version < 10
                    || !binding.events.iter().any(|e| e.state == State::Reported)
                {
                    return Err(invalid("worker result without an implementation report"));
                }
            }
            for (participant, role) in [
                (&binding.leader, super::external::Role::Lead),
                (&binding.worker, super::external::Role::Worker),
            ] {
                match &participant.external_grant {
                    Some(reference) => {
                        let grant = record.worker_grants.get(&reference.id).ok_or_else(|| {
                            invalid("binding references an unknown external grant")
                        })?;
                        check_scope(grant, participant, role, binding)?;
                    }
                    None if participant.socket_device.is_some()
                        && participant.socket_inode.is_some()
                        && participant.pid.is_some()
                        && participant.start.is_some() => {}
                    None => return Err(invalid("incomplete native generation")),
                }
            }
            if binding
                .reported_work_sha256
                .as_deref()
                .is_some_and(|digest| {
                    record.schema_version < 12
                        || !record.stage_links.contains_key(task)
                        || !super::reviews::digest(digest)
                        || !binding.events.iter().any(|e| e.state == State::Reported)
                })
            {
                return Err(invalid("invalid worker report history"));
            }
            if binding.operator_scheduled_at.is_some_and(|at| {
                !binding
                    .events
                    .iter()
                    .any(|e| e.state == State::Delegated && e.at == at)
            }) {
                return Err(invalid(
                    "operator scheduling receipt has no matching handoff",
                ));
            }
            check_bounds(task, &binding.constraints)?;
            if binding.state.active() {
                let pair = binding.worker.worktree_pair().1;
                if owners
                    .iter()
                    .any(|owner| record.may_be_one_folder(*owner, pair))
                {
                    return Err(invalid("conflicting native worktree ownership"));
                }
                owners.push(pair);
            }
        }
    }
    Ok(())
}

fn check_checkouts(root: &Path, history: &History, binding: &Binding) -> io::Result<()> {
    for session in [&binding.leader, &binding.worker] {
        let moved = || invalid("the selected session checkout was moved or replaced");
        if !std::fs::symlink_metadata(&session.worktree)?.is_dir() {
            return Err(moved());
        }
        let seen = super::folders::identify(&session.worktree).map_err(|e| match e.kind() {
            io::ErrorKind::Other => e,
            _ => moved(),
        })?;
        history
            .is_folder(session.worktree_pair().1, &seen)
            .map_err(|mismatch| match mismatch {
                super::folders::Mismatch::Replaced => moved(),
                disk => disk.error(
                    "the selected session checkout",
                    "release the binding and bind the session again",
                ),
            })?;
    }
    check_registered(root, &[&binding.leader.worktree, &binding.worker.worktree])
}

pub(super) fn check_registered(root: &Path, selected: &[&Path]) -> io::Result<()> {
    // All Cellix binders for linked checkouts use the same OS lock and history.
    // Requiring the canonical main checkout here prevents a second workspace
    // record for a linked checkout from separately claiming its directory.
    let metadata = root
        .ancestors()
        .any(|dir| std::fs::symlink_metadata(dir.join(".git")).is_ok());
    if !metadata {
        if selected.iter().all(|path| *path == root) {
            return Ok(());
        }
        return Err(invalid(
            "non-Git sessions must belong to this workspace directory",
        ));
    }
    let checkouts = cellix_review::registered_checkouts(root)
        .ok_or_else(|| invalid("Git worktree registration unavailable"))?;
    if checkouts
        .first()
        .and_then(|path| dunce::canonicalize(path).ok())
        .as_deref()
        != Some(root)
    {
        return Err(invalid(
            "manage shared native worktree ownership from the main checkout",
        ));
    }
    let paths: BTreeSet<_> = checkouts
        .iter()
        .filter_map(|path| dunce::canonicalize(path).ok())
        .collect();
    if selected.iter().any(|path| !paths.contains(*path)) {
        return Err(invalid(
            "session checkout is outside the registered worktrees",
        ));
    }
    Ok(())
}

fn check_scope(
    grant: &super::external::Grant,
    session: &Session,
    role: super::external::Role,
    binding: &Binding,
) -> io::Result<()> {
    if grant.scope.approved_revision != binding.revision {
        return Err(invalid(
            "external grant does not cover this pinned revision",
        ));
    }
    if grant.session() != *session
        || !(grant.scope.role == role || grant.scope.role == super::external::Role::Both)
    {
        return Err(invalid(
            "external grant does not authorize the selected role",
        ));
    }
    if role == super::external::Role::Worker
        && binding
            .constraints
            .operator_declared_capabilities
            .iter()
            .any(|cap| !grant.scope.capabilities.contains(cap))
    {
        return Err(invalid("worker capability exceeds the external grant"));
    }
    Ok(())
}

fn check_work(root: &Path, history: &History, binding: &Binding) -> io::Result<()> {
    for (session, role) in [
        (&binding.leader, super::external::Role::Lead),
        (&binding.worker, super::external::Role::Worker),
    ] {
        if let Some(reference) = &session.external_grant {
            let grant = reference.current(history)?;
            check_scope(grant, session, role, binding)?;
        }
    }
    history.ensure_running()?;
    let task = &binding.task;
    let pin = history
        .pins
        .get(task)
        .ok_or_else(|| invalid("pin the existing To-do before binding it"))?;
    if pin.revision != binding.revision {
        return Err(invalid("the pinned revision changed"));
    }
    if history
        .revision(&pin.revision)?
        .proposal
        .strategy
        .has_model_pin()
    {
        return Err(invalid(
            "the running session's model and effort cannot be verified against this task's pinned configuration",
        ));
    }
    if let Some(step) = stages::eligible(root, history, task)? {
        let declared = &binding.constraints.operator_declared_capabilities;
        if binding.attempt > u32::from(step.attempt_limit) {
            return Err(invalid("stage attempt limit reached"));
        }
        if !step
            .role
            .required_capabilities
            .iter()
            .all(|cap| declared.contains(cap))
        {
            return Err(invalid("worker lacks a required stage capability"));
        }
        match step.role.execution {
            Execution::Lead if binding.leader != binding.worker => {
                return Err(invalid("assign this stage to its project lead"));
            }
            Execution::SeparateSession if binding.leader == binding.worker => {
                return Err(invalid("the stage requires a separate worker session"));
            }
            Execution::NativeDelegate
                if binding.worker != binding.leader
                    || !declared.iter().any(|id| id == "native-subagents") =>
            {
                return Err(invalid(
                    "a provider-managed stage requires its lead session and a declared native-subagents capability",
                ));
            }
            _ => {}
        }
    }
    let log = work_log(root)?;
    if let Some(reason) = pin.work_blocker(&log, task) {
        return Err(invalid(reason));
    }
    let item = log
        .items
        .iter()
        .find(|item| item.id == *task)
        .ok_or_else(|| invalid("To-do missing"))?;
    if let Some(owner) = pin.taken_by(&log, item, &binding.worker.name) {
        return Err(invalid(format!(
            "{owner} has taken the To-do since it was pinned"
        )));
    }
    for id in binding
        .constraints
        .dependencies
        .iter()
        .chain(&pin.task_dependencies)
    {
        // The outcome service revalidates current work identity and evidence.
        if !outcomes::currently_accepted(root, history, id)? {
            return Err(invalid(format!(
                "dependency {id} needs current acceptance evidence"
            )));
        }
    }
    // Current acceptance requires closed work. work_blocker above rejects a
    // closed task and permits explicit remediation when the same task reopens.
    leadership::permits_binding(history, &binding.leader.provider, &binding.worker.provider)?;
    check_checkouts(&history.workspace.path, history, binding)
}

/// Prepare exactly what the operator will confirm. A second observation of the
/// live broker sessions is required when the confirmation returns.
pub fn prepare(
    root: &Path,
    task: &str,
    leader: Session,
    worker: Session,
    mut constraints: Constraints,
) -> io::Result<Binding> {
    let history = History::read(root)?;
    if let Some(reference) = &worker.external_grant
        && constraints.operator_declared_capabilities.is_empty()
    {
        constraints.operator_declared_capabilities =
            reference.current(&history)?.scope.capabilities.clone();
    }
    check_bounds(task, &constraints)?;
    let pin = history
        .pins
        .get(task)
        .ok_or_else(|| invalid("pin the To-do before binding it"))?;
    let previous = history
        .bindings
        .get(task)
        .and_then(|entries| entries.last());
    let attempt = previous.map_or(1, |entry| {
        entry.attempt + u32::from(entry.state == State::Released)
    });
    let binding = Binding {
        task: task.into(),
        revision: pin.revision.clone(),
        attempt,
        leader,
        worker,
        constraints,
        state: State::Bound,
        operator_scheduled_at: None,
        events: Vec::new(),
        reported_work_sha256: None,
        reconciliation: None,
        worker_report: None,
        todo_completion: None,
    };
    check_work(root, &history, &binding)?;
    Ok(binding)
}

fn same_grant(a: &Binding, b: &Binding) -> bool {
    a.task == b.task
        && a.revision == b.revision
        && a.attempt == b.attempt
        && a.leader == b.leader
        && a.worker == b.worker
        && a.constraints == b.constraints
}

/// The operator's approval reserves the checkout and makes the worker's pull
/// available in a single transaction. Replays preserve who actually delegated.
pub fn schedule(root: &Path, grant: Binding, leader: Session, worker: Session) -> io::Result<()> {
    update(root, |history| {
        store_binding(root, history, grant, leader, worker, true)
    })
}

pub fn bind(root: &Path, grant: Binding, leader: Session, worker: Session) -> io::Result<()> {
    update(root, |history| {
        store_binding(root, history, grant, leader, worker, false)
    })
}

fn store_binding(
    root: &Path,
    history: &mut History,
    mut grant: Binding,
    leader: Session,
    worker: Session,
    schedule: bool,
) -> io::Result<bool> {
    if grant.leader != leader
        || grant.worker != worker
        || grant.state != State::Bound
        || grant.operator_scheduled_at.is_some()
        || grant.reconciliation.is_some()
        || !grant.events.is_empty()
    {
        return Err(invalid("reviewed session binding changed"));
    }
    check_bounds(&grant.task, &grant.constraints)?;
    if let Some(prior) = history
        .bindings
        .get(&grant.task)
        .and_then(|list| list.last())
    {
        if same_grant(prior, &grant) {
            if schedule && prior.state == State::Bound {
                check_work(root, history, prior)?;
                let prior = history
                    .bindings
                    .get_mut(&grant.task)
                    .unwrap()
                    .last_mut()
                    .unwrap();
                prior.schedule_for_pull();
                return Ok(true);
            }
            return Ok(false);
        }
        if prior.state != State::Released || grant.attempt != prior.attempt + 1 {
            return Err(invalid(
                "task already bound; inspect and reconcile the existing attempt",
            ));
        }
    } else if grant.attempt != 1 {
        return Err(invalid("stale native binding"));
    }
    if grant.attempt > 32 {
        return Err(invalid("native attempt limit reached"));
    }
    check_work(root, history, &grant)?;
    let mut capacity = usize::from(
        history
            .revision(&grant.revision)?
            .proposal
            .contract
            .worker_limit(),
    );
    // Every live worker retains its approved limit. A newer revision can
    // narrow future admission while older assignments finish in place.
    let current = history
        .head()
        .ok_or_else(|| invalid("no active project revision"))?;
    capacity = capacity.min(usize::from(
        history.revision(current)?.proposal.contract.worker_limit(),
    ));
    let mut active = 0;
    for binding in history
        .bindings
        .values()
        .filter_map(|entries| entries.last())
        .filter(|b| b.state.active())
        .chain(std::iter::once(&grant))
    {
        let proposal = &history.revision(&binding.revision)?.proposal;
        let parallel = proposal
            .strategy
            .workflow
            .as_ref()
            .map_or(1, |flow| flow.max_parallel);
        capacity = capacity.min(usize::from(proposal.contract.worker_limit().min(parallel)));
        active += 1;
        if binding.task != grant.task
            && history.may_be_one_folder(
                binding.worker.worktree_pair().1,
                grant.worker.worktree_pair().1,
            )
        {
            return Err(invalid(
                "project native concurrency conflict: an active worker owns its checkout",
            ));
        }
    }
    if active > capacity {
        return Err(invalid("project native concurrency limit reached"));
    }
    grant.transition(State::Bound);
    if schedule {
        grant.schedule_for_pull();
    }
    history
        .bindings
        .entry(grant.task.clone())
        .or_default()
        .push(grant);
    history.schema_version = history.schema_version.max(6);
    Ok(true)
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    Delegate,
    Pull,
    Acknowledge,
    Finish,
}

/// Called only after the broker has attributed the connected OS process to the
/// exact live native session. No provider process is started or sent a prompt.
pub(crate) fn act(
    root: &Path,
    task: &str,
    attempt: u32,
    actor: &Session,
    action: Action,
    report: Option<WorkerReport>,
) -> io::Result<Value> {
    act_as(root, task, attempt, action, report, |_| Ok(actor.clone()))
}

pub(super) fn act_as(
    root: &Path,
    task: &str,
    attempt: u32,
    action: Action,
    report: Option<WorkerReport>,
    actor_for: impl FnOnce(&History) -> io::Result<Session>,
) -> io::Result<Value> {
    let mut output = Value::Null;
    update(root, |history| {
        let actor = actor_for(history)?;
        let binding = history
            .bindings
            .get(task)
            .and_then(|list| list.last())
            .ok_or_else(|| invalid("no native binding for this task"))?;
        let allowed = if action == Action::Delegate {
            &binding.leader
        } else {
            &binding.worker
        };
        if allowed != &actor || binding.attempt != attempt {
            return Err(invalid("stale attempt or native session identity"));
        }
        if let Some(submitted) = &report {
            submitted.check()?;
            if action != Action::Finish
                || (binding.state == State::Reported
                    && binding.worker_report.as_ref() != Some(submitted))
            {
                return Err(invalid(
                    "a worker result may only accompany its original finish",
                ));
            }
        }
        let before = binding.state;
        let after = match (action, before) {
            (Action::Delegate, State::Bound) => State::Delegated,
            (Action::Pull, State::Delegated) => State::Offered,
            (Action::Acknowledge, State::Offered) => State::Acknowledged,
            (Action::Finish, State::Acknowledged) => State::Reported,
            (
                Action::Delegate,
                State::Delegated | State::Offered | State::Acknowledged | State::Reported,
            )
            | (Action::Pull, State::Offered | State::Acknowledged | State::Reported)
            | (Action::Acknowledge, State::Acknowledged | State::Reported)
            | (Action::Finish, State::Reported) => before,
            _ => {
                return Err(invalid(
                    "operation does not match the current delivery state",
                ));
            }
        };
        output = json!({"task":task,"attempt":attempt,"delivery":after,"outcome_status":"not_evaluated"});
        if after == before {
            return Ok(false);
        }
        if matches!(action, Action::Delegate | Action::Pull) {
            check_work(root, history, binding)?;
        }
        if action == Action::Pull {
            let pin = &history.pins[task];
            let revision = history.revision(&pin.revision)?;
            let mut matching = history
                .reviews
                .iter()
                .filter(|(_, r)| r.task == task && r.revision == pin.revision);
            let reviews: Vec<_> = matching.by_ref().take(12).map(|(key,r)| json!({
                "key":key,"scope":r.gates,"artifact":r.evidence,"cancelled":r.cancelled,"finding":r.result
            })).collect();
            let stage = stages::eligible(root, history, task)?;
            let routing = stage.as_ref().map(|step| json!({
                "stage":step.stage, "role":step.role.id, "required_outcome":step.outcome,
                "execution":step.role.execution, "attempt_limit":step.attempt_limit,
                "owner":binding.worker.name, "preferred_providers":step.role.preferred_providers,
                "provider":binding.worker.provider, "selection_source":"operator_binding",
                "provider_managed_helpers":step.role.execution == Execution::NativeDelegate
            }));
            output["handoff"] = json!({"workspace":history.workspace.path, "revision":revision.id,
                "task":task,"outcome":pin.outcome,"description":pin.description,"contract":revision.proposal.contract,
                "strategy":revision.proposal.strategy, "lead":binding.leader.name,"worker":binding.worker.name,
                "worktree":binding.worker.worktree,"constraints":binding.constraints,"stage":routing,"task_dependencies":pin.task_dependencies,
                "reviews":reviews, "other_review_count":matching.count(),"checklist":outcomes::checklist(history,task)?});
        }
        let completion = (action == Action::Finish)
            .then(|| super::leaf_completion::plan(root, history, binding))
            .transpose()?;
        let reported_digest = if after == State::Reported && history.stage_links.contains_key(task)
        {
            let pin = &history.pins[task];
            super::work_log(root).ok().and_then(|log| {
                matches!(pin.work_blocker(&log, task), None | Some("todo_closed"))
                    .then(|| outcomes::report_digest(&log, task).ok())
                    .flatten()
            })
        } else {
            None
        };
        let current = history
            .bindings
            .get_mut(task)
            .and_then(|entries| entries.last_mut())
            .ok_or_else(|| invalid("binding disappeared"))?;
        current.transition(after);
        if after == State::Reported {
            current.worker_report = report;
            current.todo_completion = completion;
            history.schema_version = history.schema_version.max(11);
        }
        if reported_digest.is_some() {
            current.reported_work_sha256 = reported_digest;
            history.schema_version = history.schema_version.max(12);
        }
        Ok(true)
    })?;
    if action == Action::Finish {
        output["todo_update"] = json!(
            synchronize_todo(root, task, attempt).unwrap_or_else(|_| "retry_required".into())
        );
    }
    Ok(output)
}

/// Operator reconciliation releases a lease after inspecting the session and
/// checkout. The previous attempt remains in history and cannot be pulled.
pub fn release(root: &Path, shown: &Binding, reason: &str) -> io::Result<()> {
    if reason.trim().is_empty() || reason.len() > 1024 || reason.chars().any(char::is_control) {
        return Err(invalid("give a short plain-text reconciliation reason"));
    }
    update(root, |history| {
        let current = history
            .bindings
            .get_mut(&shown.task)
            .and_then(|entries| entries.last_mut())
            .ok_or_else(|| invalid("unknown native binding"))?;
        if current != shown || current.state == State::Released {
            return Err(invalid("native binding changed or already closed"));
        }
        current.transition(State::Released);
        current.reconciliation = Some(reason.into());
        Ok(true)
    })
}

fn inbox(root: &Path, actor: &Session) -> io::Result<Value> {
    inbox_from(&History::read(root)?, actor)
}

pub(super) fn inbox_from(history: &History, actor: &Session) -> io::Result<Value> {
    let paused = history.pause_record().is_some();
    let mut tasks = Vec::new();
    for entries in history.bindings.values() {
        let Some(binding) = entries.last() else {
            continue;
        };
        let leader = &binding.leader == actor;
        let worker = &binding.worker == actor;
        if !binding.state.active() || (!leader && !worker) {
            continue;
        }
        let next = match binding.state {
            State::Bound if leader && !paused => Some("delegate"),
            State::Delegated if worker && !paused => Some("pull"),
            State::Acknowledged if worker => Some("finish_after_implementation"),
            State::Offered if worker => Some("ack_if_received_or_reconcile_with_operator"),
            _ => None,
        };
        tasks.push(
            json!({"task":binding.task,"attempt":binding.attempt,"revision":binding.revision,
            "delivery":binding.state,"leader":leader,"worker":worker,"next":next}),
        );
    }
    Ok(
        json!({"session":actor.name,"provider":actor.provider,"workspace":history.workspace.path,"paused":paused,"tasks":tasks}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    /// The lead finds work as its role says: `cellix todo add` in its tab, which names its
    /// agent ("Claude Code") the owner, then `cellix harness pin`. That owner is who made it,
    /// and pinning gives it to the harness, so it goes to the session the person gives it to,
    /// the lead's own included, where it was refused as having another owner. A to-do whose
    /// owner changed after it was pinned has been taken since, and is refused, naming who.
    #[test]
    fn work_the_lead_made_and_pinned_goes_to_the_session_it_is_given_to() {
        use cellix_review::todos;
        let home = tempfile::tempdir().unwrap();
        let home_path = dunce::canonicalize(home.path()).unwrap();
        crate::settings::TEST_HOME.with(|h| *h.borrow_mut() = Some(home_path));
        let dir = tempfile::tempdir().unwrap();
        let root = dunce::canonicalize(dir.path()).unwrap().join("scale");
        std::fs::create_dir(&root).unwrap();
        std::fs::write(root.join("README.md"), "# Scale\n").unwrap();
        let proposal = crate::harness::preview(
            "Check the scale",
            &["engineering"],
            &["A passing check"],
            Some("claude"),
        )
        .unwrap();
        crate::harness::save(&root, &proposal).unwrap();
        let history = History::read(&root).unwrap();
        let revision = crate::harness_setup::activate(&root, &history, proposal).unwrap();
        let sequence = super::super::manage::read(&root).unwrap().sequence;
        leadership::record(
            &root,
            leadership::Request {
                expected_sequence: sequence,
                approved_revision: revision.clone(),
                request_id: "test-lead".into(),
                action: leadership::Action::Transfer {
                    provider: "claude".into(),
                },
                reason: "The test's lead".into(),
            },
        )
        .unwrap();
        let folder = std::fs::metadata(&root).unwrap();
        let session = |name: &str| Session {
            name: name.into(),
            provider: "claude".into(),
            worktree: root.clone(),
            worktree_device: folder.dev(),
            worktree_inode: folder.ino(),
            socket_device: Some(1),
            socket_inode: Some(3),
            pid: Some(1),
            start: Some("fixture".into()),
            external_grant: None,
        };
        let lead = session("harness-lead-1");
        // As `cellix todo add` writes it from the lead's tab, where CELLIX_AGENT is its agent.
        let made = todos::add(
            &root,
            "Calibrate the scale",
            "Claude Code",
            "agent:Claude Code",
            None,
            "",
        )
        .unwrap();
        super::super::pin(&root, &made, &revision).unwrap();
        let grant = prepare(
            &root,
            &made,
            lead.clone(),
            lead.clone(),
            Constraints::default(),
        )
        .unwrap();
        schedule(&root, grant, lead.clone(), lead.clone()).unwrap();
        let bound = for_task(&root, &made).unwrap().unwrap();
        assert_eq!(bound.worker.name, "harness-lead-1");
        // An agent's own list, mirrored, pinned, then written again under another tab's name.
        let line = |text: &str| todos::Mirrored {
            id: None,
            number: None,
            text: text.into(),
            state: todos::State::Todo,
            active: String::new(),
        };
        todos::mirror(
            &root,
            "claude:s",
            "Tester",
            &[line("Weigh the samples")],
            todos::now(),
        )
        .unwrap();
        let items = todos::list(&root);
        let mirrored = (items.iter())
            .find(|i| i.text == "Weigh the samples")
            .unwrap()
            .id
            .clone();
        super::super::pin(&root, &mirrored, &revision).unwrap();
        todos::mirror(
            &root,
            "claude:s",
            "Reviewer",
            &[line("Weigh the samples")],
            todos::now() + 1,
        )
        .unwrap();
        let refused = prepare(&root, &mirrored, lead.clone(), lead, Constraints::default())
            .unwrap_err()
            .to_string();
        assert!(refused.contains("Reviewer"), "{refused}");
        crate::settings::TEST_HOME.with(|h| *h.borrow_mut() = None);
    }

    #[test]
    fn linked_checkouts_share_one_local_binding_authority() {
        let temp = tempfile::tempdir().unwrap();
        let base = std::fs::canonicalize(temp.path()).unwrap();
        let main = base.join("primary");
        let linked = base.join("linked tree");
        std::fs::create_dir(&main).unwrap();
        let git = |args: &[&str]| {
            let call = Command::new("git")
                .arg("-C")
                .arg(&main)
                .args([
                    "-c",
                    "user.name=Cellix Fixture",
                    "-c",
                    "user.email=fixture@example.invalid",
                    "-c",
                    "commit.gpgsign=false",
                    "-c",
                    "core.hooksPath=/dev/null",
                ])
                .args(args)
                .output()
                .unwrap();
            assert!(
                call.status.success(),
                "{}",
                String::from_utf8_lossy(&call.stderr)
            );
        };
        git(&["init", "--quiet"]);
        git(&["commit", "--allow-empty", "--quiet", "-m", "fixture"]);
        git(&[
            "worktree",
            "add",
            "--quiet",
            "--detach",
            linked.to_str().unwrap(),
        ]);
        let session = |dir: PathBuf| {
            let folder = std::fs::metadata(&dir).unwrap();
            Session {
                name: "worker".into(),
                provider: "fixture".into(),
                worktree: dir,
                worktree_device: folder.dev(),
                worktree_inode: folder.ino(),
                socket_device: Some(1),
                socket_inode: Some(3),
                pid: Some(1),
                start: Some("fixture".into()),
                external_grant: None,
            }
        };
        let mut binding = Binding {
            task: "brief-work".into(),
            revision: "fixture".into(),
            attempt: 1,
            leader: session(main.clone()),
            worker: session(linked.clone()),
            constraints: Constraints::default(),
            state: State::Bound,
            operator_scheduled_at: None,
            events: vec![],
            reported_work_sha256: None,
            reconciliation: None,
            worker_report: None,
            todo_completion: None,
        };
        let mut history = super::super::empty(super::super::Workspace::open(&main).unwrap());
        check_checkouts(&main, &history, &binding).unwrap();
        assert!(check_checkouts(&linked, &history, &binding).is_err());
        let worker = binding.worker.clone();
        binding.worker.worktree = base.clone();
        assert!(check_checkouts(&main, &history, &binding).is_err());

        // A binding made before a restart, whose checkouts had no lasting identity recorded,
        // can't be told to be them after one changed their device numbers: refused, with the
        // way out. Recorded, it holds across one; a replaced checkout never does.
        binding.worker = worker;
        super::super::folders::tests::restart(7);
        let refused = check_checkouts(&main, &history, &binding)
            .unwrap_err()
            .to_string();
        assert!(refused.contains("disk ID changed"), "{refused}");
        assert!(refused.contains("bind the session again"), "{refused}");
        super::super::folders::tests::no_restart();
        for session in [&binding.leader, &binding.worker] {
            let (path, pair) = session.worktree_pair();
            let seen = super::super::folders::identify(path).unwrap();
            assert!(history.record_folder(pair, &seen));
        }
        super::super::folders::tests::restart(7);
        check_checkouts(&main, &history, &binding).unwrap();
        std::fs::rename(&linked, base.join("old-linked")).unwrap();
        std::fs::create_dir(&linked).unwrap();
        let refused = check_checkouts(&main, &history, &binding)
            .unwrap_err()
            .to_string();
        assert_eq!(
            refused,
            "the selected session checkout was moved or replaced"
        );
        super::super::folders::tests::no_restart();
    }

    /// A checkout away when its record was migrated, as on a volume not mounted then, isn't
    /// recorded when it comes back, where a folder that only happened to match would be taken
    /// for it for good; it is as it's bound again, which checks it.
    #[test]
    fn a_checkout_away_at_migration_is_recorded_only_as_its_bound_again() {
        let base = tempfile::tempdir().unwrap();
        let base = dunce::canonicalize(base.path()).unwrap();
        let (main, away) = (base.join("main"), base.join("away"));
        std::fs::create_dir(&main).unwrap();
        std::fs::create_dir(&away).unwrap();
        let session = |dir: &Path| {
            let folder = std::fs::metadata(dir).unwrap();
            Session {
                name: "worker".into(),
                provider: "fixture".into(),
                worktree: dir.to_owned(),
                worktree_device: folder.dev(),
                worktree_inode: folder.ino(),
                socket_device: Some(1),
                socket_inode: Some(3),
                pid: Some(1),
                start: Some("fixture".into()),
                external_grant: None,
            }
        };
        let binding = |attempt: u32, state: State| Binding {
            task: "brief-work".into(),
            revision: "fixture".into(),
            attempt,
            leader: session(&main),
            worker: session(&away),
            constraints: Constraints::default(),
            state,
            operator_scheduled_at: None,
            events: vec![],
            reported_work_sha256: None,
            reconciliation: None,
            worker_report: None,
            todo_completion: None,
        };
        let away_pair = binding(1, State::Delegated).worker.worktree_pair().1;
        let mut history = super::super::empty(super::super::Workspace::open(&main).unwrap());
        history
            .bindings
            .insert("brief-work".into(), vec![binding(1, State::Delegated)]);
        let before = |h: &History| h.unrecorded().into_iter().map(|(_, p)| p).collect();
        // Migrated with the checkout away: the workspace is recorded, the checkout isn't.
        std::fs::rename(&away, base.join("unmounted")).unwrap();
        let named = before(&history);
        assert!(history.record_folders(&named));
        assert!(history.workspace_recorded());
        assert!(!history.has_folder(away_pair));
        // Back, it isn't recorded by a later update that didn't bind it.
        std::fs::rename(base.join("unmounted"), &away).unwrap();
        let named = before(&history);
        assert!(!history.record_folders(&named));
        assert!(!history.has_folder(away_pair));
        // Bound again, after the attempt is released, it is.
        history.bindings.get_mut("brief-work").unwrap()[0].state = State::Released;
        let named = before(&history);
        history
            .bindings
            .get_mut("brief-work")
            .unwrap()
            .push(binding(2, State::Bound));
        assert!(history.record_folders(&named));
        assert!(history.has_folder(away_pair));
    }

    /// A binding's programs may still run unless it was released or each is shown to have
    /// ended: a native one by its process, gone or another's now, whatever the boot time says;
    /// an external one, which can't be seen, only by the binding last changing before the
    /// machine last started.
    #[test]
    fn a_bindings_programs_may_run_until_shown_ended() {
        let me = std::process::id();
        let session = |pid: Option<u32>, start: Option<String>| Session {
            name: "worker".into(),
            provider: "fixture".into(),
            worktree: "/".into(),
            worktree_device: 1,
            worktree_inode: 2,
            socket_device: pid.map(|_| 1),
            socket_inode: pid.map(|_| 3),
            pid,
            start,
            external_grant: None,
        };
        let mut gone = std::process::Command::new("true").spawn().unwrap();
        let gone_pid = gone.id();
        gone.wait().unwrap();
        let running = || session(Some(me), native::process_start(me));
        let reused = || session(Some(me), Some("an earlier start".into()));
        let ended = || session(Some(gone_pid), Some("its start".into()));
        let external = || session(None, None);
        let at = cellix_review::todos::now();
        let mut binding = Binding {
            task: "brief-work".into(),
            revision: "fixture".into(),
            attempt: 1,
            leader: ended(),
            worker: running(),
            constraints: Constraints::default(),
            state: State::Delegated,
            operator_scheduled_at: None,
            events: vec![Transition {
                state: State::Bound,
                at,
            }],
            reported_work_sha256: None,
            reconciliation: None,
            worker_report: None,
            todo_completion: None,
        };
        let booted = |ms: u64| Some(std::time::UNIX_EPOCH + std::time::Duration::from_millis(ms));
        assert!(binding.may_be_running(booted(at - 1)));
        assert!(binding.may_be_running(None));
        // A clock set forward moves the boot time past the binding: a native program still
        // running is still running.
        assert!(
            binding.may_be_running(booted(at + 1)),
            "the boot time is no rule for it"
        );
        binding.worker = reused();
        assert!(!binding.may_be_running(booted(at - 1)));
        binding.worker = external();
        assert!(
            binding.may_be_running(booted(at - 1)),
            "an external program can't be seen"
        );
        assert!(binding.may_be_running(None));
        assert!(
            !binding.may_be_running(booted(at + 1)),
            "changed before the start"
        );
        binding.state = State::Released;
        assert!(!binding.may_be_running(None));
    }

    /// The machine's start is read from the kernel, as the system's own `sysctl` says it.
    #[cfg(target_os = "macos")]
    #[test]
    fn the_boot_time_is_the_kernels() {
        let said = std::process::Command::new("/usr/sbin/sysctl")
            .args(["-n", "kern.boottime"])
            .output()
            .unwrap();
        let said = String::from_utf8(said.stdout).unwrap();
        let seconds: u64 = said
            .split("sec = ")
            .nth(1)
            .unwrap()
            .split(',')
            .next()
            .unwrap()
            .trim()
            .parse()
            .unwrap();
        let booted = crate::hold::booted_at().unwrap();
        assert_eq!(
            booted,
            std::time::UNIX_EPOCH + std::time::Duration::from_secs(seconds)
        );
    }

    /// Only no such process, or another started in its place, is a program ended: a read that
    /// failed otherwise, as one refused, counts as running.
    #[test]
    fn only_a_missing_or_other_process_is_one_ended() {
        let refused = || Err(std::io::Error::from_raw_os_error(libc::EPERM));
        let missing = || Err(std::io::Error::from_raw_os_error(libc::ESRCH));
        let gone = || Err(std::io::Error::from(std::io::ErrorKind::NotFound));
        assert!(!native::ended(refused(), "1:2"));
        assert!(!native::ended(Err(std::io::Error::other("short")), "1:2"));
        assert!(native::ended(missing(), "1:2"));
        assert!(native::ended(gone(), "1:2"));
        assert!(native::ended(Ok("3:4".into()), "1:2"));
        assert!(!native::ended(Ok("1:2".into()), "1:2"));
    }

    /// A session holding harness work hears its pace now and then as it works: nothing in its
    /// first quarter of an hour, which it heard with the work; then the to-do, the person's
    /// choice and the time gone. `cellix harness done` takes it through pull, acknowledge and
    /// finish from where it is, as the five commands did one by one.
    #[test]
    fn work_out_is_told_its_pace_and_the_time_gone() {
        use super::super::pace::{self, Mode, Pace};
        use cellix_review::todos;
        let home = tempfile::tempdir().unwrap();
        let home_path = dunce::canonicalize(home.path()).unwrap();
        crate::settings::TEST_HOME.with(|h| *h.borrow_mut() = Some(home_path));
        let dir = tempfile::tempdir().unwrap();
        let root = dunce::canonicalize(dir.path()).unwrap().join("scale");
        std::fs::create_dir(&root).unwrap();
        let proposal = crate::harness::preview(
            "Check the scale",
            &["engineering"],
            &["A passing check"],
            Some("claude"),
        )
        .unwrap();
        crate::harness::save(&root, &proposal).unwrap();
        let history = History::read(&root).unwrap();
        let revision = crate::harness_setup::activate(&root, &history, proposal).unwrap();
        let sequence = super::super::manage::read(&root).unwrap().sequence;
        leadership::record(
            &root,
            leadership::Request {
                expected_sequence: sequence,
                approved_revision: revision.clone(),
                request_id: "test-lead".into(),
                action: leadership::Action::Transfer {
                    provider: "claude".into(),
                },
                reason: "The test's lead".into(),
            },
        )
        .unwrap();
        let folder = std::fs::metadata(&root).unwrap();
        let lead = Session {
            name: "harness-lead-1".into(),
            provider: "claude".into(),
            worktree: root.clone(),
            worktree_device: folder.dev(),
            worktree_inode: folder.ino(),
            socket_device: Some(1),
            socket_inode: Some(3),
            pid: Some(1),
            start: Some("fixture".into()),
            external_grant: None,
        };
        let made = todos::add(&root, "Calibrate the scale", "you", "you", None, "").unwrap();
        super::super::pin(&root, &made, &revision).unwrap();
        let grant = prepare(
            &root,
            &made,
            lead.clone(),
            lead.clone(),
            Constraints::default(),
        )
        .unwrap();
        schedule(&root, grant, lead.clone(), lead.clone()).unwrap();
        let out = for_task(&root, &made).unwrap().unwrap();
        let at = out.operator_scheduled_at.unwrap();
        let told = |minutes: u64| {
            super::super::manage::pace_for(&root, "harness-lead-1", at + minutes * 60_000)
        };
        assert_eq!(told(5), None, "heard with the work");
        assert_eq!(
            told(20).as_deref(),
            Some(
                "On #1 “Calibrate the scale”: Pace: the person asks you to take the time the work \
                 needs. There's no time limit; you've been on it 20 min."
            )
        );
        pace::set(
            &root,
            Pace {
                mode: Mode::Fast,
                limit_minutes: Some(60),
            },
        )
        .unwrap();
        assert!(
            told(45)
                .unwrap()
                .ends_with("Plan for 1 h in all; 45 min of it has gone."),
            "{:?}",
            told(45)
        );
        assert_eq!(
            super::super::manage::pace_for(&root, "reviewer-1", at + 45 * 60_000),
            None,
            "a session holding nothing hears nothing"
        );
        // Reported, it's no longer out, and nothing more is said.
        for action in [Action::Pull, Action::Acknowledge, Action::Finish] {
            act(&root, &made, 1, &lead, action, None).unwrap();
        }
        assert_eq!(told(60), None);
    }
}
