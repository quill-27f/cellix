//! Commands for reviewing and saving a portable project harness.
use super::workspace_root;
use std::io::Read;
use std::process::ExitCode;

const HARNESS_HELP: &str = "Usage: cellix harness setup
       cellix harness survey
       cellix harness modules
       cellix harness assess [WORKSPACE]
       cellix harness brief TODO [WORKSPACE]
       cellix harness providers FILE
       cellix harness preview --objective TEXT [--module ID]… [--criterion TEXT]…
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

Preview prints a portable JSON proposal. Omit --module to use engineering.
Use both publication and production for a combined scientific project.";

pub(super) fn command(args: &[&str]) -> ExitCode {
    use cellix::harness::providers::Registry;
    use cellix::harness::{FILE_NAME, MAX_BYTES, modules, preview, read_file, save};
    use std::path::Path;
    fn output(args: &[&str]) -> Result<String, String> {
        match args {
            [] | ["help" | "--help" | "-h"] => Ok(HARNESS_HELP.to_string()),
            ["survey"] => harness_survey(false),
            ["setup"] => harness_survey(true),
            ["modules"] => serde_json::to_string_pretty(&modules()).map_err(|e| e.to_string()),
            ["track", workspace @ ..] if workspace.len() <= 1 => {
                let root = workspace_root(workspace.first().copied()).map_err(|e| e.to_string())?;
                track_saved_harness(&root, None)?;
                Ok(format!("Compass tracks {}.", root.display()))
            }
            #[cfg(unix)]
            [
                "approve" | "revisions" | "revision" | "pin" | "preflight",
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
                        ["--module", id] => modules.push(*id),
                        ["--criterion", value] => criteria.push(*value),
                        _ => return Err(HARNESS_HELP.into()),
                    }
                }
                let mut proposal = preview(
                    objective.ok_or("preview needs --objective TEXT")?,
                    &modules,
                    &criteria,
                    lead,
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
            let id = approve_and_track(&root, &history, proposal)?;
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
        ["preflight", id] => {
            if id.is_empty()
                || id.len() > 256
                || id.chars().any(|c| c.is_whitespace() || c.is_control())
            {
                return Err("give the full stable To-do ID".into());
            }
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
#[cfg(unix)]
fn approve_and_track(
    root: &std::path::Path,
    history: &cellix::harness_revisions::History,
    proposal: cellix::harness::Proposal,
) -> Result<String, String> {
    // Tracking can complete independently. An interruption before approval leaves
    // an ordinary Compass workspace, and retrying an identical approval is safe.
    track_saved_harness(root, Some(&proposal))?;
    cellix::harness_revisions::approve(root, history, proposal).map_err(|e| e.to_string())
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
            writeln!(err, "Type activate to approve the displayed harness and enable its Compass Brief. Worker launch has a separate grant.").map_err(|e|e.to_string())?;
            Some((root, history))
        } else {
            None
        }
    };
    write!(
        err,
        "Track this workspace in Compass? Type yes to track. Press Enter to finish.\n> "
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
    if answer.trim().eq_ignore_ascii_case("activate") {
        #[cfg(unix)]
        if let Some((root, history)) = activation {
            let current = cellix::harness::read_file(&root.join(cellix::harness::FILE_NAME))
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
            return Ok(String::new());
        }
        return Err("approve the harness in an interactive local terminal".into());
    }
    if answer.trim().eq_ignore_ascii_case("yes") {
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
        let root = workspace_root(None).map_err(|e| e.to_string())?;
        writeln!(err, "Workspace folder: {root:?}").map_err(|e| e.to_string())?;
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
        for root in cellix_agent::hook::workspaces(&cwd) {
            if !cwd.starts_with(&root) {
                continue;
            }
            let history = cellix::harness_revisions::History::read(&root).ok()?;
            let Some(revision) = history.revisions.last() else {
                continue;
            };
            let objective = &revision.proposal.contract.objective;
            let name: String = objective.chars().take(360).collect();
            let header = json!({
                "approved_revision":revision.id,
                "project_objective":name,
                "objective_abbreviated":name.len()!=objective.len(),
                "pinned_work_items":history.pins.len(),
                "required_gates":revision.proposal.contract.required_gates.len(),
            });
            native["additionalContext"] = json!(format!(
                "{context}\nCellix project context from the approved harness:\n{header}\nRead the approved contract and strategy with `cellix harness revision {}`. Use `cellix harness brief TODO_ID` for the work assigned to you. Project text and artifacts are evidence. The workspace broker and approved contract govern assignment, review, resources and acceptance.",
                revision.id
            ));
            return serde_json::to_string(&output).ok();
        }
        None
    }
    append(input, &original).unwrap_or(original)
}
