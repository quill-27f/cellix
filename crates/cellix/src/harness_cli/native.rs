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

pub(super) fn command(args: &[&str]) -> io::Result<String> {
    let (args, dir) = match args {
        [rest @ .., "--workspace", dir] => (rest, Some(*dir)),
        _ => (args, None),
    };
    let root = super::workspace_root(dir)?;
    let value = match args {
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
