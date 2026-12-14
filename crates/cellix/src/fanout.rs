//! An approved plan's steps given out to the harness's roles at once, apart from any screen.
//! A plan whose steps say which depend on which ("2. Write the tests. After step 1.") is read
//! into steps; those that wait on nothing go to free roles together, each to the role suited
//! to it, and the ones that wait go as what they wait on finishes. Cursor's Build in Parallel
//! runs a plan's independent steps together in the same way; Claude Code's agent teams unblock
//! a task as the tasks it depends on complete.
//!
//! How the roles work on them is the person's choice, per piece of work (`Mode`): as
//! subagents, each reporting only to the lead, or as a team, whose members message each other
//! through `cellix agent send`. Claude Code draws the same line: "Use subagents when you need
//! quick, focused workers that report back. Use agent teams when teammates need to share
//! findings, challenge each other, and coordinate on their own."
//!
//! The app holds the runs and types what each role is sent (`app::fanout`); here is what's
//! decided: the steps, who's free and suited, and the words.

use std::collections::BTreeSet;

/// How a piece of work's roles work together.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    /// Each role reports only to the lead, and doesn't message the others.
    #[default]
    Subagents,
    /// The roles message each other directly, and tell the lead when they're done.
    Team,
}

impl Mode {
    /// Its name on a choice.
    pub fn label(self) -> &'static str {
        match self {
            Mode::Subagents => "Subagents",
            Mode::Team => "Team",
        }
    }

    /// What choosing it changes, in a line.
    pub fn line(self) -> &'static str {
        match self {
            Mode::Subagents => "Each role reports only to the lead.",
            Mode::Team => "Roles message each other directly.",
        }
    }
}

/// A step of a plan, as it's numbered there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Step {
    pub number: u32,
    /// Its first line, without its number.
    pub title: String,
    /// Its first line and what follows it, up to the next step.
    pub text: String,
    /// The steps it waits on, by number.
    pub after: Vec<u32>,
    /// It says outright that it waits on nothing.
    pub independent: bool,
}

/// What a step's text says to wait on it: "after step 1", "depends on 2 and 3".
const WAITS: [&str; 14] = [
    "after",
    "depends on",
    "depend on",
    "dependent on",
    "waits on",
    "waits for",
    "wait for",
    "needs step",
    "needs steps",
    "requires step",
    "requires steps",
    "once step",
    "blocked by",
    "following step",
];

/// Words after a number that make it an amount, not a step: "after 2 minutes".
const AMOUNTS: [&str; 16] = [
    "minute", "minutes", "hour", "hours", "day", "days", "second", "seconds", "ms", "mb", "gb",
    "kb", "times", "percent", "%", "x",
];

/// What a step's text says to wait on nothing.
const ALONE: [&str; 6] = [
    "independent",
    "no dependencies",
    "depends on nothing",
    "doesn't depend",
    "does not depend",
    "in parallel",
];

/// The number and first words of a line that starts a step: a list item at the margin ("1.",
/// "2)"), or a heading ("## Step 3: …", "### 4. …").
fn step_start(line: &str) -> Option<(u32, String)> {
    let heading = line.starts_with('#');
    let rest = if heading {
        let rest = line.trim_start_matches('#');
        if !rest.starts_with(' ') {
            return None;
        }
        let rest = rest.trim_start();
        let lower = rest.to_lowercase();
        if lower.starts_with("step ") {
            rest[5..].trim_start()
        } else {
            rest
        }
    } else {
        // Only at the margin: an indented list is a part of the step above it.
        if line.starts_with(' ') || line.starts_with('\t') {
            return None;
        }
        line
    };
    let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
    if digits.is_empty() || digits.len() > 3 {
        return None;
    }
    let after = &rest[digits.len()..];
    let title = if heading {
        let mut after = after.trim_start();
        for mark in [".", ":", ")", "—", "–", "-"] {
            if let Some(rest) = after.strip_prefix(mark) {
                after = rest;
                break;
            }
        }
        after.trim()
    } else {
        let after = after
            .strip_prefix('.')
            .or_else(|| after.strip_prefix(')'))?;
        if !after.starts_with(' ') {
            return None;
        }
        after.trim()
    };
    let number = digits.parse().ok()?;
    Some((number, title.to_string()))
}

/// The numbers a list of them says, from the start of `text`: "1", "#2", "steps 1 and 3",
/// "1, 2 & 4", "2-4". Stops at the first word that isn't one of them; none where that word
/// makes them amounts ("2 minutes").
fn numbers(text: &str) -> Vec<u32> {
    let mut found = Vec::new();
    let mut rest = text.trim_start();
    loop {
        let before = rest;
        for word in ["steps", "step", "and", "&", ",", "+", "#", "/"] {
            if let Some(after) = rest.strip_prefix(word) {
                rest = after.trim_start();
            }
        }
        let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
        if !digits.is_empty() {
            let first: u32 = digits.parse().unwrap_or(0);
            rest = rest[digits.len()..].trim_start();
            // A range: "2-4", "2–4", "2 to 4".
            let mut range = None;
            for dash in ["-", "–", "to "] {
                if let Some(after) = rest.strip_prefix(dash) {
                    let after = after.trim_start();
                    let last: String = after.chars().take_while(char::is_ascii_digit).collect();
                    if let Ok(last) = last.parse::<u32>()
                        && last >= first
                        && last - first < 50
                    {
                        range = Some(last);
                        rest = after[last.to_string().len()..].trim_start();
                    }
                    break;
                }
            }
            found.extend(first..=range.unwrap_or(first));
            continue;
        }
        if rest == before {
            let next: String = rest
                .chars()
                .take_while(|c| c.is_alphanumeric() || *c == '%')
                .collect();
            if AMOUNTS.contains(&next.as_str()) {
                found.clear();
            }
            return found;
        }
    }
}

/// The steps a step's text says it waits on.
fn waits_on(text: &str) -> Vec<u32> {
    let lower = text.to_lowercase();
    let mut found = Vec::new();
    for phrase in WAITS {
        let mut from = 0;
        while let Some(at) = lower[from..].find(phrase) {
            let start = from + at;
            let end = start + phrase.len();
            from = end;
            // Whole words only: "thereafter" isn't "after".
            let before = lower[..start].chars().next_back();
            if before.is_some_and(char::is_alphanumeric) {
                continue;
            }
            if lower[end..]
                .chars()
                .next()
                .is_some_and(char::is_alphanumeric)
            {
                continue;
            }
            found.extend(numbers(&lower[end..]));
        }
    }
    found
}

/// The steps of a plan, in order: the run of numbered steps whose words say which waits on
/// which, where a plan has more than one numbered list. Empty where none says.
pub fn parse(plan: &str) -> Vec<Step> {
    let mut runs: Vec<Vec<Step>> = Vec::new();
    let mut open = false;
    let mut fenced = false;
    for line in plan.lines() {
        if line.trim_start().starts_with("```") {
            fenced = !fenced;
        }
        if fenced {
            if open && let Some(step) = runs.last_mut().and_then(|r| r.last_mut()) {
                step.text.push('\n');
                step.text.push_str(line);
            }
            continue;
        }
        if let Some((number, title)) = step_start(line) {
            // A number that doesn't follow on starts another list.
            let follows = runs
                .last()
                .and_then(|r| r.last())
                .is_some_and(|last| number > last.number);
            if !follows || !open {
                runs.push(Vec::new());
            }
            if let Some(run) = runs.last_mut() {
                run.push(Step {
                    number,
                    text: title.clone(),
                    title,
                    after: Vec::new(),
                    independent: false,
                });
            }
            open = true;
        } else if line.starts_with('#') {
            // A heading of its own ends the step above it, and the list.
            open = false;
        } else if open && let Some(step) = runs.last_mut().and_then(|r| r.last_mut()) {
            step.text.push('\n');
            step.text.push_str(line);
        }
    }
    for run in &mut runs {
        let known: BTreeSet<u32> = run.iter().map(|s| s.number).collect();
        for step in run.iter_mut() {
            let mut after: Vec<u32> = waits_on(&step.text)
                .into_iter()
                .filter(|n| *n != step.number && known.contains(n))
                .collect();
            after.sort_unstable();
            after.dedup();
            step.after = after;
            let lower = step.text.to_lowercase();
            step.independent = ALONE.iter().any(|w| lower.contains(w));
        }
    }
    runs.into_iter()
        .find(|run| ordered(run))
        .unwrap_or_default()
}

/// Whether steps say which depend on which, so they can go out apart: two or more, one at
/// least saying what it waits on or that it waits on nothing, and none waiting on itself
/// through others.
pub fn ordered(steps: &[Step]) -> bool {
    if steps.len() < 2 || !steps.iter().any(|s| !s.after.is_empty() || s.independent) {
        return false;
    }
    // Every step can be reached by finishing those it waits on first.
    let mut done: BTreeSet<u32> = BTreeSet::new();
    loop {
        let next: Vec<u32> = steps
            .iter()
            .filter(|s| !done.contains(&s.number) && s.after.iter().all(|a| done.contains(a)))
            .map(|s| s.number)
            .collect();
        if next.is_empty() {
            return done.len() == steps.len();
        }
        done.extend(next);
    }
}

/// A role open in a tab that can take a step.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Role {
    /// The name other agents reach its session by.
    pub name: String,
    /// What the person calls it: "Reviewer", "Tester".
    pub title: String,
    /// What it does, in words a step about it would use: its stages, and its name's root.
    pub words: Vec<String>,
}

impl Role {
    pub fn new(name: &str, title: &str, stages: &[String]) -> Self {
        let lower = title.to_lowercase();
        let mut words: Vec<String> = stages.iter().map(|s| s.to_lowercase()).collect();
        for word in lower.split_whitespace() {
            // "reviewer" → "review", "tester" → "test", "designer" → "design".
            let root = ["er", "or", "ist"]
                .iter()
                .find_map(|end| word.strip_suffix(end).filter(|r| r.len() >= 3))
                .unwrap_or(word);
            words.push(root.to_string());
        }
        words.sort();
        words.dedup();
        Self {
            name: name.to_string(),
            title: title.to_string(),
            words,
        }
    }

    /// The role that reviews, which takes other work only when nobody else is free.
    fn reviews(&self) -> bool {
        self.words.iter().any(|w| w == "review")
    }

    /// The tab, as the person knows it.
    pub fn tab(&self) -> String {
        format!("the {} tab", self.title)
    }
}

/// Whether `word` starts a word of `text`: "test" in "tests" and "testing".
fn has_word(text: &str, word: &str) -> bool {
    let mut from = 0;
    while let Some(at) = text[from..].find(word) {
        let start = from + at;
        if !text[..start]
            .chars()
            .next_back()
            .is_some_and(char::is_alphanumeric)
        {
            return true;
        }
        from = start + word.len();
    }
    false
}

/// Whether `word` is a whole word of `text`: "Tester" in "(Tester)", not in "Testers".
fn whole_word(text: &str, word: &str) -> bool {
    let mut from = 0;
    while let Some(at) = text[from..].find(word) {
        let start = from + at;
        let end = start + word.len();
        let before = text[..start].chars().next_back();
        let after = text[end..].chars().next();
        if !before.is_some_and(char::is_alphanumeric) && !after.is_some_and(char::is_alphanumeric) {
            return true;
        }
        from = end;
    }
    false
}

/// How well `role` suits `step`: 3 named in it, 2 doing what it's about, 1 any other role,
/// and 0 the reviewer for work that isn't reviewing.
fn suits(step: &Step, role: &Role) -> u8 {
    let text = step.text.to_lowercase();
    if whole_word(&text, &role.title.to_lowercase()) {
        return 3;
    }
    if role
        .words
        .iter()
        .any(|w| w.len() >= 3 && has_word(&text, w))
    {
        return 2;
    }
    if role.reviews() { 0 } else { 1 }
}

/// Where a step is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum State {
    /// Waiting on other steps, or on a free role.
    Waiting,
    /// Its words on their way into the role's tab.
    Sending(Role),
    /// The role has it: `turns` is how many turns it had finished as it was given it.
    Held {
        role: Role,
        turns: u64,
    },
    Done(Role),
    /// Its role stopped on an error.
    Stopped(Role),
}

/// A plan given out: its steps, where each is, and how its roles work together.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Run {
    /// Where the approved plan is kept, for the roles to read it whole.
    pub plan: String,
    pub mode: Mode,
    pub steps: Vec<Step>,
    pub states: Vec<State>,
}

/// Numbers in words: "2", "2 and 3", "1, 2 and 4".
pub fn listed(numbers: &[u32]) -> String {
    let words: Vec<String> = numbers.iter().map(u32::to_string).collect();
    match words.as_slice() {
        [] => String::new(),
        [one] => one.clone(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}

/// What the person reads as steps start: "Steps 2 and 3 started together: they don't depend
/// on each other."
pub fn together(numbers: &[u32]) -> String {
    match numbers {
        [] => String::new(),
        [one] => format!("Step {one} started."),
        many => format!(
            "Steps {} started together: they don't depend on each other.",
            listed(many)
        ),
    }
}

impl Run {
    pub fn new(plan: String, mode: Mode, steps: Vec<Step>) -> Self {
        let states = vec![State::Waiting; steps.len()];
        Self {
            plan,
            mode,
            steps,
            states,
        }
    }

    fn done(&self, number: u32) -> bool {
        self.steps
            .iter()
            .zip(&self.states)
            .any(|(s, state)| s.number == number && matches!(state, State::Done(_)))
    }

    /// The steps that can go out now: waiting, and what they wait on done.
    pub fn ready(&self) -> Vec<usize> {
        (self.steps.iter().zip(&self.states).enumerate())
            .filter(|(_, (step, state))| {
                **state == State::Waiting && step.after.iter().all(|a| self.done(*a))
            })
            .map(|(i, _)| i)
            .collect()
    }

    /// Every step done.
    pub fn finished(&self) -> bool {
        self.states.iter().all(|s| matches!(s, State::Done(_)))
    }

    /// Whether any step is still out or waiting: a run with a stopped step and nothing else
    /// to do is over too.
    pub fn going(&self) -> bool {
        self.states
            .iter()
            .any(|s| matches!(s, State::Sending(_) | State::Held { .. }))
            || !self.ready().is_empty()
    }

    /// Which free role takes which ready step: a step suited to a role (named in it, or about
    /// what it does) goes only to that kind of role, waiting while it's busy; any other step
    /// goes to whichever free role suits it best, the reviewer last. Each role takes one.
    /// Given as (step, index into `free`).
    pub fn pick(&self, open: &[Role], free: &[Role]) -> Vec<(usize, usize)> {
        let ready = self.ready();
        let best = |step: &Step| open.iter().map(|r| suits(step, r)).max().unwrap_or(0);
        // The steps for a role of their own first, so a general step doesn't take it.
        let (suited, general): (Vec<usize>, Vec<usize>) =
            ready.into_iter().partition(|i| best(&self.steps[*i]) >= 2);
        let mut taken: Vec<bool> = vec![false; free.len()];
        let mut picked = Vec::new();
        for i in suited {
            let step = &self.steps[i];
            let want = best(step);
            let found = (free.iter().enumerate())
                .filter(|(f, r)| !taken[*f] && suits(step, r) >= 2.min(want))
                .max_by_key(|(f, r)| (suits(step, r), std::cmp::Reverse(*f)));
            if let Some((f, _)) = found {
                taken[f] = true;
                picked.push((i, f));
            }
        }
        for i in general {
            let step = &self.steps[i];
            let found = (free.iter().enumerate())
                .filter(|(f, _)| !taken[*f])
                .max_by_key(|(f, r)| (suits(step, r), std::cmp::Reverse(*f)));
            if let Some((f, _)) = found {
                taken[f] = true;
                picked.push((i, f));
            }
        }
        picked.sort_unstable();
        picked
    }

    /// The roles holding a step of this run, or having it on its way to them.
    pub fn holders(&self) -> Vec<(u32, &Role)> {
        (self.steps.iter().zip(&self.states))
            .filter_map(|(step, state)| match state {
                State::Sending(role) | State::Held { role, .. } => Some((step.number, role)),
                _ => None,
            })
            .collect()
    }

    /// The role holding step `number`, or that had it last.
    fn role_of(&self, number: u32) -> Option<&Role> {
        let at = self.steps.iter().position(|s| s.number == number)?;
        match &self.states[at] {
            State::Sending(role)
            | State::Held { role, .. }
            | State::Done(role)
            | State::Stopped(role) => Some(role),
            State::Waiting => None,
        }
    }

    /// The steps out with a role, by number.
    pub fn out(&self) -> Vec<u32> {
        self.holders().into_iter().map(|(n, _)| n).collect()
    }

    /// Where each step is, a line each, in the plan's order, as Manage harness lists them:
    /// "Step 1 · Tester tab", "Step 2 · waits on 1", "Step 3 · done".
    pub fn lines(&self) -> Vec<String> {
        if self.finished() {
            return vec![format!("All {} steps done", self.steps.len())];
        }
        (self.steps.iter().zip(&self.states))
            .map(|(step, state)| {
                let n = step.number;
                match state {
                    State::Sending(role) | State::Held { role, .. } => {
                        format!("Step {n} · {} tab", role.title)
                    }
                    State::Done(_) => format!("Step {n} · done"),
                    State::Stopped(role) => format!("Step {n} · stopped in the {} tab", role.title),
                    State::Waiting => {
                        let open: Vec<u32> = (step.after.iter().copied())
                            .filter(|a| !self.done(*a))
                            .collect();
                        if open.is_empty() {
                            format!("Step {n} · waits for a free role")
                        } else {
                            format!("Step {n} · waits on {}", listed(&open))
                        }
                    }
                }
            })
            .collect()
    }

    /// The tab holding step `number`, as the person knows it.
    pub fn tab_of(&self, number: u32) -> String {
        self.role_of(number)
            .map_or_else(|| "no tab yet".into(), Role::tab)
    }

    /// The role holding step `number`, as agents reach it: "codex-1 (Tester)".
    pub fn name_of(&self, number: u32) -> String {
        self.role_of(number).map_or_else(
            || "nobody yet".into(),
            |r| format!("{} ({})", r.name, r.title),
        )
    }

    /// Who has what, and what waits on what, in a line: "Step 1 with the Reviewer tab · step 3
    /// with the Tester tab · step 2 waits on 1".
    #[cfg(test)]
    pub fn status(&self) -> String {
        self.status_with(Role::tab)
    }

    /// The same for an agent, which reaches the roles by name: "step 1 with codex-1 (Tester)".
    pub fn status_by_name(&self) -> String {
        let line = self.status_with(|r| format!("{} ({})", r.name, r.title));
        let mut chars = line.chars();
        chars.next().map_or_else(String::new, |first| {
            first.to_lowercase().chain(chars).collect()
        })
    }

    fn status_with(&self, called: impl Fn(&Role) -> String) -> String {
        let mut parts: Vec<String> = Vec::new();
        for (step, state) in self.steps.iter().zip(&self.states) {
            let n = step.number;
            match state {
                State::Sending(role) | State::Held { role, .. } => {
                    parts.push(format!("step {n} with {}", called(role)));
                }
                State::Stopped(role) => parts.push(format!("step {n} stopped in {}", called(role))),
                _ => {}
            }
        }
        for (step, state) in self.steps.iter().zip(&self.states) {
            if *state != State::Waiting {
                continue;
            }
            let open: Vec<u32> = (step.after.iter().copied())
                .filter(|a| !self.done(*a))
                .collect();
            if open.is_empty() {
                parts.push(format!("step {} waits for a free role", step.number));
            } else {
                parts.push(format!("step {} waits on {}", step.number, listed(&open)));
            }
        }
        let done = self
            .states
            .iter()
            .filter(|s| matches!(s, State::Done(_)))
            .count();
        if done > 0 {
            parts.push(format!("{done} of {} done", self.steps.len()));
        }
        let mut line = parts.join(" · ");
        if let Some(first) = line.get(..1) {
            line = first.to_uppercase() + &line[1..];
        }
        line
    }

    /// What a role is sent with its step: the step, where the whole plan is, and how it works
    /// with the others, as the person chose.
    pub fn brief(&self, i: usize, lead: Option<&str>) -> String {
        let step = &self.steps[i];
        let others: Vec<String> = self
            .holders()
            .into_iter()
            .filter(|(n, _)| *n != step.number)
            .map(|(n, r)| format!("step {n} is with {} ({})", r.name, r.title))
            .collect();
        let mut text = format!(
            "Step {} of the plan the person approved is yours: start on it now. The whole plan \
             is in {}. Your step:\n\n{}\n\n",
            step.number,
            self.plan,
            step.text.trim()
        );
        match self.mode {
            Mode::Subagents => {
                let to = lead.map_or_else(
                    || "the person".to_string(),
                    |lead| format!("the lead ({lead})"),
                );
                text.push_str(&format!(
                    "Run as subagents: report only to {to}, and don't message the other roles. \
                     Do only your step. When it's done, end your turn with a short report of \
                     what you did: Cellix tells {to}."
                ));
            }
            Mode::Team => {
                let team = if others.is_empty() {
                    "Nobody else holds a step yet; Cellix tells you as others start.".to_string()
                } else {
                    format!("{}.", others.join(", "))
                };
                text.push_str(&format!(
                    "Run as a team: {team} Message them directly with `cellix agent send NAME \
                     \"…\"` where your work touches theirs, and answer what they send you. Do \
                     only your step. When it's done, end your turn with a short report of what \
                     you did: Cellix tells the lead."
                ));
            }
        }
        text
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PLAN: &str = "# Plan: CSV export\n\n\
        Why: people want their invoices in a spreadsheet.\n\n\
        ## Steps\n\n\
        1. Add the export in src/export.rs.\n\
        2. Write the tests for it. After step 1.\n   Cover an empty ledger.\n\
        3. Update the README's usage section.\n\
        4. Review the whole change. Depends on 2 and 3.\n\n\
        ## Risks\n\n1. A big ledger is slow.\n";

    #[test]
    fn a_plan_says_its_steps_and_what_each_waits_on() {
        let steps = parse(PLAN);
        let found: Vec<(u32, &str, Vec<u32>)> = steps
            .iter()
            .map(|s| (s.number, s.title.as_str(), s.after.clone()))
            .collect();
        assert_eq!(
            found,
            vec![
                (1, "Add the export in src/export.rs.", vec![]),
                (2, "Write the tests for it. After step 1.", vec![1]),
                (3, "Update the README's usage section.", vec![]),
                (
                    4,
                    "Review the whole change. Depends on 2 and 3.",
                    vec![2, 3]
                ),
            ]
        );
        assert!(
            steps[1].text.contains("Cover an empty ledger"),
            "{:?}",
            steps[1]
        );
        assert!(
            !steps[3].text.contains("Risks"),
            "the heading ends the step"
        );
        // Headings and other ways of saying it.
        let headed = parse(
            "## Step 1: Schema\n\nAdd the table.\n\n## Step 2: API\n\nNeeds steps 1.\n\n\
             ## Step 3 — Docs\n\nIndependent of the others.\n",
        );
        let after: Vec<Vec<u32>> = headed.iter().map(|s| s.after.clone()).collect();
        assert_eq!(after, vec![vec![], vec![1], vec![]]);
        assert!(headed[2].independent);
        assert_eq!(numbers(" steps 1-3, #5 and 7 then"), vec![1, 2, 3, 5, 7]);
        assert!(waits_on("Retry after 2 minutes.").is_empty());
        assert!(waits_on("Thereafter 2.").is_empty());
    }

    #[test]
    fn a_plan_that_says_nothing_of_order_or_goes_round_is_not_given_out() {
        assert!(parse("1. One thing.\n2. Another.\n").is_empty());
        assert!(parse("1. A. After 2.\n2. B. After 1.\n").is_empty());
        assert!(parse("Just a paragraph, after 1 and 2.\n").is_empty());
        assert!(parse("1. Only one step, after nothing.\n").is_empty());
    }

    fn roles() -> Vec<Role> {
        vec![
            Role::new("codex-1", "Reviewer", &["review".into()]),
            Role::new("codex-2", "Tester", &[]),
            Role::new("claude-2", "Designer", &[]),
        ]
    }

    #[test]
    fn steps_that_wait_on_nothing_go_out_together_each_to_its_role() {
        let mut run = Run::new("plan.md".into(), Mode::Subagents, parse(PLAN));
        let open = roles();
        // 1 and 3 wait on nothing; the reviewer takes neither while others are free.
        let picked = run.pick(&open, &open);
        assert_eq!(picked, vec![(0, 1), (2, 2)]);
        for (i, f) in &picked {
            run.states[*i] = State::Held {
                role: open[*f].clone(),
                turns: 0,
            };
        }
        assert_eq!(
            run.status(),
            "Step 1 with the Tester tab · step 3 with the Designer tab · step 2 waits on 1 · \
             step 4 waits on 2 and 3"
        );
        // Step 1 done: 2 is about tests, and waits for the Tester, not the free reviewer.
        run.states[0] = State::Done(open[1].clone());
        let free = vec![open[0].clone()];
        assert_eq!(run.pick(&open, &free), vec![]);
        let free = vec![open[0].clone(), open[1].clone()];
        assert_eq!(run.pick(&open, &free), vec![(1, 1)]);
        // A step done twice over isn't given out again; a step given isn't waiting.
        run.states[1] = State::Sending(open[1].clone());
        assert!(run.ready().is_empty());
        run.states[1] = State::Done(open[1].clone());
        run.states[2] = State::Done(open[2].clone());
        // 4 is a review: it's the reviewer's.
        assert_eq!(run.pick(&open, &open), vec![(3, 0)]);
        run.states[3] = State::Done(open[0].clone());
        assert!(run.finished());
        assert_eq!(
            together(&[2, 3]),
            "Steps 2 and 3 started together: they don't depend on each other."
        );
    }

    #[test]
    fn what_a_role_is_sent_says_how_it_works_with_the_others() {
        let open = roles();
        let mut run = Run::new(".cellix/plans/001.md".into(), Mode::Subagents, parse(PLAN));
        run.states[0] = State::Held {
            role: open[1].clone(),
            turns: 0,
        };
        run.states[2] = State::Sending(open[2].clone());
        let sent = run.brief(2, Some("claude-1"));
        for words in [
            "Step 3 of the plan the person approved is yours",
            ".cellix/plans/001.md",
            "Update the README's usage section.",
            "report only to the lead (claude-1), and don't message the other roles",
        ] {
            assert!(sent.contains(words), "{words:?} missing: {sent}");
        }
        run.mode = Mode::Team;
        let sent = run.brief(2, Some("claude-1"));
        for words in [
            "Run as a team: step 1 is with codex-2 (Tester).",
            "cellix agent send NAME",
        ] {
            assert!(sent.contains(words), "{words:?} missing: {sent}");
        }
        assert!(!sent.contains("don't message"), "{sent}");
    }
}
