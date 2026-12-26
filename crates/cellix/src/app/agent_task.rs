//! The Task page in the app: opening it, drawing it where the file would be, and doing what
//! its buttons, rows and menus ask.

use std::path::PathBuf;

use cellix_core::Buffer;
use cellix_input::{Key, KeyEvent, MouseEvent, MouseKind};
use cellix_render::{Font, Grid, Rect};
use cellix_review::tasks::{self, Event as TaskEvent, Step, TurnStep};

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
                    .when(turn.can_undo() && !page.log_behind),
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

    pub(super) fn use_task_hit(&mut self, hit: Hit) {
        let Some(page) = &mut self.task_page else {
            return;
        };
        // What's undone goes by the turns there are now, not as the page last read them.
        if matches!(hit, Hit::UndoTurn | Hit::UndoFromHere) {
            page.catch_up();
        }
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
                    let why = if page.in_git {
                        crate::acp::NO_CHECKPOINT
                    } else {
                        "This folder isn't in git, so the turn has no checkpoint to go back to"
                    };
                    self.say(why);
                    return;
                };
                if page.log_behind {
                    self.say("This turn can't be undone yet: the log isn't written");
                    return;
                }
                if turn.end_unsaved() {
                    self.say("This turn can't be undone: where it ended wasn't saved");
                    return;
                }
                // Only what this turn wrote goes: later turns, this agent's and others', stay.
                let later = page.turns_after() > 0 || !page.others_after().is_empty();
                // The latest turn's work goes up to the tree as it is now, asked about: what
                // comes while the question stands isn't its own (codex-review).
                let root = page.root().to_path_buf();
                let history = page.history();
                let end = match &turn.until {
                    Some(until) => Some(until.clone()),
                    None => cellix_review::pin(&root, "Before undoing a turn"),
                };
                // The page's own rows are read in the background, and a file saved since isn't
                // in them: the question says what would really go back (codex-review).
                page.read_changes_later();
                let Some(end) = end else {
                    self.say("Could not save the current state");
                    return;
                };
                let Some(changes) = cellix_review::differing(&root, &commit, &end) else {
                    self.say("This turn can't be undone: git can't say what it changed");
                    return;
                };
                if changes.is_empty() {
                    self.say("This turn changed no files");
                    return;
                }
                let what = match changes.len() {
                    1 => "the file it changed".to_string(),
                    n => format!("the {n} files it changed"),
                };
                let keeping = if later {
                    ", keeping what came after"
                } else {
                    ""
                };
                let mut detail =
                    format!("Puts back {what}{keeping}. A checkpoint is kept, so you can redo.\n");
                const NAMED: usize = 6;
                for change in changes.iter().take(NAMED) {
                    detail.push_str(&format!("\n  {}", change.path.display()));
                }
                if changes.len() > NAMED {
                    detail.push_str(&format!("\n  \u{2026}and {} more", changes.len() - NAMED));
                }
                detail.push_str("\n\nAnything you changed by hand in these files during that turn goes back too.");
                let span = TurnSpan {
                    root,
                    at: turn.at,
                    start: commit,
                    end,
                    latest: turn.until.is_none(),
                    history,
                };
                self.put_question(Confirm {
                    title: format!("Undo turn {}?", turn.number),
                    detail,
                    buttons: vec![
                        ("Undo", Choice::UndoTurnOnly(span)),
                        ("Cancel", Choice::Cancel),
                    ],
                    selected: 0,
                });
            }
            Hit::UndoFromHere => {
                let history = page.history();
                let after = page.turns_after();
                let others = page.others_after();
                let Some(turn) = page.chosen_turn().cloned() else {
                    return;
                };
                let Some(commit) = turn.commit.clone() else {
                    let why = if page.in_git {
                        crate::acp::NO_CHECKPOINT
                    } else {
                        "This folder isn't in git, so the turn has no checkpoint to go back to"
                    };
                    self.say(why);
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
                // The person's own work isn't in any turn, so that it goes too is said first.
                let detail = if also.is_empty() {
                    format!(
                        "{ALL_SINCE} Files go back to how they were before \u{201c}{}\u{201d}. A checkpoint is kept, so you can redo.",
                        tasks::name_from(&turn.text)
                    )
                } else {
                    format!(
                        "{ALL_SINCE} This also undoes {} since then. A checkpoint is kept, so you can redo.",
                        also.join(" and ")
                    )
                };
                self.put_question(Confirm {
                    title,
                    detail,
                    buttons: vec![
                        ("Undo", Choice::Undo(commit, history)),
                        ("Cancel", Choice::Cancel),
                    ],
                    selected: 0,
                });
            }
            Hit::Test(index) => {
                let Some(run) = page.chosen_turn().and_then(|t| t.tests.get(index)) else {
                    return;
                };
                let text = format!("$ {}\n\n{}", run.command, run.output);
                self.show_text(&text);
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
            self.say(if page.in_git {
                "This turn has no checkpoint, so there's nothing to compare it with"
            } else {
                "This folder isn't in git, so the turn has no checkpoint to compare with"
            });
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

/// What a question to put the whole tree back begins with.
pub(super) const ALL_SINCE: &str =
    "All file changes since this point will be undone, including yours.";

/// The turn a question to undo it was about, as it stood then: where it began and ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct TurnSpan {
    pub(super) root: PathBuf,
    pub(super) at: u64,
    pub(super) start: String,
    /// The next turn's checkpoint, or for the latest one saved as the question was put.
    pub(super) end: String,
    pub(super) latest: bool,
    /// The prompts there were as it was asked (`tasks::identity`).
    pub(super) history: u64,
}

impl TurnSpan {
    /// Whether the log still says so of it. By another turn begun since, it ended elsewhere.
    fn stands(&self) -> bool {
        // Its order, or that of one after it, isn't sure till the log is written.
        if tasks::behind(&self.root) {
            return false;
        }
        let events = tasks::load(&self.root);
        // Another prompt may have a time before this one's, by another clock or one set back.
        if self.latest && tasks::identity(&events) != self.history {
            return false;
        }
        let tasks = tasks::tasks(&events, tasks::plan_title);
        let mut turns = tasks.iter().flat_map(|task| task.turns());
        let same =
            |turn: &&TurnStep| turn.at == self.at && turn.commit.as_deref() == Some(&self.start);
        turns.find(same).is_some_and(|turn| {
            if self.latest {
                turn.ended.is_none()
            } else {
                turn.until.as_deref() == Some(&self.end)
            }
        })
    }
}

impl App {
    /// Takes back one turn as it was asked about, and says what was put back and what wasn't.
    pub(super) fn undo_turn_asked(&mut self, span: &TurnSpan) {
        if !span.stands() {
            self.say("Could not undo: work went on since, so ask again");
            return;
        }
        // Only the tree saved for the question becomes a point. A past turn's end is one already,
        // or it's of a time or place that isn't undone here, and stays so (codex-review).
        if span.latest
            && let Err(why) = cellix_review::keep(&span.root, &span.start, &span.end)
        {
            self.say(format!("Could not undo: {why}"));
            return;
        }
        match cellix_review::undo_turn(&span.root, &span.start, Some(&span.end)) {
            Ok(undone) if undone.left.is_empty() => self.say(format!(
                "Put back {} file{}, and saved a point to redo",
                undone.files,
                if undone.files == 1 { "" } else { "s" }
            )),
            Ok(undone) => {
                let left = undone.left.len();
                self.say(format!(
                    "{} of {} files put back, {left} left as {}",
                    undone.files,
                    undone.files + left,
                    if left == 1 { "it is" } else { "they are" }
                ));
                let why: Vec<String> = (undone.left.iter())
                    .map(|left| format!("{}: {}", left.path.display(), left.why))
                    .collect();
                let title = match left {
                    1 => "1 file couldn't be undone".to_string(),
                    n => format!("{n} files couldn't be undone"),
                };
                let redo = (undone.files > 0).then_some("Saved a point to redo");
                self.show_not_undone(title, &why, redo);
            }
            Err(why) => self.say_not_undone(&why),
        }
    }

    /// Says an undo put nothing back, and why, a line for each file in the way.
    pub(super) fn say_not_undone(&mut self, why: &str) {
        let why: Vec<String> = why.lines().map(str::to_string).collect();
        self.say(match &why[..] {
            [one] => format!("Could not undo: {one}"),
            many => format!("Could not undo: {} files are in the way", many.len()),
        });
        // Several are files in the way of going back to a point, which then does nothing.
        let (title, after) = match why.len() {
            1 => ("Could not undo".to_string(), None),
            n => (
                format!("{n} files couldn't be put back"),
                Some("Nothing was changed"),
            ),
        };
        self.show_not_undone(title, &why, after);
    }

    /// What an undo left and why, in the question's box: the status line has room for neither.
    /// As many as fit stand there; where some don't, Show All opens them all as text, as a test's
    /// output does. `after` stands under them.
    fn show_not_undone(&mut self, title: String, why: &[String], after: Option<&str>) {
        const AROUND: usize = 8;
        let around = AROUND + after.map_or(0, |_| 2);
        let room = usize::from(self.view.size.1).saturating_sub(around).max(1);
        let width = super::CONFIRM_WIDTH.min(self.view.size.0);
        let mut detail = String::new();
        let mut shown = 0;
        let words = f32::from(width.saturating_sub(4));
        for one in why {
            let one = broken(&*self.view.measure, one, words);
            let more = if detail.is_empty() {
                one.clone()
            } else {
                format!("{detail}\n{one}")
            };
            let rows = cellix_components::dialog::lines(&*self.view.measure, &more, width).len();
            if rows + usize::from(shown + 1 < why.len()) > room {
                break;
            }
            detail = more;
            shown += 1;
        }
        let mut buttons = vec![("Close", Choice::Cancel)];
        if shown < why.len() {
            let all = format!("{title}\n\n{}\n", why.join("\n"));
            buttons.push(("Show All", Choice::ShowText(all)));
            let more = format!("\u{2026}and {} more", why.len() - shown);
            detail = [detail, more]
                .into_iter()
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
                .join("\n");
        }
        if let Some(after) = after {
            detail = format!("{detail}\n\n{after}");
        }
        self.put_question(Confirm {
            title,
            detail,
            buttons,
            selected: 0,
        });
    }

    /// Opens text of Cellix's own in a tab, to read, over whatever is in front but a proposal that
    /// waits for its answer. Closing it goes back there.
    pub(super) fn show_text(&mut self, text: &str) {
        let editor = Editor::new(
            Buffer::from_text(text),
            self.view.measure.clone(),
            self.registry.clone(),
        );
        let over = TextOver {
            text: editor.object,
            editor: self.editors.get(self.active()).map(|e| e.object),
            task: self.task_shown(),
            review: self.review.take_unasked(),
        };
        self.settings_page = None;
        self.compass_page = None;
        self.setup_page = None;
        self.editors.push(editor);
        self.set_active(self.editors.len() - 1);
        self.text_over = Some(over);
    }

    /// Closes the text `show_text` opened, where it's editor `index` and still what was opened
    /// last, and shows what it was opened over.
    pub(super) fn close_text(&mut self, index: usize) -> bool {
        let text = self.editors.get(index).map(|e| e.object);
        let Some(over) = self.text_over.take_if(|over| Some(over.text) == text) else {
            return false;
        };
        if let Some(cleared) = self.clear_to_close(index) {
            self.take_tab(cleared);
        }
        let last = self.editors.len().saturating_sub(1);
        let back = (over.editor).and_then(|o| self.editors.iter().position(|e| e.object == o));
        for pane in &mut self.panes {
            *pane = match (*pane).cmp(&index) {
                std::cmp::Ordering::Less => *pane,
                std::cmp::Ordering::Equal => back.unwrap_or(last),
                std::cmp::Ordering::Greater => *pane - 1,
            };
        }
        if over.task {
            self.front_task();
        }
        if let Some(mut review) = over.review.filter(|_| self.review.is_none()) {
            review.refresh();
            self.review.show(review);
        }
        true
    }
}

/// `said` with a line break in each word wider than `room`, after a `/` where one is far enough
/// along: a dialog wraps between words, and a long path lost its end at the edge.
fn broken(measure: &dyn cellix_render::Measure, said: &str, room: f32) -> String {
    let mut lines = String::new();
    let mut line = String::new();
    for c in said.chars() {
        let word = line.rfind(' ').map_or(0, |at| at + 1);
        let long =
            c != ' ' && measure.width(&format!("{}{c}", &line[word..]), Font::default()) > room;
        if long && word < line.len() {
            let half = word + (line.len() - word) / 2;
            let at = line
                .rfind('/')
                .filter(|at| *at > half)
                .map_or(line.len(), |at| at + 1);
            let rest = line.split_off(at);
            lines.push_str(&line);
            lines.push('\n');
            line = rest;
        }
        line.push(c);
    }
    lines + &line
}

/// What text of Cellix's own was opened over, to go back to as it's closed. Going to another tab
/// from it leaves this behind.
pub(super) struct TextOver {
    text: u64,
    editor: Option<u64>,
    task: bool,
    review: Option<crate::review::Review>,
}

impl TextOver {
    /// Whether an editor is the text's own.
    pub(super) fn is_of(&self, editor: Option<u64>) -> bool {
        editor == Some(self.text)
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
            attempt: None,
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
        // Its file on the page's own row under CHANGED, not the Explorer's.
        let lines: Vec<&str> = text.lines().collect();
        let heading = lines.iter().position(|l| l.contains("CHANGED  1 file"));
        let heading = heading.unwrap_or_else(|| panic!("what it changed:\n{text}"));
        let before = lines[heading].split("CHANGED").next().unwrap();
        let from = before.chars().count();
        let file: String = lines[heading + 1].chars().skip(from).collect();
        assert!(
            file.contains("unpaid.rs") && file.contains("-0"),
            "{file:?}:\n{text}"
        );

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

    /// The task's page with its last turn in front, its changes read.
    fn at_the_latest(app: &mut App) {
        app.run(Command::ShowAgentTask);
        wait_for(app, "[Undo Turn]");
    }

    fn put_undo(app: &mut App) {
        click_on(app, MouseKind::Left, "[Undo Turn]");
        assert!(app.asking.is_some(), "{}", screen(app).text());
    }

    /// Another agent begins and writes while the question to undo the latest turn stands: its
    /// yes is refused, and nothing of either goes. What's written with no turn begun isn't the
    /// turn's either: it stays, and the turn's own goes (codex-review).
    #[test]
    fn undo_turn_takes_nothing_that_came_while_its_question_stood() {
        let (dir, mut app) = worked_on();
        let root = dir.path().canonicalize().unwrap();
        at_the_latest(&mut app);
        put_undo(&mut app);
        let mut other = prompt(tasks::now(), "Add a page");
        if let Event::Prompt { session, agent, .. } = &mut other {
            (*session, *agent) = ("s2".into(), "Codex".into());
        }
        tasks::checkpoint_prompt(&root, "Add a page", Some((&root, other)));
        fs::write(root.join("page.rs"), "by the other\n").unwrap();
        app.press_button("Undo");
        let said = app.message.borrow().to_string();
        assert_eq!(said, "Could not undo: work went on since, so ask again");
        assert!(root.join("page.rs").exists() && root.join("unpaid.rs").exists());

        let (dir, mut app) = worked_on();
        let root = dir.path().canonicalize().unwrap();
        at_the_latest(&mut app);
        put_undo(&mut app);
        fs::write(root.join("mine.rs"), "by the person\n").unwrap();
        app.press_button("Undo");
        assert!(app.message.borrow().contains("Put back 1 file"));
        assert!(root.join("mine.rs").exists() && !root.join("unpaid.rs").exists());
    }

    /// A path too long for a row of the list goes on in the next one: nothing of it is lost.
    #[test]
    fn a_long_path_an_undo_leaves_is_shown_whole() {
        let long =
            "docs/how-the-reader-batches/\u{f6}ts-items-under-load-and-then-some-more-of-it.md";
        let said = format!("{long}: it's read-only");
        let (_dir, app) = worked_on();
        let measure = &*app.view.measure;
        for room in [8.0, 36.0, 52.0] {
            let broken = super::broken(measure, &said, room);
            assert_eq!(broken.replace('\n', ""), said);
            let rows = cellix_components::dialog::lines(measure, &broken, room as u16 + 4);
            for row in &rows {
                assert!(
                    measure.width(row, cellix_render::Font::default()) <= room,
                    "{rows:?}"
                );
            }
        }
        assert_eq!(
            super::broken(measure, "a b.rs: it's read-only", 9.0),
            "a b.rs: it's read-only"
        );
        let (_dir, mut app) = worked_on();
        app.handle(Input::Resize(40, 24));
        app.say_not_undone(&said);
        let text = screen(&app).text();
        let flat: String = text.split_whitespace().collect();
        assert!(flat.contains("docs/how-the-reader-batches/"), "{text}");
        assert!(text.contains("it's read-only"), "{text}");
        let whole: String = super::broken(&*app.view.measure, &said, 36.0);
        for row in whole.lines() {
            assert!(
                text.contains(row.split(' ').next().unwrap()),
                "{row:?}:\n{text}"
            );
        }
    }

    /// Turns an older Cellix saved, which can't show where they were taken: trying to undo one, the
    /// latest or one before it, changes nothing and makes none of them a point here
    /// (codex-review).
    #[test]
    fn trying_to_undo_an_old_turn_makes_no_point_of_it() {
        let (dir, mut app) = worked_on();
        let root = dir.path().canonicalize().unwrap();
        let saved = cellix_review::turns(&root);
        assert_eq!(saved.len(), 2);
        let mut listed = Process::new("git");
        let listed = (listed.arg("-C").arg(&root))
            .args(["for-each-ref", "--format=%(refname)", "refs/cellix/places/"])
            .output()
            .unwrap();
        for name in String::from_utf8(listed.stdout).unwrap().lines() {
            git(&root, &["update-ref", "-d", name]);
        }
        for (n, turn) in saved.iter().enumerate() {
            let name = format!("refs/cellix/turns/{:010}", n + 1);
            git(&root, &["update-ref", &name, &turn.commit]);
        }
        at_the_latest(&mut app);
        for past in [false, true] {
            if past {
                click_on(&mut app, MouseKind::Left, "1  Add a refund");
                wait_for(&mut app, "Turn 1");
            }
            put_undo(&mut app);
            app.press_button("Cancel");
            assert!(
                cellix_review::turns(&root).is_empty(),
                "cancelled, past: {past}"
            );
            put_undo(&mut app);
            app.press_button("Undo");
            let said = app.message.borrow().to_string();
            assert!(said.starts_with("Could not undo: "), "{said}");
            if app.asking.is_some() {
                app.press_button("Close");
            }
            assert!(cellix_review::turns(&root).is_empty(), "past: {past}");
            for turn in &saved {
                assert!(cellix_review::restore(&root, &turn.commit).is_err());
            }
            let orders = fs::read_to_string(root.join("orders.rs")).unwrap();
            assert!(orders.contains("refund_paid") && root.join("unpaid.rs").exists());
        }
    }

    /// A past turn that began at a point here and ended at a commit that's none: trying to undo it
    /// is refused, and doesn't make its end a point.
    #[test]
    fn a_past_turn_whose_end_isnt_a_point_here_makes_none_of_it() {
        let (dir, mut app) = worked_on();
        let root = dir.path().canonicalize().unwrap();
        let saved = cellix_review::turns(&root);
        let [first, second] = &saved[..] else {
            panic!("two turns: {saved:?}");
        };
        let mut listed = Process::new("git");
        let listed = (listed.arg("-C").arg(&root))
            .args(["for-each-ref", "--format=%(refname)", "--points-at"])
            .args([&second.commit, "refs/cellix/places/"])
            .output()
            .unwrap();
        let name = String::from_utf8(listed.stdout).unwrap();
        git(&root, &["update-ref", "-d", name.trim()]);
        git(
            &root,
            &["update-ref", "refs/cellix/turns/0000000001", &second.commit],
        );
        at_the_latest(&mut app);
        click_on(&mut app, MouseKind::Left, "1  Add a refund");
        wait_for(&mut app, "Turn 1");
        put_undo(&mut app);
        app.press_button("Undo");
        let said = app.message.borrow().to_string();
        assert!(said.starts_with("Could not undo: "), "{said}");
        let now: Vec<_> = cellix_review::turns(&root)
            .into_iter()
            .map(|t| t.commit)
            .collect();
        assert_eq!(now, std::slice::from_ref(&first.commit));
        assert!(cellix_review::restore(&root, &second.commit).is_err());
    }

    /// Show All brings the list in front of what was there, a file, the Task page or Review, and
    /// closing it goes back (codex-review).
    #[cfg(unix)]
    #[test]
    fn show_all_opens_in_front_and_closing_it_goes_back() {
        use std::os::unix::fs::PermissionsExt;
        for from_review in [false, true] {
            let (dir, mut app) = worked_on();
            let root = dir.path().canonicalize().unwrap();
            for n in 1..=30 {
                let file = root.join(format!("left{n:02}.rs"));
                fs::write(&file, "made\n").unwrap();
                fs::set_permissions(file, fs::Permissions::from_mode(0o444)).unwrap();
            }
            app.open(&root.join("orders.rs")).unwrap();
            app.handle(Input::Resize(150, 24));
            let there = if from_review {
                app.run(Command::OpenDiff);
                app.run(Command::UndoTurn);
                app.press_button("Undo Turn");
                "couldn't be put back"
            } else {
                at_the_latest(&mut app);
                put_undo(&mut app);
                app.press_button("Undo");
                "couldn't be undone"
            };
            let shown = screen(&app).text();
            assert!(shown.contains(there), "{shown}");
            app.press_button("Show All");
            let shown = screen(&app).text();
            assert!(shown.contains("left01.rs: it's read-only"), "{shown}");
            let whole = app.editor_mut().unwrap().buffer.text();
            assert!(whole.contains("left30.rs: it's read-only"), "{whole}");
            assert!(app.review.is_none() && !app.task_shown());
            app.run(Command::CloseTab);
            let shown = screen(&app).text();
            assert!(!shown.contains("it's read-only"), "{shown}");
            assert_eq!(
                (app.review.is_some(), app.task_shown()),
                (from_review, !from_review)
            );
            let front = app
                .editor_mut()
                .unwrap()
                .buffer
                .path()
                .unwrap()
                .to_path_buf();
            assert_eq!(front, root.join("orders.rs"));
        }
    }

    /// The question to undo a turn names what would go back, read as it's put: the page's own rows
    /// are from before a file saved just now (codex-review). What it can't learn it doesn't ask.
    #[test]
    fn undo_turn_asks_about_the_files_that_would_go_back() {
        let (dir, mut app) = worked_on();
        let root = dir.path().canonicalize().unwrap();
        at_the_latest(&mut app);
        wait_for(&mut app, "CHANGED");
        fs::write(root.join("mine.rs"), "by the person\n").unwrap();
        put_undo(&mut app);
        let asked = app.asking.as_ref().unwrap().detail.clone();
        let saved = cellix_review::turns(&root).len();
        assert!(
            asked.starts_with("Puts back the 2 files it changed."),
            "{asked}"
        );
        assert!(asked.contains("\n  mine.rs\n  unpaid.rs"), "{asked}");
        // Cancelled, it leaves no point behind, which Review would take for the last turn.
        app.press_button("Cancel");
        assert_eq!(cellix_review::turns(&root).len(), saved);
        assert_eq!(saved, 2);
        put_undo(&mut app);
        app.press_button("Undo");
        assert!(!root.join("mine.rs").exists() && !root.join("unpaid.rs").exists());

        let (dir, mut app) = worked_on();
        let root = dir.path().canonicalize().unwrap();
        at_the_latest(&mut app);
        let turn = app.task_page.as_ref().unwrap().chosen_turn().unwrap();
        let commit = turn.commit.clone().unwrap();
        let object = root
            .join(".git/objects")
            .join(&commit[..2])
            .join(&commit[2..]);
        fs::remove_file(object).unwrap();
        click_on(&mut app, MouseKind::Left, "[Undo Turn]");
        assert!(app.asking.is_none());
        let said = app.message.borrow().to_string();
        assert_eq!(
            said,
            "This turn can't be undone: git can't say what it changed"
        );
    }

    /// Undo Turn in a workspace that's a folder under the repository's top: the turn's own goes
    /// back, and what came while the question stood stays, in the folder and beside it.
    #[test]
    fn undo_turn_in_a_folder_under_the_top_takes_only_the_turns_own() {
        let dir = tempfile::tempdir().unwrap();
        let top = dir.path().canonicalize().unwrap();
        let root = top.join("app");
        fs::create_dir(&root).unwrap();
        git(&top, &["init", "-q"]);
        git(&top, &["config", "user.email", "t@example.com"]);
        git(&top, &["config", "user.name", "T"]);
        fs::write(root.join("f.rs"), "was\n").unwrap();
        fs::write(top.join("f.rs"), "the top's\n").unwrap();
        git(&top, &["add", "."]);
        git(&top, &["commit", "-qm", "start"]);
        let first = prompt(tasks::now() - MINUTE, "Change it");
        tasks::checkpoint_prompt(&root, "Change it", Some((&root, first)));
        fs::write(root.join("f.rs"), "now\n").unwrap();
        fs::write(root.join("new.rs"), "new\n").unwrap();
        let mut app = App::new(root.clone(), (150, 40));
        at_the_latest(&mut app);
        put_undo(&mut app);
        fs::write(root.join("late.rs"), "late\n").unwrap();
        fs::write(top.join("f.rs"), "late\n").unwrap();
        app.press_button("Undo");
        let said = app.message.borrow().to_string();
        assert_eq!(said, "Put back 2 files, and saved a point to redo");
        let read = |path: std::path::PathBuf| fs::read_to_string(path).ok();
        assert_eq!(read(root.join("f.rs")).as_deref(), Some("was\n"));
        assert_eq!(read(root.join("new.rs")), None);
        assert_eq!(read(root.join("late.rs")).as_deref(), Some("late\n"));
        assert_eq!(read(top.join("f.rs")).as_deref(), Some("late\n"));
    }

    /// A turn after which another began with no checkpoint saved isn't offered to undo, and says
    /// why: what it changed can't be told from what came later (codex-review).
    #[test]
    fn a_turn_whose_end_wasnt_saved_isnt_undone() {
        let (dir, mut app) = worked_on();
        let root = dir.path().canonicalize().unwrap();
        tasks::record(&root, &prompt(tasks::now(), "With no checkpoint")).unwrap();
        fs::write(root.join("later.rs"), "later\n").unwrap();
        app.run(Command::ShowAgentTask);
        wait_for(&mut app, "With no checkpoint");
        click_on(&mut app, MouseKind::Left, "2  Reject a refund");
        let text = wait_for(&mut app, "no undo, its end wasn't saved");
        assert!(!text.contains("[Undo Turn]"), "{text}");
        app.use_task_hit(super::Hit::UndoTurn);
        let said = app.message.borrow().to_string();
        assert_eq!(
            said,
            "This turn can't be undone: where it ended wasn't saved"
        );
        assert!(app.asking.is_none());
        assert!(root.join("unpaid.rs").exists() && root.join("later.rs").exists());
    }

    /// Putting the whole tree back takes what the person did by hand since then, before the
    /// question and while it stands, and that's what the question begins with, from the page and
    /// by the command alike (codex-review on #397).
    #[test]
    fn a_whole_tree_undo_says_first_that_the_persons_changes_go() {
        for by_command in [true, false] {
            let (dir, mut app) = worked_on();
            let root = dir.path().canonicalize().unwrap();
            fs::write(root.join("by-hand.rs"), "mine\n").unwrap();
            app.run(Command::ShowAgentTask);
            wait_for(&mut app, "Reject a refund");
            if by_command {
                app.run(Command::UndoTurn);
            } else {
                at_the_latest(&mut app);
                app.use_task_hit(super::Hit::UndoFromHere);
            }
            let asked = app.asking.as_ref().expect("a question");
            assert!(
                asked.detail.starts_with(super::ALL_SINCE),
                "{}",
                asked.detail
            );
            fs::write(root.join("meanwhile.rs"), "mine too\n").unwrap();
            app.answer_question(if by_command { "Undo Turn" } else { "Undo" });
            let said = app.message.borrow().to_string();
            assert!(said.contains("saved a point to redo"), "{said}");
            for gone in ["by-hand.rs", "meanwhile.rs", "unpaid.rs"] {
                assert!(!root.join(gone).exists(), "{gone} is there");
            }
            // The point to redo has them, and is what the command goes to next.
            app.run(Command::UndoTurn);
            app.answer_question("Undo Turn");
            for back in ["by-hand.rs", "meanwhile.rs", "unpaid.rs"] {
                assert!(root.join(back).exists(), "{back} isn't back");
            }
        }
    }

    /// A prompt that began once the question stood, and whose hook was killed: its agent works all
    /// the same, so what it wrote stays and it's asked again, by the command and from the page
    /// (codex-review on #398). Asked anew, it says that a turn without a checkpoint goes too.
    #[test]
    fn a_whole_tree_undo_asks_again_once_a_prompt_has_begun() {
        for by_command in [true, false] {
            let (dir, mut app) = worked_on();
            let root = dir.path().canonicalize().unwrap();
            app.run(Command::ShowAgentTask);
            wait_for(&mut app, "Reject a refund");
            if by_command {
                app.run(Command::UndoTurn);
            } else {
                at_the_latest(&mut app);
                app.use_task_hit(super::Hit::UndoFromHere);
            }
            assert!(app.asking.is_some());
            let begins = Event::Begins {
                at: tasks::now(),
                attempt: "killed".into(),
            };
            tasks::record(&root, &begins).unwrap();
            fs::write(root.join("b.rs"), "by the other agent\n").unwrap();
            app.answer_question(if by_command { "Undo Turn" } else { "Undo" });
            let said = app.message.borrow().to_string();
            assert_eq!(said, "Could not undo: work went on since, so ask again");
            assert!(root.join("b.rs").exists() && root.join("unpaid.rs").exists());
            app.run(Command::UndoTurn);
            let detail = app.asking.take().unwrap().detail;
            assert!(detail.contains("no checkpoint of its own"), "{detail}");
        }
    }

    /// A turn that went without a checkpoint says so where Undo would stand, not that the folder
    /// isn't in git, and Undo Turn says what it would take with it (#397).
    #[test]
    fn a_turn_without_a_checkpoint_says_why_it_cant_be_undone() {
        let (dir, mut app) = worked_on();
        let root = dir.path().canonicalize().unwrap();
        tasks::record(&root, &prompt(tasks::now(), "Went without one")).unwrap();
        app.run(Command::ShowAgentTask);
        wait_for(&mut app, "Went without one");
        let text = wait_for(&mut app, "no undo, it has no checkpoint");
        assert!(!text.contains("[Undo Turn]"), "{text}");
        assert!(!text.contains("isn't in git"), "{text}");
        for hit in [super::Hit::UndoTurn, super::Hit::UndoFromHere] {
            app.use_task_hit(hit);
            let said = app.message.borrow().to_string();
            assert_eq!(said, "This turn has no checkpoint, so it can't be undone");
            assert!(app.asking.is_none());
        }
        app.run(Command::UndoTurn);
        let detail = app.asking.as_ref().unwrap().detail.clone();
        assert!(
            detail.contains("The last turn has no checkpoint of its own"),
            "{detail}"
        );
    }

    /// What an undo leaves is listed whole, each file with its reason, where it can be read: the
    /// status line has the count. In a narrow window too; many are opened as text by Show All.
    #[cfg(unix)]
    #[test]
    fn what_an_undo_leaves_is_listed_with_why_at_any_width() {
        use std::os::unix::fs::PermissionsExt;
        let flat = |app: &App| {
            let text = screen(app).text();
            text.split_whitespace().collect::<Vec<_>>().join(" ")
        };
        for (width, files) in [(80, 2), (40, 2), (80, 30), (40, 30)] {
            let (dir, mut app) = worked_on();
            let root = dir.path().canonicalize().unwrap();
            let name = |n: usize| format!("left{n:02}.rs");
            for n in 1..=files {
                fs::write(root.join(name(n)), "made\n").unwrap();
            }
            at_the_latest(&mut app);
            put_undo(&mut app);
            for n in 1..=files {
                let readable = fs::Permissions::from_mode(0o444);
                fs::set_permissions(root.join(name(n)), readable).unwrap();
            }
            app.handle(Input::Resize(width, 24));
            app.press_button("Undo");
            let said = app.message.borrow().to_string();
            let count = format!(
                "1 of {} files put back, {files} left as they are",
                files + 1
            );
            assert_eq!(said, count);
            let shown = flat(&app);
            assert!(
                shown.contains(&format!("{files} files couldn't be undone"))
                    && shown.contains("Saved a point to redo"),
                "{shown}"
            );
            assert!(shown.contains("left01.rs: it's read-only"), "{shown}");
            if files == 2 {
                assert!(shown.contains("left02.rs: it's read-only"), "{shown}");
                app.press_button("Close");
            } else {
                assert!(
                    shown.contains("\u{2026}and ") && shown.contains("[Close]"),
                    "{shown}"
                );
                app.press_button("Show All");
                let whole = app.editor_mut().unwrap().buffer.text();
                assert!(whole.contains("left01.rs: it's read-only"), "{whole}");
                assert!(whole.contains("left30.rs: it's read-only"), "{whole}");
            }
            // Going back to the point altogether does nothing, and lists what's in the way.
            app.say_not_undone("a.rs: it's read-only\nb.rs: it's read-only");
            let shown = flat(&app);
            for said in [
                "2 files couldn't be put back",
                "a.rs: it's read-only",
                "b.rs: it's read-only",
                "Nothing was changed",
            ] {
                assert!(shown.contains(said), "{shown}");
            }
            assert!(!shown.contains("[Show All]"), "all of it is here: {shown}");
            let said = app.message.borrow().to_string();
            assert_eq!(said, "Could not undo: 2 files are in the way");
        }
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
            attempt: None,
        };
        tasks::record(&root, &codex).unwrap();
        app.run(Command::ShowAgentTask);
        wait_for(&mut app, "1 file +1 -0");
        click_on(&mut app, MouseKind::Right, "1  Add a refund route");
        click_on(&mut app, MouseKind::Left, "Undo From Here");
        // The question's own columns: beside it stands the page.
        let area = app.confirm_area(app.asking.as_ref().expect("a question"));
        let grid = screen(&app);
        let mut text = String::new();
        for y in area.y..area.bottom() {
            text.extend((area.x..area.right()).map(|x| grid.cell(x, y).symbol.as_str()));
            text.push(' ');
        }
        let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
        assert!(text.contains("Undo turn 1 and the one after it?"), "{text}");
        assert!(
            text.contains(
                "All file changes since this point will be undone, including yours. This also \
                 undoes Codex's turn since then."
            ),
            "{text}"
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
