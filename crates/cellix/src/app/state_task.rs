//! The Task page of a window drawn from data: this window's own `TaskPage`, read and polled as
//! a frame window's is, and sent as `cellix_wire::task::Page`. Its presses do what the page's
//! buttons do, on the task and the step the window had drawn.

use cellix_core::Buffer;
use cellix_review::tasks::{Outcome, Step, Task, name_from};
use cellix_wire::agent::AgentState;
use cellix_wire::state::ObjectId;
use cellix_wire::task::WORDS;
use cellix_wire::task::{At, Changes, Comment, Do, FILES, File, Listed, PLAN, Page, Plan, Press};

use super::App;
use super::agent_task::Act;
use crate::agent_task::{Hit, TaskPage};
use crate::editor::Editor;

/// What the page is made of, to know without making it whether it changed.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Made {
    version: u64,
    shown: (usize, usize),
    comments: Vec<Comment>,
    state: Option<AgentState>,
    pending: Option<String>,
}

fn cut(words: &str, most: usize) -> String {
    words[..words.floor_char_boundary(most)].to_string()
}

fn number(count: usize) -> u32 {
    u32::try_from(count).unwrap_or(u32::MAX)
}

/// The task as a window needs it to draw.
fn sent(task: &Task) -> Task {
    let mut task = task.clone();
    task.name = cut(&task.name, WORDS);
    for step in &mut task.steps {
        match step {
            Step::Plan(plan) => {
                if let Outcome::SentBack(note) = &mut plan.outcome {
                    *note = cut(note, WORDS);
                }
            }
            Step::Turn(turn) => {
                turn.text = cut(&turn.text, WORDS);
                for run in &mut turn.tests {
                    run.command = cut(&run.command, WORDS);
                    run.output = String::new();
                }
            }
        }
    }
    task
}

impl App {
    /// Has this window's Task page stand where a frame window's does, for what works on that.
    fn with_state_task<R>(&mut self, run: impl FnOnce(&mut App) -> R) -> R {
        std::mem::swap(&mut self.task_page, &mut self.view.state_task);
        let shown = std::mem::replace(&mut self.task_shown, true);
        let done = run(self);
        self.task_shown = shown;
        std::mem::swap(&mut self.task_page, &mut self.view.state_task);
        done
    }

    /// Takes in what changed since each window's page was sent. Says whether any did.
    pub(super) fn poll_state_tasks(&mut self) -> bool {
        let mut changed = false;
        for id in self.views_where(|view| view.state_task.is_some()) {
            self.with_view(id, |app| {
                if let Some(page) = &mut app.view.state_task {
                    changed |= page.poll();
                }
            });
        }
        changed
    }

    /// Reads again what a turn still going has changed, for each window with the page.
    pub(super) fn refresh_state_tasks(&mut self) {
        for id in self.views_where(|view| view.state_task.is_some()) {
            self.with_view(id, |app| {
                if let Some(page) = app.view.state_task.as_mut().filter(|p| !p.is_reading()) {
                    page.read_changes_later();
                }
            });
        }
    }

    /// The page for this window where it isn't as `was`, with what it's made of now.
    pub(crate) fn state_task(&self, was: Option<&Made>) -> Option<(Made, Page)> {
        let page = self.view.state_task.as_ref()?;
        let task = page.task();
        let comments: Vec<Comment> = task.map_or_else(Vec::new, |task| {
            let held = |id| task.turns().any(|turn| turn.holds_thread(id));
            (self.threads.iter())
                .filter(|thread| held(thread.id))
                .map(|thread| Comment {
                    id: thread.id,
                    file: thread.file.clone(),
                    line: number(thread.line),
                    text: cut(&name_from(&thread.text), WORDS),
                    replies: number(thread.replies.len()),
                    resolved: thread.resolved,
                })
                .collect()
        });
        let newest = task.is_some_and(|task| {
            let same = page.tasks.iter().filter(|t| t.session == task.session);
            same.max_by_key(|t| t.started())
                .is_some_and(|t| t.id == task.id)
        });
        let state = task.filter(|t| newest && !t.session.is_empty());
        let state = state.and_then(|task| {
            (self.agents.running.iter())
                .find(|e| e.session == task.session)
                .map(|e| e.state)
        });
        let made = Made {
            version: page.version(),
            shown: (page.shown, page.step),
            comments,
            state,
            pending: self.plan.as_ref().map(|p| p.path.display().to_string()),
        };
        if was == Some(&made) {
            return None;
        }
        let mut order: Vec<&Task> = page.tasks.iter().collect();
        order.sort_by_key(|task| std::cmp::Reverse(task.latest()));
        let sent = Page {
            list: (order.into_iter())
                .map(|task| Listed {
                    id: task.id.clone(),
                    name: cut(&task.name, WORDS),
                    agent: task.agent.clone(),
                    turns: number(task.turns().count()),
                    waiting: task.waiting_plan().is_some(),
                })
                .collect(),
            task: task.map(sent),
            changes: task.map_or_else(Vec::new, |task| {
                task.turns()
                    .filter_map(|turn| Some((turn.at, page.changes_of(turn)?)))
                    .map(|(turn, files)| Changes {
                        turn,
                        files: (files.iter().take(FILES))
                            .map(|file| File {
                                path: file.path.to_string_lossy().into_owned(),
                                status: file.status,
                                added: number(file.added),
                                removed: number(file.removed),
                            })
                            .collect(),
                        count: number(files.len()),
                        added: number(files.iter().map(|f| f.added).sum()),
                        removed: number(files.iter().map(|f| f.removed).sum()),
                    })
                    .collect()
            }),
            contexts: task.map_or_else(Vec::new, |task| {
                task.turns()
                    .filter_map(|turn| Some((turn.at, page.context_of(task, turn)?)))
                    .collect()
            }),
            comments: made.comments.clone(),
            state: made.state,
            pending: made.pending.clone(),
            plan: task.zip(page.chosen_plan()).map(|(task, plan)| Plan {
                at: plan.at,
                text: page.plan_words(task, plan).map(|text| cut(&text, PLAN)),
            }),
            others: task.and_then(|task| {
                let others = page.tasks.iter().filter(|t| t.session != task.session);
                others.flat_map(|t| t.turns()).map(|turn| turn.at).max()
            }),
            in_git: page.in_git,
            log_behind: page.log_behind,
        };
        Some((made, sent))
    }

    /// Does a press on this window's page. Gives the document to bring to the front in it,
    /// with the line, from one.
    pub(crate) fn state_task_press(
        &mut self,
        press: Press,
    ) -> Result<Option<(ObjectId, Option<u32>)>, String> {
        match press {
            Press::Open(id) => {
                let root = self.workspace.root().to_path_buf();
                let page = self
                    .view
                    .state_task
                    .get_or_insert_with(|| TaskPage::new(root));
                page.catch_up();
                if let Some(index) = page.tasks.iter().position(|t| Some(&t.id) == id.as_ref()) {
                    page.show_task(index);
                }
                Ok(None)
            }
            Press::Close => {
                self.view.state_task = None;
                Ok(None)
            }
            Press::Look { task, step } => {
                self.state_task_at(&task, Some(step))?;
                Ok(None)
            }
            Press::Rename { task, name } => {
                self.state_task_at(&task, None)?;
                self.with_state_task(|app| app.rename_task(&name));
                Ok(None)
            }
            Press::Do { task, step, what } => {
                self.state_task_at(&task, Some(step))?;
                self.state_task_do(what)
            }
            Press::Unknown => Err("Update the server to do that with a task".into()),
        }
    }

    /// Puts the page on the task and the step the window had when it was pressed.
    fn state_task_at(&mut self, id: &str, step: Option<At>) -> Result<(), String> {
        let page = self
            .view
            .state_task
            .as_mut()
            .ok_or("The Task page closed")?;
        page.catch_up();
        let index = page.tasks.iter().position(|t| t.id == id);
        let index = index.ok_or("That task has changed. Check the page and try again")?;
        if index != page.shown {
            page.show_task(index);
        }
        if let Some(step) = step {
            let steps = page.task().map(|t| &t.steps);
            let place = steps.and_then(|s| s.iter().position(|s| At::of(s) == step));
            let place = place.ok_or("That step has changed. Check the page and try again")?;
            page.choose(place);
        }
        Ok(())
    }

    fn state_task_do(&mut self, what: Do) -> Result<Option<(ObjectId, Option<u32>)>, String> {
        let page = self
            .view
            .state_task
            .as_ref()
            .ok_or("The Task page closed")?;
        let hit = match what {
            Do::Thread(id) => {
                let thread = self.threads.iter().find(|t| t.id == id);
                let thread = thread.ok_or("That comment is gone")?;
                let (file, line) = (thread.file.clone(), number(thread.line));
                return Ok(Some((self.state_open(&file)?, Some(line))));
            }
            Do::OpenPlan => {
                let path = (page.task().zip(page.chosen_plan()))
                    .and_then(|(task, plan)| page.plan_path(task, plan))
                    .filter(|path| path.exists());
                let path = path.ok_or("This version is no longer on disk")?;
                return Ok(Some((self.state_open(&path.to_string_lossy())?, None)));
            }
            Do::Transcript => {
                let task = page.task().ok_or("The Task page closed")?;
                let (agent, session) = (task.agent.clone(), task.session.clone());
                let source = crate::transcript::find(&agent, &session)
                    .ok_or_else(|| format!("Can't find {agent}'s transcript for this task"))?;
                self.open_transcript_file(&agent, &session, source);
                let name = crate::transcript::page_name(&agent, &session);
                let page = crate::transcript::page_file(self.workspace.root(), &name);
                return Ok(self.state_id_of(&page).map(|id| (id, None)));
            }
            Do::Test(index) => {
                let run = page.chosen_turn().and_then(|t| t.tests.get(index as usize));
                let run = run.ok_or("That test run is gone")?;
                let text = format!("$ {}\n\n{}", run.command, run.output);
                let editor = Editor::new(
                    Buffer::from_text(&text),
                    self.view.measure.clone(),
                    self.registry.clone(),
                );
                let id = editor.object;
                self.editors.push(editor);
                return Ok(Some((id, None)));
            }
            Do::Split => {
                self.with_state_task(|app| app.run_task_act(Act::Split));
                return Ok(None);
            }
            Do::File(name) => {
                let changes = page.chosen_turn().and_then(|turn| page.changes_of(turn));
                let file = changes.and_then(|files| {
                    files
                        .iter()
                        .find(|file| file.path.to_string_lossy() == name)
                });
                Hit::File(file.ok_or("That file is gone from the turn")?.path.clone())
            }
            Do::ReviewAll => Hit::ReviewAll,
            Do::ReviewTurn => Hit::ReviewTurn,
            Do::UndoTurn => Hit::UndoTurn,
            Do::UndoFromHere => Hit::UndoFromHere,
            Do::Approve | Do::SendBack | Do::ComparePlan => {
                // The answer is to the plan drawn, not to another that has come since.
                let waits = self.plan.as_ref().map(|p| p.path.display().to_string());
                if waits.is_none() || page.chosen_plan().map(|p| &p.file) != waits.as_ref() {
                    return Err("That plan no longer waits for an answer".into());
                }
                match what {
                    Do::Approve => Hit::Approve,
                    Do::SendBack => Hit::SendBack,
                    _ => Hit::ComparePlan,
                }
            }
            Do::Unknown => return Err("Update the server to do that with a task".into()),
        };
        self.with_state_task(|app| app.as_let_through(|app| app.use_task_hit(hit)));
        Ok(None)
    }
}
