//! The Task page in the app: opening it, drawing it where the file would be, and doing what
//! its buttons, rows and menus ask.

use std::path::PathBuf;

use cellix_core::Buffer;
use cellix_input::{Key, KeyEvent, MouseEvent, MouseKind};
use cellix_render::{Font, Grid, Rect};
use cellix_review::tasks::{self, Event as TaskEvent, Step};

use super::{
    App, Choice, Command, Confirm, Front, Overlay, Prompt, PromptAction, TAB_PADDING,
    TASK_AIR_FROM, TASK_TAB_ICON, TASK_TAB_NAME,
};
use crate::agent_task::{Context, Hit, TaskPage};
use crate::editor::Editor;
use crate::menu::{Action as MenuAction, Item as MenuItem};
use crate::theme::Theme;

/// What a row of a Task page menu does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Act {
    /// Shows another task, by its place in the page's list.
    Show(usize),
    ReviewTurn,
    UndoTurn,
    UndoFromHere,
    Split,
    Rename,
}

impl App {
    pub(super) fn task_shown(&self) -> bool {
        self.task_shown && self.task_page.is_some()
    }

    /// Opens the Task page on the work an agent did last here, or where it was left. It's a
    /// tab among the files', which stays in the strip until it's closed.
    pub(super) fn show_task_page(&mut self) {
        let root = self.workspace.root().to_path_buf();
        match &mut self.task_page {
            Some(page) if page.root() == root => page.reload(),
            _ => self.task_page = Some(TaskPage::new(root)),
        }
        self.front_task();
    }

    /// Brings the Task page's tab to the front, as it was left.
    pub(super) fn front_task(&mut self) {
        if self.task_page.is_some() {
            self.leave_review(super::Until::Page);
            self.settings_page = None;
            self.task_shown = true;
        }
    }

    /// Closes the Task page's tab, which leaves the file that was behind it.
    pub(super) fn close_task_page(&mut self) {
        self.task_page = None;
        self.task_shown = false;
    }

    /// Where the Task page's tab stands among the tabs while it's open: after every file's.
    pub(super) fn task_tab(&self) -> Option<usize> {
        self.task_page.is_some().then_some(self.editors.len())
    }

    /// What the tab says: the task in view, as much of its name as a tab has room for.
    pub(super) fn task_tab_title(&self) -> String {
        let task = self.task_page.as_ref().and_then(|page| page.task());
        match task {
            Some(task) => {
                let name = crate::context::elide(&task.name, TASK_TAB_NAME, &*self.view.measure);
                format!("Task · {name}")
            }
            None => "Task".to_string(),
        }
    }

    /// Columns that tab takes: a file's tab's, and on cells its mark's, which a file's tab
    /// has only where there are pictures.
    pub(super) fn task_tab_width(&self) -> u16 {
        let name = self
            .view
            .measure
            .width(&self.task_tab_title(), Font::default());
        if self.view.measure.in_cells() {
            return name.ceil() as u16 + TAB_PADDING + TASK_TAB_ICON;
        }
        self.tab_columns(name)
    }

    /// Where the page stands: under the tabs, with a row of air over its title when the
    /// window has rows to spare.
    pub(super) fn task_area(&self) -> Rect {
        let sheet = self.sheet_area();
        let air = u16::from(sheet.h > TASK_AIR_FROM);
        Rect::new(sheet.x, sheet.y + air, sheet.w, sheet.h - air)
    }

    pub(super) fn task_context(&self) -> Context<'_> {
        Context {
            threads: &self.threads,
            running: &self.agents.running,
            pending_plan: self.plan.as_ref().map(|p| p.path.as_path()),
            measure: &*self.view.measure,
        }
    }

    /// Draws the page if it's in view, and says whether it was.
    pub(super) fn draw_task_page(&self, grid: &mut Grid, theme: &Theme) -> bool {
        let Some(page) = self.task_page.as_ref().filter(|_| self.task_shown) else {
            return false;
        };
        // Its tab is lit among the files', and the icons at the top right stand in that row.
        self.draw_tabs(grid);
        grid.fill(self.sheet_area(), theme.text);
        page.draw(
            grid,
            self.task_area(),
            self.view.hover,
            &self.task_context(),
            theme,
        );
        true
    }

    /// Takes in what changed since the page was drawn. Says whether to draw it again.
    pub(super) fn poll_task_page(&mut self) -> bool {
        if !self.task_shown {
            return false;
        }
        self.task_page.as_mut().is_some_and(TaskPage::poll)
    }

    /// A turn that is still going changes the tree, so what it changed is read again now
    /// and then.
    pub(super) fn refresh_task_page(&mut self) {
        if let Some(page) = self.task_page.as_mut().filter(|p| !p.is_reading())
            && self.task_shown
        {
            page.read_changes_later();
        }
    }

    pub(super) fn task_key(&mut self, key: KeyEvent) -> bool {
        if !self.task_shown() || self.review.is_some() {
            return false;
        }
        let Some(page) = &mut self.task_page else {
            return false;
        };
        match key.key {
            // Back to the file; the tab stays in the strip.
            Key::Esc => self.task_shown = false,
            Key::Down | Key::Right => page.step_by(1),
            Key::Up | Key::Left => page.step_by(-1),
            Key::Enter => match page.chosen() {
                Some(Step::Turn(_)) => self.use_task_hit(Hit::ReviewTurn),
                Some(Step::Plan(_)) => self.use_task_hit(Hit::OpenPlan),
                None => {}
            },
            // Typing has nowhere to go on this page, and mustn't reach the file behind it.
            // Ctrl keys and the like still reach the app, so Ctrl+P works from here.
            Key::Char(_) if !key.mods.ctrl && !key.mods.alt => {}
            Key::Backspace | Key::Delete | Key::Tab => {}
            _ => return false,
        }
        true
    }

    /// Handles the pointer over the page. Says whether it was the page's.
    pub(super) fn task_mouse(&mut self, mouse: MouseEvent) -> bool {
        // The row of tabs over the page is the strip's own.
        let sheet = self.sheet_area();
        if !self.task_shown() || self.review.is_some() || !sheet.contains(mouse.x, mouse.y) {
            return false;
        }
        let area = self.task_area();
        let hit = {
            let context = self.task_context();
            let page = self.task_page.as_ref();
            page.and_then(|p| p.hit(area, mouse.x, mouse.y, &context, &self.view.theme))
        };
        match mouse.kind {
            MouseKind::Left => {
                if let Some(hit) = hit {
                    self.use_task_hit(hit);
                }
            }
            MouseKind::Right => {
                if let Some(Hit::Step(index)) = hit {
                    if let Some(page) = &mut self.task_page {
                        page.choose(index);
                    }
                    self.task_step_menu(mouse.x, mouse.y);
                }
            }
            MouseKind::ScrollUp | MouseKind::ScrollDown => {
                let delta = if mouse.kind == MouseKind::ScrollUp {
                    -self.view.wheel_lines
                } else {
                    self.view.wheel_lines
                };
                if let Some(page) = &mut self.task_page {
                    page.scroll_by(area, mouse.x, delta);
                }
            }
            _ => {}
        }
        true
    }

    fn task_step_menu(&mut self, x: u16, y: u16) {
        let Some(page) = &self.task_page else {
            return;
        };
        let mut items = Vec::new();
        if let Some(turn) = page.chosen_turn() {
            items.push(MenuItem::new(
                "Review Turn",
                MenuAction::Task(Act::ReviewTurn),
            ));
            items.push(
                MenuItem::new("Undo Turn", MenuAction::Task(Act::UndoTurn))
                    .when(turn.commit.is_some()),
            );
            // The whole tree back to before it, where anything came after.
            if page.turns_after() > 0 || !page.others_after().is_empty() {
                items.push(
                    MenuItem::new("Undo From Here", MenuAction::Task(Act::UndoFromHere))
                        .when(turn.commit.is_some()),
                );
            }
            items.push(
                MenuItem::new("Start a New Task Here", MenuAction::Task(Act::Split))
                    .when(turn.number > 1)
                    .after_rule(),
            );
        }
        items.push(MenuItem::new("Rename Task…", MenuAction::Task(Act::Rename)).after_rule());
        self.show_menu((x, y.saturating_add(1)), items);
    }

    /// Lists the tasks here, newest first, to switch to one.
    fn task_switch_menu(&mut self, row: u16) {
        let Some(page) = &self.task_page else {
            return;
        };
        let mut order: Vec<usize> = (0..page.tasks.len()).collect();
        order.sort_by_key(|&i| std::cmp::Reverse(page.tasks[i].latest()));
        let mut items: Vec<MenuItem> = order
            .into_iter()
            .map(|i| {
                let task = &page.tasks[i];
                let turns = task.turns().count();
                let state = if task.waiting_plan().is_some() {
                    "plan waiting".to_string()
                } else {
                    format!("{turns} turn{}", if turns == 1 { "" } else { "s" })
                };
                let label = format!("{}  ·  {}, {state}", task.name, task.agent);
                MenuItem::new(label, MenuAction::Task(Act::Show(i))).when(i != page.shown)
            })
            .collect();
        items.push(MenuItem::new("Rename This Task…", MenuAction::Task(Act::Rename)).after_rule());
        let area = self.task_area();
        self.show_menu((area.x + 2, row.saturating_add(1)), items);
    }

    pub(super) fn run_task_act(&mut self, act: Act) {
        match act {
            Act::Show(index) => {
                if let Some(page) = &mut self.task_page {
                    page.show_task(index);
                }
            }
            Act::ReviewTurn => self.use_task_hit(Hit::ReviewTurn),
            Act::UndoTurn => self.use_task_hit(Hit::UndoTurn),
            Act::UndoFromHere => self.use_task_hit(Hit::UndoFromHere),
            Act::Split => {
                let event = self.task_page.as_ref().and_then(|page| page.split_here());
                if let Some(TaskEvent::Split { at, session }) = &event {
                    let id = format!("{session}@{at}");
                    self.log_task_event(event.clone().into_iter().collect());
                    if let Some(page) = &mut self.task_page
                        && let Some(index) = page.tasks.iter().position(|t| t.id == id)
                    {
                        page.show_task(index);
                        page.choose(0);
                    }
                }
            }
            Act::Rename => {
                let name = self
                    .task_page
                    .as_ref()
                    .and_then(|p| p.task())
                    .map(|t| t.name.clone())
                    .unwrap_or_default();
                let action = PromptAction::RenameTask;
                self.view.overlay = Overlay::Prompt(Prompt::new("Name this task", name, action));
            }
        }
    }

    pub(super) fn rename_task(&mut self, name: &str) {
        let event = self.task_page.as_ref().and_then(|p| p.rename(name));
        self.log_task_event(event.into_iter().collect());
    }

    /// Adds the reviewer's own events to the log, and shows what they did.
    fn log_task_event(&mut self, events: Vec<TaskEvent>) {
        let Some(page) = &mut self.task_page else {
            return;
        };
        for event in &events {
            if let Err(e) = tasks::record(page.root(), event) {
                self.say(format!("Could not save the task: {e}"));
                return;
            }
        }
        page.reload();
    }

    fn use_task_hit(&mut self, hit: Hit) {
        let Some(page) = &mut self.task_page else {
            return;
        };
        match hit {
            Hit::Step(index) => page.choose(index),
            Hit::Previous => page.step_by(-1),
            Hit::Next => page.step_by(1),
            Hit::Switch(row) => self.task_switch_menu(row),
            Hit::ReviewTurn => self.review_task_turn(None),
            Hit::File(path) => self.review_task_turn(Some(path)),
            Hit::ReviewAll => {
                let Some(first) = page.first_commit() else {
                    return;
                };
                let root = page.root().to_path_buf();
                let mut review = self.new_review(root);
                if review.show_turn(&first, None) {
                    self.show_review(review);
                } else {
                    self.say("The task's first checkpoint is gone");
                }
            }
            Hit::UndoTurn => {
                let Some(turn) = page.chosen_turn().cloned() else {
                    return;
                };
                let Some(commit) = turn.commit.clone() else {
                    self.say(
                        "This folder isn't in git, so the turn has no checkpoint to go back to",
                    );
                    return;
                };
                let files = page.changes_of(&turn).map(Vec::len);
                let what = match files {
                    Some(1) => "the file it changed".to_string(),
                    Some(n) => format!("the {n} files it changed"),
                    None => "the files it changed".to_string(),
                };
                // Only what this turn wrote goes: later turns, this agent's and others', stay.
                let later = page.turns_after() > 0 || !page.others_after().is_empty();
                let detail = if later {
                    format!(
                        "Puts back {what}, keeping what came after. A checkpoint is kept, so you can redo."
                    )
                } else {
                    format!("Puts back {what}. A checkpoint is kept, so you can redo.")
                };
                self.put_question(Confirm {
                    title: format!("Undo turn {}?", turn.number),
                    detail,
                    buttons: vec![
                        ("Undo", Choice::UndoTurnOnly(commit, turn.until.clone())),
                        ("Cancel", Choice::Cancel),
                    ],
                    selected: 0,
                });
            }
            Hit::UndoFromHere => {
                let after = page.turns_after();
                let others = page.others_after();
                let Some(turn) = page.chosen_turn().cloned() else {
                    return;
                };
                let Some(commit) = turn.commit.clone() else {
                    self.say(
                        "This folder isn't in git, so the turn has no checkpoint to go back to",
                    );
                    return;
                };
                let title = match after {
                    0 => format!("Undo turn {}?", turn.number),
                    1 => format!("Undo turn {} and the one after it?", turn.number),
                    n => format!("Undo turn {} and the {n} after it?", turn.number),
                };
                // The whole tree goes back, so other agents' work since then goes too.
                let also = others
                    .iter()
                    .map(|(agent, count)| match count {
                        1 => format!("{}'s turn", crate::agents::tab_name(agent)),
                        n => format!("{}'s {n} turns", crate::agents::tab_name(agent)),
                    })
                    .collect::<Vec<_>>();
                // The detail has one line, so when other agents' work goes too, that's what
                // it says.
                let detail = if also.is_empty() {
                    format!(
                        "Files go back to how they were before \u{201c}{}\u{201d}. A checkpoint is kept, so you can redo.",
                        tasks::name_from(&turn.text)
                    )
                } else {
                    format!(
                        "This also undoes {} since then. A checkpoint is kept, so you can redo.",
                        also.join(" and ")
                    )
                };
                self.put_question(Confirm {
                    title,
                    detail,
                    buttons: vec![("Undo", Choice::Undo(commit)), ("Cancel", Choice::Cancel)],
                    selected: 0,
                });
            }
            Hit::Test(index) => {
                let Some(run) = page.chosen_turn().and_then(|t| t.tests.get(index)) else {
                    return;
                };
                let text = format!("$ {}\n\n{}", run.command, run.output);
                let editor = Editor::new(
                    Buffer::from_text(&text),
                    self.view.measure.clone(),
                    self.registry.clone(),
                );
                self.editors.push(editor);
                self.set_active(self.editors.len() - 1);
            }
            Hit::Thread(id) => {
                let Some(thread) = self.threads.iter().find(|t| t.id == id) else {
                    return;
                };
                let (file, line) = (thread.file.clone(), thread.line);
                let path = page.root().join(&file);
                match self.open(&path) {
                    Ok(()) => {
                        let area = self.focused_area();
                        if let Some(editor) = self.editor_mut() {
                            editor.go_to_line(line, area);
                        }
                        if !self.dock.showing(Front::Comments) {
                            self.run_here(Command::ShowComments);
                        }
                    }
                    Err(e) => self.say(format!("Could not open {file}: {e}")),
                }
            }
            Hit::Transcript => {
                let Some(task) = page.task() else {
                    return;
                };
                let (agent, session) = (task.agent.clone(), task.session.clone());
                match crate::transcript::find(&agent, &session) {
                    Some(source) => self.open_transcript_file(&agent, &session, source),
                    None => self.say(format!("Can't find {agent}'s transcript for this task")),
                }
            }
            Hit::Approve => self.run_here(Command::ApprovePlan),
            Hit::SendBack => self.run_here(Command::SendBackPlan),
            Hit::ComparePlan => self.run_here(Command::ComparePlanVersions),
            Hit::OpenPlan => {
                let path = page
                    .task()
                    .zip(page.chosen_plan())
                    .and_then(|(task, plan)| page.plan_path(task, plan));
                if let Some(path) = path
                    && let Err(e) = self.open(&path)
                {
                    self.say(format!("Could not open the plan: {e}"));
                }
            }
        }
    }

    /// Opens Review on what the chosen turn changed, at a file if one is given.
    fn review_task_turn(&mut self, path: Option<PathBuf>) {
        let Some(page) = &self.task_page else {
            return;
        };
        let Some(turn) = page.chosen_turn().cloned() else {
            return;
        };
        let Some(commit) = turn.commit else {
            self.say("This folder isn't in git, so the turn has no checkpoint to compare with");
            return;
        };
        let root = page.root().to_path_buf();
        // Read, it no longer waits for the person's review.
        super::reviewer::mark_reviewed(&root, &commit);
        let mut review = self.new_review(root);
        if !review.show_turn(&commit, turn.until) {
            self.say("That turn's checkpoint is gone");
            return;
        }
        if let Some(path) = path {
            review.show_path(path);
        }
        self.show_review(review);
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::Path;
    use std::process::Command as Process;
    use std::time::{Duration, Instant};

    use cellix_input::{Event as Input, Key, KeyEvent, Mods, MouseEvent, MouseKind};
    use cellix_render::Grid;
    use cellix_review::tasks::{self, Event};
    use tempfile::TempDir;

    use super::super::{App, Command};

    const BACKGROUND: Duration = Duration::from_secs(30);
    const MINUTE: u64 = 60_000;

    fn git(dir: &Path, args: &[&str]) {
        let status = Process::new("git").arg("-C").arg(dir).args(args).status();
        assert!(status.unwrap().success(), "git {args:?}");
    }

    fn prompt(at: u64, text: &str) -> Event {
        Event::Prompt {
            at,
            session: "s1".into(),
            agent: "Claude Code".into(),
            text: text.into(),
            commit: None,
            threads: 0,
        }
    }

    /// A project where an agent planned, was sent back, was approved, worked and tested, and
    /// then took a second prompt, as its hooks log it.
    fn worked_on() -> (TempDir, App) {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        git(&root, &["init", "-q"]);
        git(&root, &["config", "user.email", "t@example.com"]);
        git(&root, &["config", "user.name", "T"]);
        fs::write(root.join("orders.rs"), "fn refund() {}\n").unwrap();
        git(&root, &["add", "."]);
        git(&root, &["commit", "-qm", "start"]);
        let start = tasks::now() - 30 * MINUTE;
        let first = prompt(start, "Add a refund route");
        tasks::checkpoint_prompt(&root, "Add a refund route", Some((&root, first)));
        // The plan's versions where the hook keeps them, out of the tree.
        let plans = root.join(".git/plans");
        fs::create_dir_all(&plans).unwrap();
        fs::write(plans.join("Plan v1.md"), "# Refunds\n\nRefund any order.\n").unwrap();
        fs::write(
            plans.join("Plan.md"),
            "# Refunds\n\nRefund paid orders only.\n",
        )
        .unwrap();
        let file = plans.join("Plan.md").display().to_string();
        let plan = |at| Event::Plan {
            at,
            session: "s1".into(),
            agent: "Claude Code".into(),
            file: file.clone(),
        };
        let answer = |at, approved: bool| Event::Answer {
            at,
            file: file.clone(),
            approved,
            note: if approved {
                String::new()
            } else {
                "Only paid orders".into()
            },
            kept: approved.then(|| plans.display().to_string()),
        };
        let test = |at, passed| Event::Test {
            at,
            session: "s1".into(),
            command: "cargo test".into(),
            passed,
            output: if passed {
                "ok".into()
            } else {
                "test refund ... FAILED".into()
            },
        };
        for event in [
            plan(start + MINUTE),
            answer(start + 2 * MINUTE, false),
            plan(start + 3 * MINUTE),
            answer(start + 4 * MINUTE, true),
        ] {
            tasks::record(&root, &event).unwrap();
        }
        fs::write(
            root.join("orders.rs"),
            "fn refund() {}\nfn refund_paid() {}\n",
        )
        .unwrap();
        tasks::record(&root, &test(start + 5 * MINUTE, false)).unwrap();
        tasks::record(&root, &test(start + 6 * MINUTE, true)).unwrap();
        let second = prompt(start + 10 * MINUTE, "Reject a refund on an unpaid order");
        tasks::checkpoint_prompt(&root, "Reject unpaid", Some((&root, second)));
        fs::write(root.join("unpaid.rs"), "fn unpaid() {}\n").unwrap();
        let app = App::new(root, (150, 40));
        (dir, app)
    }

    fn screen(app: &App) -> Grid {
        let mut grid = Grid::new(app.size().0, app.size().1, app.background());
        app.draw(&mut grid);
        grid
    }

    /// Waits for background reads until the screen shows `text`, and gives the screen.
    fn wait_for(app: &mut App, text: &str) -> String {
        let started = Instant::now();
        loop {
            app.poll();
            let shown = screen(app).text();
            if shown.contains(text) {
                return shown;
            }
            assert!(
                started.elapsed() < BACKGROUND,
                "never showed {text:?}:\n{shown}"
            );
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// Where `text` starts on the screen.
    fn spot(app: &App, text: &str) -> (u16, u16) {
        let grid = screen(app);
        for y in 0..grid.height() {
            let row = grid.row_text(y);
            if let Some(at) = row.find(text) {
                return (row[..at].chars().count() as u16, y);
            }
        }
        panic!("{text:?} isn't on screen:\n{}", grid.text());
    }

    fn click(app: &mut App, kind: MouseKind, (x, y): (u16, u16)) {
        app.handle(Input::Mouse(MouseEvent {
            kind,
            x: x + 1,
            y,
            fine_x: x as f32 + 1.0,
            fine_y: y as f32 + 0.5,
            mods: Mods::default(),
        }));
    }

    fn click_on(app: &mut App, kind: MouseKind, text: &str) {
        let at = spot(app, text);
        click(app, kind, at);
    }

    fn press(app: &mut App, key: Key) {
        app.handle(Input::Key(KeyEvent {
            key,
            mods: Mods::default(),
        }));
    }

    /// The Task page is a tab among the files'. It stays in the strip while a file is in
    /// front, a click on it brings the page back as it was left, and its × or Close Tab closes
    /// it and not the file behind. Typing on the page doesn't reach that file.
    #[test]
    fn the_task_page_is_a_tab_that_stays_in_the_strip_until_it_is_closed() {
        let (dir, mut app) = worked_on();
        let root = dir.path().canonicalize().unwrap();
        app.open(&root.join("orders.rs")).unwrap();
        app.run(Command::ShowAgentTask);
        wait_for(&mut app, "1 file +1 -0");
        let strip = |app: &App| screen(app).row_text(app.tabs_area().y);
        // A press and its release, as a click on a tab is.
        let press_tab = |app: &mut App, name: &str| {
            let at = spot(app, name);
            click(app, MouseKind::Left, at);
            click(app, MouseKind::Up, at);
        };
        let tab = "Task · Add a refund route";
        let row = strip(&app);
        assert!(row.contains("orders.rs") && row.contains(tab), "{row}");
        let (_, title) = spot(&app, "Open Transcript");
        assert!(
            title > app.tabs_area().y,
            "the page's title is under the strip"
        );

        // Typing has nowhere to go on the page, and the file behind it is left alone.
        let before = app.editors[0].buffer.text();
        press(&mut app, Key::Char('x'));
        press(&mut app, Key::Backspace);
        assert_eq!(app.editors[0].buffer.text(), before);

        // The file's tab shows the file, and the Task page's tab stays beside it.
        press_tab(&mut app, "orders.rs");
        assert!(!app.task_shown());
        let text = screen(&app).text();
        assert!(text.contains("fn refund_paid() {}"), "{text}");
        assert!(strip(&app).contains(tab), "{}", strip(&app));

        // A click on it brings the page back, where it was left.
        press_tab(&mut app, tab);
        assert!(app.task_shown());
        click_on(&mut app, MouseKind::Left, "Plan v1  sent back");
        press_tab(&mut app, "orders.rs");
        press_tab(&mut app, tab);
        assert!(app.task_shown());
        let text = screen(&app).text();
        assert!(
            text.contains("Refund any order."),
            "the step it was on:\n{text}"
        );

        // Its × closes it, and the file is in view again.
        let (x, y) = spot(&app, tab);
        let close = x + tab.chars().count() as u16 + 1;
        click(&mut app, MouseKind::Left, (close - 1, y));
        assert!(app.task_page.is_none());
        assert!(!strip(&app).contains("Task ·"), "{}", strip(&app));
        assert!(screen(&app).text().contains("fn refund_paid() {}"));

        // Close Tab closes the page's tab while it's in front, not the file behind it.
        app.run(Command::ShowAgentTask);
        app.run(Command::CloseTab);
        assert!(app.task_page.is_none());
        assert_eq!(app.editors.len(), 1, "the file stays open");
    }

    /// Find on the Task page looks through its timeline and the step beside it, and marks
    /// what it finds.
    #[test]
    fn find_looks_through_the_task_page() {
        let (_dir, mut app) = worked_on();
        app.run(Command::ShowAgentTask);
        wait_for(&mut app, "1 file +1 -0");
        app.handle(Input::Key(KeyEvent::ctrl('f')));
        let on_task = matches!(&app.view.overlay, crate::app::Overlay::Find(find)
            if find.listed && find.looked == crate::find::Looked::Task);
        assert!(on_task, "Find is the Task page's");
        for letter in "refund".chars() {
            press(&mut app, Key::Char(letter));
        }
        let grid = screen(&app);
        let text = grid.text();
        assert!(text.contains("1 of "), "{text}");
        let marked = (0..grid.height()).any(|y| {
            (0..grid.width()).any(|x| grid.cell(x, y).style.bg == app.view.theme.current_match())
        });
        assert!(marked, "the one Find is on is marked:\n{text}");
        press(&mut app, Key::Esc);
        assert!(matches!(app.view.overlay, crate::app::Overlay::None));
    }

    #[test]
    fn the_task_page_shows_a_plan_its_versions_turns_and_tests() {
        let (_dir, mut app) = worked_on();
        app.run(Command::ShowAgentTask);
        let text = wait_for(&mut app, "1 file +1 -0");
        assert!(text.contains("Add a refund route"), "{text}");
        assert!(text.contains("Plan v1  sent back"), "{text}");
        assert!(text.contains("Plan v2  approved"), "{text}");
        assert!(text.contains("tests passed"), "{text}");
        assert!(text.contains("2 turns  ·  2 test runs"), "{text}");
        // The latest step is chosen, with what it changed so far.
        assert!(text.contains("Turn 2"), "{text}");
        assert!(text.contains("unpaid.rs"), "{text}");

        // A plan version shows what was said about it and its own text.
        click_on(&mut app, MouseKind::Left, "Plan v1  sent back");
        let text = screen(&app).text();
        assert!(
            text.contains("You ") && text.contains("Only paid orders"),
            "{text}"
        );
        assert!(text.contains("Refund any order."), "{text}");
        press(&mut app, Key::Down);
        assert!(screen(&app).text().contains("Refund paid orders only."));

        // The first turn's tests, newest last, each opening its output.
        click_on(&mut app, MouseKind::Left, "1  Add a refund route");
        let text = screen(&app).text();
        assert!(text.contains("TESTS  2 runs"), "{text}");
        click_on(&mut app, MouseKind::Left, "✗ cargo test");
        assert!(screen(&app).text().contains("test refund ... FAILED"));
        // The output stands in front of the page; the palette brings the page back as it was.
        app.run(Command::ShowAgentTask);
        assert!(screen(&app).text().contains("TESTS  2 runs"));
    }

    #[test]
    fn a_narrow_task_header_wraps_and_keeps_the_approval_and_step_in_view() {
        let (dir, mut app) = worked_on();
        let root = dir.path().canonicalize().unwrap();
        let task = tasks::tasks(&tasks::load(&root), tasks::plan_title)
            .pop()
            .unwrap();
        let name = "Add a refund route for paid orders and cover rejected requests in the integration tests";
        tasks::record(
            &root,
            &Event::Rename {
                at: tasks::now(),
                task: task.id,
                name: name.into(),
            },
        )
        .unwrap();
        app.run(Command::ShowAgentTask);
        for width in [72, 80] {
            app.handle(Input::Resize(width, 40));
            let text = wait_for(&mut app, "Step 4 of 4");
            let header: Vec<_> = text
                .lines()
                .skip(app.task_area().y as usize)
                .take_while(|line| !line.contains("Step 4 of 4"))
                .map(|line| {
                    line.chars()
                        .skip(app.task_area().x as usize + 2)
                        .collect::<String>()
                })
                .collect();
            let words = header
                .iter()
                .map(|line| line.trim())
                .collect::<Vec<_>>()
                .join(" ");
            assert!(words.starts_with(name), "{text}");
            assert!(words.contains("plan v2 approved"), "{text}");
            assert!(text.contains("[Review Turn]"), "{text}");
            press(&mut app, Key::Left);
            assert!(screen(&app).text().contains("Step 3 of 4"));
            press(&mut app, Key::Right);
        }
    }

    /// At a 72-column page with the pixel measure the header keeps both actions and the
    /// whole approval phrase on screen, rather than clipping it at the sheet's edge.
    #[test]
    fn a_pixel_narrow_task_header_keeps_its_actions_and_approval_whole() {
        let (dir, mut app) = worked_on();
        let root = dir.path().canonicalize().unwrap();
        let task = tasks::tasks(&tasks::load(&root), tasks::plan_title)
            .pop()
            .unwrap();
        let name = "Add a refund route for paid orders and cover rejected requests in the integration tests";
        tasks::record(
            &root,
            &Event::Rename {
                at: tasks::now(),
                task: task.id,
                name: name.into(),
            },
        )
        .unwrap();
        app.set_measure(std::rc::Rc::new(cellix_render::FontMeasure::new(17, 50)));
        app.run(Command::ShowAgentTask);
        for width in [72, 80] {
            app.handle(Input::Resize(width, 44));
            let text = wait_for(&mut app, "Step 4 of 4");
            assert!(text.contains("Review All Changes"), "{text}");
            assert!(text.contains("Open Transcript"), "{text}");
            let header: Vec<_> = text
                .lines()
                .skip(app.task_area().y as usize)
                .take_while(|line| !line.contains("Step 4 of 4"))
                .map(|line| {
                    line.chars()
                        .skip(app.task_area().x as usize + 2)
                        .collect::<String>()
                })
                .collect();
            let words = header
                .iter()
                .map(|line| line.trim())
                .collect::<Vec<_>>()
                .join(" ");
            assert!(words.starts_with(name), "{text}");
            assert!(words.contains("plan v2 approved"), "{text}");
        }
    }

    /// The pager's arrow with nowhere to go is quiet: the next at the last step, the
    /// previous at the first, and both lit in between.
    #[test]
    fn the_pager_dims_the_arrow_with_nowhere_to_go() {
        use cellix_render::{Paint, Rgb, UNIT};
        let (_dir, mut app) = worked_on();
        app.set_measure(std::rc::Rc::new(cellix_render::FontMeasure::new(17, 36)));
        app.run(Command::ShowAgentTask);
        // The pager stands where the timeline has no column, on a narrow page.
        app.handle(Input::Resize(72, 44));
        wait_for(&mut app, "Step 4 of 4");
        let arrows = |app: &App| -> (Rgb, Rgb) {
            let grid = screen(app);
            let y = (0..grid.height())
                .find(|y| grid.row_text(*y).contains("Step"))
                .expect("the pager");
            let mut icons: Vec<(i32, Rgb)> = grid
                .paint
                .iter()
                .filter_map(|paint| match paint {
                    Paint::Icon { bounds, color, .. } if bounds.y / UNIT == i32::from(y) => {
                        Some((bounds.x, *color))
                    }
                    _ => None,
                })
                .collect();
            icons.sort_by_key(|(x, _)| *x);
            assert_eq!(icons.len(), 2, "the two arrows: {icons:?}");
            (icons[0].1, icons[1].1)
        };
        let (lit, quiet) = (app.view.theme.text.fg, app.view.theme.disabled);
        // The last step: the next arrow is quiet.
        assert_eq!(arrows(&app), (lit, quiet));
        press(&mut app, Key::Left);
        assert!(screen(&app).text().contains("Step 3 of 4"));
        assert_eq!(arrows(&app), (lit, lit), "both go somewhere");
        press(&mut app, Key::Left);
        press(&mut app, Key::Left);
        assert!(screen(&app).text().contains("Step 1 of 4"));
        assert_eq!(arrows(&app), (quiet, lit), "the first step's previous");
    }

    /// At 72 columns a turn says its whole agent name: the timestamp and name move to a row
    /// of their own rather than cutting "Claude Code" with the buttons' padding still free.
    #[test]
    fn a_narrow_turns_agent_name_moves_to_its_own_row() {
        let (_dir, mut app) = worked_on();
        app.set_measure(std::rc::Rc::new(cellix_render::FontMeasure::new(17, 36)));
        app.handle(Input::Resize(72, 44));
        app.run(Command::ShowAgentTask);
        wait_for(&mut app, "Step 4 of 4");
        let grid = screen(&app);
        let turn = (0..grid.height())
            .find(|y| grid.row_text(*y).contains("Turn 2"))
            .expect("the turn's row");
        let said = format!(
            "{} {}",
            grid.row_text(turn),
            grid.row_text(turn.saturating_add(1))
        );
        assert!(said.contains("Claude Code"), "{said:?}\n{}", grid.text());
        assert!(!said.contains("Claude…"), "{said:?}");
    }

    /// Review's Compare-with rows start where its headings and files do, and one too long for
    /// the list is cut with a "…" that stands 16 px clear of the band behind a picked row,
    /// where they started a column further left and ran 7 px past the band, cut through a
    /// letter (0.11.0's final review, 153).
    #[test]
    fn compare_with_rows_line_up_and_are_cut_clear_of_their_band() {
        use cellix_render::{Paint, UNIT};
        let (_dir, mut app) = worked_on();
        app.run(Command::ShowAgentTask);
        wait_for(&mut app, "1 file +1 -0");
        click_on(&mut app, MouseKind::Left, "1  Add a refund route");
        click_on(&mut app, MouseKind::Left, "[Review Turn]");
        let grid = screen(&app);
        let text = grid.text();
        let lines: Vec<&str> = text.lines().collect();
        let column = |line: &str, words: &str| line[..line.find(words).unwrap()].chars().count();
        let heading = lines
            .iter()
            .find(|l| l.contains("COMPARE WITH"))
            .expect("the heading");
        let second = lines
            .iter()
            .find(|l| l.contains("2  Reject"))
            .expect("the second turn");
        let first = lines
            .iter()
            .find(|l| l.contains("1  Add"))
            .expect("the first turn");
        // Its file under CHANGES, not the tab over the diff that names it too.
        let mut changes = lines.iter().skip_while(|l| !l.contains("CHANGES"));
        let file = changes.find(|l| l.contains("orders.rs")).expect("its file");
        let left = column(heading, "COMPARE WITH");
        assert_eq!(column(second, "2  Reject"), left, "{second}");
        assert_eq!(column(first, "1  Add"), left, "{first}");
        assert_eq!(column(file, "orders.rs"), left, "{file}");
        // Where there are pictures, the words of every row end 16 px clear of the band a picked
        // one has, cut with a "…" where they'd run on.
        app.set_measure(std::rc::Rc::new(cellix_render::FontMeasure::new(17, 36)));
        let grid = screen(&app);
        let y = (0..grid.height())
            .find(|y| grid.row_text(*y).contains("1  Add"))
            .expect("the picked turn");
        let (top, bottom) = (i32::from(y) * UNIT, i32::from(y + 1) * UNIT);
        let picked = app.view.theme.row_active;
        let band = grid.paint.iter().find_map(|p| match p {
            Paint::Panel {
                bounds,
                fill: Some(fill),
                ..
            } if *fill == picked && bounds.y >= top && bounds.y < bottom => Some(*bounds),
            _ => None,
        });
        let band = band.expect("the picked row's band");
        let right = (band.x + band.w) as f32 / UNIT as f32;
        let measure = cellix_render::FontMeasure::new(17, 36);
        let rows: Vec<(f32, String)> = (grid.paint.iter())
            .filter_map(|p| match p {
                Paint::Text { x, text, .. }
                    if text.starts_with("1  ") || text.starts_with("2  ") =>
                {
                    Some((*x as f32 / UNIT as f32, text.clone()))
                }
                _ => None,
            })
            .filter(|(x, _)| *x < right)
            .collect();
        assert_eq!(rows.len(), 2, "both turns: {rows:?}");
        for (x, words) in &rows {
            let end = x + cellix_render::Measure::width(&measure, words, Default::default());
            let clear = (right - end) * 17.0;
            assert!(clear >= 15.0, "{words:?}: {clear} px clear of the band");
        }
    }

    #[test]
    fn a_turn_is_reviewed_alone_and_undone_from_the_task_page() {
        let (dir, mut app) = worked_on();
        let root = dir.path().canonicalize().unwrap();
        app.run(Command::ShowAgentTask);
        wait_for(&mut app, "1 file +1 -0");
        click_on(&mut app, MouseKind::Left, "1  Add a refund route");
        click_on(&mut app, MouseKind::Left, "[Review Turn]");
        let text = screen(&app).text();
        assert!(text.contains("in the turn"), "{text}");
        assert!(text.contains("orders.rs"), "{text}");
        // A past turn is a comparison: its end asks for no commit, and names none the page
        // doesn't have.
        assert!(text.contains("That's every change here."), "{text}");
        assert!(!text.contains("Commit in the panel"), "{text}");
        assert!(!text.contains("Git: Commit Staged Changes"), "{text}");
        assert!(
            !text.contains("unpaid.rs"),
            "only what that turn changed:\n{text}"
        );
        assert!(
            !text.contains("[Keep]"),
            "a past turn is only to read:\n{text}"
        );

        press(&mut app, Key::Esc);
        assert!(screen(&app).text().contains("Turn 1"), "back on the page");
        // The step's menu puts the whole tree back, the turn after it too.
        click_on(&mut app, MouseKind::Right, "1  Add a refund route");
        click_on(&mut app, MouseKind::Left, "Undo From Here");
        let text = screen(&app).text();
        assert!(text.contains("Undo turn 1 and the one after it?"), "{text}");
        press(&mut app, Key::Enter);
        assert_eq!(
            fs::read_to_string(root.join("orders.rs")).unwrap(),
            "fn refund() {}\n"
        );
        assert!(!root.join("unpaid.rs").exists());
    }

    /// Undo Turn takes back what that turn wrote and nothing after it: turn 1's change to
    /// orders.rs goes, and turn 2's unpaid.rs stays. A file the later turn changed on the same
    /// lines is left, and named.
    #[test]
    fn undo_turn_takes_back_only_what_that_turn_wrote() {
        let (dir, mut app) = worked_on();
        let root = dir.path().canonicalize().unwrap();
        app.run(Command::ShowAgentTask);
        wait_for(&mut app, "1 file +1 -0");
        click_on(&mut app, MouseKind::Left, "1  Add a refund route");
        let text = screen(&app).text();
        assert!(text.contains("[Undo Turn]"), "{text}");
        assert!(!text.contains("[Undo From Here]"), "{text}");
        click_on(&mut app, MouseKind::Left, "[Undo Turn]");
        let flat = screen(&app)
            .text()
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        assert!(flat.contains("Undo turn 1?"), "{flat}");
        // The dialog stands over the page, so its words are read a line at a time.
        assert!(
            flat.contains("Puts back the file it changed, keeping what came"),
            "{flat}"
        );
        press(&mut app, Key::Enter);
        assert_eq!(
            fs::read_to_string(root.join("orders.rs")).unwrap(),
            "fn refund() {}\n"
        );
        assert_eq!(
            fs::read_to_string(root.join("unpaid.rs")).unwrap(),
            "fn unpaid() {}\n",
            "the later turn's file stays"
        );
        assert!(app.message.borrow().contains("Put back 1 file"));
    }

    /// Undo puts the whole tree back, so it says when another agent's work goes with it.
    #[test]
    fn undoing_a_turn_names_other_agents_turns_it_undoes() {
        let (dir, mut app) = worked_on();
        let root = dir.path().canonicalize().unwrap();
        // Between Claude Code's two turns, so its task is still the one shown.
        let codex = Event::Prompt {
            at: tasks::now() - 25 * MINUTE,
            session: "s2".into(),
            agent: "Codex".into(),
            text: "Add a currency field".into(),
            commit: None,
            threads: 0,
        };
        tasks::record(&root, &codex).unwrap();
        app.run(Command::ShowAgentTask);
        wait_for(&mut app, "1 file +1 -0");
        click_on(&mut app, MouseKind::Right, "1  Add a refund route");
        click_on(&mut app, MouseKind::Left, "Undo From Here");
        let text = screen(&app).text().replace('\n', " ");
        assert!(text.contains("Undo turn 1 and the one after it?"), "{text}");
        let flat: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
        assert!(
            flat.contains("This also undoes Codex's turn since then."),
            "{flat}"
        );
        press(&mut app, Key::Esc);
    }

    #[test]
    fn a_task_can_be_split_at_a_turn_and_renamed() {
        let (dir, mut app) = worked_on();
        let root = dir.path().canonicalize().unwrap();
        app.run(Command::ShowAgentTask);
        wait_for(&mut app, "1 file +1 -0");
        click_on(&mut app, MouseKind::Right, "2  Reject a refund");
        click_on(&mut app, MouseKind::Left, "Start a New Task Here");
        let text = screen(&app).text();
        assert!(
            text.contains("Reject a refund on an unpaid order ▾"),
            "{text}"
        );
        assert!(
            !text.contains("Plan v1"),
            "the plan stays with the first task:\n{text}"
        );

        // The arrow lists the tasks here, to go back to the first.
        let (x, y) = spot(&app, "unpaid order ▾");
        click(
            &mut app,
            MouseKind::Left,
            (x + "unpaid order ".len() as u16, y),
        );
        click_on(&mut app, MouseKind::Left, "Add a refund route  ·");
        assert!(screen(&app).text().contains("Plan v1"));

        click_on(&mut app, MouseKind::Right, "Plan v1");
        click_on(&mut app, MouseKind::Left, "Rename Task…");
        for _ in 0.."Add a refund route".len() {
            press(&mut app, Key::Backspace);
        }
        for c in "Refunds".chars() {
            press(&mut app, Key::Char(c));
        }
        press(&mut app, Key::Enter);
        assert!(screen(&app).text().contains("Refunds ▾"));
        // Both are kept in the log, so they hold the next time.
        let log = tasks::load(&root);
        assert!(log.iter().any(|e| matches!(e, Event::Split { .. })));
        assert!(
            log.iter()
                .any(|e| matches!(e, Event::Rename { name, .. } if name == "Refunds"))
        );
    }

    /// The line between the page's two columns is a hairline, as the header's rule is, with
    /// as much between its top and that rule as between its foot and the page's: it was the
    /// cells' bar and a hairline beside it, 4 px wide, and ran on into the foot. Narrow, the
    /// step's place stands in the middle between the buttons that step: by its cells it
    /// stood 34 px from one and 90 from the other.
    #[test]
    fn the_task_pages_lines_and_step_control_are_even() {
        use cellix_render::{Paint, UNIT};
        let (_dir, mut app) = worked_on();
        let airy = cellix_render::FontMeasure::new(17, 50).with_type_row(36);
        app.set_measure(std::rc::Rc::new(airy));
        app.run(Command::ShowAgentTask);
        wait_for(&mut app, "1 file +1 -0");
        let grid = screen(&app);
        let lines: Vec<cellix_render::Bounds> = grid
            .paint
            .iter()
            .filter_map(|p| match p {
                Paint::Hairline { bounds, .. } => Some(*bounds),
                _ => None,
            })
            .collect();
        let divider = lines
            .iter()
            .find(|b| b.w == 0 && b.h > 3 * UNIT)
            .expect("the line between the columns");
        // The header's rule: the nearest line across over it.
        let rule = lines
            .iter()
            .filter(|b| b.h == 0 && b.y < divider.y && b.w > 20 * UNIT)
            .max_by_key(|b| b.y)
            .expect("the header's rule");
        let column = (divider.x / UNIT) as u16;
        let rows: Vec<u16> = (0..grid.height())
            .filter(|y| grid.cell(column, *y).symbol == "│")
            .collect();
        assert!(!rows.is_empty(), "the cell tier's bar");
        for y in &rows {
            assert!(
                grid.cell(column, *y).style.painted,
                "only on cells: row {y}"
            );
        }
        let foot = i32::from(rows[rows.len() - 1] + 1) * UNIT;
        let (over, under) = (divider.y - rule.y, foot - (divider.y + divider.h));
        assert!(
            (over - under).abs() <= 1,
            "{over} over it, {under} under it"
        );

        // Narrow, the step's place between its buttons.
        app.handle(Input::Resize(70, 40));
        let grid = screen(&app);
        let place = grid.paint.iter().find_map(|p| match p {
            Paint::Text { text, x, y, .. } if text.starts_with("Step ") => {
                Some((text.clone(), *x, *y))
            }
            _ => None,
        });
        let (place, x, y) = place.expect("the step's place");
        let chips: Vec<cellix_render::Bounds> = grid
            .paint
            .iter()
            .filter_map(|p| match p {
                Paint::Panel {
                    bounds,
                    fill: Some(_),
                    shadow: false,
                    ..
                } if (bounds.y - y).abs() < UNIT => Some(*bounds),
                _ => None,
            })
            .collect();
        let before = chips.iter().filter(|b| b.x < x).map(|b| b.x + b.w).max();
        let after = chips.iter().filter(|b| b.x > x).map(|b| b.x).min();
        let (before, after) = (before.expect("◂"), after.expect("▸"));
        let wide = app
            .view
            .measure
            .width(&place, cellix_render::Font::default());
        let end = x + cellix_render::units(wide);
        let (left, right) = (x - before, after - end);
        assert!(
            (left - right).abs() <= UNIT / 8,
            "{left} before the words, {right} after them"
        );
    }

    #[test]
    fn with_no_agent_work_the_page_says_how_a_task_starts() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = App::new(dir.path().to_path_buf(), (150, 40));
        app.run(Command::ShowAgentTask);
        let text = screen(&app).text();
        assert!(text.contains("No agent work in this folder yet"), "{text}");
        assert!(text.contains("first prompt to an agent"), "{text}");
    }
}
