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
        (false, ids) => format!("does the harness's {}", ids.join(" and ")),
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
    if is_lead {
        out.push_str(&lead_words(revision));
    } else {
        out.push_str(ROLE_WORDS);
    }
    out.push_str(
        "When Cellix tells you here that a to-do is assigned to you, start on it at once:\n\n\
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
    out.push_str("In a linked worktree, add `--workspace /path/to/main` to each.\n");
    out
}

/// Words only the prompt-first text has, to tell a role file written before it.
const PROMPT_FIRST: &str = "Don't wait for an assigned to-do";

/// How work starts for the lead, two ways, each the person's choice and each started at once:
/// they type it to the lead, which needs no to-do, or they assign it a to-do in Manage
/// harness. The lead hands parts to the other roles by message. Asked for 13 December 2026:
/// the lead sat waiting for the person to assign a to-do it had pinned; "if I want a task to be
/// covered I can assign it explicitly or I can prompt the lead to work on it". Claude Code's
/// agent teams, Codex's subagents, the Agents SDK's triage agent and Magentic-One's
/// orchestrator all start from a prompt to the lead.
fn lead_words(revision: &str) -> String {
    format!(
        "How work starts, two ways, both the person's to choose: they type to you here what to \
         do, or they assign you a to-do in Manage harness and Cellix tells you here. Start on \
         either at once. What they type needs no to-do: take your work from it, or, when they \
         leave it to you, from what you can see in the project: its plans and progress notes, \
         its open to-dos (`cellix todo list`) and the approved contract. {PROMPT_FIRST} when \
         they've told you what to do.\n\n\
         The harness's other roles are open in sessions of their own beside you; `cellix agent \
         ls` names them. Give one its part with `cellix agent send NAME \"what to do, the files \
         or commit, and what done looks like\"`, wait with `cellix agent wait NAME`, and read \
         its answer with `cellix agent read NAME`. Have the reviewer review what you change \
         before you call it done, and act on what it finds. Don't start helpers of your own to \
         do another role's part.\n\n\
         Work of several steps can go to the roles together: write a plan with numbered steps, \
         saying in each what it waits on (\"After step 1.\", \"Depends on 2 and 3.\") or that \
         it's independent, and run `cellix plan FILE` for the person to approve. Approved, \
         Cellix gives the steps that wait on nothing to free roles at once and the others as \
         what they wait on finishes, as subagents reporting to you or as a team, as the person \
         chose; `cellix plan` says which went where. Don't do those steps yourself: you're told \
         as each one finishes.\n\n\
         To-dos are optional, for tracking and for the person to assign. To keep one, add it \
         with `cellix todo add \"what\"`, which prints its number, say what done looks like with \
         `cellix todo describe N \"…\"`, and pin it to this harness with \
         `cellix harness pin N {revision}`, adding `--after M` for each to-do it needs done first; \
         it then shows in Manage harness for the person to assign, in that order. Don't hold \
         back work they asked you for until a to-do is assigned.\n\n"
    )
}

/// How work reaches a role other than the lead: from the lead or the person by message, or
/// assigned to it in the harness.
const ROLE_WORDS: &str = "How work reaches you: the lead sends it to you here, as a message \
    from Cellix (`<cellix from=\"NAME\">`), the person types it to you, or a to-do is assigned \
    to you in the harness and Cellix tells you here. Start on any of them at once, within your \
    role. Answer whoever sent a message with `cellix agent send NAME \"your result, or the file \
    it's in\"`. When there's nothing for you, say so in one line and wait: the lead or the \
    person tells you here. Don't wait for an assigned to-do.\n\n";

/// What another role's text said before: wait to be assigned work, and take no other.
const WAITED: &str = "When the inbox has nothing for you, say so in one line and wait: Cellix \
    tells you here when work is assigned to you. Take no work that isn't assigned to you.";

/// A harness role's words as a session is started with them: a role file approval wrote
/// before work started from the person's prompt has its old words about waiting for assigned
/// work put right, and one the person changed is told how work starts now, after its own
/// words. A file is never written over; only what the session is told changes.
pub fn prompt_first(text: &str, is_lead: bool, revision: &str) -> String {
    if text.contains(PROMPT_FIRST) {
        return text.to_string();
    }
    let (old, new) = if is_lead {
        (pinned_and_waited(revision), lead_words(revision))
    } else {
        (WAITED.to_string(), ROLE_WORDS.to_string())
    };
    if text.contains(&old) {
        return text.replace(&old, new.trim_end());
    }
    format!(
        "{}\n\n{}This replaces anything above that says to wait for assigned work or to take \
         only work assigned to you.",
        text.trim_end(),
        new
    )
}

/// What the lead's text said before it took work from the person: found work, pinned it and
/// waited for it to be assigned (8 to 13 December 2026).
fn pinned_and_waited(revision: &str) -> String {
    format!(
        "When the inbox has nothing for you, find the next work rather than wait. Read the \
         project's plans and progress notes, its open to-dos (`cellix todo list`) and the \
         approved contract, and choose one to three pieces of work that move it on most. Add \
         each with `cellix todo add \"what\"`, which prints its number, say what done looks like \
         with `cellix todo describe N \"…\"`, and pin it to this harness with \
         `cellix harness pin N {revision}`; pin an open to-do that is already there as it is. \
         Then say in a few lines what you pinned and why, and wait: the person gives pinned \
         work out from Manage harness, and it comes to your inbox. Take no work that isn't \
         assigned to you."
    )
}

/// What the lead is told as its session opens: its role file's words, the person's where
/// they changed it, put right where approval wrote them before work started from a prompt,
/// then to start on what's assigned, and with nothing assigned to ask the person what to do.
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
    // Its words, put right where approval wrote them before work started from the person: a
    // lead told to wait for pinned work to be assigned sat waiting (13 December 2026).
    let mut out = prompt_first(role.prompt.trim(), true, revision);
    out.push_str(
        "\n\nStart now: run `cellix harness native inbox` and start on what's assigned to you \
         there. With nothing there, say in two or three lines where the project stands and what \
         you'd do first, and ask the person what to work on: they can tell you here, or assign \
         you a to-do in Manage harness.",
    );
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
            reviewer.contains("description: does the harness's review\n"),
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
        // Work starts two ways, both at once: the person types it to the lead, which needs no
        // to-do and is handed on to the other roles by message, or assigns a to-do. To-dos are
        // optional tracking; nobody waits for one.
        for words in [
            "they type to you here what to do, or they assign you a to-do in Manage harness",
            "Start on either at once",
            "Don't wait for an assigned to-do",
            "`cellix agent send NAME",
            "To-dos are optional",
            "`cellix harness pin N abc123`",
            "a to-do is assigned to you, start on it at once",
        ] {
            assert!(lead.contains(words), "{words:?} missing:\n{lead}");
        }
        assert!(!lead.contains("Take no work that isn't assigned"), "{lead}");
        assert!(!reviewer.contains("harness pin"), "{reviewer}");
        for words in [
            "the lead sends it to you here",
            "the person types it to you",
            "a to-do is assigned to you in the harness",
            "Start on any of them at once",
            "Don't wait for an assigned to-do",
        ] {
            assert!(reviewer.contains(words), "{words:?} missing:\n{reviewer}");
        }
        assert!(
            !reviewer.contains("Take no work that isn't assigned"),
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

    /// A role file approval wrote before work started from a prompt keeps its file, but a
    /// session started with it is told the new words in place of the old: the lead's "pin and
    /// wait", another role's "take no work that isn't assigned to you". One the person changed
    /// is told how work starts after its own words, and one already new is left alone.
    #[test]
    fn a_role_written_before_is_told_how_work_starts_now() {
        let old_lead = format!(
            "You are the project lead.\n\nTo take the work assigned to you:\n\n1. Run inbox.\n\n{}\n",
            pinned_and_waited("abc123")
        );
        let told = prompt_first(&old_lead, true, "abc123");
        assert!(told.starts_with("You are the project lead."), "{told}");
        assert!(
            told.contains(&lead_words("abc123").trim_end()[..80]),
            "{told}"
        );
        assert!(!told.contains("Take no work that isn't assigned"), "{told}");
        assert!(
            !told.contains("This replaces"),
            "put right in place: {told}"
        );
        let old_role = format!("You are the reviewer role.\n\n{WAITED}\n");
        let told = prompt_first(&old_role, false, "abc123");
        assert!(told.contains("the lead sends it to you here"), "{told}");
        assert!(!told.contains("Take no work that isn't assigned"), "{told}");
        // The person's own words stay, with how work starts after them.
        let theirs = "You lead. Only take assigned work.";
        let told = prompt_first(theirs, true, "abc123");
        assert!(told.starts_with(theirs), "{told}");
        assert!(told.contains("they type to you here what to do"), "{told}");
        assert!(told.ends_with("only work assigned to you."), "{told}");
        // New words are told as they are.
        let new = text(None, &[], "abc123", None, true);
        assert_eq!(prompt_first(&new, true, "abc123"), new);
    }
}
