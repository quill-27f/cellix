//! The Task page in this window: a tab after the files' own, which stays in the strip until
//! it's closed. The window steps through the task and scrolls it by itself; the workspace
//! sends the task, and a plan's text once its step is chosen.
use std::path::PathBuf;

use cellix_input::Command;
use cellix_render::{Grid, Measure, Rect};
use cellix_wire::agent::AgentEvent;
use cellix_wire::review::tasks::Step;
use cellix_wire::review::threads::{Reply, Thread};
use cellix_wire::state::{Action, SHELL};
use cellix_wire::task::{At, Do, Listed, Page, Press, SINCE};
use cellix_wire::{Input, Key, MouseKind};

use super::{Hit, LinkPick, Out, Over, Replica, Window};
use crate::agent_task::{self as page, Changed, Context, Given, View};
use crate::look::Look;
use crate::menu::{Item, Menu};
use crate::state::replica::Applied;

/// Rows from which the page has a row of air over its title.
pub const AIR_FROM: u16 = 20;
/// Columns the task's name has in its tab.
pub const TAB_NAME: f32 = 18.0;

/// What a row of the page's menus does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Pick {
    Show(String),
    Do(Do),
    Rename,
}

pub(super) struct Part {
    view: View,
    list: Vec<Listed>,
    comments: Vec<Thread>,
    running: Vec<AgentEvent>,
    pending: Option<PathBuf>,
    others: Option<u64>,
    /// It stands where the file would; behind, its tab stays.
    pub(super) front: bool,
    /// The first answer has come.
    read: bool,
    /// The plan's version whose text was asked for last.
    looked: Option<At>,
}

impl std::fmt::Debug for Part {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Task")
            .field("front", &self.front)
            .field("step", &self.view.step)
            .finish_non_exhaustive()
    }
}

/// What the page's tab says of the task called `name`.
pub fn title(name: Option<&str>, measure: &dyn Measure) -> String {
    match name {
        Some(name) => {
            let name = crate::measures::elide(name, TAB_NAME, measure);
            format!("Task · {name}")
        }
        None => "Task".to_string(),
    }
}

impl Part {
    fn new() -> Self {
        Self {
            view: View::default(),
            list: Vec::new(),
            comments: Vec::new(),
            running: Vec::new(),
            pending: None,
            others: None,
            front: true,
            read: false,
            looked: None,
        }
    }

    fn context<'a>(&'a self, measure: &'a dyn Measure) -> Context<'a> {
        Context {
            threads: &self.comments,
            running: &self.running,
            pending_plan: self.pending.as_deref(),
            measure,
        }
    }

    pub(super) fn title(&self, measure: &dyn Measure) -> String {
        title(self.view.task().map(|t| t.name.as_str()), measure)
    }

    fn id(&self) -> Option<String> {
        self.view.task().map(|t| t.id.clone())
    }

    fn at(&self) -> Option<At> {
        self.view.chosen().map(At::of)
    }

    fn take(&mut self, sent: Page) {
        let was = self.id().zip(self.at());
        let Page {
            list,
            task,
            changes,
            contexts,
            comments,
            state,
            pending,
            plan,
            others,
            in_git,
            log_behind,
        } = sent;
        self.read = true;
        self.others = others;
        self.pending = pending.map(PathBuf::from);
        self.comments = (comments.into_iter())
            .map(|c| Thread {
                id: c.id,
                file: c.file,
                line: c.line as usize,
                text: c.text,
                resolved: c.resolved,
                replies: vec![Reply::default(); c.replies as usize],
                ..Thread::default()
            })
            .collect();
        self.running = (task.as_ref().zip(state).into_iter())
            .map(|(task, state)| AgentEvent {
                session: task.session.clone(),
                agent: task.agent.clone(),
                state,
                detail: String::new(),
                folder: String::new(),
                pid: None,
                transcript: String::new(),
                name: String::new(),
                prompt: String::new(),
                by: None,
            })
            .collect();
        let mut given = Given {
            contexts: contexts.into_iter().collect(),
            plan: plan.map(|plan| (plan.at, plan.text)),
            switches: list.len() > 1,
            ..Given::default()
        };
        // A plan chosen here since keeps the text it has till its own comes.
        let kept = self.view.given.take().and_then(|g| g.plan);
        if given.plan.is_none() {
            given.plan = kept;
        }
        self.view.changes.clear();
        for of in changes {
            let turn = (task.iter().flat_map(|t| t.turns())).find(|turn| turn.at == of.turn);
            let Some(turn) = turn else { continue };
            let key = page::turn_key(turn);
            let tally = (of.count as usize, of.added as usize, of.removed as usize);
            given.tallies.insert(key.clone(), tally);
            let files = of.files.into_iter().map(|file| Changed {
                path: PathBuf::from(file.path),
                status: file.status,
                added: file.added as usize,
                removed: file.removed as usize,
            });
            self.view.changes.insert(key, files.collect());
        }
        self.list = list;
        self.view.given = Some(given);
        self.view.in_git = in_git;
        self.view.log_behind = log_behind;
        self.view.tasks = task.into_iter().collect();
        self.view.shown = 0;
        let steps = self.view.task().map_or(&[][..], |t| &t.steps);
        let same = was.filter(|(id, _)| self.id().as_ref() == Some(id));
        match same.and_then(|(_, at)| steps.iter().position(|s| At::of(s) == at)) {
            Some(step) => self.view.step = step,
            None => {
                self.view.show_task(0);
                self.looked = None;
            }
        }
    }

    /// The chosen version of a plan, where its text is still to be asked for.
    fn wanted(&mut self) -> Option<At> {
        let at = self.at().filter(|at| at.plan)?;
        let held = self.view.given.as_ref().and_then(|g| g.plan.as_ref());
        if held.is_some_and(|(held, _)| *held == at.at) || self.looked == Some(at) {
            return None;
        }
        self.looked = Some(at);
        Some(at)
    }
}

impl Window {
    pub(super) fn task_area(&self) -> Option<Rect> {
        let sheet = Self::compass_area(&self.layout())?;
        let air = u16::from(sheet.h > AIR_FROM);
        Some(Rect::new(sheet.x, sheet.y + air, sheet.w, sheet.h - air))
    }

    fn task_act(&mut self, replica: &Replica, press: Press) -> Vec<Out> {
        self.act_on(replica, SHELL, Action::Task(Box::new(press)))
    }

    /// Opens the page on the work an agent did last here, or brings it forward as it was left.
    pub(super) fn show_task(&mut self, replica: &Replica) -> Vec<Out> {
        if replica.minor < SINCE {
            self.said = Some("Update the server to show an agent's task here".into());
            return Vec::new();
        }
        let mut out = Vec::new();
        if self.settings.is_some() {
            out.extend(self.close_settings(replica));
        }
        out.extend(self.close_setup(replica));
        out.extend(self.close_compass(replica));
        out.extend(self.close_review(replica));
        self.side.focused = false;
        let part = self.task.get_or_insert_with(|| Box::new(Part::new()));
        part.front = true;
        let id = part.id();
        out.extend(self.task_act(replica, Press::Open(id)));
        out
    }

    pub(super) fn close_task(&mut self, replica: &Replica) -> Vec<Out> {
        if self.task.take().is_none() {
            return Vec::new();
        }
        self.task_act(replica, Press::Close)
    }

    /// A file came to the front, where the page was.
    pub(super) fn task_behind(&mut self) {
        if let Some(part) = &mut self.task {
            part.front = false;
        }
    }

    pub(super) fn take_task(&mut self, replica: &Replica, applied: &Applied) -> Vec<Out> {
        let Some(part) = &mut self.task else {
            return Vec::new();
        };
        if let Some(sent) = &applied.task {
            part.take((**sent).clone());
        }
        if applied.snapshot {
            part.looked = None;
            let id = part.id();
            return self.task_act(replica, Press::Open(id));
        }
        self.look_at_plan(replica)
    }

    fn look_at_plan(&mut self, replica: &Replica) -> Vec<Out> {
        let wanted = (self.task.as_mut()).and_then(|part| Some((part.id()?, part.wanted()?)));
        wanted.map_or_else(Vec::new, |(task, step)| {
            self.task_act(replica, Press::Look { task, step })
        })
    }

    pub(super) fn draw_task(&mut self, look: Look, grid: &mut Grid) {
        let (Some(sheet), Some(area)) = (Self::compass_area(&self.layout()), self.task_area())
        else {
            return;
        };
        let Some(part) = &self.task else {
            return;
        };
        grid.fill(sheet, look.theme.text);
        if part.read {
            let context = part.context(look.measure);
            part.view.draw(grid, area, self.hover, &context, look.theme);
        } else {
            let style = cellix_render::Style {
                fg: look.theme.status.fg,
                ..look.theme.text
            };
            grid.label(area.x + 2, area.y, "Reading the task…", style, area.right());
        }
    }

    /// The page's columns as Find reads them, and each one's scroll.
    pub(super) fn look_task(
        &self,
        area: Rect,
        rows: usize,
        measure: &dyn Measure,
    ) -> Vec<(Rect, usize, usize)> {
        self.task.as_ref().map_or_else(Vec::new, |part| {
            let context = part.context(measure);
            part.view.scrolling(area, rows, &context, &self.theme)
        })
    }

    pub(super) fn scroll_task(&mut self, area: Rect, part: usize, top: usize) {
        if let Some(task) = &mut self.task {
            task.view.scroll_to(area, part, top);
        }
    }

    pub(super) fn draw_task_in(&self, grid: &mut Grid, area: Rect, measure: &dyn Measure) {
        if let Some(part) = self.task.as_ref().filter(|part| part.read) {
            let context = part.context(measure);
            part.view.draw(grid, area, None, &context, &self.theme);
        }
    }

    /// Shows the tab `by` steps on where the page's tab is the one left or the one reached;
    /// None where only files are passed.
    pub(super) fn step_past_task(&mut self, by: i64) -> Option<()> {
        let front = self.task.as_ref()?.front;
        let (first, last) = (self.chrome.nth(1), self.chrome.nth(9));
        if front {
            let next = if by > 0 { first } else { last };
            if next.is_some() {
                self.pick(next);
            }
            return Some(());
        }
        let edge = if by > 0 { last } else { first };
        (edge.is_none() || edge == self.active()).then(|| self.front_task())
    }

    /// Shows the page where the tab counted `n` is its own.
    pub(super) fn show_task_tab(&mut self, n: u8) -> Option<()> {
        self.task.as_ref()?;
        let files = self.chrome.count();
        (n == 9 || usize::from(n) == files + 1).then(|| self.front_task())
    }

    fn front_task(&mut self) {
        if let Some(part) = &mut self.task {
            part.front = true;
            self.side.focused = false;
        }
    }

    pub(super) fn task_input(
        &mut self,
        replica: &mut Replica,
        input: &Input,
        measure: &dyn Measure,
    ) -> Option<Vec<Out>> {
        self.task.as_ref()?;
        if let Input::Mouse { kind, x, y, .. } = input {
            match (self.hit(x.max(0.) as u16, y.max(0.) as u16), kind) {
                (Some(Hit::TaskClose), MouseKind::Left | MouseKind::Middle)
                | (Some(Hit::TaskTab), MouseKind::Middle) => {
                    return Some(self.close_task(replica));
                }
                (Some(Hit::TaskTab), MouseKind::Left) => {
                    self.front_task();
                    return Some(Vec::new());
                }
                _ => {}
            }
        }
        if self.over() != Some(Over::Task) {
            return None;
        }
        let area = self.task_area()?;
        match input {
            Input::Mouse {
                kind, x, y, steps, ..
            } => {
                let (x, y) = (x.max(0.) as u16, y.max(0.) as u16);
                let sheet = Self::compass_area(&self.layout())?;
                if !sheet.contains(x, y) {
                    return None;
                }
                let part = self.task.as_ref()?;
                let hit = (part.view).hit(area, x, y, &part.context(measure), &self.theme);
                match kind {
                    MouseKind::Left => {
                        self.side.focused = false;
                        if let Some(hit) = hit {
                            return Some(self.use_task(replica, hit, area, measure));
                        }
                    }
                    MouseKind::Right => {
                        if let Some(page::Hit::Step(step)) = hit {
                            self.task.as_mut()?.view.choose(step);
                            self.task_step_menu((x, y.saturating_add(1)), measure);
                            return Some(self.look_at_plan(replica));
                        }
                    }
                    MouseKind::ScrollUp | MouseKind::ScrollDown => {
                        let by = 3 * isize::from((*steps).max(1));
                        let by = if *kind == MouseKind::ScrollUp {
                            -by
                        } else {
                            by
                        };
                        self.task.as_mut()?.view.scroll_by(area, x, by);
                    }
                    _ => return None,
                }
                Some(Vec::new())
            }
            Input::Key { key, mods, .. } if !self.side.focused => {
                let view = &mut self.task.as_mut()?.view;
                match key {
                    // Back to the file; the tab stays in the strip.
                    Key::Esc => self.task_behind(),
                    Key::Down | Key::Right if !mods.ctrl && !mods.alt => view.step_by(1),
                    Key::Up | Key::Left if !mods.ctrl && !mods.alt => view.step_by(-1),
                    Key::Enter => {
                        let hit = match view.chosen() {
                            Some(Step::Turn(_)) => page::Hit::ReviewTurn,
                            Some(Step::Plan(_)) => page::Hit::OpenPlan,
                            None => return Some(Vec::new()),
                        };
                        return Some(self.use_task(replica, hit, area, measure));
                    }
                    // Typing has nowhere to go here, and mustn't reach the file behind.
                    Key::Char(_) if !mods.ctrl && !mods.alt => {}
                    Key::Backspace | Key::Delete | Key::Tab => {}
                    _ => return None,
                }
                Some(self.look_at_plan(replica))
            }
            Input::Text(_) if !self.side.focused => Some(Vec::new()),
            _ => None,
        }
    }

    fn use_task(
        &mut self,
        replica: &mut Replica,
        hit: page::Hit,
        area: Rect,
        measure: &dyn Measure,
    ) -> Vec<Out> {
        let Some(part) = &mut self.task else {
            return Vec::new();
        };
        let what = match hit {
            page::Hit::Step(step) => {
                part.view.choose(step);
                return self.look_at_plan(replica);
            }
            page::Hit::Previous | page::Hit::Next => {
                let by = if hit == page::Hit::Next { 1 } else { -1 };
                part.view.step_by(by);
                return self.look_at_plan(replica);
            }
            page::Hit::Switch(row) => {
                self.task_switch_menu((area.x + 2, row.saturating_add(1)), measure);
                return Vec::new();
            }
            page::Hit::ReviewAll => Do::ReviewAll,
            page::Hit::ReviewTurn => Do::ReviewTurn,
            page::Hit::UndoTurn => Do::UndoTurn,
            page::Hit::UndoFromHere => Do::UndoFromHere,
            page::Hit::File(path) => Do::File(path.to_string_lossy().into_owned()),
            page::Hit::Test(run) => Do::Test(run as u32),
            page::Hit::Thread(id) => {
                let mut out = self.task_do(replica, Do::Thread(id));
                if !self.side.shows(super::side::Panel::Comments) {
                    out.extend(
                        self.command(replica, Command::ShowComments, measure)
                            .unwrap_or_default(),
                    );
                }
                return out;
            }
            page::Hit::Approve => Do::Approve,
            page::Hit::SendBack => Do::SendBack,
            page::Hit::OpenPlan => Do::OpenPlan,
            page::Hit::ComparePlan => Do::ComparePlan,
            page::Hit::Transcript => Do::Transcript,
        };
        self.task_do(replica, what)
    }

    fn task_do(&mut self, replica: &Replica, what: Do) -> Vec<Out> {
        let shown = self.task.as_ref();
        let Some((task, step)) = shown.and_then(|part| Some((part.id()?, part.at()?))) else {
            return Vec::new();
        };
        self.task_act(replica, Press::Do { task, step, what })
    }

    fn task_step_menu(&mut self, at: (u16, u16), measure: &dyn Measure) {
        let Some(part) = &self.task else {
            return;
        };
        let item = |label: &'static str, pick| Item::new(label, LinkPick::Task(pick));
        let mut items = Vec::new();
        if let Some(turn) = part.view.chosen_turn() {
            items.push(item("Review Turn", Pick::Do(Do::ReviewTurn)));
            items.push(
                item("Undo Turn", Pick::Do(Do::UndoTurn))
                    .when(turn.can_undo() && !part.view.log_behind),
            );
            // The whole tree back to before it, where anything came after.
            if part.view.turns_after() > 0 || part.others.is_some_and(|at| at >= turn.at) {
                items.push(
                    item("Undo From Here", Pick::Do(Do::UndoFromHere)).when(turn.commit.is_some()),
                );
            }
            items.push(
                item("Start a New Task Here", Pick::Do(Do::Split))
                    .when(turn.number > 1)
                    .after_rule(),
            );
        }
        items.push(item("Rename Task…", Pick::Rename).after_rule());
        self.task_menu(at, items, measure);
    }

    /// Lists the tasks here, newest first, to switch to one.
    fn task_switch_menu(&mut self, at: (u16, u16), measure: &dyn Measure) {
        let Some(part) = &self.task else {
            return;
        };
        let shown = part.id();
        let mut items: Vec<Item<LinkPick>> = (part.list.iter())
            .map(|task| {
                let state = match (task.waiting, task.turns) {
                    (true, _) => "plan waiting".to_string(),
                    (false, 1) => "1 turn".to_string(),
                    (false, turns) => format!("{turns} turns"),
                };
                let label = format!("{}  ·  {}, {state}", task.name, task.agent);
                Item::new(label, LinkPick::Task(Pick::Show(task.id.clone())))
                    .when(Some(&task.id) != shown.as_ref())
            })
            .collect();
        items.push(Item::new("Rename This Task…", LinkPick::Task(Pick::Rename)).after_rule());
        self.task_menu(at, items, measure);
    }

    fn task_menu(&mut self, at: (u16, u16), items: Vec<Item<LinkPick>>, measure: &dyn Measure) {
        let screen = Rect::new(0, 0, self.size.0, self.size.1);
        self.menu = Some(Menu::new(at, items, measure, screen));
    }

    pub(super) fn pick_task(&mut self, replica: &Replica, pick: Pick) -> Vec<Out> {
        match pick {
            Pick::Show(id) => self.task_act(replica, Press::Open(Some(id))),
            Pick::Do(what) => self.task_do(replica, what),
            Pick::Rename => {
                let task = self.task.as_ref().and_then(|part| part.view.task());
                if let Some(task) = task {
                    let field = crate::field::TextBox::new(task.name.clone());
                    self.prompt = Some((super::go_to_line::Prompt::Task, field));
                }
                Vec::new()
            }
        }
    }

    pub(super) fn rename_task(&mut self, replica: &Replica, name: String) -> Vec<Out> {
        let task = self.task.as_ref().and_then(|part| part.id());
        task.map_or_else(Vec::new, |task| {
            self.task_act(replica, Press::Rename { task, name })
        })
    }
}
