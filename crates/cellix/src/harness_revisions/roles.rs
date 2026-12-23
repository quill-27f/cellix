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

mod before;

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

/// The role files in `root` that are still as an approval in `history` wrote them, now or
/// before, for any lead it may have had: what taking the harness off takes away with it. One the person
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
            // As approval writes them now, and as it wrote them from 13 to 17 December 2026.
            let written = files(&revision.proposal, &revision.id, lead)
                .into_iter()
                .chain(before::files(&revision.proposal, &revision.id, lead));
            for (stem, text) in written {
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
    let review = Review::of(proposal);
    let Some(workflow) = &proposal.strategy.workflow else {
        let agent = program(&[], lead);
        return vec![(
            LEAD.to_string(),
            text(None, &[], revision, agent, true, &review),
        )];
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
                text(Some(role), &stages, revision, agent, is_lead, &review),
            )
        })
        .collect()
}

/// What the lead is told of review: the contract's independent review where one is asked
/// for (science and publication ask for one), done once on finished work; a reviewer role
/// otherwise there for a second look; or nothing, with nobody to review.
pub(crate) struct Review {
    /// The gates whose evidence must come from someone other than who did the work.
    independent: Vec<String>,
    /// Whether the workflow has a role, other than the lead, of its own session.
    reviewer: bool,
}

impl Review {
    fn of(proposal: &Proposal) -> Self {
        Review {
            independent: proposal.contract.independent_gates().into_iter().collect(),
            reviewer: proposal.strategy.workflow.as_ref().is_some_and(|w| {
                w.roles
                    .iter()
                    .any(|r| r.execution == Execution::SeparateSession)
            }),
        }
    }

    fn words(&self) -> String {
        if !self.independent.is_empty() {
            return format!(
                "The contract asks for an independent review ({}), which can't come from \
                 whoever did the work. Once the work is finished and checked, send it to the \
                 reviewer once, with what it must meet. Fix what it finds and send it back; \
                 after two rounds, stop and tell the person what's still open.\n\n",
                self.independent.join(" ")
            );
        }
        // Recommended, not required: dropping the required review cost nothing on small tasks
        // (#123's eval), but an independent review of a batch of 0.39.0 found 13 bugs its
        // authors and tests missed, three able to lose work.
        let who = if self.reviewer {
            "the reviewer, which is there for that and for work the person asks to have \
             reviewed"
        } else {
            "a subagent of your own reading the change fresh against the criteria"
        };
        format!(
            "For a large or risky change (a protocol or file format others read, data or money \
             that can be lost, many files at once), also have it read by someone who didn't \
             write it before you call it done: {who}. A fresh read finds what its author and \
             the tests both miss; on a small change it costs more than it finds, so it isn't \
             needed for every change, and it's your call.\n\n"
        )
    }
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
    review: &Review,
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
         `cellix harness revision {revision}` shows its contract: the objective, and the \
         criteria work is accepted against.\n\n"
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
        out.push_str("The harness has no other roles: you do its work.\n\n");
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
        out.push_str(&review.words());
    } else {
        out.push_str(ROLE_WORDS);
    }
    out.push_str(ASSIGNED);
    out
}

/// Words only the text of now has, to tell a role file written before it.
const NOW: &str = "`cellix harness done N";

/// Kept in the lead's words since 13 December 2026: a lead that waited for a to-do to be
/// assigned sat idle while the person had told it what to do.
const PROMPT_FIRST: &str = "Don't wait for an assigned to-do";

/// How work reaches the lead, and how it goes about it: its goal and the reasons, not steps
/// (decided 17 December 2026, to-do #123, after Anthropic's "Unhobbling agent harnesses": a
/// required delegation cost 55% more with no gain, a review of every step added cost without
/// accuracy, and newer models check their own work). Work starts two ways, both the person's
/// choice: typed to the lead, which needs no to-do, or a to-do assigned in Manage harness.
/// Delegating is the lead's call, and these words say when it pays.
fn lead_words(revision: &str) -> String {
    format!(
        "Work reaches you two ways, and which is the person's choice: they type it to you here, \
         or they assign you a to-do in Manage harness and Cellix tells you here what it is. What \
         they type needs no to-do. When they ask you to choose the work, take it from the \
         project's plans and progress notes, its open to-dos (`cellix todo list`) and the \
         approved contract; otherwise an open to-do waits for them to give it out, as they \
         choose what's worked on. {PROMPT_FIRST} when they've told you what to do: they read \
         waiting as the harness getting in their way.\n\n\
         Doing the work yourself is usually cheapest, since another session has to read again \
         what you've read. Hand a part to another session when a separate context is worth that: \
         parts that split cleanly and can run at the same time, a long search that would crowd \
         your context, or a check by someone who didn't write the change. Your own subagents \
         are fine for that. The harness's other roles, where it has any, are open in sessions \
         of their own; `cellix agent ls` names them. Give one a part with `cellix agent send \
         NAME \"what to do, the files or commit, and what done looks like\"`, wait with \
         `cellix agent wait NAME` and read its answer with `cellix agent read NAME`.\n\n\
         Check finished work once, against its criteria (the to-do's, or what the person asked \
         for, and the contract's): run what shows each one holds, and fix what doesn't.\n\n\
         Work of several steps that the roles can share: write a plan with numbered steps, \
         saying in each what it waits on (\"After step 1.\", \"Depends on 2 and 3.\") or that \
         it's independent, and run `cellix plan FILE` for the person to approve. Approved, \
         Cellix gives the steps that wait on nothing to free roles at once and the others as \
         what they wait on finishes, as subagents reporting to you or as a team, as the person \
         chose; `cellix plan` says which went where. Those steps are under way in other \
         sessions, so doing one yourself would do it twice; you're told as each one finishes, \
         and can take over one that stops.\n\n\
         To-dos are optional, for tracking and for the person to assign. To keep one, add it \
         with `cellix todo add \"what\"`, which prints its number, say what done looks like with \
         `cellix todo describe N \"…\"`, and pin it to this harness with \
         `cellix harness pin N {revision}`, adding `--after M` for each to-do it needs done \
         first; it then shows in Manage harness for the person to assign.\n\n"
    )
}

/// How work reaches a role other than the lead: from the lead or the person by message, or
/// assigned to it in the harness.
const ROLE_WORDS: &str = "Work reaches you three ways: the lead sends it here as a message \
    from Cellix (`<cellix from=\"NAME\">`), the person types it to you, or a to-do is assigned \
    to you in the harness and Cellix tells you here what it is. Do it within your role. Answer \
    whoever sent a message with `cellix agent send NAME \"your result, or the file it's in\"`: \
    that's how they learn it. With nothing for you, say so in one line and wait; the lead or \
    the person tells you here. Don't wait for an assigned to-do when you've been asked for \
    something.\n\n";

/// Work assigned in the harness, for every role: Cellix types in what it is, so there's no
/// inbox to read, and one command reports it done. Until 17 December 2026 each role was given
/// five commands in a fixed order (inbox, delegate, pull, ack, finish), which still work.
const ASSIGNED: &str = "When a to-do is assigned to you, Cellix tells you here what it is and \
    what done looks like. Report it done with `cellix harness done N --summary \"what you \
    did\"`, adding `--artifact PATH` for each file that shows it: that's how the person learns \
    it's ready for them to accept. When something in the task or your setup stops you (a file \
    it needs is missing, a credential fails, a tool fails without saying why), report it with \
    `cellix harness report \"what's wrong\"`, adding `--task N` where it's about a to-do, rather \
    than work around it: the person sees it in Manage harness, and a workaround hides it from \
    them. From a linked worktree, add `--workspace /path/to/main` to either.\n";

/// What another role's text said before 13 December 2026: wait to be assigned work, and take
/// no other.
const WAITED: &str = "When the inbox has nothing for you, say so in one line and wait: Cellix \
    tells you here when work is assigned to you. Take no work that isn't assigned to you.";

/// A harness role's words as a session is started with them: a role file approval wrote
/// before has its old words put right in place, and one the person changed is told how work
/// goes now, after its own words. A file is never written over; only what the session is told
/// changes.
pub fn prompt_first(text: &str, is_lead: bool, proposal: &Proposal, revision: &str) -> String {
    if text.contains(NOW) {
        return text.to_string();
    }
    let new = if is_lead {
        lead_words(revision) + &Review::of(proposal).words()
    } else {
        ROLE_WORDS.to_string()
    };
    // The words of each earlier text, newest first, and what takes their place.
    let mut olds: Vec<(String, String)> = Vec::new();
    if is_lead {
        olds.push((before::lead_words(revision), new.clone()));
        olds.push((pinned_and_waited(revision), new.trim_end().to_string()));
    } else {
        olds.push((before::ROLE_WORDS.to_string(), new.clone()));
        olds.push((WAITED.to_string(), new.trim_end().to_string()));
    }
    let steps = before::steps(is_lead);
    for (old, new) in &olds {
        if text.contains(old.as_str()) {
            let mut put_right = text.replace(old.as_str(), new);
            // A role's words are read trimmed, so its last line ends without its newline.
            if put_right.contains(steps.trim_end()) {
                put_right = put_right.replace(steps.trim_end(), ASSIGNED.trim_end());
            } else {
                put_right = format!("{}\n\n{ASSIGNED}", put_right.trim_end());
            }
            return put_right;
        }
    }
    format!(
        "{}\n\n{}{ASSIGNED}\nThis replaces anything above that says to wait for assigned work, \
         to take only work assigned to you, to have every change reviewed or to leave work to \
         other roles.",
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
/// they changed it, put right where approval wrote them before; then the work already
/// assigned to it, if any, and otherwise to ask the person what to work on.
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
    Ok(first_turn_of(&stem, &text, &approved.proposal, revision))
}

/// A role of the approved harness that works in a session of its own: its file's name, its
/// name as people read it, and the agent it opens in where the harness prefers one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SessionRole {
    pub stem: String,
    pub title: String,
    pub program: &'static str,
}

/// The approved harness's roles, as an agent starting one names them (#198).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SessionRoles {
    /// The lead's file name: only Cellix starts the lead, never `--role`.
    pub lead: String,
    pub roles: Vec<SessionRole>,
}

impl SessionRoles {
    /// The approved harness's, in `proposal`.
    pub fn of(proposal: &Proposal) -> Self {
        let Some(workflow) = &proposal.strategy.workflow else {
            return Self {
                lead: LEAD.to_string(),
                roles: Vec::new(),
            };
        };
        let lead = (workflow.roles.iter())
            .find(|r| r.execution == Execution::Lead)
            .map_or(LEAD.to_string(), |r| r.id.clone());
        let roles = (workflow.roles.iter())
            .filter(|r| r.execution == Execution::SeparateSession)
            .map(|r| SessionRole {
                stem: r.id.clone(),
                title: roles::title(&r.id),
                program: (r.preferred_providers.iter())
                    .find_map(|p| crate::ask::Cli::from_setting(p).map(|c| c.program()))
                    .unwrap_or(""),
            })
            .collect();
        Self { lead, roles }
    }

    /// The roles by file name, with the agent each prefers: "reviewer (codex), designer".
    pub fn listed(&self) -> String {
        (self.roles.iter())
            .map(|r| match r.program {
                "" => r.stem.clone(),
                program => format!("{} ({program})", r.stem),
            })
            .collect::<Vec<_>>()
            .join(", ")
    }

    /// Whether `role` may be given with `--role`: one of these, never the lead's. What's
    /// refused says which may.
    pub fn check(&self, role: &str) -> Result<(), String> {
        if role == self.lead {
            return Err(format!(
                "{role} is this harness's lead, which only Cellix starts, from Manage harness or \
                 Start the lead: a role is a label, and naming it gives no agent the lead's part"
            ));
        }
        if self.roles.iter().any(|r| r.stem == role) {
            return Ok(());
        }
        Err(match self.roles.is_empty() {
            true => {
                format!("this workspace's harness has no role {role}, and no roles but its lead")
            }
            false => format!(
                "this workspace's harness has no role {role}: its roles are {}",
                self.listed()
            ),
        })
    }
}

/// The roles of `root`'s approved harness; None where none is approved, or its record can't
/// be used.
pub fn session_roles(root: &Path) -> Option<SessionRoles> {
    let history = History::read(root).ok()?;
    let head = history.head()?.to_string();
    let revision = history.revision(&head).ok()?;
    Some(SessionRoles::of(&revision.proposal))
}

/// The words a role of `root`'s approved harness starts with, as Team's Open gives them: its
/// file's, the person's where they changed it, put right where approval wrote them before.
/// None for the lead, which `first_turn` starts, or a role the harness hasn't.
pub fn role_words(root: &Path, stem: &str) -> Option<String> {
    let history = History::read(root).ok()?;
    let head = history.head()?.to_string();
    let approved = history.revision(&head).ok()?;
    let roles = SessionRoles::of(&approved.proposal);
    roles.roles.iter().find(|r| r.stem == stem)?;
    let lead = leadership::status(history.coordination())
        .lead
        .map(str::to_owned)
        .or_else(|| approved.proposal.strategy.preferred_lead.clone());
    let written = files(&approved.proposal, &head, lead.as_deref())
        .into_iter()
        .find(|(s, _)| s == stem)?
        .1;
    let path = roles::project_folder(root).join(format!("{stem}.md"));
    let text = std::fs::read_to_string(&path).unwrap_or(written);
    let role = roles::Role::parse(stem, &text, roles::Source::Project);
    Some(prompt_first(
        role.prompt.trim(),
        false,
        &approved.proposal,
        &head,
    ))
}

/// What the lead is told of starting the other roles, where the harness has any: with their
/// role named, so Manage harness and Give know them whoever started them. Told on every start
/// of the lead, so a lead approved before is told it too, with no approval again (#198).
fn starting_roles(proposal: &Proposal) -> String {
    let roles = SessionRoles::of(proposal);
    let Some(first) = roles.roles.first() else {
        return String::new();
    };
    let agent = match first.program {
        "" => "claude",
        program => program,
    };
    format!(
        "\n\nTo start one of this harness's roles that isn't open, name it with --role: \
         `cellix agent run --role {stem} {agent}` starts it with its role's words, and Manage \
         harness and Give then show it as that role. Its roles: {}.",
        roles.listed(),
        stem = first.stem,
    )
}

/// The lead's first turn from its role file's text.
fn first_turn_of(stem: &str, text: &str, proposal: &Proposal, revision: &str) -> String {
    let role = roles::Role::parse(stem, text, roles::Source::Project);
    // Its words, put right where approval wrote them before: a lead told to wait for pinned
    // work to be assigned sat waiting (13 December 2026).
    let mut out = prompt_first(role.prompt.trim(), true, proposal, revision);
    out.push_str(
        "\n\nWhat's assigned to you already, if anything, `cellix harness native inbox` lists. \
         With nothing assigned and nothing typed to you yet, start nothing, as the person \
         chooses what's worked on: say briefly where the project stands and what you'd do \
         first, and ask the person what to work on: they can tell you here, or assign you a \
         to-do in Manage harness.",
    );
    out.push_str(&starting_roles(proposal));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What a harness's agents are told, as `harness/eval` gives it to the agents it runs:
    /// the role files of an independent review and of a single lead, and the lead's first
    /// turn, now (`prompts/current`) and as they were until 17 December 2026
    /// (`prompts/before`). They must match, so the eval measures the words agents get;
    /// `CELLIX_EVAL_WRITE=1` writes the current ones.
    #[test]
    fn the_eval_prompts_are_what_agents_are_told() {
        type Files = fn(&Proposal, &str, Option<&str>) -> Vec<(String, String)>;
        type FirstTurn<'a> = &'a dyn Fn(&str, &Proposal) -> String;
        let eval = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../harness/eval/prompts");
        let mut review = crate::harness::preview("OBJECTIVE", &[], &[], Some("claude")).unwrap();
        crate::harness::workflow::select(&mut review, "independent-review").unwrap();
        let single = crate::harness::preview("OBJECTIVE", &[], &[], Some("claude")).unwrap();
        let old_first = |text: &str, _: &Proposal| {
            let role = roles::Role::parse("lead", text, roles::Source::Project);
            format!(
                "{}\n\nStart now: run `cellix harness native inbox` and start on what's assigned \
                 to you there. With nothing there, say in two or three lines where the project \
                 stands and what you'd do first, and ask the person what to work on: they can \
                 tell you here, or assign you a to-do in Manage harness.",
                role.prompt.trim()
            )
        };
        let new_first =
            |text: &str, proposal: &Proposal| first_turn_of("lead", text, proposal, "REVISION");
        let conditions: [(&str, Files, FirstTurn); 2] = [
            ("before", before::files, &old_first),
            ("current", files, &new_first),
        ];
        for (condition, files, first) in conditions {
            let mut told: Vec<(String, String)> = files(&review, "REVISION", Some("claude"));
            let (_, lead) = files(&single, "REVISION", Some("claude")).remove(0);
            told.push(("single-lead".into(), lead.clone()));
            told.push(("first-turn-single".into(), first(&lead, &single)));
            let review_lead = told[0].1.clone();
            told.push(("first-turn-review".into(), first(&review_lead, &review)));
            let dir = eval.join(condition);
            let write = condition == "current" && std::env::var_os("CELLIX_EVAL_WRITE").is_some();
            for (stem, text) in told {
                let path = dir.join(format!("{stem}.md"));
                if write {
                    std::fs::create_dir_all(&dir).unwrap();
                    std::fs::write(&path, &text).unwrap();
                } else {
                    let on_disk = std::fs::read_to_string(&path).unwrap_or_default();
                    assert_eq!(
                        on_disk,
                        text,
                        "{} differs from what agents are told: CELLIX_EVAL_WRITE=1 writes the current ones",
                        path.display()
                    );
                }
            }
        }
    }

    /// The eval's bookkeeping (`harness/eval/test_run.py`): a run is rescored from the project
    /// its own model's run left, never Sonnet's for an Opus record (Codex's review of batch 3,
    /// 11), and a record naming a folder outside scratch never reaches scoring, which removes
    /// one in it (batch 4, 5).
    #[test]
    fn the_eval_rescores_each_run_from_its_own_folder() {
        let test = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../harness/eval/test_run.py");
        let out = std::process::Command::new("python3")
            .arg("-I")
            .arg("-B")
            .arg(&test)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
    }

    /// An independent review's lead and reviewer, each with its own stages and the agent its
    /// provider names; a single lead's one file. Neither holds a task. Each says how work
    /// reaches it and the one command that reports it done, and the lead isn't told to hand
    /// work on or have every change reviewed: when another session pays is its call, and a
    /// review is one check of finished work (to-do #123).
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
        let (_, reviewer) = &files[1];
        assert!(reviewer.contains("\nname: Reviewer\n"), "{reviewer}");
        assert!(
            reviewer.contains("description: does the harness's review\n"),
            "{reviewer}"
        );
        assert!(reviewer.contains("a session of your own"), "{reviewer}");
        for words in [
            "they type it to you here, or they assign you a to-do in Manage harness",
            "Don't wait for an assigned to-do when they've told you what to do",
            "Doing the work yourself is usually cheapest",
            "otherwise an open to-do waits for them to give it out",
            "Your own subagents are fine",
            "`cellix agent send NAME",
            "Check finished work once, against its criteria",
            "For a large or risky change",
            "have it read by someone who didn't write it",
            "isn't needed for every change",
            "To-dos are optional",
            "`cellix harness pin N abc123`",
            "`cellix harness done N --summary",
            "`cellix harness report \"what's wrong\"`",
        ] {
            assert!(lead.contains(words), "{words:?} missing:\n{lead}");
        }
        // What the harness held agents to before, and no more.
        for words in [
            "Have the reviewer review what you change",
            "Don't start helpers of your own",
            "Don't do those steps yourself",
            "at once:",
            "native pull",
            "Take no work that isn't assigned",
        ] {
            assert!(!lead.contains(words), "{words:?} still there:\n{lead}");
            assert!(
                !reviewer.contains(words),
                "{words:?} still there:\n{reviewer}"
            );
        }
        assert!(!reviewer.contains("harness pin"), "{reviewer}");
        for words in [
            "the lead sends it here",
            "the person types it to you",
            "a to-do is assigned to you in the harness",
            "Don't wait for an assigned to-do",
            "`cellix harness done N --summary",
            "`cellix harness report",
        ] {
            assert!(reviewer.contains(words), "{words:?} missing:\n{reviewer}");
        }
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

        // A lone lead isn't told of a reviewer it hasn't got.
        let single = crate::harness::preview("Ship it", &[], &[], None).unwrap();
        let files = super::files(&single, "def456", None);
        assert_eq!(files.len(), 1);
        assert!(
            files[0]
                .1
                .starts_with("---\ndescription: leads the approved harness\n")
        );
        assert!(files[0].1.contains("no other roles: you do its work"));
        assert!(!files[0].1.contains("reviewer"), "{}", files[0].1);
        // A risky change is still read fresh, by a subagent of its own.
        assert!(
            files[0]
                .1
                .contains("a subagent of your own reading the change fresh")
        );
    }

    /// Science asks for an independent review: the lead is told to send finished work to the
    /// reviewer once and how many rounds of fixes before it stops and tells the person.
    #[test]
    fn a_contract_that_asks_for_independent_review_has_it_once_on_finished_work() {
        let mut proposal = crate::harness::preview(
            "Check the uplift",
            &["science"],
            &["A held-out result"],
            Some("claude"),
        )
        .unwrap();
        crate::harness::workflow::select(&mut proposal, "independent-review").unwrap();
        let (_, lead) = &files(&proposal, "abc123", Some("claude"))[0];
        for words in [
            "The contract asks for an independent review (Record independent scientific and reproducibility findings.)",
            "Once the work is finished and checked, send it to the reviewer once",
            "after two rounds, stop and tell the person what's still open",
        ] {
            assert!(lead.contains(words), "{words:?} missing:\n{lead}");
        }
        assert!(!lead.contains("isn't needed for every change"), "{lead}");
    }

    /// A role file approval wrote before keeps its file, but a session started with it is
    /// told the words of now in place of the old: those of 13 to 17 December 2026 (review
    /// every change, leave steps to the roles, five commands in order), the lead's "pin and
    /// wait" before them, another role's "take no work that isn't assigned to you". One the
    /// person changed is told how work goes now after its own words, and one already new is
    /// left alone.
    #[test]
    fn a_role_written_before_is_told_how_work_starts_now() {
        let mut proposal = crate::harness::preview("Ship it", &[], &[], Some("claude")).unwrap();
        crate::harness::workflow::select(&mut proposal, "independent-review").unwrap();
        for (stem, old) in before::files(&proposal, "abc123", Some("claude")) {
            let is_lead = stem == "lead";
            let body = roles::Role::parse(&stem, &old, roles::Source::Project).prompt;
            let told = prompt_first(&body, is_lead, &proposal, "abc123");
            assert!(told.contains("revision abc123"), "{told}");
            assert!(told.contains("`cellix harness done N --summary"), "{told}");
            for gone in [
                "Have the reviewer review what you change",
                "Don't start helpers of your own",
                "native pull",
                "Start on any of them at once",
                "This replaces",
            ] {
                assert!(!told.contains(gone), "{gone:?} still told:\n{told}");
            }
        }
        let old_lead = format!(
            "You are the project lead.\n\nTo take the work assigned to you:\n\n1. Run inbox.\n\n{}\n",
            pinned_and_waited("abc123")
        );
        let told = prompt_first(&old_lead, true, &proposal, "abc123");
        assert!(told.starts_with("You are the project lead."), "{told}");
        assert!(
            told.contains(&lead_words("abc123").trim_end()[..80]),
            "{told}"
        );
        assert!(told.contains("`cellix harness done N"), "{told}");
        assert!(!told.contains("Take no work that isn't assigned"), "{told}");
        assert!(
            !told.contains("This replaces"),
            "put right in place: {told}"
        );
        let old_role = format!("You are the reviewer role.\n\n{WAITED}\n");
        let told = prompt_first(&old_role, false, &proposal, "abc123");
        assert!(told.contains("the lead sends it here"), "{told}");
        assert!(!told.contains("Take no work that isn't assigned"), "{told}");
        // The person's own words stay, with how work goes now after them.
        let theirs = "You lead. Only take assigned work.";
        let told = prompt_first(theirs, true, &proposal, "abc123");
        assert!(told.starts_with(theirs), "{told}");
        assert!(told.contains("they type it to you here"), "{told}");
        assert!(told.contains("`cellix harness done N"), "{told}");
        assert!(told.ends_with("or to leave work to other roles."), "{told}");
        // New words are told as they are.
        let review = Review::of(&proposal);
        let new = text(None, &[], "abc123", None, true, &review);
        assert_eq!(prompt_first(&new, true, &proposal, "abc123"), new);
    }

    /// Taking the harness off takes the role files approval wrote, now or as it wrote them
    /// until 17 December 2026, and leaves one the person changed.
    #[test]
    fn role_files_written_before_still_count_as_approvals() {
        let home = tempfile::tempdir().unwrap();
        let home_path = dunce::canonicalize(home.path()).unwrap();
        crate::settings::TEST_HOME.with(|h| *h.borrow_mut() = Some(home_path));
        let dir = tempfile::tempdir().unwrap();
        let root = dunce::canonicalize(dir.path()).unwrap().join("scale");
        std::fs::create_dir(&root).unwrap();
        let mut proposal = crate::harness::preview(
            "Check the scale",
            &["engineering"],
            &["A passing check"],
            Some("claude"),
        )
        .unwrap();
        crate::harness::workflow::select(&mut proposal, "independent-review").unwrap();
        crate::harness::save(&root, &proposal).unwrap();
        let history = History::read(&root).unwrap();
        let revision = crate::harness_setup::activate(&root, &history, proposal).unwrap();
        let history = History::read(&root).unwrap();
        let approved = &history.revision(&revision).unwrap().proposal;
        let folder = roles::project_folder(&root);
        std::fs::create_dir_all(&folder).unwrap();
        // The lead's as approval wrote it before; the reviewer's changed by the person.
        let old = before::files(approved, &revision, Some("claude"));
        std::fs::write(folder.join("lead.md"), &old[0].1).unwrap();
        std::fs::write(folder.join("reviewer.md"), format!("{}\nMine.\n", old[1].1)).unwrap();
        assert_eq!(unchanged(&root, &history), [folder.join("lead.md")]);
        // As approval writes it now, too.
        std::fs::write(
            folder.join("lead.md"),
            &files(approved, &revision, Some("claude"))[0].1,
        )
        .unwrap();
        assert_eq!(unchanged(&root, &history), [folder.join("lead.md")]);
    }
}
