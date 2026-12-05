//! Commands for reviewing and saving a portable project harness.
use super::workspace_root;
use std::io::Read;
use std::process::ExitCode;

const HARNESS_HELP: &str = "Usage: cellix harness setup [--choose-strategy]
       cellix harness survey [--choose-strategy]
       cellix harness strategies
       cellix harness architect context [WORKSPACE]
       cellix harness architect propose DRAFT [WORKSPACE]
       cellix harness modules [--catalog FILE]
       cellix harness assess [WORKSPACE]
       cellix harness brief TODO [WORKSPACE]
       cellix harness providers FILE
       cellix harness preview --objective TEXT [--catalog FILE] [--module ID]… [--criterion TEXT]…
                              [--strategy NAME] [--lead NAME | --registry FILE --provider ID --model ID [--effort ID]]
       cellix harness diff CURRENT CANDIDATE
       cellix harness validate FILE
       cellix harness save FILE [WORKSPACE]
       cellix harness track [WORKSPACE]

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
            ["brief", key, workspace @ ..] if workspace.len() <= 1 => {
                if key.trim_start_matches('#').trim().is_empty() {
                    return Err("give a To-do number or ID".into());
                }
                let root = workspace_root(workspace.first().copied()).map_err(|e| e.to_string())?;
                let proposal = read_file(&root.join(FILE_NAME)).map_err(|e| e.to_string())?;
                let items = cellix_review::todos::list(&root);
                let item = cellix_review::todos::find(&items, key)
                    .ok_or_else(|| format!("no unique To-do matches {key:?} in this workspace"))?;
                let workspace = root.to_str().ok_or("workspace path must be UTF-8")?;
                let brief = serde_json::json!({
                    "schema_version": 1,
                    "workspace": workspace,
                    "proposal": proposal,
                    "todo": item,
                    "acceptance": "unverified",
                });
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
                let mut strategy = None;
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
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("cellix harness: {error}");
            ExitCode::FAILURE
        }
    }
}

/// Compare the typed versions so formatting and omitted optional values have no
/// effect. Lists are presented whole, preserving their order and the author's words.
fn proposal_diff(current: &str, candidate: &str) -> Result<String, String> {
    use serde_json::{Value, json};
    use std::collections::BTreeSet;
    use std::path::Path;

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

    let read = |file: &str| {
        let proposal =
            cellix::harness::read_file(Path::new(file)).map_err(|e| format!("{file}: {e}"))?;
        serde_json::to_value(proposal).map_err(|e| e.to_string())
    };
    let old = read(current)?;
    let new = read(candidate)?;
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
fn harness_survey(setup: bool, choose_strategy: bool) -> Result<String, String> {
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
    let mut proposal = cellix::harness::preview(&objective, &modules, criteria.as_slice(), None)?;
    if choose_strategy {
        let names = cellix::harness::workflow::templates()
            .into_iter()
            .map(|w| w.id)
            .collect::<Vec<_>>();
        let answer = ask(&format!(
            "Choose a strategy: single-lead, {}. Press Enter for single-lead.",
            names.join(", ")
        ))?;
        if !answer.is_empty() {
            cellix::harness::workflow::select(&mut proposal, &answer)?;
        }
    }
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
