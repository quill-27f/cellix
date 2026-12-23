//! Compass in the window: the sidebar's view of this workspace, a project's page in the main
//! area (its map, decisions and plan then and now) with a tab of its own as Settings has, and
//! the item at the right of the bar at the foot that says what needs the person across every
//! tracked project and opens All projects, which is in the layer above every workspace
//! (`crate::above`), not in any one of them.

use std::time::{Duration, Instant};

use super::*;
use crate::compass::Waiting;
use crate::compass_view::{
    self as view, Hit as CompassHit, Page as CompassPage, View as CompassView,
};
use crate::team_core::Doing;
use cellix_review::compass::{self as model, Kind as ProjectKind};

/// Below this many columns the bar's item is its mark and the count, without its words.
const COMPASS_WORDS_FROM: u16 = 100;

/// A catch-up this window started: the agent reading a project's history in the side pane,
/// followed until its turn on it is over.
pub(crate) struct CatchUpRun {
    root: PathBuf,
    /// Its id in the project's log, which its notes carry.
    id: String,
    /// The name the agent is reached by among the agents here.
    member: String,
    /// The agent, as Cellix names it.
    agent: String,
    /// The program it runs, as a start names it.
    program: String,
    /// The day of the last catch-up that finished, which this one reads on from.
    since: Option<String>,
    /// How many times its start was asked again under another name, the one asked for being
    /// taken in the folder's broker.
    renamed: u8,
    /// How its start went: started, and its work typed in, or why not.
    answer: std::sync::mpsc::Receiver<String>,
    /// Whether its start said its work went in.
    sent: bool,
    /// When it said so: the agent's tab may still be joining this window, as where the
    /// folder's broker starts it, and a start's word of success doesn't end the catch-up
    /// until it has had a moment to.
    sent_at: Option<Instant>,
    /// When its start said it was started but not given the work, as it never said it was
    /// ready: it's given it here once it is.
    told: Option<Instant>,
    /// Whether the work is on its way in after that, its answer to come on `answer`.
    sending: bool,
    /// Whether its start has answered at all: until it has, nothing claims the agent is
    /// reading, and one that never answers is given the work (or the button) after the
    /// longest a start may take.
    answered: bool,
    /// Whether the work went in as the start's own last argument, so nothing is typed or
    /// waited for: Claude Code takes its first prompt that way.
    task_arg: bool,
    /// When its start was asked: how long it has gone unanswered.
    started_at: Instant,
    /// The work is given only by the button, not by Cellix itself: where the window took the
    /// catch-up on from an earlier one, whether the work reached it is unknown, and sending
    /// the whole of it again on a guess would run it twice.
    manual: bool,
    /// How many turns its agent had been heard to end when it started: one more is its turn
    /// on the work over. Counted by the team as its hooks' words come, so it doesn't matter
    /// whether its start's word is read before or after them.
    turns: u64,
    /// When this window took it on from an earlier one, its agent still running in its tab:
    /// a turn may be under way, so any word after this that it's done ends it.
    adopted: Option<Instant>,
    /// Whether its tab has been brought to the front: at once where this window starts it,
    /// as it joins where the folder's broker does.
    shown: bool,
}

#[cfg(test)]
impl CatchUpRun {
    /// Whether its start has said the work went in: only what its hooks say after that ends it.
    pub(crate) fn work_sent(&self) -> bool {
        self.sent
    }

    /// Holds back its start's word until the test gives it, as a folder's broker's word comes
    /// on a thread of its own, after the agent's hooks if it likes: what the start said, and
    /// where to give it.
    pub(crate) fn hold_start(
        &mut self,
    ) -> (
        std::sync::mpsc::Receiver<String>,
        std::sync::mpsc::Sender<String>,
    ) {
        let (give, held) = std::sync::mpsc::channel();
        (std::mem::replace(&mut self.answer, held), give)
    }
}

/// An agent asked for a project's Brief summary: a short-lived one started for it, or the
/// catch-up's own agent asked once more after its catch-up ended without one. Followed until
/// its turn on it is over; the one started for it is then stopped, once it wrote the summary.
pub(crate) struct BriefingRun {
    root: PathBuf,
    /// The name its tab is reached by.
    member: String,
    agent: String,
    /// The answer to the start or the message that asked it.
    answer: std::sync::mpsc::Receiver<String>,
    /// Whether that answer said the request went in: only a turn after it counts.
    sent: bool,
    /// The agent's turns ended when it was asked: one more is its turn on the summary over.
    turns: u64,
    /// When it was asked, in milliseconds: a summary saved since is its.
    since: u64,
    /// Whether its tab is closed once it has written the summary: true for an agent started
    /// for it, false for the catch-up's own, which the person may still be reading.
    stop: bool,
    /// A finished catch-up's own agent, asked once more: its tab closes when that turn is
    /// over, summary or not, as a finished catch-up's tab does.
    close: bool,
    /// The question it answers for Ask Compass, by its id; None for a summary.
    question: Option<String>,
}

/// How many times a catch-up's start is asked again under another name, where the folder's
/// broker has one of the name it asked for.
const RENAMES: u8 = 4;
/// How long a catch-up's agent sits saying nothing before the card says it's waiting for it
/// to say it's ready.
const READY_QUIET: Duration = Duration::from_secs(5);
/// How long an agent that never said it was ready shows the same screen, waiting for input,
/// before it's given its work.
const INPUT_QUIET: Duration = Duration::from_secs(2);
/// How long the work given after its start may wait to go in, as while the person types in
/// its tab, in seconds.
const SEND_WAIT: u64 = 120;
/// How long a catch-up's tab may take to join this window after its start said the work went
/// in: the folder's broker starts the agent apart from the window, and the join comes a
/// moment later. Only once it has had that long without joining does its absence end it.
const JOIN_WAIT: Duration = Duration::from_secs(5);

/// What went wrong, as a sentence the card shows.
fn sentence_of(said: &str) -> String {
    let said = said.trim();
    if said.is_empty() {
        return "It stopped on an error.".to_string();
    }
    cellix_review::compass::sentence(said)
}

/// Why a catch-up's start failed, as the card says it: the start's own words, in a person's.
/// The agents' team says them to agents, which know `catch-up` by its name.
fn start_failed(error: &str, agent: &str) -> String {
    let error = error.trim();
    // "(os error 2)" tells a person nothing.
    let error = match error.rfind(" (os error ") {
        Some(at) if error.ends_with(')') => &error[..at],
        _ => error,
    };
    if let Some(why) = error.strip_prefix("the folder's broker didn't answer: ") {
        return format!(
            "Cellix's broker for this folder didn't answer ({why}). This window starts \
             another: try again in a moment."
        );
    }
    if let Some(rest) = error.strip_prefix("could not start ")
        && let Some((_, why)) = rest.split_once(": ")
    {
        let why = why.trim_end_matches('.');
        return format!("Cellix couldn't start {agent}: {why}.");
    }
    if let Some((_, rest)) = error.split_once(" ended as it started") {
        let said = rest.trim_start_matches(':').trim();
        return if said.is_empty() {
            format!("{agent} ended as it started.")
        } else {
            format!("{agent} ended as it started, saying: {said}")
        };
    }
    if error.contains(" closed as it started") {
        return format!("{agent} ended as it started.");
    }
    sentence_of(error)
}

/// Whether an agent's screen shows it waiting at its input with nothing asked: Claude Code's
/// hint under an empty prompt, which a question such as whether to trust a folder doesn't
/// show. Only looked at where the agent never said it was ready.
fn at_input(lines: &[String]) -> bool {
    let shown = lines.iter().rev().filter(|line| !line.trim().is_empty());
    shown.take(12).any(|line| line.contains("? for shortcuts"))
}

impl App {
    /// Shows Compass in the sidebar, as its view's icon or View: Show Compass does.
    pub(super) fn show_compass(&mut self) {
        self.search.focus = None;
        self.source.focused = false;
        self.review = None;
        self.view.sidebar_view = SidebarView::Compass;
        self.view.show_sidebar = true;
        self.view.drawer = self.view_drawer();
        if self.compass.tracked(self.workspace.root()).is_some() && !self.compass.fresh {
            self.compass.read();
        }
    }

    /// What the views read Compass through.
    fn compass_source(&self) -> &dyn cellix_components::compass::Source {
        &self.compass
    }

    pub(super) fn draw_compass_side(&self, grid: &mut Grid, area: Rect, theme: &Theme) {
        let state = (
            self.compass_source(),
            self.workspace.root(),
            &self.compass_side,
        );
        view::side(
            Some(grid),
            area,
            state,
            (self.view.hover, theme, &*self.view.measure),
        );
    }

    /// What's where in the sidebar's view, as it was drawn.
    fn compass_side_spots(&self) -> Vec<(Rect, CompassHit)> {
        let Some(area) = self.sidebar_area() else {
            return Vec::new();
        };
        let theme = self.view.theme.on_frame();
        let state = (
            self.compass_source(),
            self.workspace.root(),
            &self.compass_side,
        );
        view::side(None, area, state, (None, &theme, &*self.view.measure))
    }

    pub(super) fn click_compass_side(&mut self, x: u16, y: u16) {
        let hit = self
            .compass_side_spots()
            .into_iter()
            // What was drawn last is on top: a button in a row is its own.
            .rev()
            .find(|(rect, _)| rect.contains(x, y))
            .map(|(_, hit)| hit);
        if let Some(hit) = hit {
            self.use_compass_hit(hit);
        }
    }

    pub(super) fn scroll_compass_side(&mut self, delta: isize) {
        let Some(area) = self.sidebar_area() else {
            return;
        };
        let theme = self.view.theme.on_frame();
        let rows = view::side_rows(
            area,
            &self.compass,
            self.workspace.root(),
            &*self.view.measure,
            &theme,
        );
        let most = rows.saturating_sub(area.h.saturating_sub(1));
        let top = (self.compass_side.top as isize + delta).clamp(0, most as isize);
        self.compass_side.top = top as u16;
    }

    /// Tracks this workspace in Compass, as its repository's root.
    pub(super) fn track_workspace(&mut self, kind: ProjectKind) {
        let folder = self.workspace.root().to_path_buf();
        match self.compass.track(&folder, kind) {
            Ok(root) => {
                if self.compass_page.as_ref().is_some_and(|p| p.brief.preview) {
                    self.open_compass_project(root.clone(), CompassView::Brief, None);
                }
                let name = view::folder_name(&root);
                let what = match kind {
                    ProjectKind::Product => "a product",
                    ProjectKind::Research => "research",
                };
                self.say(format!("Compass tracks {name} as {what}"));
            }
            Err(e) => self.say(format!("Compass couldn't keep what it tracks: {e}")),
        }
    }

    pub(super) fn untrack_workspace(&mut self) {
        let folder = self.workspace.root().to_path_buf();
        self.untrack_project(&folder);
    }

    fn untrack_project(&mut self, folder: &Path) {
        let name = self
            .compass
            .tracked(folder)
            .map(|t| view::folder_name(&t.folder));
        match self.compass.untrack(folder) {
            Ok(true) => {
                self.say(format!(
                    "Compass no longer tracks {}",
                    name.unwrap_or_default()
                ));
                // Its page goes with it: All projects isn't here to fall back to.
                if self.compass_page.as_ref().is_some_and(|page| {
                    page.project
                        .as_deref()
                        .is_none_or(|p| self.compass.tracked(p).is_none())
                }) {
                    self.compass_page = None;
                }
            }
            Ok(false) => self.say("Compass doesn't track this workspace"),
            Err(e) => self.say(format!("Compass couldn't keep what it tracks: {e}")),
        }
    }

    /// What All projects in the layer counts "since you last looked" from: when the person
    /// had last looked at each tracked project. Opening it is looking, so each is marked as
    /// looked at now, and the layer keeps the old times for as long as it stays up.
    pub(crate) fn compass_looked(&mut self) -> std::collections::HashMap<PathBuf, Option<u64>> {
        if self.view.desktop {
            self.compass.refresh_tracking();
        }
        let seen = self
            .compass
            .tracking
            .tracked
            .iter()
            .map(|t| (t.folder.clone(), self.compass.tracking.seen(&t.folder)))
            .collect();
        let roots: Vec<PathBuf> = self
            .compass
            .tracking
            .tracked
            .iter()
            .map(|t| t.folder.clone())
            .collect();
        if let Err(e) = self.compass.look(&roots) {
            self.say(format!("Compass couldn't keep when you looked: {e}"));
        }
        if self.view.desktop || (!self.compass.fresh && !self.compass.tracking.tracked.is_empty()) {
            self.compass.read();
        }
        seen
    }

    /// What Compass has read, for the layer above the workspaces.
    pub(crate) fn compass(&self) -> &crate::compass::Compass {
        &self.compass
    }

    /// A project pressed in All projects, in its own workspace: Compass in the sidebar, and
    /// the project's brief in front.
    pub(crate) fn open_project_compass(&mut self, root: PathBuf) {
        self.show_compass();
        if let Some(tracked) = self.compass.tracked(&root) {
            self.open_compass_project(tracked.folder.clone(), CompassView::Brief, None);
        } else if root == self.workspace.root() {
            self.use_compass_hit(CompassHit::PreviewBrief);
        }
    }

    /// Tracks a workspace other than this one, offered at the foot of All projects.
    pub(crate) fn track_folder(&mut self, folder: &Path) {
        match self.compass.track(folder, ProjectKind::Product) {
            Ok(root) => self.say(format!("Compass tracks {}", view::folder_name(&root))),
            Err(e) => self.say(format!("Compass couldn't keep what it tracks: {e}")),
        }
    }

    /// Opens a project's page, in a view, with an event picked or the one it opens on.
    fn open_compass_project(&mut self, root: PathBuf, which: CompassView, selected: Option<usize>) {
        if self.compass_page.is_none() {
            let seen = self
                .compass
                .tracking
                .tracked
                .iter()
                .map(|t| (t.folder.clone(), self.compass.tracking.seen(&t.folder)))
                .collect();
            self.compass_page = Some(CompassPage::all(seen));
        }
        self.settings_page = None;
        self.review = None;
        self.view.drawer = false;
        let picked = selected.or_else(|| self.compass.project(&root).and_then(view::default_event));
        if let Some(page) = &mut self.compass_page {
            page.project = Some(root.clone());
            page.view = which;
            page.selected = picked;
            page.more = false;
            page.managing = false;
            page.row = None;
            page.top = 0;
            page.review = false;
            page.asking = None;
            // A fresh project, a fresh Runs view: nothing picked, nothing charted.
            page.runs = Default::default();
            page.brief = Default::default();
        }
        if self
            .compass
            .tracking
            .tracked
            .iter()
            .any(|t| t.folder == root)
            && let Err(e) = self.compass.look(std::slice::from_ref(&root))
        {
            self.say(format!("Compass couldn't keep when you looked: {e}"));
        }
    }

    pub(crate) fn use_compass_hit(&mut self, hit: CompassHit) {
        match hit {
            CompassHit::BriefAction(..)
            | CompassHit::BriefRefresh
            | CompassHit::BriefWrite
            | CompassHit::BriefEvidence(_)
            | CompassHit::BriefTodo(_)
            | CompassHit::BriefSelect(_)
            | CompassHit::BriefSelectAll
            | CompassHit::BriefScheduleSelected
            | CompassHit::BriefRequestSelected
            | CompassHit::BriefIgnoreSelected
            | CompassHit::BriefShowAll
            | CompassHit::BriefGive(_)
            | CompassHit::BriefGiveMenu(_)
            | CompassHit::BriefExpand(_) => self.brief_hit(hit),
            CompassHit::BriefSummarySettings => self.menu_action(MenuAction::SetUpAgents),
            CompassHit::BriefQuestion => {
                if let Some(page) = &mut self.compass_page {
                    page.brief.typing = true;
                }
            }
            CompassHit::BriefAsk => self.submit_compass_question(),
            CompassHit::PreviewBrief => {
                let root = self.workspace.root().to_path_buf();
                let kind = if self.compass_side.research {
                    ProjectKind::Research
                } else {
                    ProjectKind::Product
                };
                match self
                    .compass
                    .preview_brief(model::Tracked::new(root.clone(), kind))
                {
                    Ok(()) => {
                        self.open_compass_project(root, CompassView::Brief, None);
                        self.compass_page.as_mut().unwrap().brief.preview = true;
                    }
                    Err(error) => self.say(format!("Couldn't read this workspace: {error}")),
                }
            }
            CompassHit::ManageHarness(root) => {
                self.workspace_request = Some(WorkspaceRequest::ManageHarness(root));
            }
            CompassHit::AdoptHarness(root) => {
                // The Brief of the project this workspace is in sets up this workspace's
                // harness, where its agents run; another project's, that project's.
                let root = if self.workspace.root().starts_with(&root) {
                    self.workspace.root().to_path_buf()
                } else {
                    root
                };
                self.workspace_request = Some(WorkspaceRequest::AdoptHarness(root));
            }
            CompassHit::Track => {
                let kind = if self.compass_side.research {
                    ProjectKind::Research
                } else {
                    ProjectKind::Product
                };
                self.track_workspace(kind);
            }
            CompassHit::TrackResearch => self.track_workspace(ProjectKind::Research),
            CompassHit::Research => self.compass_side.research = !self.compass_side.research,
            CompassHit::All => self.ask_above(crate::above::Tab::Projects),
            CompassHit::TrackFolder(folder) => self.track_folder(&folder),
            CompassHit::Open(root, which, selected) => {
                let picked = selected.is_some();
                self.open_compass_project(root, which, selected);
                // A row pressed for one event, as the sidebar's Recent has: shown, as on the page.
                if which == CompassView::Runs {
                    self.load_runs_histories();
                }
                if picked || which == CompassView::Runs {
                    self.reveal_compass_opened();
                }
            }
            CompassHit::Confirm(root, id) => self.answer_note(&root, &id, true),
            CompassHit::Dismiss(root, id) => self.answer_note(&root, &id, false),
            CompassHit::Manage => {
                if let Some(page) = &mut self.compass_page {
                    page.managing = !page.managing;
                }
            }
            CompassHit::Untrack(root) => self.untrack_project(&root),
            CompassHit::SwitchKind(root) => {
                let kind = match self.compass.tracked(&root).map(|t| t.kind) {
                    Some(ProjectKind::Product) => ProjectKind::Research,
                    _ => ProjectKind::Product,
                };
                if let Err(e) = self.compass.set_kind(&root, kind) {
                    self.say(format!("Compass couldn't keep what it tracks: {e}"));
                }
            }
            // All projects is above the workspaces: the project's page stays as it was.
            CompassHit::Back => self.ask_above(crate::above::Tab::Projects),
            CompassHit::View(which) => {
                let root = self.compass_page.as_ref().and_then(|p| p.project.clone());
                let picked = root
                    .as_deref()
                    .and_then(|r| self.compass.project(r))
                    .and_then(view::default_event);
                let to_runs = self
                    .compass_page
                    .as_ref()
                    .is_some_and(|page| page.view != which && which == view::View::Runs);
                if let Some(page) = &mut self.compass_page {
                    if page.view != which && page.selected.is_none() {
                        page.selected = picked;
                    }
                    if to_runs {
                        page.runs.run = None;
                        page.runs.reference = None;
                        page.runs.top = None;
                        page.runs.metric.clear();
                        page.runs.step = None;
                        page.runs.pinned = None;
                    }
                    page.view = which;
                    page.top = 0;
                    page.review = false;
                    page.asking = None;
                }
                if to_runs {
                    self.load_runs_histories();
                    self.reveal_compass_opened();
                }
            }
            CompassHit::Event(index) => {
                if let Some(page) = &mut self.compass_page {
                    page.selected = Some(index);
                    page.more = false;
                }
                self.reveal_compass_opened();
            }
            // The Runs view: a row picked to chart, its Pin, a metric, and the chart under
            // the pointer.
            CompassHit::RunPick(row, first) => self.pick_runs_row(row, Some(first)),
            CompassHit::RunPage(first) => {
                if let Some(page) = &mut self.compass_page {
                    page.runs.top = Some(first);
                }
            }
            CompassHit::RunList { .. } => (),
            CompassHit::RunPin(row) => {
                let folder = self.runs_row_folder(row);
                if let Some(page) = &mut self.compass_page {
                    if page.runs.pinned == folder {
                        page.runs.pinned = None;
                    } else {
                        // Only a run pins: a published row has no steps to chart.
                        if folder.is_some() {
                            page.runs.pinned = folder;
                        }
                    }
                    page.runs.step = None;
                }
                self.load_runs_histories();
            }
            CompassHit::RunMetric(metric) => {
                if let Some(page) = &mut self.compass_page {
                    page.runs.metric = metric;
                    page.runs.step = None;
                }
            }
            CompassHit::RunsOf(folder) => {
                // The run's detail led here: the Runs view, that run picked by its
                // folder, however the table orders the rows.
                if let Some(page) = &mut self.compass_page {
                    page.view = crate::compass_view::View::Runs;
                    page.runs.run = Some(folder);
                    page.runs.reference = None;
                    page.runs.top = None;
                    page.runs.pinned = None;
                    page.runs.step = None;
                    page.runs.metric.clear();
                    page.top = 0;
                }
                self.load_runs_histories();
                self.reveal_compass_opened();
            }
            CompassHit::RunChart => {
                // The nearest sample is said by the page's own hover, set as the pointer
                // moves; the press itself changes nothing.
            }
            CompassHit::More => {
                if let Some(page) = &mut self.compass_page {
                    page.more = !page.more;
                }
                self.reveal_compass_opened();
            }
            CompassHit::Since(since) => {
                if let Some(page) = &mut self.compass_page {
                    page.since = since;
                }
            }
            CompassHit::Row(index) => {
                if let Some(page) = &mut self.compass_page {
                    page.row = (page.row != Some(index)).then_some(index);
                }
                self.reveal_compass_opened();
            }
            CompassHit::OpenArchitecture(file) => {
                let root = self.compass_root();
                let result = super::brief::evidence_file(&root, &file)
                    .and_then(|(path, _)| self.open(&path));
                if let Err(error) = result {
                    self.say(format!("Couldn't open {file}: {error}"));
                }
            }
            CompassHit::OpenAt(file, line) => self.open_in_project(&file, line),
            CompassHit::Todo(words) => self.compass_todo(&words),
            CompassHit::PlanRun(id) => self.plan_suggested_run(&id),
            CompassHit::Scout(root) => self.start_scout(root),
            CompassHit::CatchUp(root) => self.start_catch_up(root),
            CompassHit::CatchUpLater(root) => match model::catch_up_later(&root) {
                Ok(()) => {
                    self.compass.read();
                    self.say("Not now: it's under This project whenever you want it");
                }
                Err(e) => self.say(format!("Compass couldn't keep that: {e}")),
            },
            CompassHit::CatchUpTab => self.show_catch_up_tab(),
            CompassHit::CatchUpStop => self.stop_catch_up(),
            CompassHit::CatchUpSend => self.give_catch_up_work(),
            CompassHit::Review(root) => {
                let first = self
                    .compass
                    .project(&root)
                    .and_then(|p| view::review_notes(p).first().copied());
                self.open_compass_project(root, CompassView::Decisions, first);
                if let Some(page) = &mut self.compass_page {
                    page.review = true;
                }
            }
            CompassHit::AskAll(yes) => {
                if let Some(page) = &mut self.compass_page {
                    page.asking = Some(yes);
                }
            }
            CompassHit::CancelAll => {
                if let Some(page) = &mut self.compass_page {
                    page.asking = None;
                }
            }
            CompassHit::AnswerAll(yes) => self.answer_catch_up(yes),
            CompassHit::Unfilter => {
                if let Some(page) = &mut self.compass_page {
                    page.review = false;
                    page.asking = None;
                    page.top = 0;
                }
            }
        }
    }

    /// Starts an agent in the side pane reading the project's history for the reasons nobody
    /// recorded, as `cellix agent run` starts one with its task: the person's own Default
    /// agent, told the skill's "Catching up", and only what came after the last catch-up
    /// where there was one. The catch-up is named in its environment, so its notes are known.
    pub(super) fn start_catch_up(&mut self, root: PathBuf) {
        if let Some(running) = &self.catch_up {
            let same = running.root == root;
            self.show_catch_up_tab();
            if !same {
                self.say("Another project is catching up: one at a time");
            }
            return;
        }
        let cli = match self.side_cli() {
            Ok(cli) => cli,
            Err(Some(cli)) => {
                self.say(format!(
                    "{} isn't installed, so nothing can catch up. Pick another Default agent in \
                     Settings › Integrations",
                    cli.name()
                ));
                return;
            }
            Err(None) => {
                self.say("Nothing can catch up: install Claude Code, Codex or Gemini CLI first");
                return;
            }
        };
        let since = self
            .compass
            .project(&root)
            .and_then(|p| p.catch_ups.last_finished())
            .map(|run| view::iso_date(run.at));
        let mut member = "catch-up".to_string();
        let mut n = 2;
        while self.member_index(&member).is_some() {
            member = format!("catch-up-{n}");
            n += 1;
        }
        let id = match model::start_catch_up(&root, cli.name(), &member) {
            Ok(id) => id,
            Err(e) => {
                self.say(format!("Compass couldn't start catching up: {e}"));
                return;
            }
        };
        let (_, answer) = std::sync::mpsc::channel();
        self.catch_up = Some(CatchUpRun {
            root: root.clone(),
            id: id.clone(),
            member: member.clone(),
            agent: cli.name().to_string(),
            program: cli.program().to_string(),
            since,
            renamed: 0,
            answer,
            sent: false,
            sent_at: None,
            told: None,
            sending: false,
            answered: false,
            task_arg: cli == crate::ask::Cli::Claude,
            started_at: self.clock.now(),
            manual: false,
            turns: 0,
            adopted: None,
            shown: false,
        });
        self.compass.running = Some(crate::compass::Running {
            root: root.clone(),
            id,
            agent: cli.name().to_string(),
            asking: false,
            waiting: Waiting::No,
            task_arg: cli == crate::ask::Cli::Claude,
        });
        self.ask_catch_up_start();
        // In front, so the person sees it start and anything it asks them first.
        self.show_catch_up_tab();
        self.compass.read();
        self.say(format!(
            "{} is catching up on {}'s history in the side pane",
            cli.name(),
            view::folder_name(&root)
        ));
    }

    /// Asks for the running catch-up's agent to be started, under the name it has now, with
    /// its work: by the folder's broker where it runs the team, else by this window's own.
    fn ask_catch_up_start(&mut self) {
        let Some(run) = &mut self.catch_up else {
            return;
        };
        let member = run.member.clone();
        // A tab of that name closed before is the last one's, not this one's: where the
        // folder's broker starts the agent, it joins this window only some time after, and
        // till then the closed tab would read as this one stopped.
        self.team.gone.remove(&member);
        run.turns = self.team.turns.get(&member).copied().unwrap_or(0);
        let (reply, answer) = std::sync::mpsc::channel();
        run.answer = answer;
        // Named in its environment, so each note it writes is the catch-up's.
        let named = format!("{}={}", model::CATCH_UP_VAR, run.id);
        let asked = cellix_agent::team::Asked {
            from: cellix_agent::team::Caller::default(),
            call: cellix_agent::team::Call::Run {
                name: Some(member),
                cwd: run.root.display().to_string(),
                program: vec![run.program.clone()],
                task: Some(crate::compass::catch_up_prompt(run.since.as_deref())),
                task_arg: run.task_arg,
                outlive_parent: false,
                env: vec![named],
            },
        };
        self.agent_call(asked, reply);
    }

    /// Asks the team what `cellix agent` would: the folder's broker where it runs the team,
    /// off this thread, else this window's own.
    pub(super) fn agent_call(&mut self, asked: cellix_agent::team::Asked, reply: Sender<String>) {
        if self.team.remote {
            // The folder's broker runs its agents' team: asked as `cellix agent run` asks it,
            // off this thread, since the answer comes once the work is typed in. The agent
            // joins this window as the broker starts it.
            let folder = self.workspace.root().to_path_buf();
            let line = format!(
                "agent {}",
                serde_json::to_string(&asked).unwrap_or_default()
            );
            std::thread::spawn(move || {
                let said = cellix_agent::request(&folder, &line).unwrap_or_else(|e| {
                    cellix_agent::team::Answer::fail(
                        cellix_agent::team::code::FAILED,
                        format!("the folder's broker didn't answer: {e}"),
                    )
                    .line()
                });
                let _ = reply.send(said);
            });
        } else {
            self.team_call(asked, reply);
        }
    }

    /// The palette's catch-up, for this workspace: tracked first where it isn't, and shown.
    pub(super) fn catch_up_workspace(&mut self) {
        let root = match self.compass.tracked(self.workspace.root()) {
            Some(tracked) => tracked.folder.clone(),
            None => match self
                .compass
                .track(self.workspace.root(), ProjectKind::Product)
            {
                Ok(root) => root,
                Err(e) => {
                    self.say(format!("Compass couldn't keep what it tracks: {e}"));
                    return;
                }
            },
        };
        if self.view.sidebar_view != SidebarView::Compass || !self.view.show_sidebar {
            self.show_compass();
        }
        self.start_catch_up(root);
    }

    /// Brings the running catch-up's tab to the front of the side pane.
    fn show_catch_up_tab(&mut self) {
        let Some(index) = self
            .catch_up
            .as_ref()
            .and_then(|run| self.member_index(&run.member))
        else {
            return;
        };
        self.dock.open = true;
        self.dock.active = Some(index);
        self.dock.front = Front::Session;
        self.dock.agents_tab = false;
        if let Some(run) = &mut self.catch_up {
            run.shown = true;
        }
    }

    /// The Runs view's charts follow their files as they grow: the picked and pinned
    /// histories re-read on their stamps, and the view repaints when one changed.
    pub(super) fn poll_runs_histories(&mut self) -> bool {
        if self
            .compass_page
            .as_ref()
            .is_some_and(|page| page.view == crate::compass_view::View::Runs)
        {
            self.load_runs_histories()
        } else {
            false
        }
    }

    /// Follows the catch-up's agent: whether its work was typed in, whether it's working or
    /// asking the person something, and its end, kept in the project's log with how many
    /// notes it left. True when anything shown changed.
    pub(super) fn poll_catch_up(&mut self) -> bool {
        if self.catch_up.is_none() {
            return self.adopt_catch_up();
        }
        let Some(run) = &mut self.catch_up else {
            return false;
        };
        use cellix_agent::team::code;
        let mut ended: Option<(model::CatchUpEnd, String)> = None;
        let mut changed = false;
        match run.answer.try_recv() {
            Ok(line) => {
                changed = true;
                run.answered = true;
                let answer: cellix_agent::team::Answer = serde_json::from_str(&line)
                    .unwrap_or_else(|_| cellix_agent::team::Answer {
                        code: code::FAILED,
                        out: serde_json::Value::Null,
                        error: "its start said nothing Cellix could read".to_string(),
                    });
                let not_sent = answer.out["task_sent"] == serde_json::Value::Bool(false);
                if run.sending {
                    // The work given after its start: in, or held while it asks the person.
                    run.sending = false;
                    if answer.code == code::OK {
                        run.sent = true;
                        run.sent_at = Some(Instant::now());
                        run.told = None;
                        run.turns = self.team.turns.get(&run.member).copied().unwrap_or(0);
                    } else if answer.code != code::ASKING {
                        ended = Some((
                            model::CatchUpEnd::Failed,
                            start_failed(&answer.error, &run.agent),
                        ));
                    }
                } else if answer.code == code::USAGE
                    && answer.error.contains("already called")
                    && run.renamed < RENAMES
                {
                    // The folder's broker has an agent of that name this window doesn't show, as
                    // one left from an earlier catch-up: asked again under a free one.
                    run.renamed += 1;
                    let after = (run.member.strip_prefix("catch-up-"))
                        .and_then(|n| n.parse::<u32>().ok())
                        .unwrap_or(1);
                    let (sessions, gone) = (&self.dock.sessions, &self.team.gone);
                    let free = |name: &String| {
                        crate::team_core::member_index(sessions, name).is_none()
                            && !gone.contains_key(name)
                    };
                    let member = (after + 1..)
                        .map(|n| format!("catch-up-{n}"))
                        .find(free)
                        .expect("a free number");
                    run.member = member.clone();
                    if let Err(e) = model::rename_catch_up(&run.root, &run.id, &run.agent, &member)
                    {
                        self.say(format!("Compass couldn't keep the catch-up's name: {e}"));
                    }
                    self.ask_catch_up_start();
                    return true;
                } else if answer.code == code::OK && !not_sent {
                    run.sent = true;
                    run.sent_at = Some(Instant::now());
                } else if answer.code == code::OK || answer.code == code::ASKING && not_sent {
                    // Started, but it never said it was ready, or it asks the person something
                    // first: it's given the work once it waits for input.
                    run.told = Some(Instant::now());
                } else {
                    ended = Some((
                        model::CatchUpEnd::Failed,
                        start_failed(&answer.error, &run.agent),
                    ));
                }
            }
            // Its start's answer will never come, as when the folder's broker went away: the
            // work is given as it is when an answer says it wasn't, and the card's button
            // stands in until then. Where the work went in with the start itself, it has it
            // if the start happened; whether it did is unknown, so only the button sends it
            // again.
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                changed = true;
                run.answered = true;
                run.sending = false;
                if !run.sent {
                    run.told = Some(Instant::now());
                    run.manual |= run.task_arg;
                }
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => {}
        }
        let Some(run) = &mut self.catch_up else {
            return changed;
        };
        // A start that never answers at all, as when its request went nowhere: once the
        // longest a start may take has passed, the card offers the button, and the work is
        // given on its own once the agent shows it's waiting for input. Where the work went
        // in with the start itself, it has it if the start happened; whether it did is
        // unknown, so only the button sends it again.
        if !run.answered
            && !run.sent
            && run.told.is_none()
            && self.clock.now().duration_since(run.started_at)
                > std::time::Duration::from_secs(cellix_agent::team::READY_MOST)
        {
            run.told = Some(Instant::now());
            run.manual |= run.task_arg;
            changed = true;
        }
        let (member, sent, agent) = (run.member.clone(), run.sent, run.agent.clone());
        let told = run.told;
        let manual = run.manual;
        let answered = run.answered;
        let sent_at = run.sent_at;
        let (turns, adopted) = (run.turns, run.adopted);
        let index = self.member_index(&member);
        if index.is_some() && self.catch_up.as_ref().is_some_and(|r| !r.shown) {
            self.show_catch_up_tab();
        }
        // Its turn on the work over, by its hooks: a turn ended since it started, once its start
        // has said the work went in, whichever of the two was heard first. One taken on from an
        // earlier window may be mid-turn with its start unheard here: any word since that it's
        // done ends it.
        // Or its hooks said its turn finished after the work went in, though its start of
        // work wasn't heard: given the work as it started, an agent is at it before its tab
        // joins this window, and that first word goes unheard. A turn ends with "Finished",
        // or "Stopped…" on an error; being up says "Ready", and a question doesn't end it.
        let finished_after = |at: Instant| {
            self.team.heard.get(&member).is_some_and(|(event, when)| {
                *when > at
                    && event.state == cellix_agent::AgentState::Idle
                    && (event.detail == "Finished" || event.detail.starts_with("Stopped"))
            })
        };
        let over = sent && self.team.turns.get(&member).copied().unwrap_or(0) > turns
            || sent && sent_at.is_some_and(finished_after)
            || adopted.is_some_and(|at| {
                self.team
                    .heard
                    .get(&member)
                    .is_some_and(|(_, when)| *when > at)
            });
        let mut asking = false;
        if ended.is_none() {
            match index {
                // The folder's broker starts the agent apart from this window, and its tab
                // joins a moment after its start said the work went in: until it has had that
                // moment, no tab here doesn't mean it's gone.
                None if self.team.gone.contains_key(&member) => {
                    let closed = self.team.gone.get(&member).is_some_and(|g| !g.exited);
                    ended = Some(if closed {
                        (model::CatchUpEnd::Stopped, String::new())
                    } else {
                        (
                            model::CatchUpEnd::Failed,
                            format!("{agent} ended before it finished."),
                        )
                    });
                }
                None if sent && sent_at.is_some_and(|at| at.elapsed() > JOIN_WAIT) => {
                    ended = Some((
                        model::CatchUpEnd::Failed,
                        format!("{agent} ended before it finished."),
                    ));
                }
                None => {}
                Some(index) => match self.doing(index) {
                    Doing::Asking(_) => asking = true,
                    Doing::Done(_) if over => {
                        ended = Some((model::CatchUpEnd::Finished, String::new()));
                    }
                    Doing::Failed(what) if over => {
                        ended = Some((model::CatchUpEnd::Failed, sentence_of(&what)));
                    }
                    Doing::Exited => {
                        ended = Some((
                            model::CatchUpEnd::Failed,
                            format!("{agent} ended before it finished."),
                        ));
                    }
                    _ => {}
                },
            }
        }
        // Its tab closed by the person is a stop, whatever its start had got to; its program
        // gone on its own is said plainly, not as the start's own words for an agent.
        let closed = index.is_none() && self.team.gone.get(&member).is_some_and(|g| !g.exited);
        // Only an agent whose tab came and whose program then ended "ended before it
        // finished". Where its tab never came, the start's own answer says what went wrong:
        // refused, or unable to start anything.
        let exited = match index {
            Some(index) => self.dock.sessions[index].exited,
            None => self.team.gone.get(&member).is_some_and(|g| g.exited),
        };
        let ended = ended.map(|(end, detail)| {
            if closed {
                (model::CatchUpEnd::Stopped, String::new())
            } else if end == model::CatchUpEnd::Failed && exited {
                (end, format!("{agent} ended before it finished."))
            } else {
                (end, detail)
            }
        });
        if let Some((end, detail)) = ended {
            return self.end_catch_up(end, detail);
        }
        // Started but never said it was ready: given the work once it says so after all, or
        // once its screen shows it waiting for input, and never while it asks something. A
        // run taken on from an earlier window is given it only by the button, since whether
        // it has it is unknown and the whole of it twice is worse than asking.
        if let (Some(at), Some(index)) = (told, index)
            && !asking
            && !manual
            && self.catch_up.as_ref().is_some_and(|run| !run.sending)
        {
            let said_ready = self.team.heard.get(&member).is_some_and(|(event, when)| {
                *when > at && event.state == cellix_agent::AgentState::Idle
            });
            let session = &self.dock.sessions[index];
            if said_ready || session.settled(INPUT_QUIET) && at_input(&session.lines()) {
                self.give_catch_up_work();
                changed = true;
            }
        }
        let waiting = match (sent, told, index) {
            (true, _, _) => Waiting::No,
            (false, Some(_), _) if manual => Waiting::Lost,
            (false, Some(_), _) => Waiting::Told,
            (false, None, _) if !answered => Waiting::Ready,
            (false, None, Some(index))
                if self.doing(index) == Doing::Starting
                    && self.dock.sessions[index].born.elapsed() > READY_QUIET =>
            {
                Waiting::Ready
            }
            _ => Waiting::No,
        };
        if let Some(running) = self.compass.running.as_mut()
            && (running.asking, running.waiting) != (asking, waiting)
        {
            running.asking = asking;
            running.waiting = waiting;
            changed = true;
        }
        changed
    }

    /// Gives the running catch-up's agent its work, where its start didn't: it never said
    /// it was ready. Typed in as a message from another agent is, and held while it asks the
    /// person something.
    fn give_catch_up_work(&mut self) {
        let Some(run) = &mut self.catch_up else {
            return;
        };
        // Only once its start has given up on it: till then the start gives it the work.
        if run.sent || run.sending || run.told.is_none() {
            return;
        }
        run.sending = true;
        let (reply, answer) = std::sync::mpsc::channel();
        run.answer = answer;
        let asked = cellix_agent::team::Asked {
            from: cellix_agent::team::Caller::default(),
            call: cellix_agent::team::Call::Send {
                name: run.member.clone(),
                text: crate::compass::catch_up_prompt(run.since.as_deref()),
                wait: false,
                force: false,
                timeout: SEND_WAIT,
            },
        };
        self.agent_call(asked, reply);
    }

    /// Takes on a catch-up an earlier window of this workspace started, where its agent's tab
    /// is still here running: Cellix quit or the workspace closed while it worked, and its
    /// host kept it. Its card says it's catching up, and it ends as one started here does,
    /// rather than reading as stopped while it goes on. True when it took one on.
    fn adopt_catch_up(&mut self) -> bool {
        // From what was read already, as each poll looks: finding the workspace's project
        // afresh would ask git.
        let here = self.workspace.root();
        let found = self.compass.projects.iter().find_map(|project| {
            let run = project.catch_ups.last()?;
            if run.end.is_some() || run.member.is_empty() {
                return None;
            }
            let index = self.member_index(&run.member)?;
            let here = dunce::canonicalize(here).unwrap_or_else(|_| here.to_path_buf());
            if !here.starts_with(&project.root) {
                return None;
            }
            (!self.dock.sessions[index].exited).then(|| {
                (
                    project.root.clone(),
                    run.id.clone(),
                    run.member.clone(),
                    run.by.clone(),
                )
            })
        });
        let Some((root, id, member, agent)) = found else {
            return false;
        };
        // Its start was answered in the window that started it: whether the work reached it
        // isn't known here, so nothing is typed on a guess (it could run the whole of it
        // twice); the card offers the button instead.
        let (_, answer) = std::sync::mpsc::channel();
        self.catch_up = Some(CatchUpRun {
            root: root.clone(),
            id: id.clone(),
            turns: self.team.turns.get(&member).copied().unwrap_or(0),
            member,
            agent: agent.clone(),
            program: String::new(),
            since: None,
            renamed: 0,
            answer,
            sent: false,
            sent_at: None,
            told: Some(Instant::now()),
            sending: false,
            answered: true,
            task_arg: false,
            started_at: self.clock.now(),
            manual: true,
            adopted: Some(Instant::now()),
            shown: true,
        });
        self.compass.running = Some(crate::compass::Running {
            root,
            id,
            agent,
            asking: false,
            waiting: Waiting::Lost,
            task_arg: false,
        });
        true
    }

    /// Stop on the running catch-up's card: its agent's tab is closed as its × closes it,
    /// asking first where that would stop what it's doing, and the run ends as stopped once
    /// it has gone. One whose agent isn't here yet (the folder's broker still starting it)
    /// ends now.
    fn stop_catch_up(&mut self) {
        let Some(run) = &self.catch_up else {
            return;
        };
        match self.member_index(&run.member) {
            Some(index) => self.close_session_tab(index),
            None => {
                let detail = format!("You stopped it before {} started.", run.agent);
                self.end_catch_up(model::CatchUpEnd::Stopped, detail);
            }
        }
    }

    /// Ends the running catch-up as `end`: kept in the project's log with what went wrong,
    /// shown at once, and said with how many notes it left.
    fn end_catch_up(&mut self, end: model::CatchUpEnd, detail: String) -> bool {
        let Some(run) = self.catch_up.take() else {
            return false;
        };
        self.compass.running = None;
        if let Err(e) = model::end_catch_up(&run.root, &run.id, end, &detail) {
            self.say(format!("Compass couldn't keep how the catch-up ended: {e}"));
        }
        let left = model::load(&run.root)
            .iter()
            .filter(|line| line.catch_up.as_deref() == Some(run.id.as_str()))
            .count();
        // Shown so at once, and over any read from before its end, till a read says the same.
        self.compass.catch_up_ended(model::CatchUp {
            id: run.id.clone(),
            at: 0,
            by: run.agent.clone(),
            member: run.member.clone(),
            end: Some(end),
            ended: Some(crate::compass::now_ms()),
            detail: detail.clone(),
            left,
            waiting: 0,
        });
        self.say(match end {
            model::CatchUpEnd::Finished if left == 0 => {
                format!(
                    "{} finished catching up and found nothing to note",
                    run.agent
                )
            }
            model::CatchUpEnd::Finished => format!(
                "{} finished catching up: {} for you in Compass",
                run.agent,
                if left == 1 {
                    "1 note waits".to_string()
                } else {
                    format!("{left} notes wait")
                }
            ),
            model::CatchUpEnd::Stopped => "The catch-up was stopped".to_string(),
            model::CatchUpEnd::Failed => "The catch-up didn't finish".to_string(),
        });
        if end == model::CatchUpEnd::Finished {
            self.follow_up_summary(&run.root, &run.id, &run.member, &run.agent);
            // Finished, its notes wait in Compass and its agent has nothing more to do here:
            // its tab closes rather than stay for the person to close, which read as stopping
            // it. Asked once more for the Brief's summary, it closes when that turn is over.
            let asked = self
                .briefing
                .as_ref()
                .is_some_and(|briefing| briefing.member == run.member);
            if !asked && let Some(index) = self.member_index(&run.member) {
                self.dock.close(index);
            }
        }
        self.compass.read();
        true
    }

    /// After a catch-up finished: its last step writes the Brief's summary, and where it
    /// didn't (an older agent, a step skipped), its agent is asked once more, by message,
    /// while its tab is still here. Asked once per catch-up, kept in the project's log.
    fn follow_up_summary(&mut self, root: &Path, id: &str, member: &str, agent: &str) {
        use cellix_review::brief_synthesis;
        let lines = model::load(root);
        let started = lines
            .iter()
            .find(|l| l.kind == "catch_up" && l.id == id)
            .map_or(0, |l| l.at);
        let written = lines
            .iter()
            .any(|l| l.kind == "brief_synthesis" && l.at >= started);
        let asked = format!("catch-up:{id}");
        if written
            || brief_synthesis::requested(&lines, &asked).is_some()
            || self.briefing.is_some()
            || self.member_index(member).is_none()
        {
            return;
        }
        if let Err(e) = brief_synthesis::record_request(root, &asked, agent) {
            self.say(format!(
                "Compass couldn't keep that it asked for a summary: {e}"
            ));
            return;
        }
        let (reply, answer) = std::sync::mpsc::channel();
        self.compass.writing_summary = Some(root.to_path_buf());
        self.briefing = Some(BriefingRun {
            root: root.to_path_buf(),
            member: member.to_string(),
            agent: agent.to_string(),
            answer,
            sent: false,
            turns: self.team.turns.get(member).copied().unwrap_or(0),
            since: crate::compass::now_ms(),
            stop: false,
            close: true,
            question: None,
        });
        let asked = cellix_agent::team::Asked {
            from: cellix_agent::team::Caller::default(),
            call: cellix_agent::team::Call::Send {
                name: member.to_string(),
                text: brief_synthesis::ASK.to_string(),
                wait: false,
                force: false,
                timeout: SEND_WAIT,
            },
        };
        self.agent_call(asked, reply);
    }

    /// Write summary on the Brief: the person's default agent, started for it in the side
    /// pane with the request as its work, once per evidence revision unless the person asks
    /// again. A catch-up running on the project writes it as its last step instead.
    pub(super) fn start_briefing(&mut self, root: PathBuf, revision: String) {
        if self.catch_up.as_ref().is_some_and(|run| run.root == root) {
            self.say("The catch-up writes the summary as its last step");
            return;
        }
        if let Some(run) = &self.briefing {
            let member = run.member.clone();
            if let Some(index) = self.member_index(&member) {
                self.dock.open = true;
                self.dock.active = Some(index);
                self.dock.front = Front::Session;
            }
            self.say("An agent is already writing a summary");
            return;
        }
        self.start_summary_agent(root, revision, false);
    }

    /// Starts the Default agent on the Brief's summary, asked by the person or, `auto`, by
    /// Compass keeping it current: that request is kept as one, so the day's cap counts it,
    /// and the window says so in the status bar rather than with the person's words.
    fn start_summary_agent(&mut self, root: PathBuf, revision: String, auto: bool) {
        use cellix_review::brief_synthesis;
        let cli = match self.side_cli() {
            Ok(cli) => cli,
            Err(_) => {
                if !auto {
                    self.say("A summary needs an agent: install Claude Code, Codex or Gemini CLI");
                }
                return;
            }
        };
        let kept = if auto {
            brief_synthesis::record_auto_request(&root, &revision, cli.name())
        } else {
            brief_synthesis::record_request(&root, &revision, cli.name())
        };
        if let Err(e) = kept {
            self.say(format!("Compass couldn't keep the request: {e}"));
            return;
        }
        let mut member = "brief".to_string();
        let mut n = 2;
        while self.member_index(&member).is_some() || self.team.gone.contains_key(&member) {
            member = format!("brief-{n}");
            n += 1;
        }
        let (reply, answer) = std::sync::mpsc::channel();
        self.compass.writing_summary = Some(root.clone());
        self.briefing = Some(BriefingRun {
            root: root.clone(),
            member: member.clone(),
            agent: cli.name().to_string(),
            answer,
            sent: false,
            turns: self.team.turns.get(&member).copied().unwrap_or(0),
            since: crate::compass::now_ms(),
            stop: true,
            close: false,
            question: None,
        });
        let asked = cellix_agent::team::Asked {
            from: cellix_agent::team::Caller::default(),
            call: cellix_agent::team::Call::Run {
                name: Some(member),
                cwd: root.display().to_string(),
                program: vec![cli.program().to_string()],
                task: Some(brief_synthesis::ASK.to_string()),
                task_arg: cli == crate::ask::Cli::Claude,
                outlive_parent: false,
                env: Vec::new(),
            },
        };
        self.agent_call(asked, reply);
        if auto {
            self.say(format!(
                "Compass is bringing {}'s summary up to date with {}, as Settings allows",
                view::folder_name(&root),
                cli.name()
            ));
        } else {
            self.say(format!(
                "{} is writing {}'s summary in the side pane",
                cli.name(),
                view::folder_name(&root)
            ));
        }
    }

    /// Ask Compass: keeps the person's question in the project's log and starts the Default
    /// agent on it in the side pane, told to answer from the Brief's facts and the project's
    /// files, citing them (`compass_ask`); its answer is kept only when it checks, and the
    /// Brief shows it with its sources. One agent writes for Compass at a time.
    pub(super) fn ask_compass(&mut self, question: &str) {
        use cellix_review::compass_ask;
        let Some(root) = self
            .compass
            .tracked(self.workspace.root())
            .map(|t| t.folder.clone())
        else {
            self.say("Track this workspace in Compass to ask about it");
            return;
        };
        if self.briefing.is_some() || self.catch_up.as_ref().is_some_and(|r| r.root == root) {
            self.say("An agent is writing for Compass now: ask again once it's done");
            return;
        }
        let cli = match self.side_cli() {
            Ok(cli) => cli,
            Err(_) => {
                self.say("Asking needs an agent: install Claude Code, Codex or Gemini CLI");
                return;
            }
        };
        let id = match compass_ask::ask(&root, question, model::YOU) {
            Ok(id) => id,
            Err(e) => {
                self.say(format!("Compass couldn't keep the question: {e}"));
                return;
            }
        };
        if let Some(page) = &mut self.compass_page {
            page.brief.question.clear();
            page.brief.typing = false;
        }
        let mut member = "ask".to_string();
        let mut n = 2;
        while self.member_index(&member).is_some() || self.team.gone.contains_key(&member) {
            member = format!("ask-{n}");
            n += 1;
        }
        let (reply, answer) = std::sync::mpsc::channel();
        self.compass.answering = Some(id.clone());
        self.briefing = Some(BriefingRun {
            root: root.clone(),
            member: member.clone(),
            agent: cli.name().to_string(),
            answer,
            sent: false,
            turns: self.team.turns.get(&member).copied().unwrap_or(0),
            since: crate::compass::now_ms(),
            stop: true,
            close: false,
            question: Some(id.clone()),
        });
        let asked = cellix_agent::team::Asked {
            from: cellix_agent::team::Caller::default(),
            call: cellix_agent::team::Call::Run {
                name: Some(member),
                cwd: root.display().to_string(),
                program: vec![cli.program().to_string()],
                task: Some(compass_ask::task(&id)),
                task_arg: cli == crate::ask::Cli::Claude,
                outlive_parent: false,
                env: Vec::new(),
            },
        };
        self.agent_call(asked, reply);
        self.compass.read();
        self.say(format!(
            "{} is answering from the project's facts and files, in the side pane",
            cli.name()
        ));
    }

    /// Ask's button, or Enter in its field: the question written there, asked.
    pub(super) fn submit_compass_question(&mut self) {
        let question = self
            .compass_page
            .as_ref()
            .map(|page| page.brief.question.text().trim().to_string())
            .unwrap_or_default();
        if question.is_empty() {
            if let Some(page) = &mut self.compass_page {
                page.brief.typing = true;
            }
            self.say("Write a question first: where something stands, or why it was decided");
            return;
        }
        self.ask_compass(&question);
    }

    /// Compass: Ask about this project: the workspace's Brief, with the keys in its question.
    pub(super) fn focus_compass_question(&mut self) {
        let Some(root) = self
            .compass
            .tracked(self.workspace.root())
            .map(|t| t.folder.clone())
        else {
            self.say("Track this workspace in Compass to ask about it");
            return;
        };
        let here = self.compass_page.as_ref().is_some_and(|page| {
            page.project.as_ref() == Some(&root) && page.view == CompassView::Brief
        });
        if !here {
            self.open_compass_project(root, CompassView::Brief, None);
        }
        if let Some(page) = &mut self.compass_page {
            page.brief.typing = true;
            page.top = 0;
        }
    }

    /// Compass: Why is this file like this?: asks Compass about the file in front, which
    /// the agent answers from the decisions linked to it and the file itself.
    pub(super) fn ask_why_file(&mut self) {
        let path = self
            .editors
            .get(self.active())
            .and_then(|e| e.buffer.path().map(Path::to_path_buf));
        let Some(path) = path else {
            self.say("Open a file to ask why it's like this");
            return;
        };
        let file = self.relative(&path);
        self.ask_compass(&format!("Why is {file} like it is?"));
        if self.briefing.is_some() {
            let root = self
                .compass
                .tracked(self.workspace.root())
                .map(|t| t.folder.clone());
            if let Some(root) = root {
                self.open_compass_project(root, CompassView::Brief, None);
            }
        }
    }

    /// Keeps the summary of the project open here current by itself, where the person
    /// turned that on (Settings › Integrations › Compass summaries): once its evidence has
    /// moved past the summary (the revision leaves out what moves without changing the
    /// story) and then stood still for `SUMMARY_QUIET`, the Default agent is asked once for
    /// that revision, at most as many times a day as the person picked, counted over every
    /// window from the project's log. Only a project with a summary already: the first one
    /// is the person's to ask for. True when it started one.
    pub(super) fn keep_summary_current(&mut self) -> bool {
        use cellix_review::brief_synthesis;
        let per_day = self.compass.summaries_a_day;
        if per_day == 0 || self.briefing.is_some() || self.catch_up.is_some() {
            return false;
        }
        let Some(root) = self
            .compass
            .tracked(self.workspace.root())
            .map(|t| t.folder.clone())
        else {
            return false;
        };
        if !self.compass.fresh || self.compass.current_syntheses.contains(&root) {
            return false;
        }
        let Some(project) = self.compass.project(&root) else {
            return false;
        };
        if project.brief_synthesis.is_none() {
            return false;
        }
        let Some(brief) = self.compass.briefs.get(&root) else {
            return false;
        };
        let revision = brief_synthesis::revision(brief);
        let now = crate::compass::now_ms();
        let quiet = self
            .compass
            .summary_quiet
            .unwrap_or(crate::compass::SUMMARY_QUIET);
        match &self.compass.watch {
            Some((watched, rev, since)) if *watched == root && *rev == revision => match since {
                Some(since) if now.saturating_sub(*since) >= quiet => {}
                _ => return false,
            },
            _ => {
                self.compass.watch = Some((root, revision, Some(now)));
                return false;
            }
        }
        // Settled either way for this revision: asked once, or not at all.
        self.compass.watch = Some((root.clone(), revision.clone(), None));
        let lines = model::load(&root);
        if brief_synthesis::requested(&lines, &revision).is_some()
            || brief_synthesis::auto_requests_since(
                &lines,
                now.saturating_sub(brief_synthesis::DAY_MS),
            ) >= per_day
        {
            return false;
        }
        self.start_summary_agent(root, revision, true);
        self.briefing.is_some()
    }

    /// Follows the agent writing a summary to the end of its turn: the Brief is read again,
    /// and an agent started for it is stopped once it saved one. One that ended without a
    /// summary keeps its tab, which says why.
    pub(super) fn poll_briefing(&mut self) -> bool {
        use cellix_agent::team::code;
        let Some(run) = &mut self.briefing else {
            return false;
        };
        let mut failed = None;
        match run.answer.try_recv() {
            Ok(line) => {
                let answer: cellix_agent::team::Answer = serde_json::from_str(&line)
                    .unwrap_or_else(|_| cellix_agent::team::Answer {
                        code: code::FAILED,
                        out: serde_json::Value::Null,
                        error: "its start said nothing Cellix could read".to_string(),
                    });
                if answer.code == code::OK || answer.code == code::ASKING {
                    run.sent = true;
                } else {
                    failed = Some(answer.error);
                }
            }
            Err(std::sync::mpsc::TryRecvError::Disconnected) => run.sent = true,
            Err(std::sync::mpsc::TryRecvError::Empty) => {}
        }
        let member = run.member.clone();
        let index = self.member_index(&member);
        let over = self.briefing.as_ref().is_some_and(|run| {
            run.sent && self.team.turns.get(&member).copied().unwrap_or(0) > run.turns
        });
        let gone = index.is_none() && self.team.gone.contains_key(&member);
        let done =
            index.is_some_and(|i| matches!(self.doing(i), Doing::Done(_) | Doing::Failed(_)));
        if failed.is_none() && !gone && !(over && done) {
            return false;
        }
        let Some(run) = self.briefing.take() else {
            return false;
        };
        self.compass.writing_summary = None;
        self.compass.answering = None;
        if let Some(question) = &run.question {
            // An answer for Ask Compass: kept or not, its agent is done.
            let kept = model::load(&run.root).iter().any(|l| {
                l.kind == cellix_review::compass_ask::ANSWER
                    && &l.id == question
                    && l.at >= run.since
            });
            self.compass.read();
            if let Some(error) = failed {
                self.say(format!(
                    "{} couldn't start on the question: {error}",
                    run.agent
                ));
            } else if kept {
                if index.is_some() {
                    let (reply, _) = std::sync::mpsc::channel();
                    let stop = cellix_agent::team::Asked {
                        from: cellix_agent::team::Caller::default(),
                        call: cellix_agent::team::Call::Stop { name: run.member },
                    };
                    self.agent_call(stop, reply);
                }
                self.say(format!("{} answered: it's on the Brief", run.agent));
            } else if gone {
                self.say(format!("{} ended without answering", run.agent));
            } else {
                self.say(format!(
                    "{} finished without an answer Compass could keep: its tab says why",
                    run.agent
                ));
            }
            return true;
        }
        if let Some(error) = failed {
            self.say(format!(
                "{} couldn't start on the summary: {error}",
                run.agent
            ));
            return true;
        }
        let wrote = model::load(&run.root)
            .iter()
            .any(|l| l.kind == "brief_synthesis" && l.at >= run.since);
        self.compass.read();
        if run.close {
            if let Some(index) = index {
                self.dock.close(index);
            }
            self.say(if wrote {
                format!("{} wrote the Brief's summary", run.agent)
            } else {
                format!("{} finished without writing the Brief's summary", run.agent)
            });
            return true;
        }
        if wrote {
            if run.stop && index.is_some() {
                let (reply, _) = std::sync::mpsc::channel();
                let stop = cellix_agent::team::Asked {
                    from: cellix_agent::team::Caller::default(),
                    call: cellix_agent::team::Call::Stop { name: run.member },
                };
                self.agent_call(stop, reply);
            }
            self.say(format!("{} wrote the Brief's summary", run.agent));
        } else if gone {
            self.say(format!("{} ended without writing the summary", run.agent));
        } else {
            self.say(format!(
                "{} finished without saving a summary: its tab says why",
                run.agent
            ));
        }
        true
    }

    /// Records or dismisses every note the catch-up left still waiting, as the person said
    /// once they were asked.
    fn answer_catch_up(&mut self, yes: bool) {
        let root = self.compass_root();
        let ids: Vec<String> = self
            .compass
            .project(&root)
            .map(|p| {
                view::review_notes(p)
                    .into_iter()
                    .map(|i| p.events[i].id.clone())
                    .collect()
            })
            .unwrap_or_default();
        if let Some(page) = &mut self.compass_page {
            page.asking = None;
        }
        match model::answer_all(&root, &ids, yes) {
            Ok(done) => {
                self.compass.answered_all(&done, yes);
                self.pick_after_answer(&root, None);
                let n = done.len();
                let notes = if n == 1 {
                    "1 note".to_string()
                } else {
                    format!("{n} notes")
                };
                self.say(if yes {
                    format!("Recorded {notes}: they're on the map now")
                } else {
                    format!("Set aside {notes}")
                });
            }
            Err(e) => self.say(format!("Compass couldn't answer the notes: {e}")),
        }
    }

    /// After notes were answered while reviewing, the next one waiting is picked, where the
    /// one picked has left the list or moved.
    fn pick_after_answer(&mut self, root: &Path, picked: Option<(String, u64, String)>) {
        let Some(project) = self.compass.project(root) else {
            return;
        };
        let waiting = view::review_notes(project);
        let now = picked.and_then(|(id, at, title)| {
            (project.events.iter()).position(|e| e.id == id && e.at == at && e.title == title)
        });
        let Some(page) = self
            .compass_page
            .as_mut()
            .filter(|p| p.project.as_deref() == Some(root))
        else {
            return;
        };
        // An event answered no is gone, and those after it moved up a place.
        page.selected = now;
        if page.review && !now.is_some_and(|i| waiting.contains(&i)) {
            page.selected = waiting.first().copied();
        }
        self.reveal_compass_opened();
    }

    /// The project the page shows, else this workspace's.
    fn compass_root(&self) -> PathBuf {
        self.compass_page
            .as_ref()
            .and_then(|page| page.project.clone())
            .or_else(|| {
                self.compass
                    .tracked(self.workspace.root())
                    .map(|t| t.folder.clone())
            })
            .unwrap_or_else(|| self.workspace.root().to_path_buf())
    }

    /// Opens a file of the project's in a tab, at a line where one's given: a section of the
    /// paper at its heading, a run's results, a figure.
    fn open_in_project(&mut self, file: &str, line: Option<usize>) {
        let path = self.compass_root().join(file);
        if let Err(e) = self.open(&path) {
            self.say(format!("Couldn't open {file}: {e}"));
            return;
        }
        if let Some(line) = line {
            self.go_to(crate::palette::Place { line, column: None });
        }
    }

    /// Makes a to-do in the project that names what it's about. The link goes one way: the
    /// to-do is the person's from then on, and nothing keeps the two in step.
    /// The literature scout's suggestion made a planned run: a to-do saying what to try, from
    /// which paper and what it should beat, with the paper, its reported number, the cost and
    /// the risk in its description, and how to link the run back to the idea.
    fn plan_suggested_run(&mut self, id: &str) {
        let root = self.compass_root();
        let Some(suggestion) = self
            .compass
            .project(&root)
            .and_then(|p| p.research.as_ref())
            .and_then(|r| r.scout.as_ref())
            .and_then(|s| s.suggestions.iter().find(|s| s.id == id))
            .cloned()
        else {
            return;
        };
        let words = suggestion.todo();
        if cellix_review::todos::list(&root)
            .iter()
            .any(|item| item.text == words)
        {
            self.say(format!("Already planned: {words}"));
            return;
        }
        let you = cellix_review::compass::YOU;
        let description = suggestion.todo_description();
        match cellix_review::todos::add_with(&root, &words, you, you, None, "", &description) {
            Ok(_) => self.say(format!("Planned a run: {words}")),
            Err(e) => self.say(format!("Couldn't add the to-do: {e}")),
        }
    }

    /// Starts the person's agent in the side pane scouting the literature for the project:
    /// it reads recent papers, adds their numbers to the reference file with their sources,
    /// and writes its suggestions where Compass reads them. Cellix itself reads no web page.
    pub(super) fn start_scout(&mut self, root: PathBuf) {
        let cli = match self.side_cli() {
            Ok(cli) => cli,
            Err(_) => {
                self.say("Scouting needs an agent: install Claude Code, Codex or Gemini CLI");
                return;
            }
        };
        let mut member = "scout".to_string();
        let mut n = 2;
        while self.member_index(&member).is_some() || self.team.gone.contains_key(&member) {
            member = format!("scout-{n}");
            n += 1;
        }
        let (reply, _answer) = std::sync::mpsc::channel();
        let asked = cellix_agent::team::Asked {
            from: cellix_agent::team::Caller::default(),
            call: cellix_agent::team::Call::Run {
                name: Some(member),
                cwd: root.display().to_string(),
                program: vec![cli.program().to_string()],
                task: Some(crate::compass::scout_prompt()),
                task_arg: cli == crate::ask::Cli::Claude,
                outlive_parent: false,
                env: Vec::new(),
            },
        };
        self.agent_call(asked, reply);
        self.say(format!(
            "{} is scouting the literature for {} in the side pane",
            cli.name(),
            view::folder_name(&root)
        ));
    }

    fn compass_todo(&mut self, words: &str) {
        let root = self.compass_root();
        let you = cellix_review::compass::YOU;
        match cellix_review::todos::add(&root, words, you, you, None, "") {
            Ok(_) => self.say(format!("Added a to-do: {words}")),
            Err(e) => self.say(format!("Couldn't add the to-do: {e}")),
        }
    }

    /// The paper's figures the page shows, asked for small enough for it, where there are
    /// pixels to draw them with.
    fn want_pictures(&mut self, root: &Path) {
        let Some(cell) = self
            .view
            .measure
            .cell_pixels()
            .filter(|_| !self.view.measure.in_cells())
        else {
            return;
        };
        let paths: Vec<PathBuf> = self
            .compass
            .project(root)
            .and_then(|p| p.research.as_ref())
            .map(|research| {
                (research.figures.iter())
                    .filter_map(|f| f.path.as_ref().map(|p| root.join(p)))
                    .collect()
            })
            .unwrap_or_default();
        for path in paths {
            self.compass.picture(&path, cell, view::FIGURE_SIZE);
        }
    }

    /// The person's yes or no to an agent's note: written to the project's log, and shown at
    /// once, before the next read says the same.
    fn answer_note(&mut self, root: &Path, id: &str, yes: bool) {
        let picked = self.compass_page.as_ref().and_then(|page| {
            let project = self.compass.project(page.project.as_deref()?)?;
            let event = project.events.get(page.selected?)?;
            Some((event.id.clone(), event.at, event.title.clone()))
        });
        let written = if yes {
            model::confirm(root, id)
        } else {
            model::dismiss(root, id)
        };
        match written {
            Ok(_) => {
                self.compass.answered(id, yes);
                self.pick_after_answer(root, picked);
                self.say(if yes {
                    "Recorded: it's on the map now"
                } else {
                    "Set aside: it isn't a decision"
                });
            }
            Err(e) => self.say(format!("Compass couldn't answer the note: {e}")),
        }
    }

    // -----------------------------------------------------------------------------------
    // The page

    /// Whether the sidebar beside the page shows this project in Compass's view, with its
    /// cards: what needs the person and the catch-up. The page then leaves out what would
    /// say those again.
    pub(super) fn compass_beside(&self, page: &crate::compass_view::Page) -> bool {
        self.view.show_sidebar
            && self.view.sidebar_view == SidebarView::Compass
            && self.sidebar_area().is_some()
            && page.project.as_ref().is_some_and(|root| {
                self.compass
                    .tracked(self.workspace.root())
                    .is_some_and(|t| &t.folder == root)
            })
    }

    /// Draws the Compass page and its tab, when it's open: true when it was.
    pub(super) fn draw_compass_page(&self, grid: &mut Grid) -> bool {
        let Some(page) = &self.compass_page else {
            return false;
        };
        self.draw_compass_tab(grid, &page.title());
        let area = self.sheet_area();
        let state = (
            self.compass_source(),
            page,
            self.workspace.root(),
            self.compass_beside(page),
        );
        view::page(
            Some(grid),
            area,
            state,
            (self.view.hover, &self.view.theme, &*self.view.measure),
        );
        true
    }

    /// The page's tab, as Settings' is: its mark, its name and its ×.
    fn draw_compass_tab(&self, grid: &mut Grid, name: &str) {
        let main = self.main_area();
        let theme = &self.view.theme;
        grid.fill(Rect::new(main.x, main.y, main.w, 1), theme.tab);
        self.rule_under_tabs(grid, main);
        self.draw_tabs_button(grid, main);
        let area = self.tabs_area();
        let wide = self.view.measure.width(name, Font::default());
        let width = self.tab_columns(wide).min(area.w);
        let tab = Rect::new(area.x, area.y, width, 1);
        let style = self.front_tab();
        grid.fill(tab, style);
        if self.view.measure.in_cells() {
            let close = tab.right().saturating_sub(2);
            let (x, y) = (area.x, area.y);
            grid.label_at(f32::from(x) + 1.5, x + 2, y, name, style, close, 100);
            grid.glyph(close as f32, area.y, Icon::Close, theme.tab.fg, "×", style);
            return;
        }
        let top = tab.y as f32 + 1.0 - TAB_LINE;
        let edge = Bounds::cells(tab.x as f32, top, tab.w as f32, TAB_LINE);
        grid.panel(edge, 0, Some(theme.accent), None);
        let third = (f32::from(width) - crate::measures::tab_painted(wide, 0.0)) / 3.0;
        let lead = f32::from(tab.x) + third;
        let mark = Bounds::cells(
            lead + crate::measures::TAB_MARK,
            f32::from(tab.y) + (1.0 - TAB_ICON_SIZE) / 2.0,
            TAB_ICON_SIZE * 2.0,
            TAB_ICON_SIZE,
        );
        grid.paint.push(cellix_render::Paint::Icon {
            bounds: mark,
            icon: Icon::Compass,
            color: theme.tab.fg,
        });
        let last = tab.right().saturating_sub(1);
        let at = lead + crate::measures::TAB_NAME;
        grid.label_at(at, tab.x + 3, tab.y, name, style, last, 100);
        let close = at + wide + crate::measures::TAB_CLOSE_AIR + third;
        grid.glyph_in(
            (close, last),
            tab.y,
            (Icon::Close, theme.tab.fg),
            "×",
            style,
        );
    }

    /// Where the page's tab's × is.
    fn compass_tab_close(&self) -> Option<Rect> {
        let page = self.compass_page.as_ref()?;
        let area = self.tabs_area();
        let wide = self.view.measure.width(&page.title(), Font::default());
        let width = self.tab_columns(wide).min(area.w);
        let end = area.x + width;
        Some(Rect::new(end.saturating_sub(3), area.y, 3, 1))
    }

    /// What's where on the page, as it was drawn, and how many rows it has.
    pub(crate) fn compass_page_spots(&self) -> (Vec<(Rect, CompassHit)>, u16) {
        let Some(page) = &self.compass_page else {
            return (Vec::new(), 0);
        };
        let area = self.sheet_area();
        let state = (
            self.compass_source(),
            page,
            self.workspace.root(),
            self.compass_beside(page),
        );
        // The pointer puts a row's hover controls up, as the draw lays them out with it.
        view::page(
            None,
            area,
            state,
            (self.view.hover, &self.view.theme, &*self.view.measure),
        )
    }

    /// A press, the wheel or the pointer over the page or its tab. True when it was the
    /// page's.
    pub(super) fn compass_mouse(&mut self, mouse: MouseEvent) -> bool {
        if self.compass_page.is_none() || !self.main_area().contains(mouse.x, mouse.y) {
            return false;
        }
        let on_tabs = self.tabs_area().contains(mouse.x, mouse.y);
        match mouse.kind {
            MouseKind::Middle if on_tabs => self.compass_page = None,
            MouseKind::Left if on_tabs => {
                if self
                    .compass_tab_close()
                    .is_some_and(|close| close.contains(mouse.x, mouse.y))
                {
                    self.compass_page = None;
                }
            }
            MouseKind::Left => {
                let hit = self
                    .compass_page_spots()
                    .0
                    .into_iter()
                    .rev()
                    .find(|(rect, _)| rect.contains(mouse.x, mouse.y))
                    .map(|(_, hit)| hit);
                // A press anywhere but Ask Compass's field or its button leaves the field.
                if !matches!(hit, Some(CompassHit::BriefQuestion | CompassHit::BriefAsk))
                    && let Some(page) = &mut self.compass_page
                {
                    page.brief.typing = false;
                }
                if let Some(hit) = hit {
                    self.use_compass_hit(hit);
                }
            }
            MouseKind::ScrollUp | MouseKind::ScrollDown => {
                let delta = if mouse.kind == MouseKind::ScrollUp {
                    -self.view.wheel_lines
                } else {
                    self.view.wheel_lines
                };
                let list =
                    self.compass_page_spots()
                        .0
                        .into_iter()
                        .find_map(|(rect, hit)| match hit {
                            CompassHit::RunList { first, last_start }
                                if rect.contains(mouse.x, mouse.y) =>
                            {
                                Some((first, last_start))
                            }
                            _ => None,
                        });
                if let Some((first, last_start)) = list
                    && let Some(page) = &mut self.compass_page
                {
                    page.runs.top = Some(first.saturating_add_signed(delta).min(last_start));
                } else {
                    self.scroll_compass_page(delta);
                }
            }
            _ => {}
        }
        true
    }

    /// Scrolls the page as little as brings what a press just opened into view, the detail of
    /// an event or a results row: one opened under a long list stood below the sheet's foot.
    pub(super) fn reveal_compass_opened(&mut self) {
        let Some(page) = &self.compass_page else {
            return;
        };
        let area = self.sheet_area();
        let state = (
            self.compass_source(),
            page,
            self.workspace.root(),
            self.compass_beside(page),
        );
        let Some(shown) = view::opened(area, state, (&self.view.theme, &*self.view.measure)) else {
            return;
        };
        let top = view::reveal(page.top, area.h, shown);
        self.scroll_compass_page(top as isize - page.top as isize);
    }

    fn scroll_compass_page(&mut self, delta: isize) {
        let (_, rows) = self.compass_page_spots();
        let visible = self.sheet_area().h;
        let most = rows.saturating_sub(visible.saturating_sub(1));
        if let Some(page) = &mut self.compass_page {
            let top = (page.top as isize + delta).clamp(0, most as isize);
            page.top = top as u16;
        }
    }

    /// Keys while the page is in front: Escape closes it; the arrows and the page keys
    /// scroll. True when the page took the key.
    pub(super) fn compass_key(&mut self, key: KeyEvent) -> bool {
        let page_rows = self.sheet_area().h.saturating_sub(2) as isize;
        if !self.nothing_over() || key.mods.ctrl || key.mods.alt {
            return false;
        }
        if self.compass_page.is_none() {
            return false;
        }
        if self.brief_key(key) {
            return true;
        }
        match key.key {
            Key::Esc => self.compass_page = None,
            Key::Down => self.scroll_compass_page(1),
            Key::Up => self.scroll_compass_page(-1),
            Key::PageDown => self.scroll_compass_page(page_rows),
            Key::PageUp => self.scroll_compass_page(-page_rows),
            _ => return false,
        }
        true
    }

    /// Takes in what Compass read, asks for the plan compared where the page shows it, and
    /// picks the event a project's page opens on once the project has been read.
    pub(super) fn poll_compass(&mut self) -> bool {
        let changed = self.compass.poll();
        if changed {
            // Which agent would write a summary: looked up as reads come, not every frame.
            self.compass.summary_agent = self.side_cli().ok().map(|cli| cli.name().to_string());
        }
        self.compass.summaries_a_day =
            crate::settings::summaries_a_day(self.settings.compass_summaries.as_deref());
        let changed = self.keep_summary_current() || changed;
        if let Some((root, reply)) = self.compass.brief_reply.take() {
            match reply {
                Ok(messages) => {
                    if let Some(page) = self
                        .compass_page
                        .as_mut()
                        .filter(|page| page.project.as_ref() == Some(&root))
                    {
                        page.brief.selected.clear();
                    }
                    self.say(messages.join(" · "));
                }
                Err(error) => self.say(format!("Couldn't update recommendations: {error}")),
            }
        }
        let shown = self.compass_page.as_ref().and_then(|p| {
            p.project
                .clone()
                .map(|root| (root, p.view, p.since, p.selected))
        });
        if let Some((root, which, since, selected)) = shown {
            if which == CompassView::Plan {
                self.compass.drift(&root, since);
            }
            if which == CompassView::Research {
                self.want_pictures(&root);
            }
            if selected.is_none() {
                let picked = self.compass.project(&root).and_then(view::default_event);
                if let Some(page) = &mut self.compass_page {
                    page.selected = picked;
                }
            }
        }
        changed
    }

    // -----------------------------------------------------------------------------------
    // The bar at the foot

    /// What the bar's item says: its name, where there's room for it, and what needs the
    /// person, if anything does.
    fn compass_words(&self) -> (Option<&'static str>, Option<String>) {
        let wide = self.view.size.0 >= COMPASS_WORDS_FROM;
        let n = self.compass.needs_count();
        let needs = (n > 0).then(|| {
            if !wide {
                n.to_string()
            } else if n == 1 {
                "1 needs you".to_string()
            } else {
                format!("{n} need you")
            }
        });
        (wide.then_some("Compass"), needs)
    }

    /// The item's chip from its place `at`, as where it starts and ends, in columns: the air
    /// rule's 8 px before the mark's ink and after the words'. Sized by its cells, it had 10
    /// before the mark and 54 after the words (the ui-expert's review). None without pixels,
    /// where the item keeps the cells it was always given.
    pub(super) fn compass_chip(&self, at: f32) -> Option<(f32, f32)> {
        let measure = self.view.measure.as_ref();
        let air = crate::measures::columns(crate::measures::LINE_AIR, measure)?;
        let icon = status_icon(measure);
        let (name, needs) = self.compass_words();
        // Placed as `draw_status_compass` places them.
        let mark = 1.0 + STATUS_PAD;
        let (mut end, mut x) = (mark + icon, 3.0);
        if let Some(name) = name {
            x += measure.width(name, STATUS_FONT);
            end = x;
            x += 0.7;
        }
        if let Some(needs) = &needs {
            end = x + 1.2 + measure.width(needs, STATUS_FONT);
        }
        let (before, after) = (
            air - super::status_end::ICON_BEARING,
            air - super::status_end::WORDS_END_BEARING,
        );
        Some((at + (mark - icon - before).max(0.0), at + end + after))
    }

    /// The columns the Compass item's cells take, when anything is tracked: its place on the
    /// cell tier, and what the bar counts it as needing on every tier.
    pub(crate) fn compass_cells(&self) -> Option<u16> {
        if self.view.desktop || self.view.in_pane || self.compass.tracking.tracked.is_empty() {
            return None;
        }
        let (name, needs) = self.compass_words();
        let mut width = 2 + 1;
        if let Some(name) = name {
            width += self.status_span(name) + 1;
        }
        if let Some(needs) = &needs {
            width += 2 + self.status_span(needs) + 1;
        }
        Some(width)
    }

    /// Where the Compass item sits in the status bar, as (start, end) columns: before the
    /// bell, when anything is tracked.
    pub(crate) fn status_compass(&self) -> Option<(u16, u16)> {
        let width = self.compass_cells()?;
        // Where there are pixels, as the bar's items at its end are placed.
        if let Some(end) = self.end_items() {
            return end.compass.map(super::status_end::cells_of);
        }
        let end = match self.status_bell().or_else(|| self.status_settings()) {
            Some((at, _)) => at.saturating_sub(1),
            None => self.status_last(),
        };
        Some((end.saturating_sub(width), end))
    }

    /// Where the bar's own items at its right end start: the offer to restart for a newer
    /// Cellix, else the workspaces' button, else Compass's, else the bell's, else Settings'.
    pub(crate) fn status_tail(&self) -> Option<u16> {
        self.status_update()
            .or_else(|| self.status_workspaces())
            .or_else(|| self.status_compass())
            .or_else(|| self.status_bell())
            .or_else(|| self.status_settings())
            .map(|(at, _)| at)
    }

    /// The Compass item: its mark and name, and what needs the person in the colour that
    /// says so, with the needs-you dot the bar's other word of it has. Quiet when nothing
    /// does.
    pub(super) fn draw_status_compass(
        &self,
        grid: &mut Grid,
        (at, end): (u16, u16),
        y: u16,
    ) -> Bounds {
        let theme = &self.view.theme;
        let bar = theme.status;
        let hovered = self
            .view
            .hover
            .is_some_and(|h| h.1 == y && h.0 >= at && h.0 < end);
        let showing = self.view.above.get() == Some(crate::above::Tab::Projects);
        let (name, needs) = self.compass_words();
        // The height of every item's chip: a count ending in “you” needs it to clear the
        // chip's foot on a roomy graphical row.
        let (top, bottom) =
            super::status_end::item_chip(self.view.measure.as_ref(), self.one_row_foot());
        // Where the bar's items are placed, its mark and words from the chip's start.
        let placed = self.end_items().and_then(|e| e.compass);
        let from = match (placed, self.compass_chip(0.0)) {
            (Some((left, _)), Some((offset, _))) => left - offset,
            _ => f32::from(at),
        };
        let (left, right) =
            (self.compass_chip(from)).unwrap_or((at as f32 + 0.4, end as f32 - 0.4));
        let chip = Bounds::cells(left, y as f32 + top, right - left, bottom - top);
        if let Some(fill) = self.status_fill(hovered, showing) {
            grid.panel(chip, 22, Some(fill), None);
        }
        let color = if hovered || showing {
            theme.text.fg
        } else {
            bar.fg
        };
        let style = Style { fg: color, ..bar };
        let icon = status_icon(self.view.measure.as_ref());
        let middle = from + 1.0 + STATUS_PAD;
        let level = y as f32 + (top + bottom) / 2.0;
        grid.glyph(from + 1.0, y, Icon::Compass, color, "◈", bar);
        if let Some(Paint::Icon { bounds, .. }) = grid.paint.last_mut() {
            *bounds = Bounds::cells(middle - icon, level - icon / 2.0, icon * 2.0, icon);
        }
        // Placed by what the words measure, so the count stands as near its name as the
        // name does its mark; the cells follow on.
        let (mut x, mut cell) = (from + 3.0, at + 3);
        if let Some(name) = name {
            cell = grid.label_at(x, cell, y, name, style, end, 90) + 1;
            x += self.view.measure.width(name, STATUS_FONT) + 0.7;
        }
        if let Some(needs) = needs {
            let spin = crate::measures::WAIT_SPIN;
            grid.dot_in((x - 0.3, cell), y, spin, theme.attention, bar);
            let said = Style {
                fg: theme.attention,
                ..bar
            };
            grid.label_at(x + 1.2, cell + 2, y, &needs, said, end, 90);
        }
        chip
    }
}

impl App {
    /// Reads the Runs view's picked rows' histories, and only those: each run's
    /// `runs/<name>/history.jsonl`, read afresh when it changed since the page kept it. The
    /// reference's published numbers have no steps, so no history.
    /// The Runs view's pick, moved to `row` by press or key: picking the pinned run swaps
    /// pick and pin, so the two stay compared and a run never stands beside itself. The
    /// histories keep only what the two still need, by their folders, never by a row's
    /// place.
    /// A list row's run folder: None for a published row, whose numbers have no steps.
    fn runs_row_folder(&self, row: usize) -> Option<String> {
        let page = self.compass_page.as_ref()?;
        let research = page
            .project
            .as_deref()
            .and_then(|root| self.compass.project(root))?
            .research
            .as_ref()?;
        research
            .runs
            .get(row.checked_sub(research.reference.len())?)
            .map(|run| run.folder.clone())
    }

    /// The Runs view's pick, moved to the run at `row` by a press: picking the pinned
    /// run swaps pick and pin, so the two stay compared and a run never stands beside
    /// itself. The pick is the run's folder, so the rows may move under it.
    pub(super) fn pick_runs_row(&mut self, row: usize, first: Option<usize>) {
        let Some(page) = &mut self.compass_page else {
            return;
        };
        let Some(research) = page
            .project
            .as_ref()
            .and_then(|root| self.compass.project(root))
            .and_then(|project| project.research.as_ref())
        else {
            return;
        };
        let folder = row
            .checked_sub(research.reference.len())
            .and_then(|index| research.runs.get(index))
            .map(|run| run.folder.clone());
        let published = research.reference.get(row);
        if folder.is_none() && published.is_none() {
            return;
        }
        if page.runs.pinned.is_some() && page.runs.pinned == folder {
            page.runs.pinned = page.runs.run.clone();
        }
        page.runs.run = folder;
        page.runs.reference = published.cloned();
        page.runs.top = first;
        page.runs.step = None;
        page.runs.history.retain(|kept, _| {
            Some(kept.as_str()) == page.runs.run.as_deref()
                || Some(kept.as_str()) == page.runs.pinned.as_deref()
        });
        self.load_runs_histories();
        self.reveal_compass_opened();
    }

    /// The picked and pinned runs' histories, by their folders, re-read when a file's
    /// whole stamp (modified to the nanosecond, and its length) changed. The chart and
    /// the keys both read this one snapshot. True when something was re-read.
    pub(super) fn load_runs_histories(&mut self) -> bool {
        let Some(page) = &mut self.compass_page else {
            return false;
        };
        let Some(project) = page
            .project
            .as_deref()
            .and_then(|root| self.compass.project(root))
        else {
            return false;
        };
        let Some(research) = &project.research else {
            return false;
        };
        if page
            .runs
            .run
            .as_ref()
            .is_none_or(|folder| !research.runs.iter().any(|r| r.folder == *folder))
            && page
                .runs
                .reference
                .as_ref()
                .is_none_or(|p| !research.reference.contains(p))
        {
            page.runs.run = research.runs.first().map(|r| r.folder.clone());
            page.runs.reference = if page.runs.run.is_none() {
                research.reference.first().cloned()
            } else {
                None
            };
            page.runs.top = None;
        }
        let want: Vec<String> = [&page.runs.run, &page.runs.pinned]
            .into_iter()
            .flatten()
            .cloned()
            .collect();
        let mut changed = false;
        for folder in &want {
            let path = project.root.join("runs").join(folder).join("history.jsonl");
            let stamp = std::fs::metadata(&path)
                .ok()
                .and_then(|meta| {
                    meta.modified()
                        .ok()
                        .and_then(|modified| modified.duration_since(std::time::UNIX_EPOCH).ok())
                        .map(|since| (since.as_secs(), since.subsec_nanos(), meta.len()))
                })
                .unwrap_or((0, 0, 0));
            if page
                .runs
                .history
                .get(folder)
                .is_some_and(|(kept, _)| *kept == stamp)
            {
                continue;
            }
            let history = cellix_review::compass::read_history(&path);
            page.runs.history.insert(folder.clone(), (stamp, history));
            changed = true;
        }
        // The picked run's own metrics are what the chips offer: one picked stays while
        // the run has it, and none yet (or one the new run lacks) takes its first.
        let picked = page
            .runs
            .run
            .as_deref()
            .and_then(|folder| page.runs.history.get(folder))
            .map(|(_, history)| {
                history
                    .series
                    .iter()
                    .map(|series| series.metric.as_str())
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        if !picked.iter().any(|metric| *metric == page.runs.metric)
            && let Some(metric) = picked.first()
        {
            page.runs.metric = (*metric).to_string();
        }
        changed
    }
}
