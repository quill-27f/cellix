//! Role files for an approved harness: one in `.cellix/roles` for each role its workflow
//! names, and its lead, so the Agents tab and the + start each on its part of the work. A
//! role says which stages are its own, the revision approved, and how to take assigned work;
//! never a task, so it stays true as the work changes. One already there is the person's,
//! edited or not, and is never written over.
use super::{History, leadership};
use crate::harness::Proposal;
use crate::harness::workflow::{Execution, Role, Stage, StageOutcome};
use crate::roles;
use std::io;
use std::path::{Path, PathBuf};

/// What the lead's file is called where the strategy names no workflow.
pub(super) const LEAD: &str = "lead";

/// Writes the roles of the approved `revision` that `root` has no file for yet, and says
/// which it wrote.
pub fn write(root: &Path, revision: &str) -> io::Result<Vec<PathBuf>> {
    let history = History::read(root)?;
    let approved = history.revision(revision)?;
    let recorded = leadership::status(history.coordination()).lead;
    let lead = recorded
        .map(str::to_owned)
        .or_else(|| approved.proposal.strategy.preferred_lead.clone());
    let folder = roles::project_folder(root);
    roles::make_folder(&folder, Some(root))?;
    let mut written = Vec::new();
    for (stem, text) in files(&approved.proposal, revision, lead.as_deref()) {
        if roles::write_missing(&folder, &stem, &text)? {
            written.push(folder.join(format!("{stem}.md")));
        }
    }
    Ok(written)
}

/// The role files in `root` that are still as an approval in `history` wrote them, for any
/// lead it may have had: what taking the harness off takes away with it. One the person
/// changed is theirs, and isn't among them.
pub fn unchanged(root: &Path, history: &History) -> Vec<PathBuf> {
    let folder = roles::project_folder(root);
    let recorded = leadership::status(history.coordination()).lead;
    let mut found = Vec::new();
    for revision in &history.revisions {
        let strategy = &revision.proposal.strategy;
        let leads = [None, Some("claude"), Some("codex"), recorded]
            .into_iter()
            .chain(std::iter::once(strategy.preferred_lead.as_deref()))
            .chain(strategy.fallback_leads.iter().map(|l| Some(l.as_str())));
        for lead in leads {
            for (stem, text) in files(&revision.proposal, &revision.id, lead) {
                let path = folder.join(format!("{stem}.md"));
                let regular = std::fs::symlink_metadata(&path).is_ok_and(|m| m.is_file());
                if regular
                    && !found.contains(&path)
                    && std::fs::read_to_string(&path).is_ok_and(|on_disk| on_disk == text)
                {
                    found.push(path);
                }
            }
        }
    }
    found
}

/// Each role's file, by its name without `.md`, and its text.
pub(crate) fn files(
    proposal: &Proposal,
    revision: &str,
    lead: Option<&str>,
) -> Vec<(String, String)> {
    let Some(workflow) = &proposal.strategy.workflow else {
        let agent = program(&[], lead);
        return vec![(LEAD.to_string(), text(None, &[], revision, agent, true))];
    };
    workflow
        .roles
        .iter()
        .map(|role| {
            let stages: Vec<&Stage> = workflow
                .stages
                .iter()
                .filter(|s| s.role == role.id)
                .collect();
            let agent = program(&role.preferred_providers, lead);
            let is_lead = role.execution == Execution::Lead;
            (
                role.id.clone(),
                text(Some(role), &stages, revision, agent, is_lead),
            )
        })
        .collect()
}

/// The program that runs a role: its first preferred provider Cellix can start, else the
/// lead's. None leaves it to the first agent installed.
fn program(preferred: &[String], lead: Option<&str>) -> Option<&'static str> {
    let cli =
        |provider: &str| crate::ask::Cli::from_setting(provider).map(crate::ask::Cli::program);
    preferred
        .iter()
        .find_map(|provider| cli(provider))
        .or_else(|| lead.and_then(cli))
}

/// A stage as its role is told it: its id, when it comes, and its outcome.
fn stage_line(stage: &Stage) -> String {
    let mut when = Vec::new();
    if !stage.after.is_empty() {
        when.push(format!("after {}", stage.after.join(" and ")));
    }
    if let Some(condition) = &stage.when {
        let outcome = match condition.outcome {
            StageOutcome::Reported => "reports",
            StageOutcome::Completed => "completes",
            StageOutcome::ChangesRequested => "asks for changes",
            StageOutcome::Blocked => "is blocked",
        };
        when.push(format!("when {} {outcome}", condition.stage));
    }
    let when = if when.is_empty() {
        String::new()
    } else {
        format!(" ({})", when.join(", "))
    };
    format!("- {}{when}: {}", stage.id, stage.outcome.trim())
}

fn text(
    role: Option<&Role>,
    stages: &[&Stage],
    revision: &str,
    agent: Option<&str>,
    is_lead: bool,
) -> String {
    let name = if is_lead {
        "Project lead".to_string()
    } else {
        role.map_or_else(String::new, |r| roles::title(&r.id))
    };
    let ids: Vec<&str> = stages.iter().map(|s| s.id.as_str()).collect();
    let description = match (is_lead, ids.as_slice()) {
        (true, []) => "leads the approved harness".to_string(),
        (true, ids) => format!("leads the harness: {}", ids.join(", ")),
        (false, [one]) => format!("harness stage: {one}"),
        (false, ids) => format!("harness stages: {}", ids.join(", ")),
    };
    let mut out = String::from("---\n");
    if let Some(agent) = agent {
        out.push_str(&format!("agent: {agent}\n"));
    }
    out.push_str(&format!("description: {description}\nname: {name}\n---\n"));
    let part = if is_lead {
        "the project lead".to_string()
    } else {
        format!("the {} role", name.to_lowercase())
    };
    out.push_str(&format!(
        "You are {part} in this project's approved harness, revision {revision}. \
         `cellix harness revision {revision}` shows its contract and strategy.\n\n"
    ));
    match role.map(|r| r.execution) {
        Some(Execution::SeparateSession) => {
            out.push_str("You work in a session of your own, apart from the lead's.\n\n");
        }
        Some(Execution::NativeDelegate) => {
            out.push_str("The lead hands you your work from its own session.\n\n");
        }
        _ => {}
    }
    if stages.is_empty() {
        out.push_str("The harness has one lead, who does its work.\n\n");
    } else {
        out.push_str("Your stages in its workflow:\n\n");
        for stage in stages {
            out.push_str(&stage_line(stage));
            out.push('\n');
        }
        out.push('\n');
    }
    out.push_str(
        "To take the work assigned to you:\n\n\
         1. Run `cellix harness native inbox` for your assigned To-do, its attempt and the next action.\n",
    );
    let mut step = 2;
    if is_lead {
        out.push_str(
            "2. Where the next action is to delegate, hand it on with \
             `cellix harness native delegate TODO_ID ATTEMPT`.\n",
        );
        step = 3;
    }
    out.push_str(&format!(
        "{step}. Where the work is yours, run `cellix harness native pull TODO_ID ATTEMPT`, then \
         `cellix harness native ack TODO_ID ATTEMPT`, and once it's done \
         `cellix harness native finish TODO_ID ATTEMPT --summary \"what you did\" --artifact PATH`.\n\n"
    ));
    out.push_str("In a linked worktree, add `--workspace /path/to/main` to each.\n\n");
    if is_lead {
        out.push_str(&find_work(revision));
    } else {
        out.push_str(
            "When the inbox has nothing for you, say so in one line and wait: Cellix tells you \
             here when work is assigned to you. Take no work that isn't assigned to you.\n",
        );
    }
    out
}

/// What a lead does when its inbox is empty: finds the next work and pins it for the person
/// to give out, rather than wait on work nobody has made.
fn find_work(revision: &str) -> String {
    format!(
        "When the inbox has nothing for you, find the next work rather than wait. Read the \
         project's plans and progress notes, its open to-dos (`cellix todo list`) and the \
         approved contract, and choose one to three pieces of work that move it on most. Add \
         each with `cellix todo add \"what\"`, which prints its number, say what done looks like \
         with `cellix todo describe N \"…\"`, and pin it to this harness with \
         `cellix harness pin N {revision}`; pin an open to-do that is already there as it is. \
         Then say in a few lines what you pinned and why, and wait: the person gives pinned \
         work out from Manage harness, and it comes to your inbox. Take no work that isn't \
         assigned to you.\n"
    )
}

/// What the lead is told as its session opens: its role file's words, the person's where
/// they changed it, and to look at its inbox now. One written before leads found their own
/// work is told that too.
pub fn first_turn(root: &Path, revision: &str) -> io::Result<String> {
    let history = History::read(root)?;
    let approved = history.revision(revision)?;
    let recorded = leadership::status(history.coordination()).lead;
    let lead = recorded
        .map(str::to_owned)
        .or_else(|| approved.proposal.strategy.preferred_lead.clone());
    let stem = match &approved.proposal.strategy.workflow {
        Some(workflow) => workflow
            .roles
            .iter()
            .find(|r| r.execution == Execution::Lead)
            .map_or(LEAD.to_string(), |r| r.id.clone()),
        None => LEAD.to_string(),
    };
    let written = files(&approved.proposal, revision, lead.as_deref())
        .into_iter()
        .find(|(s, _)| *s == stem)
        .map(|(_, text)| text)
        .unwrap_or_default();
    let path = roles::project_folder(root).join(format!("{stem}.md"));
    let text = std::fs::read_to_string(&path).unwrap_or(written);
    let role = roles::Role::parse(&stem, &text, roles::Source::Project);
    let mut out = role.prompt.trim().to_string();
    if !out.contains("find the next work") {
        out.push_str("\n\n");
        out.push_str(&find_work(revision));
    }
    // A lead sent a review to the reviewer's session by message, which refused it as not
    // assigned, then asked the person to let it start a helper of its own instead (13 December
    // 2026): a stage of another role's goes there through the harness.
    let separate = (approved.proposal.strategy.workflow.iter())
        .flat_map(|w| &w.roles)
        .any(|r| r.execution == Execution::SeparateSession);
    if separate {
        out.push_str(
            "\nA stage of another role's, such as a review, reaches that role's session through \
             the harness, never by message: finish your part with `cellix harness native \
             finish`, and say the next stage is ready for the person to assign in Manage \
             harness; Cellix then tells you here to hand it on. A role's session takes only \
             work assigned to it, so don't send it work yourself or start helpers to do a \
             harness stage.\n",
        );
    }
    out.push_str("\nStart now: run `cellix harness native inbox`.");
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An independent review's lead and reviewer, each with its own stages and the agent its
    /// provider names; a single lead's one file. Neither holds a task.
    #[test]
    fn each_role_says_its_stages_and_how_to_take_work() {
        let mut proposal =
            crate::harness::preview("Correct customer totals", &[], &[], Some("codex")).unwrap();
        crate::harness::workflow::select(&mut proposal, "independent-review").unwrap();
        let files = files(&proposal, "abc123", Some("codex"));
        let names: Vec<&str> = files.iter().map(|(stem, _)| stem.as_str()).collect();
        assert_eq!(names, ["lead", "reviewer"]);
        let (_, lead) = &files[0];
        assert!(lead.starts_with("---\nagent: codex\n"), "{lead}");
        assert!(lead.contains("\nname: Project lead\n"), "{lead}");
        assert!(
            lead.contains("description: leads the harness: implement, remediate\n"),
            "{lead}"
        );
        assert!(lead.contains("revision abc123"), "{lead}");
        assert!(
            lead.contains("- remediate (after review, when review asks for changes): Address"),
            "{lead}"
        );
        assert!(
            lead.contains("cellix harness native delegate TODO_ID ATTEMPT"),
            "{lead}"
        );
        let (_, reviewer) = &files[1];
        assert!(reviewer.contains("\nname: Reviewer\n"), "{reviewer}");
        assert!(
            reviewer.contains("description: harness stage: review\n"),
            "{reviewer}"
        );
        assert!(reviewer.contains("a session of your own"), "{reviewer}");
        assert!(
            reviewer.contains("cellix harness native inbox"),
            "{reviewer}"
        );
        assert!(
            reviewer.contains("cellix harness native pull TODO_ID ATTEMPT"),
            "{reviewer}"
        );
        assert!(!reviewer.contains("delegate"), "{reviewer}");
        // With nothing in its inbox, the lead finds the next work and pins it for the person
        // to give out; the reviewer waits to be told.
        assert!(lead.contains("find the next work"), "{lead}");
        assert!(lead.contains("`cellix harness pin N abc123`"), "{lead}");
        assert!(!reviewer.contains("harness pin"), "{reviewer}");
        assert!(
            reviewer.contains("Cellix tells you here when work is assigned to you"),
            "{reviewer}"
        );
        assert!(
            !reviewer.contains("Correct customer totals"),
            "no task text"
        );
        let role = roles::Role::parse("reviewer", reviewer, roles::Source::Project);
        assert_eq!(
            role.agent.as_deref(),
            Some("codex"),
            "the lead's, with no preference"
        );

        let single = crate::harness::preview("Ship it", &[], &[], None).unwrap();
        let files = super::files(&single, "def456", None);
        assert_eq!(files.len(), 1);
        assert!(
            files[0]
                .1
                .starts_with("---\ndescription: leads the approved harness\n")
        );
    }
}
