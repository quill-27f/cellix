//! Commands for reviewing and saving a portable project harness.
#[cfg(unix)]
mod native;
use super::workspace_root;
use std::io::Read;
use std::process::ExitCode;

const HARNESS_HELP: &str = "Usage: cellix harness setup
       cellix harness survey
       cellix harness modules [--catalog FILE]
       cellix harness assess [WORKSPACE]
       cellix harness brief TODO [WORKSPACE]
       cellix harness providers FILE
       cellix harness preview --objective TEXT [--catalog FILE] [--module ID]… [--criterion TEXT]…
                              [--lead NAME | --registry FILE --provider ID --model ID [--effort ID]]
       cellix harness diff CURRENT CANDIDATE
       cellix harness validate FILE
       cellix harness save FILE [WORKSPACE]
       cellix harness track [WORKSPACE]

Unix approval records:
       cellix harness approve
       cellix harness revisions
       cellix harness revision ID
       cellix harness pin TODO REVISION_ID
       cellix harness preflight TODO_ID
       cellix harness native bind TODO_ID LEAD_SESSION WORKER_SESSION [--depends ID]... [--requires ID]... [--capable ID]...
       cellix harness native inbox [--workspace DIR]
       cellix harness native show TODO_ID
       cellix harness native delegate|pull|ack|finish TODO_ID ATTEMPT [--workspace DIR]
       cellix harness native reconcile TODO_ID REASON
       cellix harness control
       cellix harness pause REQUEST_ID REASON
       cellix harness resume PAUSE_ID REQUEST_ID REASON
       cellix harness leadership [REQUEST_ID | --broker]
       cellix harness transfer SEQUENCE REVISION REQUEST_ID PROVIDER REASON
       cellix harness availability SEQUENCE REVISION REQUEST_ID PROVIDER available|unavailable|unknown REASON
       cellix harness review assign KEY TODO_ID REVIEWER ARTIFACT [--share-artifact] [--gate CRITERION]... [--resolves PRIOR_REVIEW]
       cellix harness review show|cancel KEY
       cellix harness acceptance checklist|show TODO_ID
       cellix harness accept TODO_ID --evidence FILE

Preview prints a portable JSON proposal. Omit --module to use engineering.
Use both publication and production for a combined scientific project.";

pub(super) fn command(args: &[&str]) -> ExitCode {
    use cellix::harness::providers::Registry;
    use cellix::harness::{FILE_NAME, MAX_BYTES, modules, read_file, save};
    use std::path::Path;
    fn output(args: &[&str]) -> Result<String, String> {
        match args {
            [] | ["help" | "--help" | "-h"] => Ok(HARNESS_HELP.to_string()),
            ["survey"] => harness_survey(false),
            ["setup"] => harness_survey(true),
            ["modules"] => serde_json::to_string_pretty(&modules()).map_err(|e| e.to_string()),
            ["modules", "--catalog", path] => {
                let catalog = cellix::harness::catalog::list(Path::new(path))?;
                serde_json::to_string_pretty(&catalog).map_err(|e| e.to_string())
            }
            ["track", workspace @ ..] if workspace.len() <= 1 => {
                let root = workspace_root(workspace.first().copied()).map_err(|e| e.to_string())?;
                track_saved_harness(&root, None)?;
                Ok(format!("Compass tracks {}.", root.display()))
            }
            #[cfg(unix)]
            ["control" | "pause" | "resume", ..] => control_command(args),
            #[cfg(unix)]
            ["native", rest @ ..] => native::command(rest).map_err(|e| e.to_string()),
            #[cfg(unix)]
            ["leadership" | "transfer" | "availability", ..] => coordination_command(args),
            #[cfg(unix)]
            [
                "acceptance" | "accept" | "approve" | "revisions" | "revision" | "pin"
                | "preflight" | "review",
                ..,
            ] => revision_command(args),
            ["brief", key, workspace @ ..] if workspace.len() <= 1 => {
                if key.trim_start_matches('#').trim().is_empty() {
                    return Err("give a To-do number or ID".into());
                }
                let root = workspace_root(workspace.first().copied()).map_err(|e| e.to_string())?;
                let workspace = root.to_str().ok_or("workspace path must be UTF-8")?;
                #[cfg(unix)]
                let history =
                    cellix::harness_revisions::History::read(&root).map_err(|e| e.to_string())?;
                #[cfg(unix)]
                let log = cellix::harness_revisions::work_log(&root).map_err(|e| e.to_string())?;
                #[cfg(unix)]
                let items = &log.items;
                #[cfg(not(unix))]
                let items = &cellix_review::todos::list(&root);
                let item = cellix_review::todos::find(items, key)
                    .ok_or_else(|| format!("no unique To-do matches {key:?} in this workspace"))?;
                #[cfg(unix)]
                let pinned = history
                    .pins
                    .get(&item.id)
                    .map(|pin| {
                        history
                            .revision(&pin.revision)
                            .map(|rev| (&rev.proposal, pin))
                    })
                    .transpose()
                    .map_err(|e| e.to_string())?;
                let mut brief = serde_json::json!({
                    "schema_version": 1,
                    "workspace": workspace,
                    "todo": item,
                    "acceptance": "unverified",
                });
                #[cfg(unix)]
                if let Some((proposal, pin)) = pinned {
                    if let Some(reason) = pin.work_blocker(&log, &item.id) {
                        return Err(format!("cannot prepare this pinned work brief: {reason}"));
                    }
                    brief["proposal"] = serde_json::json!(proposal);
                    brief["work_pin"] = serde_json::json!(pin);
                    return serde_json::to_string_pretty(&brief).map_err(|e| e.to_string());
                }
                brief["proposal"] =
                    serde_json::json!(read_file(&root.join(FILE_NAME)).map_err(|e| e.to_string())?);
                serde_json::to_string_pretty(&brief).map_err(|e| e.to_string())
            }
            ["assess", workspace @ ..] if workspace.len() <= 1 => {
                let root = workspace_root(workspace.first().copied()).map_err(|e| e.to_string())?;
                std::env::set_current_dir(root).map_err(|e| e.to_string())?;
                let report = cellix::harness::assessment::assess(Path::new("."));
                serde_json::to_string_pretty(&report).map_err(|e| e.to_string())
            }
            ["providers", path] => serde_json::to_string_pretty(&Registry::read(Path::new(path))?)
                .map_err(|e| e.to_string()),
            ["diff", current, candidate] => proposal_diff(current, candidate),
            ["validate", path] => {
                read_file(Path::new(path)).map_err(|e| format!("{path}: {e}"))?;
                Ok("Valid harness proposal.".into())
            }
            ["save", path, workspace @ ..] if workspace.len() <= 1 => {
                let proposal = read_file(Path::new(path)).map_err(|e| format!("{path}: {e}"))?;
                let root = workspace_root(workspace.first().copied()).map_err(|e| e.to_string())?;
                // This CLI process performs one save. Pin its directory before publishing
                // the fixed leaf so a rename of the workspace cannot redirect the save.
                std::env::set_current_dir(&root).map_err(|e| e.to_string())?;
                let created = save(Path::new("."), &proposal).map_err(|e| e.to_string())?;
                Ok(if created {
                    format!("Saved {}.", root.join(FILE_NAME).display())
                } else {
                    format!(
                        "{} already contains this proposal.",
                        root.join(FILE_NAME).display()
                    )
                })
            }
            ["preview", flags @ ..] => {
                let mut objective = None;
                let mut lead = None;
                let mut registry = None;
                let mut provider = None;
                let mut model = None;
                let mut effort = None;
                let mut catalog = None;
                let mut modules = Vec::new();
                let mut criteria = Vec::new();
                for pair in flags.chunks(2) {
                    match pair {
                        ["--objective", value] if objective.is_none() => objective = Some(*value),
                        ["--lead", value] if lead.is_none() => lead = Some(*value),
                        ["--registry", path] if registry.is_none() => registry = Some(*path),
                        ["--provider", id] if provider.is_none() => provider = Some(*id),
                        ["--model", id] if model.is_none() => model = Some(*id),
                        ["--effort", id] if effort.is_none() => effort = Some(*id),
                        ["--catalog", path] if catalog.is_none() => catalog = Some(*path),
                        ["--module", id] => modules.push(*id),
                        ["--criterion", value] => criteria.push(*value),
                        _ => return Err(HARNESS_HELP.into()),
                    }
                }
                let extensions = catalog
                    .map(|path| cellix::harness::catalog::read(Path::new(path)))
                    .transpose()?
                    .unwrap_or_default();
                let mut proposal = cellix::harness::preview_with_modules(
                    objective.ok_or("preview needs --objective TEXT")?,
                    &modules,
                    &criteria,
                    lead,
                    &extensions,
                )?;
                match (registry, provider, model, effort) {
                    (None, None, None, None) => (),
                    (Some(path), Some(provider), Some(model), effort) => {
                        Registry::read(Path::new(path))?.recommend(
                            &mut proposal,
                            provider,
                            model,
                            effort,
                        )?;
                    }
                    _ => {
                        return Err(
                            "model selection needs --registry FILE --provider ID --model ID".into(),
                        );
                    }
                }
                let json = serde_json::to_string_pretty(&proposal).map_err(|e| e.to_string())?;
                if json.len() + 1 > MAX_BYTES {
                    return Err("proposal exceeds 64 KiB".into());
                }
                Ok(json)
            }
            _ => Err(HARNESS_HELP.into()),
        }
    }
    match output(args) {
        Ok(value) => {
            if !value.is_empty() {
                println!("{value}");
            }
            if args.first() == Some(&"preflight") {
                return ExitCode::FAILURE;
            }
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("cellix harness: {error}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(unix)]
fn revision_command(args: &[&str]) -> Result<String, String> {
    use cellix::harness_revisions::{self as revisions, History};
    use std::io::{BufRead, IsTerminal, Write};
    let root = workspace_root(None).map_err(|e| e.to_string())?;
    let result = match args {
        ["approve"] => {
            if !std::io::stdin().is_terminal() || !std::io::stderr().is_terminal() {
                return Err("review and confirm the proposal in an interactive terminal".into());
            }
            let history = History::read(&root).map_err(|e| e.to_string())?;
            let proposal = cellix::harness::read_file(&root.join(cellix::harness::FILE_NAME))
                .map_err(|e| e.to_string())?;
            let words = serde_json::to_string_pretty(&proposal).map_err(|e| e.to_string())?;
            let previous = history.head().unwrap_or("none");
            let mut err = std::io::stderr().lock();
            writeln!(
                err,
                "Workspace {}\nCurrent approved revision {previous}\n{words}",
                root.display()
            )
            .map_err(|e| e.to_string())?;
            if let Some(last) = history.revisions.last()
                && last.proposal != proposal
            {
                let diff = diff_values(&last.proposal, &proposal)?;
                writeln!(err, "Changes since the previous approval\n{diff}")
                    .map_err(|e| e.to_string())?;
            }
            writeln!(err, "Type approve to record this contract and strategy. Worker execution requires separate authorization.").and_then(|()| err.flush()).map_err(|e| e.to_string())?;
            let mut answer = String::new();
            std::io::stdin()
                .lock()
                .take(32)
                .read_line(&mut answer)
                .map_err(|e| e.to_string())?;
            if answer.trim_end_matches(['\r', '\n']) != "approve" {
                return Err("approval cancelled".into());
            }
            let id = revisions::approve(&root, &history, proposal).map_err(|e| e.to_string())?;
            serde_json::json!({"workspace":root,"revision":id})
        }
        ["revisions"] => {
            let history = History::read(&root).map_err(|e| e.to_string())?;
            let revisions: Vec<_> = history
                .revisions
                .iter()
                .map(|r| serde_json::json!({"id":r.id,"objective":r.proposal.contract.objective}))
                .collect();
            let pins: std::collections::BTreeMap<_, _> = history
                .pins
                .iter()
                .map(|(id, pin)| (id, &pin.revision))
                .collect();
            serde_json::json!({"workspace":root,"head":history.head(),"revisions":revisions,"pins":pins})
        }
        ["revision", id] => {
            let history = History::read(&root).map_err(|e| e.to_string())?;
            serde_json::json!(history.revision(id).map_err(|e| e.to_string())?)
        }
        ["pin", key, revision] => {
            let id = revisions::pin(&root, key, revision).map_err(|e| e.to_string())?;
            serde_json::json!({"workspace":root,"todo_id":id,"revision":revision})
        }
        ["review", "assign", key, task, reviewer, path, extra @ ..] => {
            let mut options = revisions::reviews::AssignmentOptions::default();
            let mut arguments = extra.iter().copied();
            while let Some(flag) = arguments.next() {
                match flag {
                    "--share-artifact" if !options.share_artifact => options.share_artifact = true,
                    "--gate" => {
                        let gate = arguments.next().ok_or("missing review criterion")?;
                        if !options.gates.insert(gate.to_string()) {
                            return Err("duplicate review criterion".into());
                        }
                    }
                    "--resolves" if options.resolves.is_none() => {
                        options.resolves =
                            Some(arguments.next().ok_or("missing prior review")?.into());
                    }
                    _ => return Err(format!("invalid review assignment option {flag}")),
                }
            }
            revisions::reviews::assign(&root, key, task, reviewer, path, options)
                .map_err(|e| e.to_string())?;
            serde_json::json!({"review":key,"task":task,"reviewer":reviewer})
        }
        ["acceptance", "checklist", task] => {
            let history = History::read(&root).map_err(|e| e.to_string())?;
            serde_json::json!(
                revisions::outcomes::checklist(&history, task).map_err(|e| e.to_string())?
            )
        }
        ["acceptance", "show", task] => {
            revisions::outcomes::status(&root, task).map_err(|e| e.to_string())?
        }
        ["accept", task, "--evidence", path] => {
            if !std::io::stdin().is_terminal() || !std::io::stderr().is_terminal() {
                return Err("review the outcome evidence in an interactive terminal".into());
            }
            let shown = revisions::outcomes::prepare(&root, task, std::path::Path::new(path))
                .map_err(|e| e.to_string())?;
            let proof = serde_json::to_string_pretty(&shown).map_err(|e| e.to_string())?;
            let mut err = std::io::stderr().lock();
            writeln!(
                err,
                "{proof}\nType accept to record your decision on this pinned outcome."
            )
            .and_then(|()| err.flush())
            .map_err(|e| e.to_string())?;
            let mut answer = String::new();
            std::io::stdin()
                .lock()
                .take(32)
                .read_line(&mut answer)
                .map_err(|e| e.to_string())?;
            if answer.trim_end_matches(['\r', '\n']) != "accept" {
                return Err("acceptance cancelled".into());
            }
            revisions::outcomes::accept(&root, shown).map_err(|e| e.to_string())?;
            revisions::outcomes::status(&root, task).map_err(|e| e.to_string())?
        }
        ["review", "cancel", key] => {
            revisions::reviews::cancel(&root, key).map_err(|e| e.to_string())?;
            serde_json::json!({"review":key,"cancelled":true})
        }
        ["review", "show", key] => {
            let history = History::read(&root).map_err(|e| e.to_string())?;
            serde_json::to_value(history.reviews.get(*key).ok_or("unknown review")?)
                .map_err(|e| e.to_string())?
        }
        ["preflight", id] => {
            revisions::check_task_id(id).map_err(|e| e.to_string())?;
            // Ask the broker for this exact workspace, with no parent-directory fallback.
            let reply = cellix_agent::request(&root, &format!("harness-preflight {id}"))
                .map_err(|e| format!("workspace broker unavailable: {e}"))?;
            let result: serde_json::Value = serde_json::from_str(&reply)
                .map_err(|_| "broker does not support harness preflight")?;
            if result["dispatch_allowed"] != false {
                return Err("unsupported harness preflight response".into());
            }
            result
        }
        _ => return Err(HARNESS_HELP.into()),
    };
    serde_json::to_string_pretty(&result).map_err(|e| e.to_string())
}

#[cfg(unix)]
fn control_command(args: &[&str]) -> Result<String, String> {
    use cellix::harness_revisions::run_control;
    use std::io::IsTerminal;
    let root = workspace_root(None).map_err(|e| e.to_string())?;
    match args {
        ["control"] => {}
        ["pause", id, reason] => {
            run_control::record(&root, id, reason, None).map_err(|e| e.to_string())?
        }
        ["resume", pause, id, reason] => {
            if !std::io::stdin().is_terminal() || !std::io::stderr().is_terminal() {
                return Err("resume the identified pause from the local operator terminal".into());
            }
            run_control::record(&root, id, reason, Some(pause)).map_err(|e| e.to_string())?;
        }
        _ => return Err(HARNESS_HELP.into()),
    }
    serde_json::to_string_pretty(&run_control::inspect(&root).map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())
}

#[cfg(unix)]
fn coordination_command(args: &[&str]) -> Result<String, String> {
    use cellix::harness_revisions::leadership::{self, Action, Availability, Request};
    use std::io::{BufRead, IsTerminal, Write};
    let root = workspace_root(None).map_err(|e| e.to_string())?;
    match args {
        ["leadership", "--broker"] => {
            let response = cellix_agent::request(&root, "harness-leadership read")
                .map_err(|e| format!("workspace broker unavailable: {e}"))?;
            let report: serde_json::Value = serde_json::from_str(&response)
                .map_err(|_| "broker does not support leadership inspection")?;
            if !report["coordination"]["sequence"].is_u64()
                || report["workspace"] != serde_json::json!(root)
            {
                return Err("unavailable leadership report for this workspace".into());
            }
            return serde_json::to_string_pretty(&report).map_err(|e| e.to_string());
        }
        ["leadership", tail @ ..] if tail.len() <= 1 => {
            let report =
                leadership::inspect(&root, tail.first().copied()).map_err(|e| e.to_string())?;
            return serde_json::to_string_pretty(&report).map_err(|e| e.to_string());
        }
        _ => {}
    }
    let [
        operation,
        sequence,
        revision,
        request_id,
        provider,
        params @ ..,
    ] = args
    else {
        return Err(HARNESS_HELP.into());
    };
    let (reason, action) = match (*operation, params) {
        ("transfer", [reason]) => (
            *reason,
            Action::Transfer {
                provider: (*provider).into(),
            },
        ),
        ("availability", [status, reason]) => {
            let status = match *status {
                "available" => Availability::Available,
                "unavailable" => Availability::Unavailable,
                "unknown" => Availability::Unknown,
                _ => return Err("availability must be available, unavailable, or unknown".into()),
            };
            (
                *reason,
                Action::Availability {
                    provider: (*provider).into(),
                    status,
                },
            )
        }
        _ => return Err(HARNESS_HELP.into()),
    };
    let request = Request {
        expected_sequence: sequence
            .parse()
            .map_err(|_| "give the observed coordination sequence")?,
        approved_revision: (*revision).to_owned(),
        request_id: (*request_id).to_owned(),
        action,
        reason: reason.to_owned(),
    };
    if !std::io::stdin().is_terminal() || !std::io::stderr().is_terminal() {
        return Err("confirm this manual coordination change in a terminal".into());
    }
    let current = leadership::summary(&root, provider).map_err(|e| e.to_string())?;
    let reviewed = serde_json::to_string_pretty(&request).map_err(|e| e.to_string())?;
    let mut err = std::io::stderr().lock();
    writeln!(err, "Workspace {}", root.display()).map_err(|e| e.to_string())?;
    writeln!(err, "Current coordination {current}\n{reviewed}").map_err(|e| e.to_string())?;
    writeln!(err, "Type confirm to record this operator report. Worker execution requires separate authorization.")
        .and_then(|_| err.flush()).map_err(|e| e.to_string())?;
    let mut answer = String::new();
    std::io::stdin()
        .lock()
        .take(32)
        .read_line(&mut answer)
        .map_err(|e| e.to_string())?;
    if answer.trim_end_matches(['\r', '\n']) != "confirm" {
        return Err("coordination change cancelled".into());
    }
    let receipt = leadership::record(&root, request)
        .map_err(|e| format!("could not record change for {provider:?}: {e}"))?;
    serde_json::to_string_pretty(&receipt).map_err(|e| e.to_string())
}

/// Compare the typed versions so formatting and omitted optional values have no
/// effect. Lists are presented whole, preserving their order and the author's words.
fn proposal_diff(current: &str, candidate: &str) -> Result<String, String> {
    let read = |file: &str| {
        cellix::harness::read_file(std::path::Path::new(file)).map_err(|e| format!("{file}: {e}"))
    };
    diff_values(&read(current)?, &read(candidate)?)
}

fn diff_values(
    current: &cellix::harness::Proposal,
    candidate: &cellix::harness::Proposal,
) -> Result<String, String> {
    use serde_json::{Value, json};
    use std::collections::BTreeSet;

    fn changes(path: &str, old: &Value, new: &Value, result: &mut Vec<Value>) {
        if old == new {
            return;
        }
        if let (Some(before), Some(after)) = (old.as_object(), new.as_object()) {
            let keys: BTreeSet<_> = before.keys().chain(after.keys()).collect();
            for key in keys {
                let name = if path.is_empty() {
                    key.clone()
                } else {
                    format!("{path}.{key}")
                };
                changes(&name, &old[key], &new[key], result);
            }
        } else {
            result.push(json!({"field":path,"old":old,"new":new}));
        }
    }

    let old = serde_json::to_value(current).map_err(|e| e.to_string())?;
    let new = serde_json::to_value(candidate).map_err(|e| e.to_string())?;
    let mut contract = Vec::new();
    let mut strategy = Vec::new();
    changes("", &old["contract"], &new["contract"], &mut contract);
    changes("", &old["strategy"], &new["strategy"], &mut strategy);
    serde_json::to_string_pretty(&json!({"contract":contract, "strategy":strategy}))
        .map_err(|e| e.to_string())
}

fn track_saved_harness(
    root: &std::path::Path,
    reviewed: Option<&cellix::harness::Proposal>,
) -> Result<(), String> {
    let proposal = cellix::harness::read_file(&root.join(cellix::harness::FILE_NAME))
        .map_err(|e| format!("could not read saved proposal: {e}"))?;
    if reviewed.is_some_and(|seen| seen != &proposal) {
        return Err("the saved proposal changed during setup; reopen it before tracking".into());
    }
    let scientific = proposal.contract.modules.iter().any(|m| m.id == "science");
    cellix::compass::track_harness(root, scientific).map_err(|e| e.to_string())
}

/// Saving and opting in to machine-local Compass tracking are separate decisions.
/// Print the save result or existing JSON before this optional prompt, including on a PTY.
fn offer_harness_tracking(
    proposal: &cellix::harness::Proposal,
    output: &str,
    input: &mut impl std::io::BufRead,
    err: &mut impl std::io::Write,
) -> Result<String, String> {
    use std::io::{BufRead, Write};
    let mut out = std::io::stdout().lock();
    writeln!(out, "{output}")
        .and_then(|()| out.flush())
        .map_err(|e| e.to_string())?;
    write!(
        err,
        "Track this workspace in Compass? Type yes to track. Press Enter to finish.\n> "
    )
    .and_then(|()| err.flush())
    .map_err(|e| e.to_string())?;
    let mut answer = String::new();
    let size = input
        .take(4099)
        .read_line(&mut answer)
        .map_err(|e| e.to_string())?;
    if size < 4099 && answer.trim().eq_ignore_ascii_case("yes") {
        let root = workspace_root(None).map_err(|e| e.to_string())?;
        track_saved_harness(&root, Some(proposal))?;
        writeln!(err, "Compass tracks {}.", root.display()).map_err(|e| e.to_string())?;
    }
    Ok(String::new())
}

/// Interactive discovery prints its questions on stderr so stdout can be saved as JSON.
fn harness_survey(setup: bool) -> Result<String, String> {
    use cellix::harness::{FILE_NAME, assessment, read_file, save};
    use std::io::{BufRead, Write};
    use std::path::Path;

    let mut input = std::io::stdin().lock();
    let mut err = std::io::stderr().lock();
    let mut default_work = Vec::new();
    let mut default_deliverable = "experiments";
    if setup {
        let report = assessment::assess(Path::new("."));
        match report.existing_proposal {
            "valid" => {
                let current = read_file(Path::new(FILE_NAME)).map_err(|e| e.to_string())?;
                writeln!(err, "Existing proposal in {FILE_NAME}").map_err(|e| e.to_string())?;
                let json = serde_json::to_string_pretty(&current).map_err(|e| e.to_string())?;
                return offer_harness_tracking(&current, &json, &mut input, &mut err);
            }
            "absent" => (),
            state => return Err(format!("existing {FILE_NAME} is {state}")),
        }
        if report.observed_paths.is_empty() {
            writeln!(err, "No project markers found at the surveyed paths.")
        } else {
            writeln!(
                err,
                "Project files found\n  {}",
                report.observed_paths.join("\n  ")
            )
        }
        .map_err(|e| e.to_string())?;
        if !report.unavailable_paths.is_empty() {
            writeln!(
                err,
                "Unavailable project markers: {}",
                report.unavailable_paths.join(", ")
            )
            .map_err(|e| e.to_string())?;
        }
        for suggestion in report.inferred_modules {
            writeln!(
                err,
                "Suggested module: {}\n{}",
                suggestion.module, suggestion.reason
            )
            .map_err(|e| e.to_string())?;
            if suggestion.module == "publication" {
                default_work.push("science");
                default_deliverable = "publication";
            } else {
                default_work.push(suggestion.module);
            }
        }
    }
    if default_work.is_empty() {
        default_work.push("engineering");
    }
    let mut ask = |question: &str| -> Result<String, String> {
        write!(err, "{question}\n> ")
            .and_then(|()| err.flush())
            .map_err(|e| e.to_string())?;
        let mut line = String::new();
        let size = (&mut input)
            .take(4099)
            .read_line(&mut line)
            .map_err(|e| e.to_string())?;
        if size == 0 || line.trim() == ":cancel" {
            return Err("survey cancelled".into());
        }
        if size == 4099 || line.trim_end_matches(['\r', '\n']).len() > 4096 {
            return Err("survey answer exceeds 4096 bytes".into());
        }
        Ok(line.trim().to_owned())
    };
    let objective = ask("Enter :cancel to stop.\nWhat outcome should this project deliver?")?;
    if objective.is_empty() {
        return Err("an outcome is needed to preview a harness".into());
    }
    let defaults = default_work.join(", ");
    let answer = ask(&format!(
        "Which kinds of work apply?\nChoose engineering, ui, science, or a combination.\nPress Enter for {defaults}."
    ))?;
    let kinds = if answer.is_empty() { defaults } else { answer };
    let mut modules = Vec::new();
    for kind in kinds
        .split(|ch: char| ch == ',' || ch.is_whitespace())
        .filter(|s| !s.is_empty())
    {
        match kind {
            "engineering" | "ui" | "science" => modules.push(kind),
            _ => return Err(format!("unknown kind of work {kind:?}")),
        }
    }
    if modules.contains(&"science") {
        let answer = ask(&format!(
            "Which scientific deliverable? Choose experiments, publication, production, or both. Press Enter for {default_deliverable}."
        ))?;
        let deliverable = if answer.is_empty() {
            default_deliverable
        } else {
            answer.as_str()
        };
        match deliverable {
            "experiments" => (),
            "publication" => modules.push("publication"),
            "production" => modules.push("production"),
            "both" => modules.extend(["publication", "production"]),
            _ => return Err(format!("unknown scientific deliverable {deliverable:?}")),
        }
    }
    let criterion =
        ask("What measurable result would satisfy you? Press Enter to refine this later.")?;
    let criteria = (!criterion.is_empty()).then_some(criterion.as_str());
    let proposal = cellix::harness::preview(&objective, &modules, criteria.as_slice(), None)?;
    let json = serde_json::to_string_pretty(&proposal).map_err(|e| e.to_string())?;
    if !setup {
        return Ok(json);
    }
    let confirm = ask(&format!(
        "{json}\nSave this proposal to {FILE_NAME}? Type yes to save. Press Enter to cancel."
    ))?;
    if !confirm.eq_ignore_ascii_case("yes") {
        return Ok("Setup cancelled.".into());
    }
    let saved = if save(Path::new("."), &proposal).map_err(|e| e.to_string())? {
        format!("Saved {FILE_NAME}.")
    } else {
        format!("{FILE_NAME} already contains this proposal.")
    };
    offer_harness_tracking(&proposal, &saved, &mut input, &mut err)
}
