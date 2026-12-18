//! The role files approval wrote from 13 to 17 December 2026, word for word: how work
//! started from the person's prompt, before the harness got out of the agents' way (to-do
//! #123). Kept to know a file approval wrote then from one the person changed, so taking the
//! harness off takes it away and a session started with it is told the words of now. Never
//! edit these: a file on disk is compared with them byte for byte.
use super::{LEAD, PROMPT_FIRST};
use crate::harness::Proposal;
use crate::harness::workflow::{Execution, Role, Stage, StageOutcome};
use crate::roles;

/// Each role's file, by its name without `.md`, and its text.
pub(super) fn files(
    proposal: &Proposal,
    revision: &str,
    lead: Option<&str>,
) -> Vec<(String, String)> {
    let Some(workflow) = &proposal.strategy.workflow else {
        let agent = super::program(&[], lead);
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
            let agent = super::program(&role.preferred_providers, lead);
            let is_lead = role.execution == Execution::Lead;
            (
                role.id.clone(),
                text(Some(role), &stages, revision, agent, is_lead),
            )
        })
        .collect()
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

pub(super) fn text(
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
    out.push_str(&steps(is_lead));
    out
}

/// How a role took assigned work then: five commands, in order.
pub(super) fn steps(is_lead: bool) -> String {
    let mut out = String::from(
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

/// How work starts for the lead, two ways, each the person's choice and each started at once:
/// they type it to the lead, which needs no to-do, or they assign it a to-do in Manage
/// harness. The lead hands parts to the other roles by message. Asked for 13 December 2026:
/// the lead sat waiting for the person to assign a to-do it had pinned; "if I want a task to be
/// covered I can assign it explicitly or I can prompt the lead to work on it". Claude Code's
/// agent teams, Codex's subagents, the Agents SDK's triage agent and Magentic-One's
/// orchestrator all start from a prompt to the lead.
pub(super) fn lead_words(revision: &str) -> String {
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
pub(super) const ROLE_WORDS: &str = "How work reaches you: the lead sends it to you here, as a message \
    from Cellix (`<cellix from=\"NAME\">`), the person types it to you, or a to-do is assigned \
    to you in the harness and Cellix tells you here. Start on any of them at once, within your \
    role. Answer whoever sent a message with `cellix agent send NAME \"your result, or the file \
    it's in\"`. When there's nothing for you, say so in one line and wait: the lead or the \
    person tells you here. Don't wait for an assigned to-do.\n\n";
