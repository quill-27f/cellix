//! What an agent reports wrong with its task or its setup, for the person: a file the task
//! needs that isn't there, a credential that fails, a tool that fails without saying why.
//! Until 17 December 2026 only the person could report trouble (a provider's incident); an
//! agent that hit a broken setup worked around it or said so in a reply that scrolled away,
//! and a workaround hides the problem from the person (Anthropic's "Unhobbling agent
//! harnesses": in unattended runs, give the agent a way to report its environment). A report
//! is words for the person, never an instruction: it changes no work, pin or approval.
use super::{History, invalid, update};
use serde::{Deserialize, Serialize};
use std::io;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

/// How many reports the record keeps: the newest, as an agent stuck in a loop could report
/// the same thing many times.
const KEPT: usize = 50;
/// How long a report may be: a few sentences, as the person reads it on Manage harness.
const LONGEST: usize = 2000;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Problem {
    /// Ordinal within the workspace's record, never reused, so the person clears this one.
    pub id: u64,
    /// The name the agent goes by here (`$CELLIX_NAME`), as it says it: not authenticated, as
    /// a report asks for nothing.
    pub by: String,
    /// The to-do it's about, by its number or id as the agent gave it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task: Option<String>,
    pub text: String,
    pub at_unix_s: u64,
    /// When the person cleared it; a cleared report stays in the record.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cleared_at_unix_s: Option<u64>,
}

fn now() -> io::Result<u64> {
    Ok(SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(io::Error::other)?
        .as_secs())
}

/// Words a report may hold: plain text, a line or a few, of a size the page can show.
fn check(text: &str) -> io::Result<String> {
    let text = text.trim();
    if text.is_empty() {
        return Err(invalid("say what's wrong"));
    }
    if text.len() > LONGEST {
        return Err(invalid(format!(
            "say it in {LONGEST} bytes or fewer, and put the rest in a file"
        )));
    }
    if text.chars().any(|c| c.is_control() && c != '\n') {
        return Err(invalid("a report is plain text"));
    }
    Ok(text.to_string())
}

impl History {
    /// The reports the person hasn't cleared, newest first.
    pub fn open_problems(&self) -> Vec<&Problem> {
        let mut open: Vec<&Problem> = (self.problems.iter())
            .filter(|p| p.cleared_at_unix_s.is_none())
            .collect();
        open.reverse();
        open
    }
}

pub(super) fn validate(history: &History) -> io::Result<()> {
    let mut last = 0;
    for problem in &history.problems {
        check(&problem.text)?;
        if problem.id <= last || problem.by.is_empty() || problem.by.len() > 128 {
            return Err(invalid("inconsistent problem reports"));
        }
        last = problem.id;
    }
    Ok(())
}

/// Records what `by` reports wrong, about `task` where it names one, for the person to see
/// in Manage harness. Needs an approved harness: that's where the person sees it.
pub fn report(root: &Path, by: &str, task: Option<&str>, text: &str) -> io::Result<Problem> {
    let text = check(text)?;
    let by = match by.trim() {
        "" => "An agent".to_string(),
        name => name.chars().filter(|c| !c.is_control()).take(128).collect(),
    };
    let task = task.map(|t| t.trim().chars().take(256).collect::<String>());
    let mut made = None;
    update(root, |history| {
        if history.head().is_none() {
            return Err(invalid(
                "this project has no approved harness, so there's nowhere to report it: tell the \
                 person in your reply",
            ));
        }
        let id = history.problems.last().map_or(1, |p| p.id + 1);
        let problem = Problem {
            id,
            by,
            task,
            text,
            at_unix_s: now()?,
            cleared_at_unix_s: None,
        };
        made = Some(problem.clone());
        history.problems.push(problem);
        if history.problems.len() > KEPT {
            let extra = history.problems.len() - KEPT;
            history.problems.drain(..extra);
        }
        history.schema_version = history.schema_version.max(13);
        Ok(true)
    })?;
    made.ok_or_else(|| invalid("the report wasn't recorded"))
}

/// The person has read report `id` and dealt with it.
pub fn clear(root: &Path, id: u64) -> io::Result<()> {
    update(root, |history| {
        let problem = (history.problems.iter_mut())
            .find(|p| p.id == id)
            .ok_or_else(|| invalid("that report is gone"))?;
        if problem.cleared_at_unix_s.is_some() {
            return Ok(false);
        }
        problem.cleared_at_unix_s = Some(now()?);
        Ok(true)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn approved() -> (tempfile::TempDir, tempfile::TempDir, std::path::PathBuf) {
        let home = tempfile::tempdir().unwrap();
        let home_path = dunce::canonicalize(home.path()).unwrap();
        crate::settings::TEST_HOME.with(|h| *h.borrow_mut() = Some(home_path));
        let dir = tempfile::tempdir().unwrap();
        let root = dunce::canonicalize(dir.path()).unwrap().join("shop");
        std::fs::create_dir(&root).unwrap();
        let proposal = crate::harness::preview(
            "Keep prices right",
            &["engineering"],
            &["Prices match finance's export"],
            Some("claude"),
        )
        .unwrap();
        crate::harness::save(&root, &proposal).unwrap();
        let history = History::read(&root).unwrap();
        crate::harness_setup::activate(&root, &history, proposal).unwrap();
        (home, dir, root)
    }

    /// An agent's report is kept for the person, newest first, until they clear it; one with
    /// nothing to say or past its size is refused, and the record keeps the newest fifty.
    #[test]
    fn an_agent_reports_what_stops_it_and_the_person_clears_it() {
        let (_home, _dir, root) = approved();
        let first = report(
            &root,
            "lead",
            Some("#3"),
            "data/prices-2026.csv isn't in the repository",
        )
        .unwrap();
        let second = report(&root, "", None, "`gh` says the token expired").unwrap();
        assert_eq!((first.id, second.id), (1, 2));
        assert_eq!(second.by, "An agent");
        let history = History::read(&root).unwrap();
        let open: Vec<u64> = history.open_problems().iter().map(|p| p.id).collect();
        assert_eq!(open, [2, 1]);
        assert_eq!(history.open_problems()[1].task.as_deref(), Some("#3"));
        clear(&root, 1).unwrap();
        let open: Vec<u64> = (History::read(&root).unwrap().open_problems().iter())
            .map(|p| p.id)
            .collect();
        assert_eq!(open, [2]);
        assert!(report(&root, "lead", None, "  ").is_err());
        assert!(report(&root, "lead", None, &"x".repeat(LONGEST + 1)).is_err());
        for n in 0..KEPT {
            report(&root, "lead", None, &format!("again {n}")).unwrap();
        }
        let history = History::read(&root).unwrap();
        assert_eq!(history.problems.len(), KEPT);
        assert_eq!(history.problems.last().unwrap().id, 2 + KEPT as u64);
    }

    /// With no harness approved there's no page to show it on, and the agent is told to say
    /// it in its reply.
    #[test]
    fn without_a_harness_a_report_says_to_tell_the_person() {
        let home = tempfile::tempdir().unwrap();
        let home_path = dunce::canonicalize(home.path()).unwrap();
        crate::settings::TEST_HOME.with(|h| *h.borrow_mut() = Some(home_path));
        let dir = tempfile::tempdir().unwrap();
        let root = dunce::canonicalize(dir.path()).unwrap();
        let why = report(&root, "lead", None, "missing file").unwrap_err();
        assert!(why.to_string().contains("tell the person"), "{why}");
    }
}
