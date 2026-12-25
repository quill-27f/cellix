//! Manage harness on the Project setup page: the approved harness as it runs, read from its
//! history, and each change it makes, recorded through the same pause, resume and
//! coordination records `cellix harness manage` uses, against the approved revision and the
//! coordination sequence it read. A press on the page's button, after the reason, is the
//! person's confirmation, as typing `confirm` is in the terminal.
use super::leadership::{self, Action, Availability, Request};
use super::{History, evaluation, run_control};
use crate::setup_page::{AgentState, Ask, Doing, Manage, Work};
use std::path::Path;

/// The agents a harness is offered: Claude Code and Codex, as setup offers them as leads.
const OFFERED: [&str; 2] = ["claude", "codex"];

/// Reads the workspace's approved harness for Manage harness. Says why where there's none.
pub fn read(root: &Path) -> Result<Manage, String> {
    let history = History::read(root).map_err(|e| e.to_string())?;
    let id = history
        .head()
        .ok_or("This workspace has no approved harness yet. Set one up first.")?
        .to_string();
    let revision = history.revision(&id).map_err(|e| e.to_string())?;
    let status = leadership::status(&history.coordination);
    let strategy = &revision.proposal.strategy;
    let lead_recorded = status.lead.is_some();
    let lead = status
        .lead
        .map(str::to_owned)
        .or_else(|| strategy.preferred_lead.clone());
    let fallback = strategy
        .fallback_leads
        .iter()
        .find(|f| Some(*f) != lead.as_ref())
        .cloned();
    // Every agent the harness names or anyone reported on, the offered ones first.
    let mut ids: Vec<String> = OFFERED.iter().map(|s| s.to_string()).collect();
    let named = lead
        .iter()
        .chain(&strategy.fallback_leads)
        .cloned()
        .chain(status.availability.keys().map(|k| k.to_string()));
    for id in named {
        if !ids.contains(&id) {
            ids.push(id);
        }
    }
    let agents = ids
        .into_iter()
        .map(|id| {
            let available = match status.availability.get(id.as_str()) {
                Some(Availability::Available) => Some(true),
                Some(Availability::Unavailable) => Some(false),
                _ => None,
            };
            let said = history.coordination.iter().rev().find_map(|receipt| {
                let (request, at) = receipt.recorded_request();
                match &request.action {
                    Action::Availability { provider, .. } | Action::Incident { provider, .. }
                        if *provider == id =>
                    {
                        Some((request.reason.clone(), at))
                    }
                    _ => None,
                }
            });
            AgentState {
                id,
                available,
                said,
            }
        })
        .collect();
    let paused = history
        .pause_record()
        .map(|p| (p.id.clone(), p.reason.clone(), p.recorded_at_unix_s));
    let last_change = history
        .run_control
        .last()
        .map(|c| (c.resumes.is_none(), c.reason.clone(), c.recorded_at_unix_s));
    let evaluation = evaluation::evaluate(&history, &id).map_err(|e| e.to_string())?;
    let r = &evaluation.reviews;
    let suggestions = evaluation
        .recommendations
        .iter()
        .map(|rec| rec.rationale.clone())
        .collect();
    let sequence = leadership::inspect(root, None)
        .ok()
        .and_then(|v| v["coordination"]["sequence"].as_u64())
        .unwrap_or_default();
    Ok(Manage {
        workflow: crate::harness_setup::workflow_name(&revision.proposal),
        revision: id.clone(),
        paused,
        last_change,
        lead,
        lead_recorded,
        fallback,
        sequence,
        agents,
        reviews: [r.assigned, r.reviewed, r.changes_requested, r.outstanding],
        pinned: evaluation.pinned_tasks,
        accepted: evaluation.workloads_with_recorded_acceptance,
        cost: evaluation.paid_cost_per_accepted_outcome,
        suggestions,
        work: work(root, &history, &id),
        out: out(root, &history),
        doing: doing(root, &history),
        // When it was approved, as near as the record says: its first coordination, made as
        // approval records who leads. A revision hash told the person nothing (13 December 2026).
        approved_at: (history.coordination.iter())
            .map(|receipt| receipt.recorded_request())
            .filter(|(request, _)| request.approved_revision == id)
            .map(|(_, at)| at)
            .min(),
        fast: history.pace().mode == super::pace::Mode::Fast,
        limit: history.pace().limit_minutes,
        problems: (history.open_problems().into_iter())
            .map(|p| crate::setup_page::Reported {
                id: p.id,
                by: p.by.clone(),
                task: p.task.clone(),
                text: p.text.clone(),
                at: p.at_unix_s,
            })
            .collect(),
    })
}

/// The work given out and not reported yet, each by its to-do's number ("#2"), or its
/// outcome where the to-do isn't in the list: what Manage harness says the lead is working on.
fn out(root: &Path, history: &History) -> Vec<String> {
    let log = super::work_log(root).ok();
    (history.bindings.iter())
        .filter(|(_, entries)| entries.last().is_some_and(|b| b.state.active()))
        .map(|(task, _)| {
            let item = log.iter().flat_map(|l| &l.items).find(|i| i.id == *task);
            match item {
                Some(item) => format!("#{}", item.number),
                None => history
                    .pins
                    .get(task)
                    .map_or_else(|| task.clone(), |pin| format!("“{}”", pin.outcome)),
            }
        })
        .collect()
}

/// The work given out and not reported yet, as Manage harness's Now says it: each to-do's
/// number, its title and when it went out, the first given out first.
fn doing(root: &Path, history: &History) -> Vec<Doing> {
    let log = super::work_log(root).ok();
    let mut found: Vec<Doing> = (history.bindings.iter())
        .filter_map(|(task, entries)| {
            let binding = entries.last().filter(|b| b.state.active())?;
            let item = log.iter().flat_map(|l| &l.items).find(|i| i.id == *task);
            let pin = history.pins.get(task);
            Some(Doing {
                number: item.map(|i| i.number),
                title: item.map_or_else(
                    || pin.map_or_else(|| task.clone(), |p| p.outcome.clone()),
                    |i| i.text.clone(),
                ),
                since: binding
                    .operator_scheduled_at
                    .or_else(|| binding.events.first().map(|e| e.at)),
            })
        })
        .collect();
    found.sort_by_key(|d| (d.since.is_none(), d.since, d.number));
    found
}

/// The to-dos pinned to revision `head` that can be given out now: nobody has them (or the
/// last assignment was let go), they're as they were pinned and open, and their stage, where
/// the workflow links one, is ready. Each with the stage and role that takes it.
fn work(root: &Path, history: &History, head: &str) -> Vec<Work> {
    use super::scheduler::State;
    use crate::harness::workflow::Execution;
    let Ok(log) = super::work_log(root) else {
        return Vec::new();
    };
    let mut found = Vec::new();
    for (task, pin) in &history.pins {
        if pin.revision != head
            || history
                .binding(task)
                .is_some_and(|b| b.state != State::Released)
            || pin.work_blocker(&log, task).is_some()
        {
            continue;
        }
        // A stage that isn't ready yet, or a link gone wrong, isn't work to give out.
        let Ok(step) = super::stages::eligible(root, history, task) else {
            continue;
        };
        let item = log.items.iter().find(|item| item.id == *task);
        let title = item.map_or_else(|| pin.outcome.clone(), |item| item.text.clone());
        let role = step.as_ref().map(|s| s.role);
        found.push(Work {
            task: task.clone(),
            number: item.map(|item| item.number),
            after: (pin.waits_on().iter())
                .filter(|id| {
                    !super::outcomes::currently_accepted(root, history, id).unwrap_or(false)
                })
                .map(|id| {
                    (log.items.iter())
                        .find(|i| i.id == **id)
                        .map_or_else(|| id.to_string(), |i| format!("#{}", i.number))
                })
                .collect(),
            title,
            stage: step.as_ref().map(|s| s.stage.to_string()),
            role: role.map(|r| r.id.clone()),
            separate: role.is_some_and(|r| r.execution == Execution::SeparateSession),
            delegate: role.is_some_and(|r| r.execution == Execution::NativeDelegate),
            capabilities: role
                .map(|r| r.required_capabilities.clone())
                .unwrap_or_default(),
            preferred: role
                .map(|r| r.preferred_providers.clone())
                .unwrap_or_default(),
        });
    }
    // In the order they were made, as their numbers say: the pins are kept by id, and the
    // lead's "#1 first" had To assign's top row be #2 (the person, 13 December 2026). Then
    // what waits on another listed here goes after it.
    found.sort_by_key(|work| (work.number.is_none(), work.number));
    after_what_it_waits_on(found)
}

/// `work` with each piece after the listed ones it waits on, otherwise as it was.
fn after_what_it_waits_on(mut work: Vec<Work>) -> Vec<Work> {
    let mut ordered: Vec<Work> = Vec::new();
    while !work.is_empty() {
        let label = |w: &Work| w.number.map(|n| format!("#{n}"));
        let pending: Vec<String> = work.iter().filter_map(label).collect();
        // The first whose waits are all placed, or, in a loop, the first.
        let at = (work.iter())
            .position(|w| w.after.iter().all(|a| !pending.contains(a)))
            .unwrap_or(0);
        ordered.push(work.remove(at));
    }
    ordered
}

/// Gives `work` out as `cellix harness native schedule` does once it's confirmed: the lead's
/// session and the worker's, read from this window's tabs, bound to the pinned to-do and
/// made ready for the worker to pull. The press on the foot's button is the person's
/// confirmation, the capabilities it names included. Says what was done.
pub fn assign(
    root: &Path,
    work: &Work,
    (leader, worker): (&crate::dock::Session, &crate::dock::Session),
    (_lead_tab, work_tab): (&str, &str),
) -> Result<String, String> {
    use super::scheduler::{self, Constraints, Session};
    History::read(root)
        .and_then(|h| h.ensure_running())
        .map_err(|e| format!("Not assigned: {e}."))?;
    let observe = |session: &crate::dock::Session| {
        Session::observed(session).map_err(|e| format!("Not assigned: {e}."))
    };
    let (a, b) = (observe(leader)?, observe(worker)?);
    let mut declared = work.capabilities.clone();
    if work.delegate && !declared.iter().any(|id| id == "native-subagents") {
        declared.push("native-subagents".into());
    }
    let constraints = Constraints {
        dependencies: Vec::new(),
        required_capabilities: work.capabilities.clone(),
        operator_declared_capabilities: declared,
    };
    let grant = scheduler::prepare(root, &work.task, a.clone(), b.clone(), constraints)
        .map_err(|e| not_assigned(root, &e))?;
    scheduler::schedule(root, grant, a, b).map_err(|e| not_assigned(root, &e))?;
    // The tab as the person knows it, not the broker's name for it, in a short line. Work
    // for a role's own session goes to it, not through the lead's (17 December 2026).
    Ok(format!("Gave “{}” to {work_tab}.", work.title))
}

/// What the session given `task` is told as Cellix types it in: the work itself, what done
/// looks like and the pace, then the one command that reports it done. Until 17 December
/// 2026 it was told only the to-do's title and to read its inbox, then to pull and
/// acknowledge it before starting: three ways for work to reach an agent, where now it's
/// the message.
pub fn assigned_note(root: &Path, task: &str) -> Option<String> {
    let history = History::read(root).ok()?;
    let pin = history.pins.get(task)?;
    let log = super::work_log(root).ok();
    let item = log.iter().flat_map(|l| &l.items).find(|i| i.id == task);
    let title = item.map_or(pin.outcome.as_str(), |i| i.text.as_str());
    let (label, key) = match item {
        Some(item) => (format!("#{}, ", item.number), item.number.to_string()),
        None => (String::new(), task.to_string()),
    };
    let mut out = format!("The person assigned you {label}“{title}”, in the harness.");
    let description = pin.description.trim();
    if !description.is_empty() && description != title {
        out.push_str(&format!("\n\n{description}"));
    }
    let criteria = pin.criteria();
    if criteria.is_empty() {
        out.push_str(&format!(
            "\n\nIt's done when it meets the contract's criteria: `cellix harness revision {}` \
             shows them.",
            pin.revision
        ));
    } else {
        out.push_str("\n\nIt's done when:");
        for criterion in criteria {
            out.push_str(&format!("\n- {criterion}"));
        }
    }
    out.push_str(&format!(
        "\n\n{}\n\nWhen it's done, report it with `cellix harness done {key} --summary \"what you \
         did\"`.",
        super::pace::words(history.pace(), None)
    ));
    Some(out)
}

/// What the session called `name` is told of its pace on the harness work it holds, at
/// `now` (milliseconds): which to-do, the person's choice of pace and how long since it went
/// out. Nothing for a session holding no work, or one given it under a quarter of an hour
/// ago, which heard its pace with the work.
pub fn pace_for(root: &Path, name: &str, now: u64) -> Option<String> {
    let history = History::read(root).ok()?;
    let binding = (history.bindings.values())
        .filter_map(|entries| entries.last())
        .find(|b| b.state.active() && b.worker.name == name)?;
    let since = (binding.operator_scheduled_at).or_else(|| binding.events.first().map(|e| e.at))?;
    let minutes = now.saturating_sub(since) / 60_000;
    if minutes < 15 {
        return None;
    }
    let log = super::work_log(root).ok();
    let item = log
        .iter()
        .flat_map(|l| &l.items)
        .find(|i| i.id == binding.task);
    let which = item.map_or_else(
        || "the harness work you hold".to_string(),
        |i| format!("#{} “{}”", i.number, i.text),
    );
    Some(format!(
        "On {which}: {}",
        super::pace::words(history.pace(), Some(minutes))
    ))
}

/// Why work wasn't given out, in the person's words: a harness that takes no more at once
/// names the work that's out, and that the lead can be told what to do instead. The
/// scheduler's "project native concurrency limit reached" told the person nothing they could
/// act on (13 December 2026).
fn not_assigned(root: &Path, error: &std::io::Error) -> String {
    let said = error.to_string();
    if !said.contains("native concurrency") {
        return format!("Not assigned: {said}.");
    }
    let history = History::read(root).ok();
    let log = super::work_log(root).ok();
    let out: Vec<String> = (history.iter())
        .flat_map(|h| h.bindings.iter())
        .filter(|(_, entries)| entries.last().is_some_and(|b| b.state.active()))
        .map(|(task, _)| {
            let item = log.iter().flat_map(|l| &l.items).find(|i| i.id == *task);
            match item {
                Some(item) => format!("#{} “{}”", item.number, item.text),
                None => format!("“{task}”"),
            }
        })
        .collect();
    let what = if out.is_empty() {
        "Other work is out".to_string()
    } else {
        format!("{} is out", out.join(" and "))
    };
    format!(
        "Not assigned: {what}, and this harness takes no more at once. Tell the lead what to \
         do in its tab, or assign this once that's done."
    )
}

/// Records `ask` with `reason`, against what `manage` read. Says what was done.
pub fn record(root: &Path, manage: &Manage, ask: &Ask, reason: &str) -> Result<String, String> {
    record_if(root, manage, ask, reason, |_| Ok(()))
}

/// `record`, where `may` lets a change of who leads by the very record it's written to.
pub(crate) fn record_if(
    root: &Path,
    manage: &Manage,
    ask: &Ask,
    reason: &str,
    may: impl FnOnce(&History) -> std::io::Result<()>,
) -> Result<String, String> {
    let reason = reason.trim();
    if reason.is_empty() {
        return Err("Say why first: it's kept with the change.".into());
    }
    let id = format!(
        "manage-{}-{}",
        std::process::id(),
        cellix_review::todos::now()
    );
    let coordination = |action: Action| {
        leadership::record_if(
            root,
            Request {
                expected_sequence: manage.sequence,
                approved_revision: manage.revision.clone(),
                request_id: id.clone(),
                action,
                reason: reason.to_owned(),
            },
            may,
        )
        .map(|_| ())
        .map_err(|e| e.to_string())
    };
    let name = crate::harness_setup::agent_name;
    match ask {
        Ask::StartOver | Ask::Remove => remove(root, manage, reason),
        Ask::Assign { .. } => Err("Work is given out with its sessions, not a reason.".into()),
        // Asked on the Review, of a record Manage can't read (`set_aside`).
        Ask::SetAside => {
            Err("An approval is set aside from the Review, not Manage harness.".into())
        }
        Ask::Pause => run_control::record(root, &id, reason, None)
            .map(|_| "Paused. No new work goes out until it's resumed.".to_string())
            .map_err(|e| e.to_string()),
        Ask::Resume => {
            let (pause, _, _) = manage.paused.as_ref().ok_or("It isn't paused.")?;
            run_control::record(root, &id, reason, Some(pause))
                .map(|_| "Resumed. New work goes out again.".to_string())
                .map_err(|e| e.to_string())
        }
        Ask::Lead(provider) => coordination(Action::Transfer {
            provider: provider.clone(),
        })
        .map(|_| format!("{} leads now.", name(provider))),
        Ask::Available(provider, available) => coordination(Action::Availability {
            provider: provider.clone(),
            status: if *available {
                Availability::Available
            } else {
                Availability::Unavailable
            },
        })
        .map(|_| {
            let state = if *available {
                "available"
            } else {
                "unavailable"
            };
            format!("{} is marked {state}.", name(provider))
        }),
    }
}

/// The Harness Architect's proposal and its reasons, beside the harness in `.cellix`.
const DRAFTS: [&str; 2] = [
    ".cellix/harness-draft.json",
    ".cellix/harness-draft.reasons.json",
];

/// Takes the approved harness off, with `reason`, against the revision `manage` read: its
/// record is kept aside in Cellix's settings, and the project's harness, the agent's draft
/// and the roles approval wrote that are still as written are taken away. Compass keeps
/// tracking the project. Says what was done.
pub fn remove(root: &Path, manage: &Manage, reason: &str) -> Result<String, String> {
    let reason = reason.trim();
    if reason.is_empty() {
        return Err("Say why first: it's kept with the record.".into());
    }
    let history = History::read(root).map_err(|e| e.to_string())?;
    let roles = super::roles::unchanged(root, &history);
    super::remove(root, &manage.revision, reason).map_err(|e| format!("Not removed: {e}."))?;
    let mut files: Vec<std::path::PathBuf> =
        [crate::harness::FILE_NAME, crate::harness::LEGACY_FILE_NAME]
            .into_iter()
            .chain(DRAFTS)
            .map(|name| root.join(name))
            .collect();
    files.extend(roles.iter().cloned());
    let mut gone = Vec::new();
    let mut failed = Vec::new();
    for file in &files {
        // Only a file of its own: a link is left where it is.
        if !std::fs::symlink_metadata(file).is_ok_and(|m| m.is_file()) {
            continue;
        }
        let name = file
            .strip_prefix(root)
            .unwrap_or(file)
            .display()
            .to_string();
        match std::fs::remove_file(file) {
            Ok(()) => gone.push(name),
            Err(e) => failed.push(format!("{name} ({e})")),
        }
    }
    if !roles.is_empty() {
        // Gone with them where nothing else is in it.
        let _ = std::fs::remove_dir(crate::roles::project_folder(root));
    }
    let mut said = "Took the harness off; its record is kept in Cellix's settings.".to_string();
    if !gone.is_empty() {
        said.push_str(&format!(" Removed {}.", gone.join(", ")));
    }
    if !failed.is_empty() {
        said.push_str(&format!(" Couldn't remove {}.", failed.join(", ")));
    }
    Ok(said)
}
