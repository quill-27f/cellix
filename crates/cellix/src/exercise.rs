//! A local exercise in reviewing a document: a methods section an agent has changed the
//! reported sample size in, the table it cites, the reviewer's comment on the changed
//! sentence, and a prepared agent reply that proposes the correction. "Help: Try a Document
//! Review" makes it fresh under the person's cache and opens it as a workspace, so the whole
//! way — the passage, the evidence, the correction and the to-do — can be walked with no
//! agent or provider.
//!
//! The reply is written with the comment rather than arriving after an Ask: the exercise has
//! no agent to ask, and what it teaches is the rest of the way. Its comment stays unresolved,
//! so a reviewer who quits and reopens the workspace comes back to it.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use cellix_review::threads::{Reply, Thread};

/// The comment the exercise's workspace opens at.
const THREAD: u32 = 1;

/// The sentence the agent changed, as it stands in the methods section.
const SENTENCE: &str = "The study sampled 24 plots after the recount.";
/// What the agent proposes: the table's count, kept in the sentence's words.
const REWRITE: &str = "The study sampled 36 plots after the recount.";

const METHODS: &str = "\
# Methods

## Sampling

We measured each plot before the spring tide and again after it, and kept the pairs that
both passes covered.
The study sampled 24 plots after the recount.
Samples were frozen at −20 °C and read within 48 hours.

The counts by station are in [Table 1](table-1.md).

## Analysis

We fitted a mixed model with a random intercept for the station.
";

const TABLE: &str = "\
# Table 1

| Station | Plots | Pairs kept |
|---|---|---|
| North | 18 | 18 |
| South | 18 | 18 |
| Total | 36 | 36 |
";

/// Where the exercise is made: under the person's cache, fresh each time it's asked for.
pub fn folder() -> Option<PathBuf> {
    let var = |name: &str| std::env::var_os(name).map(PathBuf::from);
    let cache = var("XDG_CACHE_HOME").or_else(|| var("HOME").map(|home| home.join(".cache")))?;
    Some(cache.join("cellix").join("try-review"))
}

/// The comment a workspace made by the exercise opens at, from its mark.
pub fn marker(root: &Path) -> Option<u32> {
    let text = fs::read_to_string(root.join(".cellix").join("exercise.json")).ok()?;
    let mark: serde_json::Value = serde_json::from_str(&text).ok()?;
    let thread = mark.get("thread")?.as_u64()?;
    u32::try_from(thread).ok()
}

/// Makes the exercise at `at`, replacing whatever was there.
pub fn create(at: &Path) -> io::Result<()> {
    if at.exists() {
        fs::remove_dir_all(at)?;
    }
    crate::private::folder(at)?;
    crate::private::folder(&at.join(".cellix"))?;
    crate::private::write(&at.join("methods.md"), METHODS.as_bytes())?;
    crate::private::write(&at.join("table-1.md"), TABLE.as_bytes())?;
    let line = METHODS
        .lines()
        .position(|line| line.contains(SENTENCE))
        .map_or(1, |at| at + 1);
    let thread = Thread {
        id: THREAD,
        file: "methods.md".to_string(),
        line,
        quote: SENTENCE.to_string(),
        text: "The table counts 36 plots and this says 24. Should this be 36 after the \
               recount?"
            .to_string(),
        replies: vec![Reply::new("Claude", format!("Rewrite: {REWRITE}"))],
        ..Thread::default()
    };
    cellix_review::threads::save(at, &[thread]).map_err(io::Error::other)?;
    // The turn the comment was made in, as the agent's hooks would have logged it: the
    // reviewer's decision on its rewrite is kept in the task's history, under this turn.
    let prompt = cellix_review::tasks::Event::Prompt {
        at: cellix_review::tasks::now().saturating_sub(10 * 60 * 1000),
        session: "exercise".to_string(),
        agent: "Claude".to_string(),
        text: "Check the methods section against the table it cites.".to_string(),
        commit: None,
        threads: 0,
        attempt: None,
    };
    cellix_review::tasks::record(at, &prompt)?;
    crate::private::write(
        &at.join(".cellix").join("exercise.json"),
        format!("{{\"thread\": {THREAD}}}\n").as_bytes(),
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The exercise is a workspace a reviewer can walk: the methods section, the table it
    /// cites, the changed sentence quoted by a comment, and Claude's prepared correction.
    #[test]
    fn the_exercise_holds_the_sentence_its_table_and_the_prepared_reply() {
        let dir = tempfile::tempdir().unwrap();
        create(dir.path()).unwrap();
        let methods = fs::read_to_string(dir.path().join("methods.md")).unwrap();
        assert!(methods.contains(SENTENCE), "{methods}");
        assert!(methods.contains("(table-1.md)"), "its cited table");
        assert_eq!(marker(dir.path()), Some(THREAD));
        let threads = cellix_review::threads::load(dir.path()).unwrap();
        let thread = threads.iter().find(|t| t.id == THREAD).unwrap();
        assert!(
            methods
                .lines()
                .nth(thread.line - 1)
                .unwrap()
                .contains(SENTENCE)
        );
        assert_eq!(thread.quote, SENTENCE);
        assert!(
            thread
                .replies
                .iter()
                .any(|reply| reply.text == format!("Rewrite: {REWRITE}")),
            "{thread:?}"
        );
        // A table that disagrees with the sentence is the evidence the exercise turns on.
        let table = fs::read_to_string(dir.path().join("table-1.md")).unwrap();
        assert!(table.contains("36"), "{table}");
        // Its turn is there, holding the comment, so the reviewer's decision has a history.
        let tasks = cellix_review::tasks::tasks(&cellix_review::tasks::load(dir.path()), |_| None);
        let turn = tasks[0].turns().next().expect("its turn");
        assert!(turn.holds_thread(THREAD), "{turn:?}");
    }
}
