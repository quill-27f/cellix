//! The Task page: one piece of agent work as a timeline you can step through and act on. Its
//! plan with every version and how it was answered, each prompt with when and which agent,
//! what each turn changed, the tests run during it and the comments made on it. What a task is
//! comes from `cellix_review::tasks`; this only shows it.
//!
//! Drawn by `cellix_components::agent_task`, so a state window draws it the same (#115); the
//! log, git and the transcripts are read here.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::Receiver;

use cellix_review::tasks;
use cellix_review::{changed_between, changed_since, numstat, numstat_between};

pub use cellix_components::agent_task::*;

/// The Task page, which stands where the file would: its `View`, and where it reads it from.
pub struct TaskPage {
    view: View,
    root: PathBuf,
    /// When the log was read.
    seen: Option<tasks::Changed>,
    /// Which prompts it had then.
    history: u64,
    /// What each turn changed, read off the main thread.
    reading: Option<Receiver<HashMap<String, Vec<Changed>>>>,
    /// A session's prompts with how full its context was, read off the main thread.
    reading_context: Option<Receiver<(String, Prompts)>>,
    /// Goes up as what the page reads changes.
    version: u64,
}

impl std::ops::Deref for TaskPage {
    type Target = View;

    fn deref(&self) -> &View {
        &self.view
    }
}

impl std::ops::DerefMut for TaskPage {
    fn deref_mut(&mut self) -> &mut View {
        &mut self.view
    }
}

impl TaskPage {
    pub fn new(root: PathBuf) -> Self {
        let mut page = Self {
            view: View::default(),
            root,
            seen: None,
            history: 0,
            reading: None,
            reading_context: None,
            version: 0,
        };
        page.reload();
        page.show_latest();
        page
    }
    pub fn root(&self) -> &Path {
        &self.root
    }
    pub fn version(&self) -> u64 {
        self.version
    }
    /// Which prompts the history on the page has, to know another at a question's yes.
    pub fn history(&self) -> u64 {
        self.history
    }
    /// Reads the log again, keeping the task and step in view where they still are.
    pub fn reload(&mut self) {
        let keep = self.task().map(|t| (t.id.clone(), self.step));
        self.version += 1;
        self.seen = Some(tasks::changed(&self.root));
        self.in_git = (self.root.ancestors()).any(|folder| folder.join(".git").exists());
        self.log_behind = tasks::behind(&self.root);
        let events = tasks::load(&self.root);
        self.history = tasks::identity(&events);
        self.tasks = tasks::tasks(&events, tasks::plan_title);
        if let Some((id, step)) = keep {
            match self.tasks.iter().position(|t| t.id == id) {
                Some(index) => {
                    self.shown = index;
                    self.step = step.min(self.tasks[index].steps.len().saturating_sub(1));
                }
                None => self.show_latest(),
            }
        }
        self.read_changes_later();
        self.read_context_later();
    }
    /// Reads again what each turn changed, in the background.
    pub fn read_changes_later(&mut self) {
        let turns: Vec<(String, String, Option<String>)> = self
            .tasks
            .iter()
            .flat_map(|t| t.turns())
            .filter_map(|t| Some((turn_key(t), t.commit.clone()?, t.until.clone())))
            // A finished turn's changes never change, so they're read once.
            .filter(|(key, _, until)| until.is_none() || !self.changes.contains_key(key))
            .collect();
        if turns.is_empty() {
            return;
        }
        let root = self.root.clone();
        let (sender, receiver) = crate::wake::channel();
        self.reading = Some(receiver);
        std::thread::spawn(move || {
            let _ = sender.send(read_changes(&root, &turns));
        });
    }
    /// Takes in what changed, and reads the log again if an agent added to it. Says whether
    /// anything did.
    pub fn poll(&mut self) -> bool {
        let mut changed = false;
        if let Some(found) = self.reading.as_ref().and_then(|r| r.try_recv().ok()) {
            self.reading = None;
            self.changes.extend(found);
            changed = true;
        }
        if let Some((session, prompts)) = self
            .reading_context
            .as_ref()
            .and_then(|r| r.try_recv().ok())
        {
            self.reading_context = None;
            self.contexts.insert(session, prompts);
            changed = true;
        }
        self.version += u64::from(changed);
        changed | self.catch_up()
    }
    /// Reads the log again if it changed since, and says whether it had.
    pub fn catch_up(&mut self) -> bool {
        let changed = self.seen.as_ref() != Some(&tasks::changed(&self.root));
        if changed {
            self.reload();
        }
        changed
    }
    /// Reads, off the main thread, how full the shown task's agent's context was over each
    /// prompt, from the transcript the agent keeps. Read again each time, as it grows.
    pub fn read_context_later(&mut self) {
        let Some(task) = self.task() else {
            return;
        };
        if task.session.is_empty() || self.reading_context.is_some() {
            return;
        }
        let (agent, session) = (task.agent.clone(), task.session.clone());
        let (sender, receiver) = crate::wake::channel();
        self.reading_context = Some(receiver);
        std::thread::spawn(move || {
            let read = crate::transcript::find(&agent, &session)
                .and_then(|path| crate::transcript::read(&path).ok());
            let prompts = read.map_or_else(Vec::new, |t| {
                t.turns
                    .into_iter()
                    .map(|turn| (tasks::name_from(&turn.prompt), turn.context))
                    .collect()
            });
            let _ = sender.send((session, prompts));
        });
    }
    /// Shows a task, and reads how full its agent's context was.
    pub fn show_task(&mut self, index: usize) {
        self.view.show_task(index);
        self.read_context_later();
    }

    /// Shows the task worked on last, and reads how full its agent's context was.
    pub fn show_latest(&mut self) {
        self.view.show_latest();
        self.read_context_later();
    }

    /// Whether a read of the changes is still out.
    pub fn is_reading(&self) -> bool {
        self.reading.is_some()
    }
}

/// What every turn changed, as git tells it. Slow enough on a big tree to keep off a click.
fn read_changes(
    root: &Path,
    turns: &[(String, String, Option<String>)],
) -> HashMap<String, Vec<Changed>> {
    let mut found = HashMap::new();
    for (key, commit, until) in turns {
        let (changes, stats) = match until {
            Some(until) => (
                changed_between(root, commit, until),
                numstat_between(root, commit, until),
            ),
            None => (changed_since(root, commit), numstat(root, Some(commit))),
        };
        let rows = changes
            .into_iter()
            .map(|c| {
                // git counts no lines for a file it doesn't track yet, so those are counted here.
                let (added, removed) = stats.get(&c.path).copied().unwrap_or_else(|| {
                    let new = until.is_none() && matches!(c.status, 'A' | '?');
                    let text = if new {
                        std::fs::read_to_string(root.join(&c.path)).ok()
                    } else {
                        None
                    };
                    (text.map_or(0, |t| t.lines().count()), 0)
                });
                Changed {
                    path: c.path,
                    status: c.status,
                    added,
                    removed,
                }
            })
            .collect();
        found.insert(key.clone(), rows);
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use cellix_render::{Grid, Style};
    use cellix_review::Thread;
    use cellix_review::tasks::{Event, Step, TurnStep};
    use unicode_width::UnicodeWidthStr;

    use crate::theme::Theme;

    /// A plan's words fill the room as they're drawn: what was said about it, in a column
    /// of 60, takes one line where counting cells broke it into two and left its last word
    /// alone. A heading's words follow it with no empty line between, and the line between
    /// the page's columns is a hairline that stops as far short of the foot as it starts
    /// under the header's rule, with the cells' bar for the cell tier alone.
    #[test]
    fn a_plans_words_fill_their_room_and_stay_by_their_heading() {
        let pixels = cellix_render::FontMeasure::new(17, 50).with_type_row(36);
        let context = Context {
            threads: &[],
            running: &[],
            pending_plan: None,
            measure: &pixels,
        };
        let said = "Don't drop anything. Refuse the push and let the caller decide.";
        assert_eq!(wrap(said, 60).len(), 2, "in cells");
        assert_eq!(measured(said, 60, &context), [said], "as it's drawn");
        let cells = Context {
            measure: &cellix_render::CellMeasure,
            ..context
        };
        assert_eq!(measured(said, 60, &cells), wrap(said, 60));
        let plan = measured(
            "Over it.\n\n# Bound the queue\n\n1. Refuse a push.",
            60,
            &context,
        );
        assert_eq!(
            under_headings(plan),
            ["Over it.", "", "# Bound the queue", "1. Refuse a push."]
        );
    }

    /// On cells a word wider than the line goes on in the next rather than lose its end.
    #[test]
    fn a_long_address_goes_on_in_the_next_line() {
        let url = "https://example.com/builds/2026/12/02/nightly/report.html";
        let lines = wrap(&format!("See {url} now"), 20);
        assert!(lines.iter().all(|l| l.width() <= 20), "{lines:?}");
        assert_eq!(lines.concat().replace(' ', ""), format!("See{url}now"));
    }

    #[test]
    fn words_wrap_to_the_width_and_keep_paragraphs() {
        let lines = wrap(
            "Rename refund_full to refund, and keep the old name.\n\nThen test.",
            20,
        );
        assert_eq!(
            lines,
            [
                "Rename refund_full",
                "to refund, and keep",
                "the old name.",
                "",
                "Then test."
            ]
        );
    }

    #[test]
    fn a_turn_says_how_full_the_agents_context_grew() {
        let dir = tempfile::tempdir().unwrap();
        let prompt = Event::Prompt {
            at: tasks::now(),
            session: "s1".into(),
            agent: "Claude Code".into(),
            text: "Add a refund route".into(),
            commit: None,
            threads: 0,
            attempt: None,
        };
        tasks::record(dir.path(), &prompt).unwrap();
        let mut page = TaskPage::new(dir.path().to_path_buf());
        // As the transcript tells it, for this session.
        page.contexts.insert(
            "s1".into(),
            vec![("Add a refund route".into(), Some((41_000, 88_000)))],
        );
        let mut grid = Grid::new(140, 30, Style::default());
        let context = Context {
            threads: &[],
            running: &[],
            pending_plan: None,
            measure: &cellix_render::CellMeasure,
        };
        let area = grid.area();
        page.draw(&mut grid, area, None, &context, &Theme::named(None));
        let text = grid.text();
        assert!(text.contains("context 41k → 88k"), "{text}");
        assert!(text.contains("[Open Transcript]"), "{text}");
    }

    /// The reviewer's decision on a rewrite stands in the turn's history, under the comment
    /// whose reply proposed it, so the task says what was accepted and when.
    #[test]
    fn a_rewrites_decision_is_shown_in_the_turns_history() {
        let dir = tempfile::tempdir().unwrap();
        let start = tasks::now();
        let prompt = Event::Prompt {
            at: start,
            session: "s1".into(),
            agent: "Claude Code".into(),
            text: "Check the sample size".into(),
            commit: None,
            threads: 0,
            attempt: None,
        };
        tasks::record(dir.path(), &prompt).unwrap();
        tasks::record(
            dir.path(),
            &Event::Decision {
                at: start + 60_000,
                thread: 7,
                accepted: true,
            },
        )
        .unwrap();
        let threads = [Thread {
            id: 7,
            file: "methods.md".into(),
            line: 3,
            quote: "24 participants".into(),
            text: "The sample size says 24".into(),
            resolved: true,
            ..Thread::default()
        }];
        let page = TaskPage::new(dir.path().to_path_buf());
        let mut grid = Grid::new(140, 30, Style::default());
        let context = Context {
            threads: &threads,
            running: &[],
            pending_plan: None,
            measure: &cellix_render::CellMeasure,
        };
        let area = grid.area();
        page.draw(&mut grid, area, None, &context, &Theme::named(None));
        let text = grid.text();
        assert!(text.contains("COMMENTS"), "{text}");
        assert!(text.contains("The sample size says 24"), "{text}");
        assert!(text.contains("Accepted the rewrite"), "{text}");
    }

    #[test]
    fn your_prompt_fills_its_box_before_it_wraps() {
        let dir = tempfile::tempdir().unwrap();
        // Longer in cells than the box, shorter as a proportional font draws it.
        let text =
            "Bound the queue so a fast producer can't outrun its consumer, and say why it refuses.";
        let prompt = Event::Prompt {
            at: tasks::now(),
            session: "s1".into(),
            agent: "Claude Code".into(),
            text: text.into(),
            commit: None,
            threads: 0,
            attempt: None,
        };
        tasks::record(dir.path(), &prompt).unwrap();
        let page = TaskPage::new(dir.path().to_path_buf());
        let mut grid = Grid::new(140, 30, Style::default());
        let measure = cellix_render::FontMeasure::new(17, 37);
        let context = Context {
            threads: &[],
            running: &[],
            pending_plan: None,
            measure: &measure,
        };
        let area = grid.area();
        page.draw(&mut grid, area, None, &context, &Theme::named(None));
        let y = (0..grid.height())
            .find(|y| grid.row_text(*y).contains("You "))
            .expect("the You box");
        // Its cells clip what the font fits; nothing carries on to the next row.
        let next = grid.row_text(y + 1);
        assert!(!next.contains("refuses"), "one row, not two: {next}");
    }

    #[test]
    fn a_prompt_said_again_gets_its_own_turns_context() {
        let dir = tempfile::tempdir().unwrap();
        let start = tasks::now();
        for (n, text) in ["Add a refund route", "continue", "continue"]
            .iter()
            .enumerate()
        {
            let prompt = Event::Prompt {
                at: start + n as u64 * 1000,
                session: "s1".into(),
                agent: "Claude Code".into(),
                text: (*text).into(),
                commit: None,
                threads: 0,
                attempt: None,
            };
            tasks::record(dir.path(), &prompt).unwrap();
        }
        let mut page = TaskPage::new(dir.path().to_path_buf());
        page.contexts.insert(
            "s1".into(),
            vec![
                ("Add a refund route".into(), Some((10_000, 20_000))),
                ("continue".into(), Some((20_000, 30_000))),
                ("continue".into(), Some((30_000, 45_000))),
            ],
        );
        let task = page.tasks.iter().find(|t| t.session == "s1").unwrap();
        let turns: Vec<&TurnStep> = task
            .steps
            .iter()
            .filter_map(|s| match s {
                Step::Turn(turn) => Some(turn),
                Step::Plan(_) => None,
            })
            .collect();
        let contexts: Vec<_> = turns.iter().map(|t| page.context_of(task, t)).collect();
        assert_eq!(
            contexts,
            [
                Some((10_000, 20_000)),
                Some((20_000, 30_000)),
                Some((30_000, 45_000))
            ]
        );
    }

    #[test]
    fn durations_read_briefly() {
        assert_eq!(took(42_000), "42s");
        assert_eq!(took(220_000), "3m 40s");
        assert_eq!(took(3_900_000), "1h 05m");
    }
}
