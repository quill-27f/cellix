//! A project command runs in a terminal tab of the side pane named for it. Once it ends,
//! the errors it printed join the Problems list beside the language servers' own.

mod window;
pub(crate) use window::Picker;

use std::collections::HashMap;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use cellix_lang::lsp::Diagnostic;

use super::{App, Choice, Confirm, Overlay};
use crate::palette::{Item, Palette};
use crate::tasks::{self, Task};

/// What the last line of a task's tab says, which is also how its exit code is read back,
/// since a task can run under a host that only says it ended.
const EXITED: &str = "exited with code ";

const NO_TASKS: &str = "No project commands here: they come from package.json, Cargo.toml, a Makefile, a \
                 justfile, go.mod, pytest or .vscode/tasks.json";

/// How long a task stopped to run again waits for its last run to end.
const RERUN_WAIT: Duration = Duration::from_secs(10);

struct Waiting {
    id: usize,
    task: Task,
    since: Instant,
    /// Dropped if the state window disconnects before the old run stops.
    target: Option<window::Target>,
}

/// Tasks run and running, and what they found wrong.
#[derive(Default)]
pub struct State {
    /// Each task started, by its label, and whether its end was taken in.
    runs: Vec<(Task, bool)>,
    targets: HashMap<String, window::Target>,
    /// The tab each task by its label last started in, by the id it started with: a tab is
    /// never found by its name, which another's can have too (972979ce review, 2).
    tabs: Vec<(String, usize)>,
    /// A task to run again once its last run, in the tab of that id, is proven to have ended,
    /// and since when it waits: the person agreed to stop it for this, in a question of its
    /// own. Run beside it, two ran at once (841266a5 review, 2). It runs only on that proof,
    /// and only while nothing else happens: any other question, quitting, or the tab closing
    /// drops it, as does no proof in `RERUN_WAIT` (7c26929d review).
    waiting: Option<Waiting>,
    /// Labels run, newest first, for the top of the picker.
    pub recently: Vec<String>,
    /// The problems each task printed, by its label.
    problems: Vec<(String, PathBuf, Diagnostic)>,
}

impl App {
    /// Every task in the workspace, as the picker offers them.
    pub(super) fn found_tasks(&self) -> Vec<Task> {
        tasks::find(self.workspace.root())
    }

    /// Run Project Command: the picker.
    pub(super) fn pick_task(&mut self) {
        let found = self.found_tasks();
        if found.is_empty() {
            self.say(NO_TASKS);
            return;
        }
        let items = self.task_items(found);
        self.view.overlay =
            Overlay::Palette(Palette::asking(items, "Select the project command to run"));
    }

    /// The picker's rows: what ran lately first, then each source's tasks under its name.
    fn task_items(&self, mut found: Vec<Task>) -> Vec<Item> {
        // Ctrl+Shift+B's task says so, wherever it's listed.
        let default = tasks::default_build(&found).map(|t| t.label.clone());
        for task in &mut found {
            task.default_build = Some(&task.label) == default.as_ref();
        }
        let recently = &self.workflow.tasks.recently;
        let ran: Vec<&Task> = recently
            .iter()
            .filter_map(|label| found.iter().find(|t| &t.label == label))
            .collect();
        let mut items = Vec::new();
        if !ran.is_empty() {
            items.push(Item::Header("RECENTLY RUN".into()));
            items.extend(ran.iter().map(|t| Item::Task((*t).clone())));
        }
        let mut group = None;
        for task in &found {
            if ran.iter().any(|t| t.label == task.label) {
                continue;
            }
            let name = self.group_name(task);
            if group.as_ref() != Some(&name) {
                items.push(Item::Header(name.clone()));
                group = Some(name);
            }
            items.push(Item::Task(task.clone()));
        }
        items
    }

    /// A source's name over its group, with the folder when it isn't the workspace's own.
    fn group_name(&self, task: &Task) -> String {
        let name = task.source.name().to_uppercase();
        match task.folder.strip_prefix(self.workspace.root()) {
            Ok(inside)
                if !inside.as_os_str().is_empty() && task.source != tasks::Source::Configured =>
            {
                format!("{name} · {}", inside.display())
            }
            _ => name,
        }
    }

    /// Run Build Task, Ctrl+Shift+B: the default build task, or a choice of build tasks.
    pub(super) fn run_build_task(&mut self) {
        let found = self.found_tasks();
        if let Some(task) = tasks::default_build(&found) {
            let task = task.clone();
            self.run_task(task);
            return;
        }
        let builds: Vec<Item> = found
            .into_iter()
            .filter(|t| t.build)
            .map(Item::Task)
            .collect();
        if builds.is_empty() {
            self.pick_task();
            return;
        }
        self.view.overlay =
            Overlay::Palette(Palette::asking(builds, "Select the build task to run"));
    }

    /// Rerun Last Task.
    pub(super) fn rerun_last_task(&mut self) {
        let last = self
            .workflow
            .tasks
            .runs
            .last()
            .map(|(task, _)| task.clone());
        match last {
            Some(task) => self.run_task(task),
            None => self.pick_task(),
        }
    }

    /// Runs a task in a terminal tab named for it. Running it again replaces its own tab, found
    /// by the id it started with, and closed as the person closes it: asked first where it
    /// still runs, and then it runs again only once they've said. A tab of another's called the
    /// same, as a Terminal an earlier Cellix left running, was closed in its place, unasked
    /// (972979ce review, 2); it stays, and the task opens a tab of its own.
    pub(super) fn run_task(&mut self, task: Task) {
        if let Some(question) = self.try_task(task, None) {
            self.put_question(question);
        }
    }

    /// The caller shows any confirmation in the window that asked to run it.
    fn try_task(&mut self, task: Task, target: Option<window::Target>) -> Option<Confirm> {
        let before = (self.workflow.tasks.tabs.iter())
            .find(|(label, _)| *label == task.label)
            .map(|(_, id)| *id);
        let tab_of = |sessions: &[crate::dock::Session]| {
            before.and_then(|id| sessions.iter().position(|s| s.local_id == id))
        };
        // A request of its own replaces one that waits, which is said, and said again once
        // what's asked has started, so it's what stays on the bar.
        let dropped = (self.workflow.tasks.waiting.take()).map(|wait| wait.task.label);
        if let Some(label) = &dropped {
            self.say(may_still_run(label));
        }
        // A run whose tab closed before its end was proven may still be going. While its end
        // can still be seen nothing runs beside it; once it never can, the person is asked.
        if let Some(old) = (self.dock.ending.iter()).find(|s| s.name == task.label && !s.browser) {
            if old.exited {
                return Some(Self::ask_run_anyway(task));
            }
            self.refuse_beside(&task.label, dropped.as_deref());
            return None;
        }
        if let Some(index) = tab_of(&self.dock.sessions) {
            let session = &self.dock.sessions[index];
            if !session.busy() && !session.seen_to_end() {
                // Its end wasn't seen, as when its host's connection went without a word, and
                // never will be: it may still run, and a run beside it is only the person's to
                // start (7c26929d review, 1; claude-review of c743ea6c).
                return Some(Self::ask_run_anyway(task));
            }
            if session.busy() {
                // Asked in a question of its own, which carries the task: replaced, or the
                // tab's own Stop agreed to, nothing runs again (841266a5 review, 1).
                let id = session.local_id;
                return Some(Confirm {
                    title: format!("Run {} again?", task.label),
                    detail: "Its last run is still running. It stops first, and the task runs \
                             again once it has ended."
                        .to_string(),
                    buttons: vec![
                        ("Cancel", Choice::Cancel),
                        ("Stop and Run Again", Choice::RerunTask(id, Box::new(task))),
                    ],
                    selected: 0,
                });
            }
            self.dock.close(index);
            if tab_of(&self.dock.sessions).is_some() {
                return None;
            }
        }
        let argv = task_argv(&task);
        let count = self.dock.sessions.len();
        if let Some(target) = &target {
            let window = target.updates.upgrade()?;
            let member = self.member_for(&task.label, &argv);
            match self.spawn_sized_session(
                &task.label,
                &argv,
                &[],
                &task.folder,
                member,
                target.size,
            ) {
                Ok(index) => window.lock().unwrap().opened = Some(self.dock.sessions[index].object),
                Err(e) => {
                    target.say(crate::hold::start_failed_said(&task.label, &e));
                    return None;
                }
            }
        } else {
            self.start_session(&task.label, &argv, &[], &task.folder);
        }
        if self.dock.sessions.len() <= count {
            return None;
        }
        let session = self.dock.sessions.last_mut()?;
        session.printed = Some(Vec::new());
        let id = session.local_id;
        let state = &mut self.workflow.tasks;
        state.tabs.retain(|(label, _)| *label != task.label);
        state.tabs.push((task.label.clone(), id));
        state.runs.retain(|(t, _)| t.label != task.label);
        state.recently.retain(|l| *l != task.label);
        state.recently.insert(0, task.label.clone());
        state.problems.retain(|(label, ..)| *label != task.label);
        state.targets.remove(&task.label);
        if let Some(target) = target {
            state.targets.insert(task.label.clone(), target);
        } else {
            self.dock.focused = false;
        }
        state.runs.push((task, false));
        if let Some(label) = dropped {
            self.say(may_still_run(&label));
        }
        None
    }

    /// Refuses to run `label` beside its last run, whose end may still be seen, saying so
    /// after the rerun `dropped` to ask it, if any, so neither hides the other.
    fn refuse_beside(&mut self, label: &str, dropped: Option<&str>) {
        match dropped {
            Some(dropped) if dropped != label => self.say(format!(
                "{} {}",
                may_still_run(dropped),
                may_still_run(label)
            )),
            _ => self.say(may_still_run(label)),
        }
    }

    /// Asks whether to run `task` though its last run's end can't be seen any more: Cancel
    /// first, and what Enter does.
    fn ask_run_anyway(task: Task) -> Confirm {
        Confirm {
            title: format!("Run {} anyway?", task.label),
            detail: format!(
                "{}'s last run may still be running. Its end can't be seen any more: Run \
                 Anyway starts it beside that run, which is forgotten.",
                task.label
            ),
            buttons: vec![
                ("Cancel", Choice::Cancel),
                ("Run Anyway", Choice::RunAnyway(Box::new(task))),
            ],
            selected: 0,
        }
    }

    /// Run Anyway: forgets the last run of `task` whose end can't be seen any more, its tab
    /// closed, and runs it. One whose end can still be seen, or was seen meanwhile, is left
    /// to `run_task`'s own rules.
    pub(super) fn run_anyway(&mut self, task: Task) {
        self.forget_unseen(&task);
        self.run_task(task);
    }

    fn forget_unseen(&mut self, task: &Task) {
        let tab = (self.workflow.tasks.tabs.iter())
            .find(|(label, _)| *label == task.label)
            .and_then(|(_, id)| self.dock.sessions.iter().position(|s| s.local_id == *id));
        if let Some(index) = tab {
            let session = &self.dock.sessions[index];
            if session.exited && !session.seen_to_end() {
                self.dock.close(index);
            }
        }
        (self.dock.ending).retain(|s| s.name != task.label || !s.exited);
    }

    /// Stop and Run Again: stops the last run, in the tab `id`, and runs `task` once it's seen
    /// to end (`poll_rerun`).
    pub(super) fn stop_to_rerun(&mut self, id: usize, task: Task) {
        let Some(index) = self.dock.sessions.iter().position(|s| s.local_id == id) else {
            // Gone meanwhile: what became of its run isn't known (7c26929d review, 1).
            self.say(may_still_run(&task.label));
            return;
        };
        if self.dock.sessions[index].stop() {
            self.workflow.tasks.waiting = Some(Waiting {
                id,
                task,
                since: Instant::now(),
                target: None,
            });
        }
    }

    /// Runs again the task that waits, once its last run is seen to end. One whose end can't
    /// be told, or that doesn't end in time, isn't run, and that's said; one whose tab the
    /// person closed meanwhile isn't either.
    pub(super) fn poll_rerun(&mut self) -> bool {
        let Some(Waiting { id, since, .. }) = &self.workflow.tasks.waiting else {
            return false;
        };
        let (id, since) = (*id, *since);
        if self.quit {
            self.drop_rerun();
            return false;
        }
        let index = self.dock.sessions.iter().position(|s| s.local_id == id);
        let in_time = since.elapsed() < RERUN_WAIT;
        match index {
            // Proven ended in time: the one way it runs.
            Some(index) if in_time && self.dock.sessions[index].seen_to_end() => {
                let Some(Waiting { task, target, .. }) = self.workflow.tasks.waiting.take() else {
                    return false;
                };
                if let Some(target) = target {
                    let Some(_window) = target.updates.upgrade() else {
                        return true;
                    };
                    if !self.task_unchanged(&task) {
                        target.say(window::CHANGED.into());
                        return true;
                    }
                    self.dock.close(index);
                    if self.try_task(task, Some(target)).is_some() {
                        _window.lock().unwrap().note =
                            Some("Check the previous run before running again.".into());
                    }
                } else {
                    self.dock.close(index);
                    self.run_task(task);
                }
            }
            // Still running, in time: it waits.
            Some(index) if in_time && !self.dock.sessions[index].exited => return false,
            // Gone, ended without proof, or out of time: nothing runs.
            _ => self.drop_rerun(),
        }
        true
    }

    /// Drops a rerun that waits, and says so: never silently, and never as stopped, which
    /// nothing proved (d810645c review).
    pub(super) fn drop_rerun(&mut self) {
        if let Some(Waiting { task, .. }) = self.workflow.tasks.waiting.take() {
            self.say(may_still_run(&task.label));
        }
    }

    /// Takes in tasks that ended: their problems, and a word on how they went.
    pub(super) fn watch_tasks(&mut self) {
        let mut ended = Vec::new();
        for (task, taken) in &mut self.workflow.tasks.runs {
            if *taken {
                continue;
            }
            let id = (self.workflow.tasks.tabs.iter())
                .find(|(label, _)| *label == task.label)
                .map(|(_, id)| *id);
            let session = (self.dock.sessions.iter()).find(|s| Some(s.local_id) == id);
            match session {
                Some(session) if session.exited => {
                    *taken = true;
                    let said = session.printed.as_deref().unwrap_or_default();
                    ended.push((task.clone(), String::from_utf8_lossy(said).into_owned()));
                }
                // Closed before it ended: nothing to read.
                None => {
                    self.workflow.tasks.targets.remove(&task.label);
                    *taken = true;
                }
                Some(_) => {}
            }
        }
        for (task, said) in ended {
            self.task_ended(&task, &said);
        }
    }

    fn task_ended(&mut self, task: &Task, said: &str) {
        let found = tasks::problems(said, &task.folder);
        let code = said
            .rfind(EXITED)
            .and_then(|at| said[at + EXITED.len()..].split_whitespace().next())
            .and_then(|n| n.parse::<i32>().ok());
        let count = found.len();
        for problem in found {
            let diagnostic = Diagnostic {
                line: problem.line.saturating_sub(1),
                column: problem.column.saturating_sub(1),
                message: problem.message,
                severity: problem.severity,
            };
            let row = (task.label.clone(), problem.file, diagnostic);
            self.workflow.tasks.problems.push(row);
        }
        let label = &task.label;
        let problems = match count {
            1 => "1 problem".to_string(),
            n => format!("{n} problems"),
        };
        let note = match code {
            Some(0) if count == 0 => format!("{label} finished"),
            Some(0) => format!("{label} finished, with {problems} in Problems"),
            // A failure carries the error's own mark, not the bar's plain words.
            _ if count > 0 => format!("⊗ {label} failed, with {problems} in Problems"),
            Some(code) => format!("⊗ {label} failed with code {code}"),
            None => format!("{label} ended"),
        };
        if count > 0 {
            // Problems gets a tab beside the task's, which stays in front.
            self.dock.problems = true;
            self.dock.tops.set(super::Front::Problems, 0);
        }
        if let Some(target) = self.workflow.tasks.targets.remove(label) {
            target.say(note.clone());
            self.say_to_one(note);
        } else {
            self.say(note);
        }
    }

    /// Every problem known, from the language servers and from tasks, by file.
    pub(crate) fn all_problems(&self) -> HashMap<PathBuf, Vec<Diagnostic>> {
        let mut all = self.diagnostics.clone();
        for (_, file, problem) in &self.workflow.tasks.problems {
            let list = all.entry(file.clone()).or_default();
            // A server and a build often say the same thing, quoted or not: once is enough.
            // The build's words are the ones the person ran, so they replace the server's:
            // the Problems row and the task's output then quote one message.
            let plain = |m: &str| m.replace(['\'', '`', '"'], "").to_lowercase();
            let same = |d: &Diagnostic| {
                d.line == problem.line && plain(&d.message) == plain(&problem.message)
            };
            match list.iter().position(same) {
                Some(at) => list[at] = problem.clone(),
                None => list.push(problem.clone()),
            }
        }
        all
    }

    /// Whether the Problems tab is in front, for tests.
    #[cfg(test)]
    pub(super) fn problems_in_front(&self) -> bool {
        self.dock.front == super::Front::Problems
    }
}

/// What's said where a task isn't run again, as its last run's end wasn't proven.
fn may_still_run(label: &str) -> String {
    format!("{label} may still be running. Run it again when it has ended.")
}

/// What runs a task: the shell with its command, then a line saying how it ended.
fn task_argv(task: &Task) -> Vec<String> {
    if cfg!(windows) {
        return vec!["cmd".into(), "/C".into(), task.command.clone()];
    }
    let label = task.label.replace('\'', r"'\''");
    let command = task.command.replace('\'', r"'\''");
    // What runs is said first, dimmed, as VS Code's "Executing task".
    let script = format!(
        "printf '\\033[2m> %s\\033[0m\\n\\n' '{command}'\n{}\ncode=$?\nprintf '\\n\\033[2m%s {EXITED}%s\\033[0m\\n' '{label}' \"$code\"\nexit $code",
        task.command
    );
    vec!["sh".into(), "-c".into(), script]
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::time::{Duration, Instant};

    use cellix_input::{Command, Event};

    use super::*;

    fn wait_for(app: &mut App, done: impl Fn(&App) -> bool) {
        let start = Instant::now();
        while !done(app) {
            assert!(start.elapsed() < Duration::from_secs(30), "timed out");
            std::thread::sleep(Duration::from_millis(20));
            app.poll();
            app.handle(Event::Tick);
        }
    }

    fn task(folder: &std::path::Path, label: &str, command: &str) -> Task {
        Task {
            label: label.to_string(),
            command: command.to_string(),
            folder: folder.to_path_buf(),
            source: tasks::Source::Configured,
            build: false,
            default_build: false,
        }
    }

    /// Runs `task`, runs it again while it runs, and agrees to Stop and Run Again. The id of
    /// its first run's tab.
    fn rerun_agreed(app: &mut App, task: &Task) -> usize {
        app.run_task(task.clone());
        let first = app.dock.sessions.last().unwrap().local_id;
        app.run_task(task.clone());
        let asking = app.asking.as_ref().expect("running it again asks");
        let go = (asking.buttons.iter())
            .position(|(label, _)| *label == "Stop and Run Again")
            .expect("Stop and Run Again");
        app.answer(go).unwrap();
        first
    }

    /// Whether a run of `label` other than the one in tab `first` was started.
    fn ran_again(app: &App, label: &str, first: usize) -> bool {
        (app.dock.sessions.iter()).any(|s| s.name == label && s.local_id != first)
    }

    /// Polls for `long`, as the app's loop does.
    fn poll_for(app: &mut App, long: Duration) {
        let until = Instant::now() + long;
        while Instant::now() < until {
            app.poll();
            app.handle(Event::Tick);
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// A rerun waits for nothing else: another question asked meanwhile drops it, and it never
    /// runs once its last run ends, which is said (7c26929d review, 2).
    #[test]
    #[cfg(unix)]
    fn another_question_drops_a_waiting_rerun() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = App::new(dir.path().to_path_buf(), (120, 36));
        let task = task(dir.path(), "watch", "trap '' HUP; sleep 1");
        let first = rerun_agreed(&mut app, &task);
        app.run(Command::Quit);
        assert!(app.asking.is_some(), "quitting asks");
        // Said as it's dropped, never "Stopped", which nothing proved (d810645c review).
        assert_eq!(
            app.message.borrow().as_str(),
            "watch may still be running. Run it again when it has ended."
        );
        poll_for(&mut app, Duration::from_secs(3));
        assert!(
            !ran_again(&app, "watch", first),
            "it ran after another question"
        );
    }

    /// Stop and Quit drops a waiting rerun: decided on, quitting starts nothing (7c26929d
    /// review, 2).
    #[test]
    #[cfg(unix)]
    fn stop_and_quit_drops_a_waiting_rerun() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = App::new(dir.path().to_path_buf(), (120, 36));
        let task = task(dir.path(), "watch", "trap '' HUP; sleep 1");
        let first = rerun_agreed(&mut app, &task);
        app.run(Command::Quit);
        let asking = app.asking.as_ref().expect("quitting asks");
        let stop = (asking.buttons.iter())
            .position(|(label, _)| *label == "Stop and Quit")
            .expect("Stop and Quit");
        app.answer(stop).unwrap();
        poll_for(&mut app, Duration::from_secs(3));
        assert!(
            !ran_again(&app, "watch", first),
            "it ran after Stop and Quit"
        );
    }

    /// A quit asked of Cellix with nothing left to ask, as Desktop's Stop, drops a waiting
    /// rerun and says so: none is dropped silently (d810645c review).
    #[test]
    #[cfg(unix)]
    fn a_quit_without_a_question_says_the_rerun_was_dropped() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = App::new(dir.path().to_path_buf(), (120, 36));
        let task = task(dir.path(), "watch", "trap '' HUP; sleep 1");
        let first = rerun_agreed(&mut app, &task);
        app.view.desktop = true;
        // Stop as Desktop sends it, with the token of the list it showed (#107).
        let shown = app.stop_shown().1;
        assert!(
            app.request_desktop_quit(false, Some(&shown)),
            "Desktop's Stop quits"
        );
        assert_eq!(
            app.message.borrow().as_str(),
            "watch may still be running. Run it again when it has ended."
        );
        poll_for(&mut app, Duration::from_secs(3));
        assert!(!ran_again(&app, "watch", first), "it ran after quitting");
    }

    /// Another task run while a rerun waits drops it, and says so (d810645c review).
    #[test]
    #[cfg(unix)]
    fn another_task_run_says_the_rerun_was_dropped() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = App::new(dir.path().to_path_buf(), (120, 36));
        let watch = task(dir.path(), "watch", "trap '' HUP; sleep 1");
        rerun_agreed(&mut app, &watch);
        app.run_task(task(dir.path(), "build", "true"));
        assert_eq!(
            app.message.borrow().as_str(),
            "watch may still be running. Run it again when it has ended."
        );
    }

    /// A task called Terminal keeps its rerun like any task: its tab isn't taken away as a
    /// shell's is when it ends, which dropped the rerun (7c26929d review, 3).
    #[test]
    #[cfg(unix)]
    fn a_task_called_terminal_keeps_its_rerun() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = App::new(dir.path().to_path_buf(), (120, 36));
        let task = task(dir.path(), crate::agents::SHELL.0, "trap '' HUP; sleep 1");
        let first = rerun_agreed(&mut app, &task);
        wait_for(&mut app, |app| {
            ran_again(app, crate::agents::SHELL.0, first)
        });
    }

    /// Agreed to with its last run's tab gone, a rerun runs nothing: what became of that run
    /// isn't known (7c26929d review, 1).
    #[test]
    fn a_rerun_whose_tab_is_gone_runs_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = App::new(dir.path().to_path_buf(), (120, 36));
        app.stop_to_rerun(usize::MAX, task(dir.path(), "watch", "true"));
        assert!(!app.dock.sessions.iter().any(|s| s.name == "watch"));
    }

    /// A task's run in a tab of its own, under a host that answers and keeps its connection
    /// `open`, then lets it go without saying its program ended, so its end is never proven.
    /// The tab's id, once it's seen to have gone where `gone`.
    #[cfg(unix)]
    fn held_run(app: &mut App, root: &std::path::Path, open: Duration, gone: bool) -> usize {
        use std::io::Write;
        use std::os::unix::fs::PermissionsExt;
        let folder = crate::hold::folder_of(root);
        fs::create_dir_all(&folder).unwrap();
        fs::set_permissions(&folder, fs::Permissions::from_mode(0o700)).unwrap();
        let job = crate::hold::Job {
            name: "watch".to_string(),
            argv: vec!["sh".to_string()],
            env: Vec::new(),
            folder: root.to_path_buf(),
            size: (80, 24),
            pixels: (0, 0),
            member: None,
        };
        fs::write(folder.join("9-9.json"), serde_json::to_vec(&job).unwrap()).unwrap();
        let listener = std::os::unix::net::UnixListener::bind(folder.join("9-9.sock")).unwrap();
        std::thread::spawn(move || {
            if let Ok((mut stream, _)) = listener.accept() {
                let mut frames = vec![b'o', 0, 0, 0, 7];
                frames.extend(b"$ ready");
                let _ = stream.write_all(&frames);
                std::thread::sleep(open);
            }
        });
        let held = crate::hold::Held::connect_in(&folder.join("9-9.sock"), &folder).unwrap();
        let mut session =
            crate::dock::Session::join("watch", held, (80, 24), app.cell_size()).unwrap();
        session.printed = Some(Vec::new());
        let id = session.local_id;
        app.dock.sessions.push(session);
        app.workflow.tasks.tabs.push(("watch".to_string(), id));
        if gone {
            wait_for(app, |app| {
                (app.dock.sessions.iter()).any(|s| s.local_id == id && s.exited)
            });
        }
        id
    }

    /// A run whose host went without saying its program ended: its end can never be seen.
    #[cfg(unix)]
    fn run_whose_end_is_unknown(app: &mut App, root: &std::path::Path) -> usize {
        held_run(app, root, Duration::from_millis(300), true)
    }

    /// Asks to run `watch` again, where its last run's end can never be seen: the question,
    /// with Cancel first and chosen, and the index of Run Anyway.
    #[cfg(unix)]
    fn asked_to_run_anyway(app: &mut App, root: &std::path::Path) -> usize {
        app.run_task(task(root, "watch", "true"));
        let asking = app
            .asking
            .as_ref()
            .expect("it asks, rather than refuse for good");
        assert_eq!(asking.title, "Run watch anyway?");
        assert!(
            (asking.detail).starts_with("watch's last run may still be running."),
            "{}",
            asking.detail
        );
        assert_eq!(asking.buttons[0].0, "Cancel");
        assert!(matches!(asking.buttons[0].1, Choice::Cancel));
        assert_eq!(asking.selected, 0, "Cancel is what Enter does");
        (asking.buttons.iter())
            .position(|(label, _)| *label == "Run Anyway")
            .expect("Run Anyway")
    }

    /// A run whose host's connection went without the host saying its program ended can never
    /// be seen to end: running the task again asks, Cancel first, and starts nothing beside it
    /// unless the person says Run Anyway, which runs it and forgets the old run (7c26929d
    /// review, 1; claude-review of c743ea6c).
    #[test]
    #[cfg(unix)]
    fn a_run_whose_end_is_unknown_is_run_again_only_when_the_person_says() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = App::new(dir.path().to_path_buf(), (120, 36));
        let id = run_whose_end_is_unknown(&mut app, dir.path());
        asked_to_run_anyway(&mut app, dir.path());
        app.answer(0).unwrap();
        assert!(!ran_again(&app, "watch", id), "Cancel ran it beside");
        let anyway = asked_to_run_anyway(&mut app, dir.path());
        app.answer(anyway).unwrap();
        assert!(ran_again(&app, "watch", id), "Run Anyway ran nothing");
        assert!(
            !app.dock.sessions.iter().any(|s| s.local_id == id),
            "the old run is forgotten"
        );
        let _ = fs::remove_dir_all(crate::hold::folder_of(dir.path()));
    }

    /// Its tab closed, a run whose end can never be seen is asked about the same way: closing
    /// the tab proved nothing, and Rerun Last Task ran it again (d810645c review). Run Anyway
    /// forgets it, so the next run isn't asked about again.
    #[test]
    #[cfg(unix)]
    fn a_closed_tab_whose_end_is_unknown_is_run_again_only_when_the_person_says() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = App::new(dir.path().to_path_buf(), (120, 36));
        let id = run_whose_end_is_unknown(&mut app, dir.path());
        let index = (app.dock.sessions.iter())
            .position(|s| s.local_id == id)
            .unwrap();
        app.close_session_tab(index);
        assert!(
            !app.dock.sessions.iter().any(|s| s.local_id == id),
            "its tab closed"
        );
        asked_to_run_anyway(&mut app, dir.path());
        app.answer(0).unwrap();
        assert!(
            !app.dock.sessions.iter().any(|s| s.name == "watch"),
            "Cancel ran it beside"
        );
        let anyway = asked_to_run_anyway(&mut app, dir.path());
        app.answer(anyway).unwrap();
        assert!(
            app.dock.sessions.iter().any(|s| s.name == "watch"),
            "Run Anyway ran nothing"
        );
        assert!(app.dock.ending.is_empty(), "the old run is forgotten");
        let _ = fs::remove_dir_all(crate::hold::folder_of(dir.path()));
    }

    /// Its tab closed while its host still answers, a run's end can still be seen: running
    /// the task meanwhile is refused plainly, with no question to run it beside, and a rerun
    /// dropped by asking is still said (claude-review of c743ea6c).
    #[test]
    #[cfg(unix)]
    fn a_closed_tab_whose_end_can_still_be_seen_is_refused_and_a_drop_still_said() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = App::new(dir.path().to_path_buf(), (120, 36));
        let id = held_run(&mut app, dir.path(), Duration::from_secs(30), false);
        let index = (app.dock.sessions.iter())
            .position(|s| s.local_id == id)
            .unwrap();
        app.close_session_tab(index);
        // A running tab asks before it closes.
        let asking = app.asking.as_ref().expect("closing what runs asks");
        let close = (asking.buttons.iter())
            .position(|(_, choice)| matches!(choice, Choice::CloseSession(_)))
            .expect("its Stop");
        app.answer(close).unwrap();
        assert!(!app.dock.ending.is_empty(), "its end is still watched");
        let build = task(dir.path(), "build", "trap '' HUP; sleep 1");
        rerun_agreed(&mut app, &build);
        app.run_task(task(dir.path(), "watch", "true"));
        assert!(
            app.asking.is_none(),
            "it asked to run beside what can still be seen"
        );
        assert!(
            !app.dock.sessions.iter().any(|s| s.name == "watch"),
            "it ran beside a run whose end isn't known"
        );
        let said = app.message.borrow().clone();
        assert!(
            said.contains("build may still be running.") && said.contains("watch may still"),
            "{said}"
        );
        let _ = fs::remove_dir_all(crate::hold::folder_of(dir.path()));
    }

    #[cfg_attr(not(unix), ignore = "the held task uses a Unix socket")]
    #[test]
    fn run_anyway_in_a_state_window_is_only_for_the_run_it_named() {
        #[cfg(unix)]
        {
            use cellix_wire::state::{Change, TaskPress};
            let dir = tempfile::tempdir().unwrap();
            let mut app = App::new(dir.path().to_path_buf(), (120, 36));
            let original = run_whose_end_is_unknown(&mut app, dir.path());
            fs::create_dir_all(dir.path().join(".vscode")).unwrap();
            fs::write(
                dir.path().join(".vscode/tasks.json"),
                r#"{"tasks":[{"label":"watch","command":"echo again","group":"build"}]}"#,
            )
            .unwrap();
            let mut first = super::Picker::default();
            let mut other = super::Picker::default();
            for picker in [&mut first, &mut other] {
                let mut out = Vec::new();
                picker
                    .press(&mut app, 1, TaskPress::Build, (48, 30), &mut out)
                    .unwrap();
                let [Change::Question(q)] = out.as_slice() else {
                    panic!("no question");
                };
                assert_eq!(q.title, "Run watch anyway?");
                assert_eq!(q.default, Some(0));
                assert_eq!(q.buttons[1].label, "Run Anyway");
                assert!(q.buttons[1].waits);
                assert!(app.asking.is_none());
            }
            first.answer(&mut app, 1, 400, &mut Vec::new()).unwrap();
            let tab = app.dock.sessions.last().unwrap().local_id;
            assert_ne!(tab, original);
            assert!(other.answer(&mut app, 1, 400, &mut Vec::new()).is_err());
            assert_eq!(app.dock.sessions.len(), 1);
            assert_eq!(app.dock.sessions[0].local_id, tab);
            let _ = fs::remove_dir_all(crate::hold::folder_of(dir.path()));
        }
    }

    fn screen(app: &App) -> cellix_render::Grid {
        let mut grid = cellix_render::Grid::new(app.size().0, app.size().1, app.background());
        app.draw(&mut grid);
        grid
    }

    #[test]
    fn a_task_runs_in_its_own_tab_and_its_errors_join_problems() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join("src")).unwrap();
        fs::write(dir.path().join("src/main.c"), "int main() { return x; }\n").unwrap();
        // A stand-in compiler that prints as gcc does, and fails.
        fs::write(
            dir.path().join("Makefile"),
            "build:\n\t@echo \"src/main.c:1:21: error: 'x' undeclared\"; exit 2\n",
        )
        .unwrap();
        let mut app = App::new(dir.path().to_path_buf(), (120, 36));
        app.run(Command::RunTask);
        let text = screen(&app).text();
        assert!(text.contains("make build"), "the picker lists it");
        app.handle(Event::Key(cellix_input::KeyEvent::plain(
            cellix_input::Key::Enter,
        )));
        assert!(app.dock.sessions.iter().any(|s| s.name == "make build"));
        // A real build takes longer than the few seconds in which an agent that ends is
        // taken to have failed to start; its tab must stay all the same.
        let task = app
            .dock
            .sessions
            .iter_mut()
            .find(|s| s.name == "make build");
        let born = &mut task.unwrap().born;
        *born = born.checked_sub(Duration::from_secs(60)).unwrap();
        wait_for(&mut app, |app| !app.workflow.tasks.problems.is_empty());
        assert!(
            app.dock.sessions.iter().any(|s| s.name == "make build"),
            "the task's tab stays once it ends"
        );
        let rows = app.all_problems();
        let file = dir.path().join("src/main.c");
        assert_eq!(rows[&file][0].line, 0);
        assert_eq!(rows[&file][0].message, "'x' undeclared");
        let text = screen(&app).text();
        assert!(text.contains("⊗ make build failed, with 1 problem in Problems"));
        assert!(!app.problems_in_front(), "the task's tab stays in front");
        // Running it again replaces its tab rather than adding one, and Ctrl+Shift+B finds it
        // as the only build task.
        app.run(Command::RunBuildTask);
        wait_for(&mut app, |app| {
            app.workflow.tasks.runs.iter().all(|(_, taken)| *taken)
        });
        let named = app.dock.sessions.iter().filter(|s| s.name == "make build");
        assert_eq!(named.count(), 1);
        assert_eq!(app.all_problems()[&file].len(), 1, "not twice");
    }
}
