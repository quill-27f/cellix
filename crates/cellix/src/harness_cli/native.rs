use cellix::harness_revisions::scheduler::{self, Action, Constraints, Request};
use serde::Serialize;
use std::io::{self, BufRead, IsTerminal, Read, Write};

pub(super) fn confirm(label: &str, value: &impl Serialize) -> io::Result<()> {
    if !io::stdin().is_terminal() || !io::stderr().is_terminal() {
        return Err(io::Error::other(
            "confirm this native task binding in a local terminal",
        ));
    }
    let mut err = io::stderr().lock();
    writeln!(err, "{}", serde_json::to_string_pretty(value)?)?;
    writeln!(err, "{label}\nType confirm to continue.")?;
    err.flush()?;
    let mut input = String::new();
    io::stdin().lock().take(32).read_line(&mut input)?;
    if input.trim_end_matches(['\n', '\r']) != "confirm" {
        return Err(io::Error::other("native task binding change cancelled"));
    }
    Ok(())
}

/// Prefer single-session work. If the project has several sessions for the lead
/// or needs a separate worker, show their live broker names for explicit choice.
fn choose(label: &str, candidates: &[&str]) -> io::Result<String> {
    match candidates {
        [] => Err(io::Error::other(format!(
            "No connected {label} session is available."
        ))),
        [only] => Ok(only.to_string()),
        _ => {
            let mut out = io::stderr().lock();
            writeln!(out, "Choose the {label} session")?;
            for (index, name) in candidates.iter().enumerate() {
                writeln!(out, "{}  {name}", index + 1)?;
            }
            out.flush()?;
            let mut line = String::new();
            io::stdin().lock().take(32).read_line(&mut line)?;
            let index = line
                .trim()
                .parse::<usize>()
                .ok()
                .and_then(|n| n.checked_sub(1));
            index
                .and_then(|n| candidates.get(n))
                .map(|name| name.to_string())
                .ok_or_else(|| io::Error::other("Session selection cancelled."))
        }
    }
}

fn worker_options<'a>(
    sessions: &'a [serde_json::Value],
    leader: &str,
    preferred: &[String],
    availability: &serde_json::Value,
) -> (Vec<&'a str>, String) {
    let connected: Vec<_> = sessions
        .iter()
        .filter_map(|s| {
            let name = s["name"].as_str()?;
            let provider = s["provider"].as_str()?;
            (name != leader && availability[provider] != "unavailable").then_some((name, provider))
        })
        .collect();
    for provider in preferred {
        let matching: Vec<_> = connected
            .iter()
            .filter(|(_, p)| *p == provider)
            .map(|(name, _)| *name)
            .collect();
        if !matching.is_empty() {
            return (
                matching,
                format!("Matched the role’s provider preference: {provider}."),
            );
        }
    }
    let reason = if preferred.is_empty() {
        "The role has no provider preference.".to_owned()
    } else {
        format!(
            "No eligible connected worker matched the preferred providers ({}). Review the alternative before scheduling.",
            preferred.join(", ")
        )
    };
    (
        connected.into_iter().map(|(name, _)| name).collect(),
        reason,
    )
}

fn schedule(root: &std::path::Path, task: &str) -> io::Result<serde_json::Value> {
    use cellix::harness::workflow::Execution;
    use cellix::harness_revisions::{History, leadership, stages};
    if !io::stdin().is_terminal() || !io::stderr().is_terminal() {
        return Err(io::Error::other("Open the assignment in a local terminal."));
    }
    let history = History::read(root)?;
    history.ensure_running()?;
    let pin = history.pins.get(task).ok_or_else(|| {
        io::Error::other("Request the recommendation under the approved revision first.")
    })?;
    let state = leadership::summary(root, "")?;
    let provider = state["lead"]
        .as_str()
        .ok_or_else(|| io::Error::other("Choose a project lead before scheduling work."))?;
    let observed = scheduler::request(root, &Request::Roster)?;
    let names = observed
        .as_array()
        .ok_or_else(|| io::Error::other("Broker session listing unavailable."))?;
    let leads: Vec<_> = names
        .iter()
        .filter(|s| s["provider"].as_str() == Some(provider))
        .filter_map(|s| s["name"].as_str())
        .collect();
    let leader = choose("lead", &leads)?;
    let step = stages::eligible(root, &history, task)?;
    let (worker, routing_reason) = if let Some(role) = step
        .as_ref()
        .map(|s| &s.role)
        .filter(|role| role.execution == Execution::SeparateSession)
    {
        let (others, reason) = worker_options(
            names,
            &leader,
            &role.preferred_providers,
            &state["availability"],
        );
        (choose("worker", &others)?, reason)
    } else {
        (
            leader.clone(),
            "The task can use its existing project lead.".into(),
        )
    };
    let required = step
        .as_ref()
        .map(|s| s.role.required_capabilities.clone())
        .unwrap_or_default();
    let mut declared = required.clone();
    if step
        .as_ref()
        .is_some_and(|s| s.role.execution == Execution::NativeDelegate)
        && !declared.iter().any(|id| id == "native-subagents")
    {
        declared.push("native-subagents".into());
    }
    if !declared.is_empty() {
        confirm(
            "These capabilities are unverified. Confirm that this session can supply each one.",
            &declared,
        )?;
    }
    let (a, b) = scheduler::sessions(root, &leader, &worker)?;
    let grant = scheduler::prepare(
        root,
        task,
        a,
        b,
        Constraints {
            dependencies: Vec::new(),
            required_capabilities: required,
            operator_declared_capabilities: declared,
        },
    )?;
    confirm(
        "Schedule this work for the selected session to pull?",
        &serde_json::json!({"task":task,"outcome":pin.outcome,"revision":pin.revision,
            "acceptance":cellix::harness_revisions::outcomes::checklist(&history,task)?,
            "binding":grant, "routing_reason":routing_reason, "additional_provider_turns":0}),
    )?;
    let (a, b) = scheduler::sessions(root, &leader, &worker)?;
    scheduler::schedule(root, grant, a, b)?;
    scheduler::inspect(root, task)
}

pub(super) fn schedule_brief(
    root: &std::path::Path,
    revision: &str,
    ids: &[&str],
) -> io::Result<String> {
    if !io::stdin().is_terminal() || !io::stderr().is_terminal() {
        return Err(io::Error::other("Open scheduling in a local terminal."));
    }
    eprintln!(
        "Selected recommendations become To-dos. Cancelling an assignment leaves its To-do available for later."
    );
    let linked = cellix::compass::request_recommendations(root, revision, ids)?;
    for line in linked {
        eprintln!("{line}");
    }
    let mut observed = Vec::new();
    let mut waiting = Vec::new();
    for id in ids {
        let task = format!("brief-{id}");
        match schedule(root, &task) {
            Ok(binding) => observed.push(format!(
                "{task} · {}",
                binding["state"].as_str().unwrap_or("unknown")
            )),
            Err(error) => waiting.push(format!("{task}: {error}")),
        }
    }
    if waiting.is_empty() {
        Ok(observed.join("\n"))
    } else {
        for line in observed {
            eprintln!("{line}");
        }
        Err(io::Error::other(format!(
            "Work awaiting assignment\n{}",
            waiting.join("\n")
        )))
    }
}

pub(super) fn command(args: &[&str]) -> io::Result<String> {
    let (args, dir) = match args {
        [rest @ .., "--workspace", dir] => (rest, Some(*dir)),
        _ => (args, None),
    };
    let root = super::workspace_root(dir)?;
    let value = match args {
        ["schedule", task] => schedule(&root, task)?,
        ["inbox"] => scheduler::request(&root, &Request::Inbox)?,
        ["show", task] => scheduler::inspect(&root, task)?,
        ["bind", task, lead, worker, options @ ..] => {
            let mut constraints = Constraints::default();
            for pair in options.chunks(2) {
                let [key, id] = pair else {
                    return Err(io::Error::other(
                        "each native binding option requires an ID",
                    ));
                };
                match *key {
                    "--depends" => &mut constraints.dependencies,
                    "--requires" => &mut constraints.required_capabilities,
                    "--capable" => &mut constraints.operator_declared_capabilities,
                    _ => return Err(io::Error::other("unknown native binding option")),
                }
                .push((*id).into());
            }
            let (leader, consumer) = scheduler::sessions(&root, lead, worker)?;
            let grant = scheduler::prepare(&root, task, leader, consumer, constraints)?;
            let pin = cellix::harness_revisions::History::read(&root)?;
            let reviewed = serde_json::json!({"workspace":root,"binding":grant,"pinned_work":pin.pins.get(*task),
                "contract":pin.revision(&grant.revision)?.proposal.contract,
                "capability_source":"local_operator","provider_source":"broker_job_or_scoped_grant","execution_boundary":"existing native session permissions",
                "additional_provider_turns":0});
            confirm(
                "Allow this named leader to delegate the pinned work for the selected worker to pull? External participants receive the pinned contract, task context and scoped review findings.",
                &reviewed,
            )?;
            let (leader, consumer) = scheduler::sessions(&root, lead, worker)?;
            scheduler::bind(&root, grant, leader, consumer)?;
            serde_json::to_value(scheduler::for_task(&root, task)?)?
        }
        ["sync-todo", task, attempt] => {
            let attempt = attempt
                .parse()
                .map_err(|_| io::Error::other("give the reported attempt number"))?;
            serde_json::json!({"task":task,"attempt":attempt,"todo_update":scheduler::synchronize_todo(&root,task,attempt)?})
        }
        ["reconcile", task, reason] => {
            let shown = scheduler::for_task(&root, task)?
                .ok_or_else(|| io::Error::other("unknown native binding"))?;
            confirm(
                "Confirm the session has stopped this work and its checkout can be reassigned.",
                &serde_json::json!({"workspace":root,"reason":reason,"binding":shown}),
            )?;
            scheduler::release(&root, &shown, reason)?;
            serde_json::to_value(scheduler::for_task(&root, task)?)?
        }
        [operation, task, attempt, options @ ..] => {
            let action = match *operation {
                "delegate" => Action::Delegate,
                "pull" => Action::Pull,
                "ack" => Action::Acknowledge,
                "finish" => Action::Finish,
                _ => return Err(io::Error::other("unknown native delivery action")),
            };
            let report = match options {
                [] => None,
                ["--summary", summary, files @ ..] if action == Action::Finish => {
                    let mut artifacts = vec![];
                    for pair in files.chunks(2) {
                        let ["--artifact", path] = pair else {
                            return Err(io::Error::other(
                                "give each worker artifact as --artifact PATH",
                            ));
                        };
                        artifacts.push((*path).into());
                    }
                    Some(scheduler::WorkerReport {
                        summary: (*summary).into(),
                        artifacts,
                    })
                }
                _ => {
                    return Err(io::Error::other(
                        "finish optionally accepts --summary TEXT and --artifact PATH",
                    ));
                }
            };
            let attempt = attempt
                .parse()
                .map_err(|_| io::Error::other("give the native binding attempt number"))?;
            scheduler::request(
                &root,
                &Request::Deliver {
                    action,
                    task: (*task).into(),
                    attempt,
                    report,
                },
            )?
        }
        _ => return Err(io::Error::other(super::HARNESS_HELP)),
    };
    Ok(serde_json::to_string_pretty(&value)?)
}

#[cfg(test)]
mod tests {
    #[test]
    fn worker_choices_follow_role_preferences_and_explain_fallbacks() {
        use serde_json::json;
        let sessions = [
            json!({"name":"lead","provider":"preferred"}),
            json!({"name":"worker-a","provider":"other"}),
            json!({"name":"worker-b","provider":"preferred"}),
        ];
        let preferred = vec!["paused".into(), "preferred".into()];
        let (names, reason) = super::worker_options(&sessions, "lead", &preferred, &json!({}));
        assert_eq!(names, ["worker-b"]);
        assert!(reason.contains("preference: preferred"));
        let (names, reason) = super::worker_options(
            &sessions,
            "lead",
            &preferred,
            &json!({"preferred":"unavailable"}),
        );
        assert_eq!(names, ["worker-a"]);
        assert!(reason.contains("Review the alternative"));
    }
}
