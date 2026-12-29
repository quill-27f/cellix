//! A project command is always a choice from this window's workspace.
//! Keep the actual task and any decision about a previous process here.
use super::{App, Choice, Confirm, Item, Task, tasks};
use cellix_wire::state::{Button, Change, Question, TaskList, TaskPress, TaskRow};
use std::sync::{Arc, Mutex, Weak};

/// The link consumes these on its next update. A dropped connection
/// never retains a task, or takes a replacement window's focus.
#[derive(Default)]
pub(super) struct Updates {
    pub opened: Option<u64>,
    pub note: Option<String>,
}

pub(super) struct Target {
    pub size: (u16, u16),
    pub updates: Weak<Mutex<Updates>>,
}

impl Target {
    pub fn say(&self, note: String) {
        if let Some(window) = self.updates.upgrade() {
            window.lock().unwrap().note = Some(note);
        }
    }
}

pub(super) const CHANGED: &str = "The project command changed. Choose it again.";

#[derive(Default)]
pub(crate) struct Picker {
    menu: Option<(u64, Vec<Option<Task>>)>,
    question: Option<Decision>,
    updates: Arc<Mutex<Updates>>,
    size: (u16, u16),
}

struct Decision {
    id: u64,
    action: Choice,
    previous: Option<usize>,
}

impl std::fmt::Debug for Picker {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Picker")
            .field("asking", &self.question.is_some())
            .finish_non_exhaustive()
    }
}

impl App {
    /// The run the question concerns, even if its tab was put away.
    fn previous_run(&self, task: &Task) -> Option<usize> {
        self.dock
            .ending
            .iter()
            .find(|s| s.name == task.label && !s.browser)
            .map(|s| s.local_id)
            .or_else(|| {
                self.workflow
                    .tasks
                    .tabs
                    .iter()
                    .find(|(label, _)| *label == task.label)
                    .map(|(_, id)| *id)
            })
    }

    /// The picker labels an inferred default build, too. That display flag
    /// does not affect what will run. Check the source, path and command.
    pub(super) fn task_unchanged(&self, task: &Task) -> bool {
        self.found_tasks().into_iter().any(|mut now| {
            now.default_build = task.default_build;
            now == *task
        })
    }
}

impl Picker {
    pub(crate) fn press(
        &mut self,
        app: &mut App,
        serial: u64,
        press: TaskPress,
        size: (u16, u16),
        out: &mut Vec<Change>,
    ) -> Result<(), String> {
        if self.question.is_some() {
            return Err("Answer the question about the previous run first.".into());
        }
        self.size = (size.0.clamp(1, 1000), size.1.clamp(1, 500));
        if let TaskPress::Pick { serial, index } = press {
            let task = self
                .menu
                .take_if(|(asked, _)| *asked == serial)
                .and_then(|(_, mut rows)| rows.get_mut(index as usize)?.take())
                .ok_or(CHANGED)?;
            return self.run(app, task, out);
        }
        self.menu = None;
        if press == TaskPress::Rerun
            && let Some((task, _)) = app.workflow.tasks.runs.last()
        {
            return self.run(app, task.clone(), out);
        }
        let found = app.found_tasks();
        if found.is_empty() {
            return Err(super::NO_TASKS.into());
        }
        let builds = press == TaskPress::Build && found.iter().any(|t| t.build);
        if press == TaskPress::Build
            && let Some(task) = tasks::default_build(&found)
        {
            return self.run(app, task.clone(), out);
        }
        let items = if builds {
            found
                .into_iter()
                .filter(|t| t.build)
                .map(Item::Task)
                .collect()
        } else {
            app.task_items(found)
        };
        let mut rows = Vec::new();
        let mut offered = Vec::new();
        for item in items {
            match item {
                Item::Header(name) => {
                    rows.push(TaskRow::Header(name));
                    offered.push(None);
                }
                Item::Task(task) => {
                    let aside = if task.command == task.label {
                        String::new()
                    } else {
                        task.command.clone()
                    };
                    rows.push(TaskRow::Command {
                        label: task.label.clone(),
                        aside,
                        default_build: task.default_build,
                    });
                    offered.push(Some(task));
                }
                _ => unreachable!("only tasks and headings"),
            }
        }
        self.menu = Some((serial, offered));
        out.push(Change::ProjectTasks(TaskList {
            serial,
            builds,
            rows,
        }));
        Ok(())
    }

    fn run(&mut self, app: &mut App, task: Task, out: &mut Vec<Change>) -> Result<(), String> {
        if !app.task_unchanged(&task) {
            return Err(CHANGED.into());
        }
        if let Some(confirm) = app.try_task(task, Some(self.target())) {
            self.ask(app, confirm, out);
        }
        Ok(())
    }

    fn ask(&mut self, app: &App, confirm: Confirm, out: &mut Vec<Change>) {
        let id = crate::editor::next_object();
        let buttons = confirm
            .buttons
            .iter()
            .map(|(label, choice)| Button {
                label: label.to_string(),
                destructive: choice.destroys(),
                waits: choice.loses_work(),
            })
            .collect();
        let (_, action) = confirm
            .buttons
            .into_iter()
            .nth(1)
            .expect("the rerun action");
        let previous = match &action {
            Choice::RerunTask(id, _) => Some(*id),
            Choice::RunAnyway(task) => app.previous_run(task),
            _ => unreachable!("task confirmation"),
        };
        self.question = Some(Decision {
            id,
            action,
            previous,
        });
        out.push(Change::Question(Question {
            id,
            title: confirm.title,
            detail: confirm.detail,
            buttons,
            default: Some(0),
            cancel: Some(0),
        }));
    }

    pub(crate) fn asked(&self, id: u64) -> bool {
        self.question.as_ref().is_some_and(|q| q.id == id)
    }

    pub(crate) fn answer(
        &mut self,
        app: &mut App,
        index: u32,
        ms: u32,
        out: &mut Vec<Change>,
    ) -> Result<(), String> {
        if index > 1 {
            return Err("No such answer".into());
        }
        if index == 1
            && u128::from(ms) < cellix_components::state::window::QUESTION_WAIT.as_millis()
        {
            return Err(super::super::state_surfaces::TOO_SOON.into());
        }
        let Decision {
            id,
            action,
            previous,
        } = self.question.take().ok_or("Already answered")?;
        out.push(Change::Gone(id));
        if index == 0 {
            return Ok(());
        }
        if app.state_question().is_some() {
            return Err(CHANGED.into());
        }
        match action {
            Choice::RerunTask(id, task) => {
                if app.previous_run(&task) != previous || !app.task_unchanged(&task) {
                    return Err(CHANGED.into());
                }
                app.stop_to_rerun(id, *task);
                if let Some(wait) = &mut app.workflow.tasks.waiting
                    && wait.id == id
                {
                    wait.target = Some(self.target());
                }
            }
            Choice::RunAnyway(task) => {
                if app.previous_run(&task) != previous || !app.task_unchanged(&task) {
                    return Err(CHANGED.into());
                }
                app.forget_unseen(&task);
                self.run(app, *task, out)?;
            }
            _ => unreachable!("task confirmation"),
        }
        Ok(())
    }

    fn target(&self) -> Target {
        Target {
            size: self.size,
            updates: Arc::downgrade(&self.updates),
        }
    }

    pub(crate) fn take(&self) -> (Option<u64>, Option<String>) {
        let mut updates = self.updates.lock().unwrap();
        (updates.opened.take(), updates.note.take())
    }
}
