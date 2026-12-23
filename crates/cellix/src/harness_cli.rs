//! Commands for reviewing and saving a portable project harness.
#[cfg(unix)]
mod external;
#[cfg(unix)]
mod native;
use super::workspace_root;
use cellix::harness_setup as review;
use std::io::Read;
use std::process::ExitCode;

const HARNESS_HELP: &str = "Usage: cellix harness setup [--choose-strategy]
       cellix harness setup --from PROPOSAL
       cellix harness offer PROPOSAL
       cellix harness survey [--choose-strategy]
       cellix harness manage
       cellix harness workflow show PARENT_TASK
       cellix harness workflow link PARENT_TASK STAGE TASK
       cellix harness strategies
       cellix harness architect context [WORKSPACE]
       cellix harness architect propose DRAFT [WORKSPACE]
       cellix harness modules [--catalog FILE]
       cellix harness guide MODULE [--from PROJECT_PROPOSAL]
       cellix harness assess [WORKSPACE]
       cellix harness brief TODO [WORKSPACE]
       cellix harness providers FILE
       cellix harness discover [codex|claude] [--limits]
       cellix harness preview --objective TEXT [--catalog FILE] [--module ID]… [--criterion TEXT]…
                              [--max-workers 1..8] [--strategy NAME] [--lead NAME | --registry FILE --provider ID --model ID [--effort ID]]
       cellix harness diff CURRENT CANDIDATE
       cellix harness validate FILE
       cellix harness save FILE [WORKSPACE]
       cellix harness track [WORKSPACE]

Unix approval records:
       cellix harness approve
       cellix harness set-aside
       cellix harness revisions
       cellix harness revision ID
       cellix harness rollback REVISION [--preview]
       cellix harness activate-strategy CANDIDATE [--base REVISION] [--preview]
       cellix harness request REVISION_ID RECOMMENDATION_ID…
       cellix harness schedule-brief REVISION_ID RECOMMENDATION_ID…
       cellix harness pin TODO REVISION_ID [--after TODO]...
       cellix harness preflight TODO_ID
       cellix harness native bind TODO_ID LEAD_SESSION WORKER_SESSION [--depends ID]... [--requires ID]... [--capable ID]...
       cellix harness done TODO --summary TEXT [--artifact PATH]... [--workspace DIR]
       cellix harness report TEXT [--task TODO] [--workspace DIR]
       cellix harness pace [thorough|fast] [--limit MINUTES|none]
       cellix harness native inbox [--workspace DIR]
       cellix harness native show TODO_ID
       cellix harness external authorize GRANT PARTICIPANT PROVIDER lead|worker|both [--capability ID]... [--worktree DIR]
       cellix harness external list
       cellix harness external revoke GRANT
       cellix harness assignment bind TODO_ID LEAD WORKER [OPTIONS]
       cellix harness native delegate|pull|ack|finish TODO_ID ATTEMPT [--workspace DIR]  (done does these)
       cellix harness native sync-todo TODO_ID ATTEMPT
       cellix harness native reconcile TODO_ID REASON
       cellix harness control
       cellix harness pause REQUEST_ID REASON
       cellix harness resume PAUSE_ID REQUEST_ID REASON
       cellix harness leadership [REQUEST_ID | --broker]
       cellix harness transfer SEQUENCE REVISION REQUEST_ID PROVIDER REASON
       cellix harness availability SEQUENCE REVISION REQUEST_ID PROVIDER available|unavailable|unknown REASON
       cellix harness review assign KEY TODO_ID REVIEWER ARTIFACT [--share-artifact] [--gate CRITERION]... [--resolves PRIOR_REVIEW]
       cellix harness incident SEQUENCE REVISION REQUEST PROVIDER FAILURE REASON
       cellix harness review show|cancel KEY
       cellix harness evaluate [REVISION]
       cellix harness acceptance checklist|show TODO_ID
       cellix harness accept TODO_ID --evidence FILE
       cellix harness lead-start-status

Preview prints a portable JSON proposal. Omit --module to use engineering.
Use both publication and production for a combined scientific project.";

pub(super) fn command(args: &[&str]) -> ExitCode {
    use cellix::harness::providers::Registry;
    use cellix::harness::{FILE_NAME, MAX_BYTES, modules, read_file, save};
    use std::path::Path;
    fn output(args: &[&str]) -> Result<String, String> {
        match args {
            [] | ["help" | "--help" | "-h"] => Ok(HARNESS_HELP.to_string()),
            [mode @ ("survey" | "setup"), options @ ..]
                if matches!(options, [] | ["--choose-strategy"]) =>
            {
                harness_survey(*mode == "setup", !options.is_empty())
            }
            ["setup", "--from", file] => harness_setup_from(file),
            ["offer", file] => {
                // Checked here, so an agent hears what's wrong with its proposal at once.
                read_file(Path::new(file))
                    .map_err(|e| format!("{file} isn't a proposal Cellix accepts: {e}"))?;
                let path = std::path::absolute(file).map_err(|e| e.to_string())?;
                let root = workspace_root(None).map_err(|e| e.to_string())?;
                let mut tried = cellix_agent::hook::sockets(&root);
                tried.dedup();
                let line = format!("harness-setup {}", path.display());
                let answer = tried
                    .iter()
                    .find_map(|root| cellix_agent::request(root, &line).ok())
                    .ok_or("no running Cellix for this workspace to show it in")?;
                match answer.strip_prefix("error: ") {
                    Some(why) => Err(why.to_string()),
                    None => Ok(answer),
                }
            }
            #[cfg(unix)]
            ["workflow", rest @ ..] => workflow_command(rest),
            ["strategies"] => {
                let mut options = vec![serde_json::json!({"id":"single-lead","workflow":null})];
                options.extend(
                    cellix::harness::workflow::templates()
                        .into_iter()
                        .map(|w| serde_json::json!({"id":w.id,"workflow":w})),
                );
                serde_json::to_string_pretty(&options).map_err(|e| e.to_string())
            }
            ["architect", "context", workspace @ ..] if workspace.len() <= 1 => {
                let root = workspace_root(workspace.first().copied()).map_err(|e| e.to_string())?;
                let draft = cellix::harness::workflow::context(&root)?;
                serde_json::to_string_pretty(&draft).map_err(|e| e.to_string())
            }
            ["architect", "propose", draft, workspace @ ..] if workspace.len() <= 1 => {
                let root = workspace_root(workspace.first().copied()).map_err(|e| e.to_string())?;
                let proposal = cellix::harness::workflow::propose(&root, Path::new(draft))?;
                serde_json::to_string_pretty(&proposal).map_err(|e| e.to_string())
            }
            ["guide", id, tail @ ..] => {
                let proposal = match tail {
                    [] => None,
                    ["--from", file] => {
                        Some(read_file(Path::new(file)).map_err(|e| e.to_string())?)
                    }
                    _ => return Err(HARNESS_HELP.into()),
                };
                let selected = cellix::harness::guide(id, proposal.as_ref().map(|p| &p.contract))?;
                serde_json::to_string_pretty(&selected).map_err(|e| e.to_string())
            }
            #[cfg(unix)]
            ["lead-start-status"] => {
                let root = workspace_root(None).map_err(|e| e.to_string())?;
                let status = cellix::harness_revisions::lead_start::inspect(&root)
                    .map_err(|e| e.to_string())?;
                serde_json::to_string_pretty(&status).map_err(|e| e.to_string())
            }
            ["modules"] => serde_json::to_string_pretty(&modules()).map_err(|e| e.to_string()),
            ["modules", "--catalog", path] => {
                let catalog = cellix::harness::catalog::list(Path::new(path))?;
                serde_json::to_string_pretty(&catalog).map_err(|e| e.to_string())
            }
            ["track", workspace @ ..] if workspace.len() <= 1 => {
                let root = workspace_root(workspace.first().copied()).map_err(|e| e.to_string())?;
                review::track_saved(&root, None)?;
                Ok(format!("Compass tracks {}.", root.display()))
            }
            #[cfg(unix)]
            ["control" | "pause" | "resume", ..] => control_command(args),
            #[cfg(unix)]
            ["manage"] => manage_project(),
            #[cfg(unix)]
            ["schedule-brief", revision, ids @ ..] => {
                let root = workspace_root(None).map_err(|e| e.to_string())?;
                native::schedule_brief(&root, revision, ids).map_err(|e| e.to_string())
            }
            #[cfg(unix)]
            ["request", revision, ids @ ..] => {
                let root = workspace_root(None).map_err(|e| e.to_string())?;
                let messages = cellix::compass::request_recommendations(&root, revision, ids)
                    .map_err(|e| e.to_string())?;
                serde_json::to_string_pretty(&messages).map_err(|e| e.to_string())
            }
            #[cfg(unix)]
            ["done", rest @ ..] => native::done(rest).map_err(|e| e.to_string()),
            #[cfg(unix)]
            ["report", rest @ ..] => native::report(rest).map_err(|e| e.to_string()),
            #[cfg(unix)]
            ["pace", rest @ ..] => native::pace(rest).map_err(|e| e.to_string()),
            #[cfg(unix)]
            ["native" | "assignment", rest @ ..] => {
                native::command(rest).map_err(|e| e.to_string())
            }
            #[cfg(unix)]
            ["external", rest @ ..] => external::command(rest).map_err(|e| e.to_string()),
            #[cfg(unix)]
            ["leadership" | "transfer" | "availability" | "incident", ..] => {
                coordination_command(args)
            }
            #[cfg(unix)]
            [
                "evaluate" | "activate-strategy" | "rollback" | "acceptance" | "accept" | "approve"
                | "set-aside" | "revisions" | "revision" | "pin" | "preflight" | "review",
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
                brief["proposal"] = serde_json::json!(
                    read_file(&cellix::harness::path(&root)).map_err(|e| e.to_string())?
                );
                serde_json::to_string_pretty(&brief).map_err(|e| e.to_string())
            }
            ["assess", workspace @ ..] if workspace.len() <= 1 => {
                let root = workspace_root(workspace.first().copied()).map_err(|e| e.to_string())?;
                std::env::set_current_dir(root).map_err(|e| e.to_string())?;
                let report = cellix::harness::assessment::assess(Path::new("."));
                serde_json::to_string_pretty(&report).map_err(|e| e.to_string())
            }
            ["discover", options @ ..] => {
                use cellix::ask::Cli;
                let (selection, limits) = options
                    .strip_suffix(&["--limits"])
                    .map_or((options, false), |rest| (rest, true));
                let providers: &[Cli] = match selection {
                    [] => &[Cli::Codex, Cli::Claude],
                    ["codex"] => &[Cli::Codex],
                    ["claude"] => &[Cli::Claude],
                    _ => return Err(HARNESS_HELP.into()),
                };
                let report = cellix::harness_discovery::discover(providers, limits)
                    .map_err(|e| e.to_string())?;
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
                let mut strategy = None;
                let mut worker_limit = None;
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
                        ["--strategy", id] if strategy.is_none() => strategy = Some(*id),
                        ["--max-workers", n] if worker_limit.is_none() => {
                            worker_limit =
                                Some(n.parse().map_err(|_| "choose a worker limit from 1 to 8")?);
                        }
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
                if let Some(limit) = worker_limit {
                    proposal.contract.set_worker_limit(limit)?;
                }
                if let Some(id) = strategy {
                    cellix::harness::workflow::select(&mut proposal, id)?;
                }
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
fn workflow_command(args: &[&str]) -> Result<String, String> {
    use cellix::harness_revisions::{History, stages};
    use std::io::{BufRead, IsTerminal, Write};
    let root = workspace_root(None).map_err(|e| e.to_string())?;
    let parent = match args {
        ["show", parent] => *parent,
        ["link", parent, stage, task] => {
            if !std::io::stdin().is_terminal() || !std::io::stderr().is_terminal() {
                return Err("link project work to a stage from the local operator terminal".into());
            }
            let history = History::read(&root).map_err(|e| e.to_string())?;
            let plan = stages::plan(&root, &history, parent).map_err(|e| e.to_string())?;
            let step = plan
                .iter()
                .find(|s| s.stage == *stage)
                .ok_or("unknown stage for this work package")?;
            let pin = history
                .pins
                .get(*task)
                .ok_or("pin the stage work item first")?;
            let mut err = std::io::stderr().lock();
            writeln!(err,"{}",serde_json::json!({"workspace":root,"parent":parent,"stage":step,"task":task,"pinned_work":pin})).map_err(|e|e.to_string())?;
            writeln!(err, "Type link to bind this To-do to the displayed stage.")
                .and_then(|_| err.flush())
                .map_err(|e| e.to_string())?;
            let mut answer = String::new();
            std::io::stdin()
                .lock()
                .take(32)
                .read_line(&mut answer)
                .map_err(|e| e.to_string())?;
            if answer.trim_end_matches(['\r', '\n']) != "link" {
                return Err("workflow stage assignment cancelled".into());
            }
            stages::link(&root, parent, stage, task).map_err(|e| e.to_string())?;
            *parent
        }
        _ => return Err(HARNESS_HELP.into()),
    };
    let history = History::read(&root).map_err(|e| e.to_string())?;
    let plan = stages::plan(&root, &history, parent).map_err(|e| e.to_string())?;
    serde_json::to_string_pretty(&serde_json::json!({"parent":parent,"revision":history.pins[parent].revision,"stages":plan})).map_err(|e|e.to_string())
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
            let proposal = cellix::harness::read_file(&cellix::harness::path(&root))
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
            let id = approve_and_track(&root, &history, proposal)?;
            serde_json::json!({"workspace":root,"revision":id})
        }
        ["set-aside"] => {
            // Checked before asking, so the question names what's wrong; set_aside checks again.
            let why = revisions::unmatched(&root)
                .map_err(|e| e.to_string())?
                .ok_or("the approval record matches this folder: nothing needs setting aside")?;
            // The person's own word, by the rule approve has.
            if !std::io::stdin().is_terminal() || !std::io::stderr().is_terminal() {
                return Err("confirm setting the record aside in an interactive terminal".into());
            }
            let mut err = std::io::stderr().lock();
            writeln!(
                err,
                "Workspace {}\n{why}.\nSetting it aside keeps it in removed/ and trusts nothing in it; the harness is then approved again, as a new one.\nType set aside to go on.",
                root.display()
            )
            .and_then(|()| err.flush())
            .map_err(|e| e.to_string())?;
            let mut answer = String::new();
            std::io::stdin()
                .lock()
                .take(32)
                .read_line(&mut answer)
                .map_err(|e| e.to_string())?;
            if answer.trim_end_matches(['\r', '\n']) != "set aside" {
                return Err("cancelled: the record stays".into());
            }
            let kept = revisions::set_aside(&root).map_err(|e| e.to_string())?;
            serde_json::json!({"workspace":root,"kept":kept,"next":"cellix harness approve"})
        }
        [verb @ ("rollback" | "activate-strategy"), target, opts @ ..] => {
            use revisions::StrategySource;
            let (base, flags) = match opts {
                ["--base", base, rest @ ..] if *verb == "activate-strategy" => (Some(*base), rest),
                _ => (None, opts),
            };
            if !matches!(flags, [] | ["--preview"]) {
                return Err(HARNESS_HELP.into());
            }
            let history = History::read(&root).map_err(|e| e.to_string())?;
            let active = history
                .revisions
                .last()
                .ok_or("no active project contract")?;
            if base.is_some_and(|id| id != active.id) {
                return Err("the candidate's base is no longer active".into());
            }
            let (source, confirm) = if *verb == "rollback" {
                (StrategySource::Revision(target), "restore")
            } else {
                (
                    StrategySource::Candidate(std::path::Path::new(target)),
                    "activate",
                )
            };
            let proposed = source.preview(&history).map_err(|e| e.to_string())?;
            let diff: serde_json::Value =
                serde_json::from_str(&diff_values(&active.proposal, &proposed)?)
                    .map_err(|e| e.to_string())?;
            let preview = serde_json::json!({"workspace":root,"head":active.id,"strategy_from":target,"changes":diff,"proposal":proposed});
            if !flags.is_empty() {
                preview
            } else {
                if !std::io::stdin().is_terminal() || !std::io::stderr().is_terminal() {
                    return Err("review and confirm the strategy in an interactive terminal".into());
                }
                let mut err = std::io::stderr().lock();
                writeln!(
                    err,
                    "{}\nType {confirm} to use this strategy for newly pinned work.",
                    serde_json::to_string_pretty(&preview).map_err(|e| e.to_string())?
                )
                .and_then(|()| err.flush())
                .map_err(|e| e.to_string())?;
                let mut answer = String::new();
                std::io::stdin()
                    .lock()
                    .take(32)
                    .read_line(&mut answer)
                    .map_err(|e| e.to_string())?;
                if answer.trim_end_matches(['\r', '\n']) != confirm {
                    return Err("strategy selection cancelled".into());
                }
                let id = revisions::select_strategy(&root, &history, source, proposed)
                    .map_err(|e| e.to_string())?;
                write_harness_roles(&root, &id);
                serde_json::json!({"head":id,"strategy_from":target})
            }
        }
        ["revisions"] => {
            let history = History::read(&root).map_err(|e| e.to_string())?;
            let revisions: Vec<_> = history
                .revisions
                .iter()
                .map(|r| serde_json::json!({"id":r.id,"objective":r.proposal.contract.objective,"strategy_from":r.strategy_from}))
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
        ["pin", key, revision, rest @ ..] => {
            // `--after N` for each to-do it waits on.
            let mut after = Vec::new();
            for pair in rest.chunks(2) {
                let ["--after", key] = pair else {
                    return Err(HARNESS_HELP.into());
                };
                after.push(*key);
            }
            let id =
                revisions::pin_after(&root, key, revision, &after).map_err(|e| e.to_string())?;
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
        ["evaluate", args @ ..] if args.len() <= 1 => {
            let history = History::read(&root).map_err(|e| e.to_string())?;
            let id = args
                .first()
                .copied()
                .or_else(|| history.head())
                .ok_or("no approved project revision")?;
            serde_json::to_value(
                revisions::evaluation::evaluate(&history, id).map_err(|e| e.to_string())?,
            )
            .map_err(|e| e.to_string())?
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
fn manage_project() -> Result<String, String> {
    use cellix::harness_revisions::{History, leadership};
    use std::io::{BufRead, IsTerminal, Read, Write};
    if !std::io::stdin().is_terminal() || !std::io::stderr().is_terminal() {
        return Err("Open project management in a local terminal.".into());
    }
    let root = workspace_root(None).map_err(|e| e.to_string())?;
    let history = History::read(&root).map_err(|e| e.to_string())?;
    let revision = history
        .head()
        .and_then(|id| history.revision(id).ok())
        .ok_or("This workspace needs an approved harness. Open Harness: Set up project.")?;
    let status = leadership::inspect(&root, None).map_err(|e| e.to_string())?;
    let sequence = status["coordination"]["sequence"]
        .as_u64()
        .ok_or("Coordination history unavailable.")?
        .to_string();
    let lead = status["coordination"]["lead"]
        .as_str()
        .unwrap_or("Unassigned");
    // Short lines in the words people use: the workspace by name and the revision as
    // git shortens a commit, so nothing breaks mid-word in a narrow side pane.
    let name = root.file_name().map_or_else(
        || root.display().to_string(),
        |n| n.to_string_lossy().into_owned(),
    );
    eprintln!(
        "{name}\n{}\nLead · {lead}\nWork · {}\nApproved revision · {}",
        revision.proposal.contract.objective,
        history.pause_record().map_or("Running", |_| "Paused"),
        revision.id.get(..12).unwrap_or(&revision.id)
    );
    if let Some(record) = history.pause_record() {
        eprintln!("Paused · {}", record.reason);
    }
    if let Some(providers) = status["coordination"]["availability"].as_object() {
        for (provider, state) in providers {
            eprintln!("{provider} · {}", state.as_str().unwrap_or("unknown"));
        }
    }
    let ask = |label: &str| -> Result<String, String> {
        let mut err = std::io::stderr().lock();
        write!(err, "{label}\n> ")
            .and_then(|_| err.flush())
            .map_err(|e| e.to_string())?;
        let mut line = String::new();
        let count = std::io::stdin()
            .lock()
            .take(1026)
            .read_line(&mut line)
            .map_err(|e| e.to_string())?;
        if count == 0 || count == 1026 {
            return Err("Input cancelled or too long.".into());
        }
        Ok(line.trim().to_owned())
    };
    let choice = ask(
        "\nType an action and press Enter:\n  pause  resume  transfer\n  available  unavailable\n  evaluation\nPress Enter alone to close.",
    )?;
    if choice.is_empty() {
        return Ok("Closed project management.".into());
    }
    if choice == "evaluation" {
        return revision_command(&["evaluate", &revision.id]);
    }
    let id = format!(
        "manage-{}-{}",
        std::process::id(),
        cellix_review::todos::now()
    );
    match choice.as_str() {
        "pause" if history.pause_record().is_none() => {
            control_command(&["pause", &id, &ask("Reason for pausing")?])
        }
        "resume" => {
            let pause = history.pause_record().ok_or("This project is running.")?;
            control_command(&["resume", &pause.id, &id, &ask("Reason for resuming")?])
        }
        "transfer" | "available" | "unavailable" => {
            let provider = ask("Provider ID")?;
            let reason = ask("Reason for this change")?;
            if choice == "transfer" {
                coordination_command(&[
                    "transfer",
                    &sequence,
                    &revision.id,
                    &id,
                    &provider,
                    &reason,
                ])
            } else {
                coordination_command(&[
                    "availability",
                    &sequence,
                    &revision.id,
                    &id,
                    &provider,
                    &choice,
                    &reason,
                ])
            }
        }
        "pause" => Err("This project is already paused.".into()),
        _ => Err("Unknown management action.".into()),
    }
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
        ("incident", [kind, reason]) => {
            let failure = serde_json::from_value(serde_json::Value::String((*kind).to_owned()))
                .map_err(|e| format!("invalid provider incident: {e}"))?;
            (
                *reason,
                Action::Incident {
                    provider: (*provider).into(),
                    failure,
                },
            )
        }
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

/// Saving and opting in to machine-local Compass tracking are separate decisions.
/// Print the save result or existing JSON before this optional prompt, including on a PTY.
/// Approving is the Project setup page's own approval (`harness_setup::activate`).
#[cfg(unix)]
fn approve_and_track(
    root: &std::path::Path,
    history: &cellix::harness_revisions::History,
    proposal: cellix::harness::Proposal,
) -> Result<String, String> {
    let id = review::activate(root, history, proposal)?;
    write_harness_roles(root, &id);
    Ok(id)
}

/// Writes the approved strategy's roles that `.cellix/roles` has no file for, and says which.
/// The approval stands whatever happens here: a role that can't be written is said, not an
/// error.
#[cfg(unix)]
fn write_harness_roles(root: &std::path::Path, revision: &str) {
    match cellix::harness_revisions::roles::write(root, revision) {
        Ok(written) if written.is_empty() => {}
        Ok(written) => {
            let names: Vec<String> = written
                .iter()
                .filter_map(|path| path.file_name())
                .map(|name| name.to_string_lossy().into_owned())
                .collect();
            eprintln!(
                "Roles for this harness, in .cellix/roles: {}",
                names.join(", ")
            );
        }
        Err(e) => eprintln!("The harness is approved, but its roles weren't written: {e}"),
    }
}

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
    #[cfg(unix)]
    let activation = {
        use std::io::IsTerminal;
        if std::io::stdin().is_terminal() && std::io::stderr().is_terminal() {
            let root = workspace_root(None).map_err(|e| e.to_string())?;
            let history =
                cellix::harness_revisions::History::read(&root).map_err(|e| e.to_string())?;
            if let Some(previous) = history.revisions.last() {
                writeln!(err, "Current approved revision {}", previous.id)
                    .map_err(|e| e.to_string())?;
                if previous.proposal != *proposal {
                    writeln!(
                        err,
                        "Changes since approval\n{}",
                        diff_values(&previous.proposal, proposal)?
                    )
                    .map_err(|e| e.to_string())?;
                }
            }
            writeln!(err, "Type activate to approve this harness and enable its Compass Brief.\nTo also open one idle native lead, type start claude or start codex.\nCellix checks the subscription login. You choose the first task.").map_err(|e|e.to_string())?;
            if history.has_lead_start() {
                writeln!(err, "To recover an ended lead, type restart claude or restart codex. Cellix checks the previous launch first.").map_err(|e| e.to_string())?;
            }
            Some((root, history))
        } else {
            None
        }
    };
    write!(
        err,
        "Track this workspace without activation (type yes).\nPress Enter to finish.\n> "
    )
    .and_then(|()| err.flush())
    .map_err(|e| e.to_string())?;
    let mut answer = String::new();
    if input
        .take(4099)
        .read_line(&mut answer)
        .map_err(|e| e.to_string())?
        >= 4099
    {
        return Err("setup answer exceeds 4096 bytes".into());
    }
    let choice = answer.trim().to_ascii_lowercase();
    let lead = match choice.as_str() {
        "start claude" | "restart claude" => Some(cellix::ask::Cli::Claude),
        "start codex" | "restart codex" => Some(cellix::ask::Cli::Codex),
        _ => None,
    };
    if choice == "activate" || lead.is_some() {
        #[cfg(unix)]
        if let Some((root, history)) = activation {
            let current = cellix::harness::read_file(&cellix::harness::path(&root))
                .map_err(|e| e.to_string())?;
            if &current != proposal {
                return Err(
                    "the displayed proposal changed; reopen setup to review the current version"
                        .into(),
                );
            }
            let revision = approve_and_track(&root, &history, current)?;
            writeln!(
                err,
                "Harness active at revision {revision}. Compass tracks {}.",
                root.display()
            )
            .map_err(|e| e.to_string())?;
            if let Some(cli) = lead {
                match cellix::harness_revisions::lead_start::request(
                    &root,
                    &revision,
                    cli,
                    choice.starts_with("restart "),
                ) {
                    Ok(result) => writeln!(err, "{result}"),
                    Err(e) => return Err(format!("Lead start: {e}")),
                }
                .map_err(|e| e.to_string())?;
            }
            return Ok(String::new());
        }
        return Err("approve the harness in an interactive local terminal".into());
    }
    if answer.trim().eq_ignore_ascii_case("yes") {
        let root = workspace_root(None).map_err(|e| e.to_string())?;
        review::track_saved(&root, Some(proposal))?;
        writeln!(err, "Compass tracks {}.", root.display()).map_err(|e| e.to_string())?;
    }
    Ok(String::new())
}

/// Interactive discovery prints its questions on stderr so stdout can be saved as JSON.
fn harness_survey(setup: bool, choose_strategy: bool) -> Result<String, String> {
    use cellix::harness::{FILE_NAME, assessment, read_file, save};
    use std::io::{BufRead, Write};
    use std::path::Path;

    let mut input = std::io::stdin().lock();
    let mut err = std::io::stderr().lock();
    let mut default_work = Vec::new();
    let mut default_deliverable = "experiments";
    if setup {
        let root = workspace_root(None).map_err(|e| e.to_string())?;
        writeln!(err, "Workspace folder: {root:?}").map_err(|e| e.to_string())?;
        let report = assessment::assess(Path::new("."));
        match report.existing_proposal {
            "valid" => {
                let current =
                    read_file(&cellix::harness::path(Path::new("."))).map_err(|e| e.to_string())?;
                return existing_draft(&root, current, &mut input, &mut err);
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
    let mut proposal = cellix::harness::preview(&objective, &modules, criteria.as_slice(), None)?;
    let recommended = cellix::harness::workflow::recommended(&proposal);
    let mut strategy = recommended.to_owned();
    if choose_strategy {
        let names = cellix::harness::workflow::templates()
            .into_iter()
            .map(|w| w.id)
            .collect::<Vec<_>>();
        let answer = ask(&format!(
            "Choose a strategy: single-lead, {}. Press Enter for {recommended}.",
            names.join(", ")
        ))?;
        if !answer.is_empty() {
            strategy = answer;
        }
    }
    cellix::harness::workflow::select(&mut proposal, &strategy)?;
    let json = serde_json::to_string_pretty(&proposal).map_err(|e| e.to_string())?;
    if !setup {
        return Ok(json);
    }
    let _ = json;
    let root = workspace_root(None).map_err(|e| e.to_string())?;
    if !review_proposal(
        &folder_name(&root),
        &mut proposal,
        "Draft, not saved yet",
        None,
        &mut ask,
    )? {
        return Ok("Setup cancelled.".into());
    }
    let saved = if save(Path::new("."), &proposal).map_err(|e| e.to_string())? {
        format!("Saved {FILE_NAME}.")
    } else {
        format!("{FILE_NAME} already contains this proposal.")
    };
    offer_harness_tracking(&proposal, &saved, &mut input, &mut err)
}

/// A workspace folder's name, as setup calls the project.
fn folder_name(root: &std::path::Path) -> String {
    root.file_name().map_or_else(
        || root.display().to_string(),
        |n| n.to_string_lossy().into_owned(),
    )
}

/// One answer read from the person, after `question` on the diagnostic stream.
fn ask_line(
    input: &mut impl std::io::BufRead,
    err: &mut impl std::io::Write,
    question: &str,
) -> Result<String, String> {
    use std::io::{BufRead, Read};
    write!(err, "{question}\n> ")
        .and_then(|()| err.flush())
        .map_err(|e| e.to_string())?;
    let mut line = String::new();
    let size = input
        .by_ref()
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
}

/// Setup's review: the proposal in plain words and numbered changes, until the person types
/// yes, which saves, or cancels. A change's result is said over the next summary.
fn review_proposal(
    name: &str,
    proposal: &mut cellix::harness::Proposal,
    state: &str,
    reasons: Option<&serde_json::Value>,
    ask: &mut dyn FnMut(&str) -> Result<String, String>,
) -> Result<bool, String> {
    use cellix::harness::FILE_NAME;
    let mut note = String::new();
    loop {
        // What the last change did stands just over the question, where it's still in view.
        let answer = ask(&format!(
            "{}\n\n{}\n{note}Save this proposal to {FILE_NAME}?\nType yes to save, a number to change something, or press Enter to cancel.",
            review::summary(name, proposal, state, reasons),
            review::CHANGES,
        ))?;
        match answer.as_str() {
            yes if yes.eq_ignore_ascii_case("yes") => return Ok(true),
            "" | "no" | "cancel" => return Ok(false),
            choice => note = format!("{}\n", review::change(proposal, choice, ask)?),
        }
    }
}

/// The revision a workspace approved, when the saved proposal is exactly it.
#[cfg(unix)]
fn approved_as_saved(root: &std::path::Path, current: &cellix::harness::Proposal) -> bool {
    review::approved_as_saved(root, current).is_some()
}

/// Setup on a workspace that already has a proposal. One approved as it is goes to the last
/// step, where its lead starts; a draft opens for review where it was left, and its changes are
/// saved over it. Without a terminal it's said as before, for
/// scripts.
fn existing_draft(
    root: &std::path::Path,
    current: cellix::harness::Proposal,
    input: &mut impl std::io::BufRead,
    err: &mut impl std::io::Write,
) -> Result<String, String> {
    use cellix::harness::FILE_NAME;
    use std::io::IsTerminal;
    if !std::io::stdin().is_terminal() || !std::io::stderr().is_terminal() {
        writeln!(err, "Existing proposal in {FILE_NAME}").map_err(|e| e.to_string())?;
        let json = serde_json::to_string_pretty(&current).map_err(|e| e.to_string())?;
        return offer_harness_tracking(&current, &json, input, err);
    }
    // An approved harness, as it was approved, goes straight to its last step, where its
    // lead is started or restarted; there's nothing to review, and Manage harness is in the
    // Agents tab.
    #[cfg(unix)]
    if approved_as_saved(root, &current) {
        return offer_harness_tracking(&current, &format!("Kept {FILE_NAME}."), input, err);
    }
    let bytes = serde_json::to_vec(&current).map_err(|e| e.to_string())?;
    let mut edited = cellix::harness::parse(&bytes)?;
    let keep = review_proposal(
        &folder_name(root),
        &mut edited,
        "Draft saved, not approved",
        None,
        &mut |q: &str| ask_line(input, err, q),
    )?;
    if !keep {
        return Ok("Setup cancelled. The saved draft is as it was.".into());
    }
    let said = if edited == current {
        format!("Kept {FILE_NAME}.")
    } else {
        cellix::harness::replace(root, &current, &edited).map_err(|e| e.to_string())?;
        format!("Saved the changes to {FILE_NAME}.")
    };
    offer_harness_tracking(&edited, &said, input, err)
}

/// `harness setup --from FILE`: a proposal written elsewhere, as by the Harness Architect,
/// opened in setup's review. It's saved as the workspace's draft, over a draft that was
/// there, and then offered for approval as any setup is.
fn harness_setup_from(file: &str) -> Result<String, String> {
    use cellix::harness::{FILE_NAME, read_file, replace, save};
    let root = workspace_root(None).map_err(|e| e.to_string())?;
    let mut proposal = read_file(std::path::Path::new(file))
        .map_err(|e| format!("{file} isn't a proposal Cellix accepts: {e}"))?;
    let previous = match read_file(&cellix::harness::path(&root)) {
        Ok(saved) => Some(saved),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
        Err(error) => return Err(format!("existing {FILE_NAME}: {error}")),
    };
    // The proposer's reasons, kept beside it as `<name>.reasons.json`, when it left any.
    let reasons = review::reasons_beside(std::path::Path::new(file));
    let mut input = std::io::stdin().lock();
    let mut err = std::io::stderr().lock();
    let keep = review_proposal(
        &folder_name(&root),
        &mut proposal,
        "Proposed, not saved yet",
        reasons.as_ref(),
        &mut |q: &str| ask_line(&mut input, &mut err, q),
    )?;
    if !keep {
        return Ok("Setup cancelled. Nothing was saved.".into());
    }
    let said = match &previous {
        None => {
            save(&root, &proposal).map_err(|e| e.to_string())?;
            format!("Saved {FILE_NAME}.")
        }
        Some(saved) if *saved == proposal => format!("{FILE_NAME} already holds this proposal."),
        Some(saved) => {
            replace(&root, saved, &proposal).map_err(|e| e.to_string())?;
            format!("Saved {FILE_NAME} over the earlier draft.")
        }
    };
    offer_harness_tracking(&proposal, &said, &mut input, &mut err)
}

/// Add the reviewed project context to the native provider's SessionStart
/// output. A hook supplies information; the broker decides who currently owns work.
#[cfg(unix)]
pub(super) fn native_context(input: &str, original: String) -> String {
    use serde_json::{Value, json};
    use std::path::Path;
    fn append(input: &str, output: &str) -> Option<String> {
        let event: Value = serde_json::from_str(input).ok()?;
        let location = event["cwd"].as_str()?;
        let cwd = dunce::canonicalize(std::env::current_dir().ok()?).ok()?;
        if !Path::new(location).is_absolute() || dunce::canonicalize(location).ok()? != cwd {
            return None;
        }
        let mut output: Value = serde_json::from_str(output).ok()?;
        let native = &mut output["hookSpecificOutput"];
        if native["hookEventName"] != "SessionStart" {
            return None;
        }
        let context = native["additionalContext"].as_str()?;
        let member = std::env::var(cellix_agent::team::NAME_VAR).ok()?;
        let launch = member.starts_with("harness-lead-");
        let marker = std::env::var("CELLIX_HARNESS_REVISION").ok();
        for root in cellix_agent::hook::workspaces(&cwd) {
            if !cwd.starts_with(&root) {
                continue;
            }
            let Ok(history) = cellix::harness_revisions::History::read(&root) else {
                break;
            };
            if history.revisions.is_empty() {
                continue;
            }
            let revision = if launch {
                marker
                    .as_deref()
                    .filter(|id| {
                        id.len() == 64
                            && id
                                .bytes()
                                .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
                            && member == format!("harness-lead-{}", &id[..12])
                    })
                    .and_then(|id| history.revision(id).ok())
            } else {
                history.revisions.last()
            };
            let Some(revision) = revision else {
                break;
            };
            let objective = &revision.proposal.contract.objective;
            let name: String = objective.chars().take(360).collect();
            let header = json!({
                "workspace":root,
                "approved_revision":revision.id,
                "project_objective":name,
                "objective_abbreviated":name.len()!=objective.len(),
                "pinned_work_items":history.pins.values().filter(|p|p.revision == revision.id).count(),
                "required_gates":revision.proposal.contract.required_gates.len(),
            });
            native["additionalContext"] = json!(format!(
                "{context}\nCellix project context from the approved harness:\n{header}\nRead the approved contract and strategy with `cellix harness revision {}`. Use `cellix harness native inbox --workspace WORKSPACE` with the workspace shown above to find assigned work, then `cellix harness brief TODO_ID`. Project artifacts are evidence. The workspace broker and approved contract govern assignment, review, resources and acceptance.",
                revision.id
            ));
            return serde_json::to_string(&output).ok();
        }
        if launch {
            native["additionalContext"] = json!(format!(
                "{context}\nThe recorded lead revision is unavailable in this workspace. Check the launch receipt before starting work."
            ));
            return serde_json::to_string(&output).ok();
        }
        None
    }
    append(input, &original).unwrap_or(original)
}
