//! Operator-reported coordination for the existing approval history. A logical
//! lead can receive a handoff without starting a worker or attesting its account.
use super::{History, invalid, update, work_log};
use cellix_review::harness::providers::check_id;
use cellix_review::todos::{Event, State};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::path::Path;
use std::time::SystemTime;

const WORK_LIMIT: usize = 64;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Availability {
    Unknown,
    Available,
    Unavailable,
}

/// The reported failure class determines whether the whole provider is unavailable.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Incident {
    SubscriptionExhausted,
    ProviderOutage,
    AuthenticationFailure,
    RateLimit,
    ModelLimit,
    AgentCrash,
    NetworkFailure,
    UnknownExecution,
}

impl Incident {
    pub fn provider_unavailable(self) -> bool {
        matches!(
            self,
            Self::SubscriptionExhausted | Self::ProviderOutage | Self::AuthenticationFailure
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Action {
    Transfer {
        provider: String,
    },
    Incident {
        provider: String,
        failure: Incident,
    },
    Availability {
        provider: String,
        status: Availability,
    },
}

impl Action {
    fn provider(&self) -> &str {
        match self {
            Self::Transfer { provider }
            | Self::Availability { provider, .. }
            | Self::Incident { provider, .. } => provider,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    pub expected_sequence: u64,
    pub approved_revision: String,
    pub request_id: String,
    pub action: Action,
    pub reason: String,
}

impl Request {
    fn check(&self) -> io::Result<()> {
        check_id(self.action.provider()).map_err(invalid)?;
        check_id(&self.request_id).map_err(invalid)?;
        if self.reason.trim().is_empty()
            || self.reason.len() > 2048
            || self.reason.chars().any(char::is_control)
        {
            return Err(invalid("give a plain-text reason of up to 2048 bytes"));
        }
        Ok(())
    }
}

#[derive(Default, Serialize)]
pub(crate) struct Status<'a> {
    sequence: u64,
    pub(crate) lead: Option<&'a str>,
    pub(crate) availability: BTreeMap<&'a str, Availability>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Work {
    id: Option<String>,
    number: Option<u64>,
    outcome: String,
    pinned_revision: Option<String>,
    situation: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Handoff {
    workspace: std::path::PathBuf,
    journal: String,
    closed_pins: Option<usize>,
    absent_pins: Option<usize>,
    work: Vec<Work>,
    omitted: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Receipt {
    sequence: u64,
    request: Request,
    recorded_at_unix_s: u64,
    previous_lead: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    automatic_successor: Option<String>,
    previous_availability: Availability,
    #[serde(skip_serializing_if = "Option::is_none")]
    handoff: Option<Handoff>,
}

impl Receipt {
    pub fn automatic_successor(&self) -> Option<&str> {
        self.automatic_successor.as_deref()
    }
}

impl Receipt {
    pub(crate) fn recorded_request(&self) -> (&Request, u64) {
        (&self.request, self.recorded_at_unix_s)
    }
}

impl<'a> Status<'a> {
    fn apply(&mut self, event: &'a Receipt) {
        self.sequence = event.sequence;
        match &event.request.action {
            Action::Transfer { provider } => self.lead = Some(provider),
            Action::Incident { provider, failure } => {
                if failure.provider_unavailable() {
                    self.availability
                        .insert(provider, Availability::Unavailable);
                }
                if let Some(next) = &event.automatic_successor {
                    self.lead = Some(next);
                }
            }
            Action::Availability { provider, status } => {
                self.availability.insert(provider, *status);
            }
        }
    }
    fn availability(&self, provider: &str) -> Availability {
        self.availability
            .get(provider)
            .copied()
            .unwrap_or(Availability::Unknown)
    }
}

pub(crate) fn status(events: &[Receipt]) -> Status<'_> {
    let mut snapshot = Status::default();
    for event in events {
        snapshot.apply(event);
    }
    snapshot
}

fn successor<'a>(state: &Status<'_>, action: &Action, order: &'a [String]) -> Option<&'a str> {
    let Action::Incident { provider, failure } = action else {
        return None;
    };
    if !failure.provider_unavailable() || state.lead != Some(provider) {
        return None;
    }
    order
        .iter()
        .find(|candidate| {
            *candidate != provider && state.availability(candidate) == Availability::Available
        })
        .map(String::as_str)
}

/// A first explicit session start may establish the logical lead. Later starts use
/// the existing choice, including the result of a handoff or an approved failover.
pub(super) fn initial_sequence(record: &History, provider: &str) -> io::Result<Option<u64>> {
    let state = status(&record.coordination);
    if state.availability(provider) == Availability::Unavailable {
        return Err(invalid("the native provider is marked unavailable"));
    }
    match state.lead {
        Some(existing) if existing != provider => Err(invalid(
            "the selected provider differs from the current project lead; transfer leadership first",
        )),
        Some(_) => Ok(None),
        None => Ok(Some(state.sequence)),
    }
}

/// A session binding follows the latest explicit operator choice. A registered
/// availability report alone never elects a provider.
pub(super) fn permits_binding(history: &History, lead: &str, worker: &str) -> io::Result<()> {
    let current = status(&history.coordination);
    if current.lead != Some(lead) {
        return Err(invalid(
            "the named session must match the current project lead",
        ));
    }
    if [lead, worker]
        .iter()
        .any(|name| current.availability(name) == Availability::Unavailable)
    {
        return Err(invalid("a selected provider is marked unavailable"));
    }
    Ok(())
}

pub fn summary(root: &Path, provider: &str) -> io::Result<serde_json::Value> {
    let history = History::read(root)?;
    let current = status(&history.coordination);
    Ok(
        serde_json::json!({"sequence":current.sequence, "lead":current.lead, "target_availability":current.availability(provider), "availability":current.availability}),
    )
}

pub(super) fn validate(history: &History) -> io::Result<()> {
    let mut requests = BTreeSet::new();
    let mut state = Status::default();
    for event in &history.coordination {
        event.request.check()?;
        let revision = history.revision(&event.request.approved_revision)?;
        let expected = successor(
            &state,
            &event.request.action,
            &revision.proposal.strategy.fallback_leads,
        );
        if expected != event.automatic_successor.as_deref()
            || matches!(event.request.action, Action::Incident { .. }) && history.schema_version < 7
        {
            return Err(invalid(
                "incident handoff conflicts with its approved policy",
            ));
        }
        let seq = state.sequence;
        if event.sequence != seq + 1
            || event.request.expected_sequence != seq
            || event.previous_lead.as_deref() != state.lead
            || !requests.insert(&event.request.request_id)
        {
            return Err(invalid("inconsistent coordination history"));
        }
        let provider = event.request.action.provider();
        let transfer = matches!(event.request.action, Action::Transfer { .. });
        let prior = state.availability(provider);
        if prior != event.previous_availability
            || (transfer || expected.is_some()) != event.handoff.is_some()
            || transfer && (prior == Availability::Unavailable || state.lead == Some(provider))
        {
            return Err(invalid("inconsistent coordination transition"));
        }
        state.apply(event);
    }
    Ok(())
}

fn handoff(root: &Path, history: &History) -> Handoff {
    let log = work_log(root);
    let journal = match &log {
        Ok(_) => "observed",
        Err(e) if e.kind() == io::ErrorKind::NotFound && history.pins.is_empty() => "no_record",
        Err(_) => "unavailable",
    };
    let mut entries = Vec::new();
    let mut seen = BTreeSet::new();
    let mut recorded_ids = BTreeSet::new();
    let mut closed_pins = 0;
    if let Ok(log) = &log {
        // Old mirror events omitted IDs. Native replay mints a different ID on
        // each read for those rows; their display number can still locate them.
        for event in &log.events {
            match event {
                Event::Add { id, .. } => {
                    recorded_ids.insert(id.as_str());
                }
                Event::Replace { items, .. } => {
                    recorded_ids.extend(items.iter().filter_map(|i| i.id.as_deref()))
                }
                _ => {}
            }
        }
        for item in &log.items {
            let pin = history.pins.get(&item.id);
            if pin.is_some() {
                seen.insert(item.id.as_str());
            }
            let priority = match item.effective {
                State::Doing => 0,
                State::Todo if pin.is_some() => 1,
                State::Todo => 2,
                State::Done if pin.is_some() => {
                    closed_pins += 1;
                    3
                }
                State::Done => continue,
            };
            entries.push((priority, item.id.as_str(), pin, Some(item)));
        }
    }
    let absent_pins = history.pins.len() - seen.len();
    for (id, pin) in &history.pins {
        if !seen.contains(id.as_str()) {
            entries.push((4, id.as_str(), Some(pin), None));
        }
    }
    entries.sort_by_key(|(priority, ..)| *priority);
    let omitted = entries.len().saturating_sub(WORK_LIMIT);
    let mut work = Vec::new();
    for (_, id, pin, item) in entries.into_iter().take(WORK_LIMIT) {
        let doing = item.is_some_and(|item| item.effective == State::Doing);
        let (situation, outcome, revision) = match (pin, item) {
            (Some(pin), _) => {
                let reason = match &log {
                    Err(_) => "journal_unavailable",
                    Ok(log) => pin.work_blocker(log, id).unwrap_or(if doing {
                        "in_progress_confirm_ownership"
                    } else {
                        "pending"
                    }),
                };
                (reason, pin.outcome.clone(), Some(pin.revision.clone()))
            }
            (None, Some(item)) => (
                if doing {
                    "in_progress_unpinned"
                } else {
                    "awaiting_pin"
                },
                item.text.clone(),
                None,
            ),
            (None, None) => continue,
        };
        work.push(Work {
            id: (pin.is_some() || recorded_ids.contains(id)).then(|| id.to_owned()),
            number: item.map(|i| i.number),
            outcome,
            pinned_revision: revision,
            situation: situation.into(),
        });
    }
    Handoff {
        workspace: history.workspace.path.clone(),
        journal: journal.into(),
        closed_pins: log.is_ok().then_some(closed_pins),
        absent_pins: log.is_ok().then_some(absent_pins),
        omitted,
        work,
    }
}

fn receipt_view(history: &History, event: &Receipt) -> io::Result<serde_json::Value> {
    let mut view = serde_json::to_value(event)?;
    view["workspace"] = serde_json::to_value(&history.workspace.path)?;
    let revision = history.revision(&event.request.approved_revision)?;
    view["approved_proposal"] = serde_json::to_value(&revision.proposal)?;
    view["provider_status_source"] = "manual_report".into();
    view["worker_initialization"] = "unverified".into();
    view["dispatch_allowed"] = false.into();
    Ok(view)
}

pub fn inspect(root: &Path, request: Option<&str>) -> io::Result<serde_json::Value> {
    let history = History::read(root)?;
    if let Some(id) = request {
        let event = history
            .coordination
            .iter()
            .find(|e| e.request.request_id == id)
            .ok_or_else(|| invalid("unknown coordination request"))?;
        return receipt_view(&history, event);
    }
    let requests: Vec<_> = history
        .coordination
        .iter()
        .map(|r| &r.request.request_id)
        .collect();
    Ok(serde_json::json!({
        "workspace":history.workspace.path, "coordination":status(&history.coordination),
        "approved_revision":history.head(), "approved_proposal":history.revisions.last().map(|r| &r.proposal),
        "context":handoff(root,&history), "requests":requests, "provider_status_source":"manual_report",
        "unreported_provider_availability":"unknown", "worker_initialization":"unverified", "dispatch_allowed":false
    }))
}

pub fn record(root: &Path, request: Request) -> io::Result<serde_json::Value> {
    record_if(root, request, |_| Ok(()))
}

/// `record`, where `may` lets it by the very record it's written to.
pub(crate) fn record_if(
    root: &Path,
    request: Request,
    may: impl FnOnce(&History) -> io::Result<()>,
) -> io::Result<serde_json::Value> {
    request.check()?;
    let mut receipt = None;
    update(root, |history| {
        if let Some(prior) = history
            .coordination
            .iter()
            .find(|e| e.request.request_id == request.request_id)
        {
            if prior.request != request {
                return Err(invalid(
                    "this request ID already names a different transition",
                ));
            }
            receipt = Some(receipt_view(history, prior)?);
            return Ok(false);
        }
        may(history)?;
        let current = status(&history.coordination);
        if Some(request.approved_revision.as_str()) != history.head()
            || request.expected_sequence != current.sequence
        {
            return Err(invalid(
                "coordination or approved revision changed; inspect leadership before retrying",
            ));
        }
        let provider = request.action.provider();
        let previous_availability = current.availability(provider);
        let strategy = &history
            .revision(&request.approved_revision)?
            .proposal
            .strategy;
        let automatic_successor =
            successor(&current, &request.action, &strategy.fallback_leads).map(str::to_owned);
        let context = match &request.action {
            Action::Incident { .. } => automatic_successor.as_ref().map(|_| handoff(root, history)),
            Action::Transfer { .. } => {
                if previous_availability == Availability::Unavailable {
                    return Err(invalid("target provider is marked unavailable"));
                }
                if current.lead == Some(provider) {
                    return Err(invalid("provider already holds leadership"));
                }
                Some(handoff(root, history))
            }
            Action::Availability { status, .. } => {
                if *status == previous_availability {
                    return Err(invalid("provider already has this availability"));
                }
                None
            }
        };
        let event = Receipt {
            sequence: current.sequence + 1,
            automatic_successor,
            previous_lead: current.lead.map(str::to_owned),
            previous_availability,
            request,
            handoff: context,
            recorded_at_unix_s: SystemTime::now()
                .duration_since(SystemTime::UNIX_EPOCH)
                .map_err(io::Error::other)?
                .as_secs(),
        };
        receipt = Some(receipt_view(history, &event)?);
        let version = if matches!(event.request.action, Action::Incident { .. }) {
            7
        } else {
            2
        };
        history.schema_version = history.schema_version.max(version);
        history.coordination.push(event);
        Ok(true)
    })?;
    receipt.ok_or_else(|| invalid("missing coordination receipt"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::harness_revisions::{Pin, Workspace, empty};
    use cellix_review::todos;
    use sha2::{Digest, Sha256};

    #[test]
    fn handoff_keeps_live_work_visible_among_retired_pins() {
        let project = tempfile::tempdir().unwrap();
        let root = project.path();
        let mut history = empty(Workspace::open(root).unwrap());
        for i in 0..70 {
            history.pins.insert(
                format!("retired-{i}"),
                Pin {
                    revision: "example".into(),
                    outcome: "Retired task".into(),
                    description: String::new(),
                    task_criteria: Vec::new(),
                    task_dependencies: Vec::new(),
                    journal_bytes: 0,
                    journal_sha256: format!("{:x}", Sha256::digest([])),
                },
            );
        }
        let pending = todos::add(root, "Pending work", "you", "you", None, "").unwrap();
        let doing = todos::add(root, "Work in progress", "you", "you", None, "").unwrap();
        todos::set(root, &doing, State::Doing).unwrap();
        use std::io::Write;
        let mut file = std::fs::OpenOptions::new()
            .append(true)
            .open(root.join(".cellix/todos.jsonl"))
            .unwrap();
        writeln!(file,"{}",serde_json::json!({"kind":"replace","at":1,"source":"legacy","owner":"legacy","items":[{"text":"Legacy mirrored work","state":"todo"}]})).unwrap();
        let context = handoff(root, &history);
        assert_eq!(context.work[0].id.as_deref(), Some(doing.as_str()));
        assert_eq!(context.work[0].situation, "in_progress_unpinned");
        assert_eq!(context.work[1].id.as_deref(), Some(pending.as_str()));
        assert_eq!(context.absent_pins, Some(70));
        assert_eq!(context.work[2].id, None);
        assert!(context.work[2].number.is_some());
        assert_eq!(context.omitted, 9);
        assert_eq!(context.work.len(), WORK_LIMIT);
    }
}
