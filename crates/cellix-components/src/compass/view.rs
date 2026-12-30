//! Compass's surfaces, drawn on the grid: the sidebar's view of this workspace, All projects
//! as the layer above the workspaces shows it, and a project's page with its map, its
//! decisions, and its plan then and now. Each is laid out once by a pen that either draws or only notes where its controls
//! are, so what's pressed is what was drawn there.
//!
//! Lanes over time are cells: a line of `─` where the project was worked on, `┄` for a quiet
//! stretch up to today, and a mark a cell for each release (`◆`), decision (`●`), change of
//! plan (`▲`) and what waits on the person (`○`). Where there are pictures the line is a
//! rule and the marks are painted shapes in the same places.

mod brief;
mod standing;
use brief::project_brief;
pub use brief::{comparison::Comparison, says_a_need};

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use cellix_render::{Bounds, Font, Grid, Icon, Measure, Paint, Rect, Rgb, Style};
use cellix_wire::compass::{
    CatchUpEnd, DAY, Drift, Event, EventKind, Kind, NeedKind, Project, Reference, Research, Run,
    RunStatus, Section, SectionState, Since, SourceKind, Status, lower_is_better,
};

use super::Source;
use crate::measures::elide_in;
use crate::theme::{Theme, mix};
use cellix_wire::compass::Waiting;

/// Words that explain, smaller than a row's own.
const NOTE: u8 = 90;
/// A page's title.
const TITLE: u8 = 145;
/// A project's name over its page.
const NAME: u8 = 130;
/// Columns either side of a page's text.
const MARGIN: u16 = 4;
/// The widest a page's text runs, as a page of Markdown keeps a reading width.
const PAGE_MOST: u16 = 150;
/// Columns before a lane on All projects: a project's name and status.
const NAMES: u16 = 34;
/// Columns after a lane on All projects, where there's room: what's next for the project.
const NEXT: u16 = 30;
/// The most columns a name takes in "Since you last looked".
const SINCE_NAMES: u16 = 16;
/// The widest what changed runs there, as a page keeps a reading width.
const READING: u16 = 88;
/// Columns before a lane on a project's map: the lane's name.
const LANE_NAMES: u16 = 12;
/// The detail panel beside the map, in columns, where the page has room for both.
const DETAIL: u16 = 46;
/// The fewest weeks a lane shows, and the most.
const WEEKS: (u64, u64) = (5, 13);
/// The most recent changes the sidebar lists.
const RECENT: usize = 4;

/// What a project's page shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum View {
    Brief,
    Map,
    Decisions,
    Plan,
    /// A research project's results, manuscript and figures.
    Research,
    /// A research project's runs, charted step by step, as W&B's workspace charts them.
    Runs,
}

impl View {
    pub const ALL: [View; 6] = [
        View::Brief,
        View::Map,
        View::Decisions,
        View::Plan,
        View::Runs,
        View::Research,
    ];

    pub fn name(self) -> &'static str {
        match self {
            View::Brief => "Brief",
            View::Map => "Map",
            View::Decisions => "Decisions",
            View::Plan => "Plan then and now",
            View::Research => "Research",
            View::Runs => "Runs",
        }
    }

    /// The views a project of this kind has: Runs and Research only for research.
    pub fn of(kind: Kind) -> &'static [View] {
        match kind {
            Kind::Research => &Self::ALL,
            Kind::Product => &Self::ALL[..4],
        }
    }
}

/// What a press on a Compass surface lands on.
#[derive(Clone, Debug, PartialEq)]
pub enum Hit {
    /// Track this workspace, as a product, or as research where the box is ticked.
    Track,
    AdoptHarness(PathBuf),
    ManageHarness(PathBuf),
    PreviewBrief,
    /// The sidebar's "It's research" box.
    Research,
    /// Track this workspace as research, from the page.
    TrackResearch,
    /// All projects, in the layer above the workspaces.
    All,
    /// A workspace that isn't tracked, offered at the foot of All projects.
    TrackFolder(PathBuf),
    /// A project's page, in a view, with an event picked.
    Open(PathBuf, View, Option<usize>),
    /// An agent's note, said yes to or set aside.
    Confirm(PathBuf, String),
    Dismiss(PathBuf, String),
    /// Manage on All projects, and what it offers.
    Manage,
    Untrack(PathBuf),
    SwitchKind(PathBuf),
    /// All projects, from a project's page.
    Back,
    View(View),
    BriefRefresh,
    /// Write the Brief's summary, or update it, with the person's default agent.
    BriefWrite,
    BriefSelect(String),
    BriefSelectAll,
    BriefRequestSelected,
    BriefScheduleSelected,
    BriefIgnoreSelected,
    BriefExpand(String),
    BriefCompare(Option<Box<Comparison>>),
    BriefShowAll,
    BriefEvidence(String),
    BriefTodo(String),
    BriefAction(String, BriefAction),
    /// A recommendation's Give: its words give it to the default agent, its ▾ opens the menu
    /// of everyone else.
    BriefGive(String),
    BriefGiveMenu(String),
    /// Settings at Integrations, where Compass summaries says how often the summary may
    /// update itself.
    BriefSummarySettings,
    /// Ask Compass's field, and its Ask button.
    BriefQuestion,
    BriefAsk,

    Event(usize),
    /// The evidence under the detail, shown or put away.
    More,
    Since(Since),
    /// A run row picked in the Runs view, by the table's row order; or its Pin, which
    /// charts it beside the picked one on the same axes.
    RunPick(usize, usize),
    RunPage(usize),
    RunList {
        first: usize,
        last_start: usize,
    },
    RunPin(usize),
    /// A metric picked to chart.
    RunMetric(String),
    /// A run's detail opened in the Runs view, by its folder: the pick finds the run
    /// however the table orders the rows.
    RunsOf(String),
    /// The chart itself, under the pointer: the sample nearest the pointer is said.
    RunChart,
    /// A row of the results table, picked for its detail: the published rows first, then
    /// the runs.
    Row(usize),
    /// A file of the project's, from its folder, opened in a tab: at a line, for a section.
    OpenAt(String, Option<usize>),
    OpenArchitecture(String),
    /// A to-do made in the project, its words naming what it's about.
    Todo(String),
    /// The literature scout's suggestion, by its id, made a planned run: a to-do.
    PlanRun(String),
    /// Start an agent scouting the literature for the project.
    Scout(PathBuf),
    /// Start an agent catching the project up on its history, or again after one stopped.
    CatchUp(PathBuf),
    /// Not now, to the offer or to a catch-up that stopped.
    CatchUpLater(PathBuf),
    /// The running catch-up's tab in the side pane, brought to the front.
    CatchUpTab,
    /// The running catch-up stopped: its agent asked to stop as its tab's × asks.
    CatchUpStop,
    /// The running catch-up's agent given its work now, the person saying it's ready.
    CatchUpSend,
    /// The catch-up's notes, in Decisions, to say yes or no to.
    Review(PathBuf),
    /// Record all or Dismiss all, asked about once before it's done.
    AskAll(bool),
    /// The person's yes to that: record all (true) or dismiss all.
    AnswerAll(bool),
    CancelAll,
    /// Every decision again, after the catch-up's alone.
    Unfilter,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BriefAction {
    Request,
    Schedule,
    Defer,
    Ignore,
    Restore,
    Discuss,
}

#[derive(Clone, Debug, Default)]
pub struct BriefPage {
    pub comparison: Option<Box<Comparison>>,
    pub preview: bool,
    pub selected: std::collections::BTreeMap<String, cellix_wire::compass::brief::Recommendation>,
    pub expanded: Option<String>,
    pub show_all: bool,
    pub focus: Option<Hit>,
    /// Ask Compass: the question being written, and whether keys go to it.
    pub question: crate::field::TextBox,
    pub typing: bool,
    /// What a recommendation's Give says, and the mark of who it gives to: set by the app,
    /// which knows the agents.
    pub give: Option<(String, Option<(Icon, Rgb)>)>,
}

/// What the Runs view has picked: the run charted (its place among the table's rows), the
/// metric, a second run pinned on the same axes, and the sample under the pointer. The
/// histories are read on demand and kept until their files change, as (modified, length).
#[derive(Clone, Debug, Default)]
pub struct RunsPick {
    pub too_large: bool,
    /// The run picked to chart, by its folder: the rows may move under it as the
    /// project's files change, and the pick stays on the run.
    pub run: Option<String>,
    /// The second run, pinned beside the picked one, by its folder.
    pub pinned: Option<String>,
    pub metric: String,
    /// The sample the pointer or the keys chose, by its step; None reads the latest,
    /// so a chart follows its run as it trains.
    pub step: Option<f64>,
    /// A selected published row has numerical results but no run folder or history.
    pub reference: Option<Reference>,
    /// An explicit position while browsing the list. Otherwise follow the current selection.
    pub top: Option<usize>,
    /// Each loaded run's history, by its folder, so a row's place in the table never
    /// stands for the run: the file's whole stamp, modified to the nanosecond and its
    /// length, and the series read from it.
    pub history:
        std::collections::HashMap<String, ((u64, u32, u64), cellix_wire::compass::RunHistory)>,
}

/// A project's Compass page, in the main area as Settings is; with no project, the state All
/// projects keeps in the layer above the workspaces.
#[derive(Clone, Debug)]
pub struct Page {
    /// None for All projects.
    pub project: Option<PathBuf>,
    pub view: View,
    /// The event shown in detail, by its place in the project's events.
    pub selected: Option<usize>,
    pub more: bool,
    /// Where the plan is compared from.
    pub since: Since,
    pub managing: bool,
    /// The results table's row shown in detail.
    pub row: Option<usize>,
    /// Rows scrolled past.
    pub top: u16,
    /// When the person had last looked at each project before this page opened: what
    /// "Since you last looked" counts from while it stays open.
    pub seen_before: HashMap<PathBuf, Option<u64>>,
    /// Decisions shows only the catch-up's notes still waiting, to answer one by one or
    /// all together.
    pub review: bool,
    /// Record all (true) or Dismiss all, asked about and waiting for the person's yes.
    pub asking: Option<bool>,
    /// What the Runs view has picked.
    pub runs: RunsPick,
    pub brief: BriefPage,
}

impl Page {
    pub fn all(seen_before: HashMap<PathBuf, Option<u64>>) -> Self {
        Self {
            project: None,
            view: View::Brief,
            selected: None,
            more: false,
            since: Since::Start,
            managing: false,
            row: None,
            top: 0,
            seen_before,
            review: false,
            asking: None,
            runs: RunsPick::default(),
            brief: BriefPage::default(),
        }
    }

    /// The tab's name.
    pub fn title(&self) -> String {
        match &self.project {
            Some(root) => format!("Compass: {}", folder_name(root)),
            None => "Compass".to_string(),
        }
    }
}

/// The sidebar view's own state.
#[derive(Clone, Debug, Default)]
pub struct Side {
    pub top: u16,
    /// Track as research, where the box is ticked.
    pub research: bool,
}

pub fn folder_name(root: &Path) -> String {
    root.file_name().map_or_else(
        || root.display().to_string(),
        |n| n.to_string_lossy().into_owned(),
    )
}

// ---------------------------------------------------------------------------------------
// Words

/// A status as the person reads it, capitalised.
pub fn status_words(status: Status, project: &Project) -> String {
    let words = match (status, project.kind) {
        (Status::Moving, Kind::Research) => "running".to_string(),
        _ => status.words(),
    };
    let mut chars = words.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
        None => words,
    }
}

/// The colour a status is drawn in.
pub fn status_colour(status: Status, theme: &Theme) -> Rgb {
    match status {
        Status::NeedsYou => theme.attention,
        Status::Moving => theme.accent,
        Status::Finished => theme.git_added,
        Status::Quiet { .. } => theme.secondary_words(),
    }
}

const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

/// (year, month, day) of a day number since 1970-01-01.
fn civil(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let of_era = z - era * 146_097;
    let of_year_era = (of_era - of_era / 1460 + of_era / 36_524 - of_era / 146_096) / 365;
    let of_year = of_era - (365 * of_year_era + of_year_era / 4 - of_year_era / 100);
    let shifted = (5 * of_year + 2) / 153;
    let day = (of_year - (153 * shifted + 2) / 5 + 1) as u32;
    let month = if shifted < 10 {
        shifted + 3
    } else {
        shifted - 9
    } as u32;
    let year = of_year_era + era * 400 + i64::from(month <= 2);
    (year, month, day)
}

/// "2 Dec".
pub fn date_words(at: u64) -> String {
    let (_, month, day) = civil((at / DAY) as i64);
    format!(
        "{day} {}",
        MONTHS[(month as usize).saturating_sub(1).min(11)]
    )
}

/// "2026-12-02", as a command line takes a date.
pub fn iso_date(at: u64) -> String {
    let (year, month, day) = civil((at / DAY) as i64);
    format!("{year:04}-{month:02}-{day:02}")
}

/// When, as the person says it: today, yesterday, or the date.
pub fn when_words(at: u64, now: u64) -> String {
    let (day, today) = (at / DAY, now / DAY);
    if day == today {
        "today".to_string()
    } else if day + 1 == today {
        "yesterday".to_string()
    } else {
        date_words(at)
    }
}

/// What kind of thing an event is, as its chip in the detail says.
fn kind_words(event: &Event) -> &'static str {
    match event.kind {
        EventKind::Release => "Released",
        EventKind::Milestone => "Milestone",
        EventKind::Progress => "Progress",
        EventKind::Decision if event.title.starts_with("Open question") => "Open question",
        EventKind::Decision => "Decided",
        EventKind::Change => "Change of plan",
        EventKind::Reversed => "Changed back",
        EventKind::Dropped => "Dropped",
        EventKind::Paused => "Paused",
        EventKind::Added => "Added",
        EventKind::Paper => "Paper",
        EventKind::Run => "Run",
    }
}

fn source_words(kind: SourceKind) -> &'static str {
    match kind {
        SourceKind::Commit => "Commit",
        SourceKind::Tag => "Tag",
        SourceKind::Changelog => "Changelog",
        SourceKind::Decisions => "Decision file",
        SourceKind::Progress => "Progress file",
        SourceKind::Status => "Status page",
        SourceKind::Note => "Note",
        SourceKind::Todos => "To-dos",
        SourceKind::Results => "Results",
        SourceKind::Manuscript => "Manuscript",
        SourceKind::Branch => "Branch",
        SourceKind::Plan => "Plan",
    }
}

/// Whether an event waits on the person: a decision the file has open, or a note no one has
/// said yes to.
fn waits(event: &Event) -> bool {
    !event.confirmed || (event.kind == EventKind::Decision && event.title.starts_with("Open"))
}

/// The event a project's page opens on: the newest that waits on the person, else the newest
/// change of plan or decision, else the newest of all.
pub fn default_event(project: &Project) -> Option<usize> {
    let events = &project.events;
    let newest = |keep: &dyn Fn(&Event) -> bool| {
        events
            .iter()
            .enumerate()
            .rev()
            .find(|(_, e)| keep(e))
            .map(|(i, _)| i)
    };
    newest(&|e| e.kind.is_change() && waits(e))
        .or_else(|| newest(&|e| e.kind.is_change()))
        .or_else(|| events.len().checked_sub(1))
}

/// The plural of a count: "1 change", "3 changes".
fn count(n: usize, one: &str, many: &str) -> String {
    if n == 1 {
        format!("1 {one}")
    } else {
        format!("{n} {many}")
    }
}

/// What a project has, counted: "12 releases · 5 decisions, 1 open · 2 not confirmed".
fn counts(project: &Project) -> String {
    let mut parts = vec![match project.kind {
        Kind::Product => "Product".to_string(),
        Kind::Research => "Research".to_string(),
    }];
    if !project.releases.is_empty() {
        parts.push(count(project.releases.len(), "release", "releases"));
    }
    let changes = project.events.iter().filter(|e| e.kind.is_change()).count();
    if changes > 0 {
        let open = project.decisions.iter().filter(|d| d.open).count();
        let mut said = count(changes, "decision or change", "decisions and changes");
        if open > 0 {
            said.push_str(&format!(", {open} open"));
        }
        parts.push(said);
    }
    let unconfirmed = project.events.iter().filter(|e| !e.confirmed).count();
    if unconfirmed > 0 {
        parts.push(format!("{unconfirmed} not confirmed"));
    }
    parts.join(" · ")
}

// ---------------------------------------------------------------------------------------
// The pen

/// Lays a surface out a row at a time: draws where it has a grid, and notes where each
/// control is either way. Rows are the surface's own, counted from its top; those scrolled
/// past or under its foot aren't drawn.
struct Pen<'g> {
    grid: Option<&'g mut Grid>,
    theme: &'g Theme,
    measure: &'g dyn Measure,
    hover: Option<(u16, u16)>,
    /// The ground everything stands on.
    ground: Rgb,
    /// The surface: its first row on screen, and the rows it has.
    area: Rect,
    /// Rows scrolled past.
    top: u16,
    spots: Vec<(Rect, Hit)>,
    /// The rows of what a press opened, the detail of an event or a row, from its first to the
    /// row after it: what's scrolled into view when it opens.
    shown: Option<(u16, u16)>,
}

impl Pen<'_> {
    /// Where row `r` is on screen, if it's in view.
    fn y(&self, r: u16) -> Option<u16> {
        let y = (self.area.y + r).checked_sub(self.top)?;
        (y >= self.area.y && y < self.area.bottom()).then_some(y)
    }

    /// A page row's screen row, kept within the area even when the page is scrolled past
    /// it: a chart whose top has gone may still show its foot, and paints must follow.
    fn y_loose(&self, r: u16) -> u16 {
        (self.area.y + r)
            .saturating_sub(self.top)
            .clamp(self.area.y, self.area.bottom().saturating_sub(1))
    }

    fn cells(&self) -> bool {
        self.measure.in_cells()
    }

    fn style(&self, fg: Rgb, bold: bool) -> Style {
        Style {
            fg,
            bg: self.ground,
            bold,
            italic: false,
            underline: false,
            painted: false,
        }
    }

    /// Notes a place that takes a press, `rows` tall from row `r`, and whether the pointer is
    /// on it.
    fn spot(&mut self, (x, r): (u16, u16), (w, rows): (u16, u16), hit: Hit) -> bool {
        let Some(top) = (0..rows).find_map(|i| self.y(r + i)) else {
            return false;
        };
        let bottom = (r + rows).saturating_sub(self.top) + self.area.y;
        let bottom = bottom.min(self.area.bottom());
        let rect = Rect::new(x, top, w, bottom.saturating_sub(top));
        let on = self.hover.is_some_and(|(hx, hy)| rect.contains(hx, hy));
        self.spots.push((rect, hit));
        on
    }

    /// On a console a panel has no paint. Fill the space between
    /// words too, clipping to the visible part of this scrolled page.
    fn card_background(&mut self, left: u16, right: u16, row: u16, rows: u16, bg: Rgb) {
        if !self.cells() {
            return;
        }
        let start = row.saturating_sub(self.top).min(self.area.h);
        let end = row
            .saturating_add(rows)
            .saturating_sub(self.top)
            .min(self.area.h);
        let style = Style {
            bg,
            ..self.theme.text
        };
        if let Some(grid) = self.grid.as_deref_mut() {
            grid.fill(
                Rect::new(
                    left,
                    self.area.y + start,
                    right.saturating_sub(left),
                    end - start,
                ),
                style,
            );
        }
    }

    /// The band behind a row or block under the pointer.
    fn band(&mut self, (x, r): (u16, u16), (w, rows): (u16, u16), fill: Rgb) {
        let Some(grid) = self.grid.as_deref_mut() else {
            return;
        };
        let top = f32::from(self.area.y) + f32::from(r) - f32::from(self.top);
        let from = top.max(f32::from(self.area.y));
        let to = (top + f32::from(rows)).min(f32::from(self.area.bottom()));
        if to <= from {
            return;
        }
        // The wash gets the full row on a roomy grid. A shorter band
        // shrinks to control height and meets the tails of run names.
        let inset = if grid.roomy && rows == 1 { 0.0 } else { 0.06 };
        let bounds = Bounds::cells(
            f32::from(x) - 0.4,
            from + inset,
            f32::from(w) + 0.8,
            to - from - inset * 2.0,
        );
        grid.panel(bounds, 16, Some(fill), None);
    }

    /// Words from column `x` on row `r`, cut at `right`; gives the column after them.
    fn words(
        &mut self,
        (x, r): (u16, u16),
        text: &str,
        (fg, bold, size): (Rgb, bool, u8),
        right: u16,
    ) -> f32 {
        let font = Font {
            bold,
            size,
            ..Font::default()
        };
        let wide = self.measure.width(text, font);
        let Some(y) = self.y(r) else {
            return f32::from(x) + wide;
        };
        let style = self.style(fg, bold);
        let shown = elide_in(text, f32::from(right.saturating_sub(x)), font, self.measure);
        if let Some(grid) = self.grid.as_deref_mut() {
            grid.label_at(f32::from(x), x, y, &shown, style, right, size);
        }
        f32::from(x) + self.measure.width(&shown, font)
    }

    /// Words whose right edge is at `right`.
    fn words_right(&mut self, (right, r): (u16, u16), text: &str, (fg, size): (Rgb, u8)) {
        self.words_right_bold((right, r), text, (fg, false, size));
    }

    /// The same, bold where asked: the best number in a column of the results table.
    fn words_right_bold(
        &mut self,
        (right, r): (u16, u16),
        text: &str,
        (fg, bold, size): (Rgb, bool, u8),
    ) {
        let Some(y) = self.y(r) else {
            return;
        };
        let style = self.style(fg, bold);
        if let Some(grid) = self.grid.as_deref_mut() {
            grid.label_right(right, y, text, style, size);
        }
    }

    /// A paragraph wrapped to the columns from `x` to `right`, from row `r`: the rows it took.
    fn para(&mut self, (x, r): (u16, u16), text: &str, (fg, size): (Rgb, u8), right: u16) -> u16 {
        let lines = self.wrap(text, right.saturating_sub(x), size);
        for (i, line) in lines.iter().enumerate() {
            self.words((x, r + i as u16), line, (fg, false, size), right);
        }
        lines.len() as u16
    }

    fn wrap(&self, text: &str, columns: u16, size: u8) -> Vec<String> {
        let font = Font {
            size,
            ..Font::default()
        };
        let lines = crate::wrap::wrap_in(text, f32::from(columns.max(4)), font, self.measure);
        if lines.is_empty() {
            vec![String::new()]
        } else {
            lines
        }
    }

    /// A section's heading, in capitals, with a count at the right.
    fn heading(&mut self, (x, r): (u16, u16), name: &str, note: Option<&str>, right: u16) {
        let Some(y) = self.y(r) else {
            return;
        };
        let theme = self.theme;
        let ground = Theme {
            sidebar: Style {
                bg: self.ground,
                ..theme.sidebar
            },
            ..*theme
        };
        if let Some(grid) = self.grid.as_deref_mut() {
            let note = note.map(|n| (n, theme.gutter.fg));
            crate::sidebar::section_heading(
                grid,
                (x, right, y),
                (&name.to_uppercase(), note),
                None,
                &ground,
            );
        }
    }

    /// A hairline joining two places in the middle of row `r`, as a figure's edge.
    fn connector(&mut self, r: u16, (from, to): (f32, f32), color: Rgb) {
        let Some(y) = self.y(r) else {
            return;
        };
        if to > from
            && let Some(grid) = self.grid.as_deref_mut()
        {
            grid.hairline(
                Bounds::cells(from, f32::from(y) + 0.5, to - from, 0.0),
                color,
            );
        }
    }

    /// A rule across from `x` to `right`, `at` of a row under the top of row `r`.
    fn rule(&mut self, (x, r): (u16, u16), right: u16, at: f32) {
        let Some(y) = self.y(r) else {
            return;
        };
        let color = self.theme.border;
        if let Some(grid) = self.grid.as_deref_mut() {
            let line = Bounds::cells(f32::from(x), f32::from(y) + at, f32::from(right - x), 0.0);
            grid.hairline(line, color);
        }
    }

    /// A button from column `x` on row `r`: the main one filled, the rest quiet. Gives the
    /// column after it.
    fn button(&mut self, (x, r): (u16, u16), label: &str, primary: bool, hit: Hit) -> u16 {
        let cells = crate::measures::button_cells(label, self.measure);
        let width = cells.chars().count() as u16;
        // Keep the tab shortcut at its usual height so stacked buttons
        // stay separate. Both catch-up actions need room below the p.
        let catch_up = matches!(hit, Hit::CatchUp(_) | Hit::CatchUpStop);
        let on = self.spot((x, r), (width, 1), hit);
        let theme = self.theme;
        let (fill, fg) = if primary {
            (theme.button, theme.button_text)
        } else {
            (theme.quiet_button(self.ground), theme.text.fg)
        };
        let fill = if on { theme.quiet_button(fill) } else { fill };
        let style = self.style(fg, false);
        if let (Some(y), Some(grid)) = (self.y(r), self.grid.as_deref_mut()) {
            if catch_up {
                grid.full_row_button(x, y, &cells, label, fill, style);
            } else {
                grid.button(x, y, &cells, label, fill, style);
            }
        }
        x + width
    }

    /// Give's split button from column `x` on row `r`: its words give to the default, its ▾
    /// opens the menu of everyone else. Gives the column after it.
    fn give_split(
        &mut self,
        (x, r): (u16, u16),
        (label, icon): (&str, Option<(Icon, Rgb)>),
        primary: bool,
        (main, arrow): (Hit, Hit),
    ) -> u16 {
        let (main_w, arrow_w) = crate::give::widths(label, icon.is_some(), self.measure);
        let on_main = self.spot((x, r), (main_w, 1), main);
        let on_arrow = self.spot((x + main_w, r), (arrow_w, 1), arrow);
        let (theme, measure, ground) = (self.theme, self.measure, self.ground);
        if let (Some(y), Some(grid)) = (self.y(r), self.grid.as_deref_mut()) {
            crate::give::draw(
                grid,
                (x, y),
                &crate::give::Look {
                    label,
                    icon,
                    primary,
                    ground,
                    large: false,
                },
                (on_main, on_arrow),
                (theme, measure),
            );
        }
        x + main_w + arrow_w
    }

    /// A ghost button whose right edge is at `right`: no fill, the quiet words, and under the
    /// pointer a wash and the page's words. Gives the column it starts at.
    fn ghost_right(&mut self, (right, r): (u16, u16), label: &str, hit: Hit) -> u16 {
        let width = self.button_width(label);
        let x = right.saturating_sub(width);
        let on = self.spot((x, r), (width, 1), hit);
        let (theme, ground) = (self.theme, self.ground);
        if on {
            let wash = theme.quiet_button(ground);
            self.band((x, r), (width, 1), wash);
        }
        let fg = if on {
            theme.text.fg
        } else {
            theme.secondary_words()
        };
        self.words_right((right.saturating_sub(1), r), label, (fg, NOTE));
        x
    }

    /// How wide a button is.
    fn button_width(&self, label: &str) -> u16 {
        crate::measures::button_cells(label, self.measure)
            .chars()
            .count() as u16
    }

    /// A chip of coloured words, their colour's wash behind them: a status, a kind. Gives
    /// where it ends.
    fn chip(&mut self, (x, r): (f32, u16), text: &str, color: Rgb) -> f32 {
        self.chip_with_room((x, r), text, color, None)
    }

    /// In a table's last column, cell text can use the space after the painted chip.
    fn chip_with_room(
        &mut self,
        (x, r): (f32, u16),
        text: &str,
        color: Rgb,
        cell_right: Option<u16>,
    ) -> f32 {
        let font = Font {
            size: NOTE,
            ..Font::default()
        };
        let pad = if self.cells() { 1.0 } else { 0.7 };
        let wide = self.measure.width(text, font);
        let end = x + wide + pad * 2.0;
        let Some(y) = self.y(r) else {
            return end;
        };
        let style = Style {
            painted: true,
            ..self.style(color, false)
        };
        let ground = self.ground;
        let cell = x.ceil() as u16;
        if let Some(grid) = self.grid.as_deref_mut() {
            let inset = if grid.roomy { 0.0 } else { 0.05 };
            let chip = Bounds::cells(x, f32::from(y) + inset, wide + pad * 2.0, 1.0 - 2.0 * inset);
            grid.panel(chip, 30, Some(mix(ground, color, 0.16)), None);
            let first = cell + if pad >= 1.0 { 1 } else { 0 };
            grid.put_str(
                first,
                y,
                text,
                style,
                cell_right.unwrap_or(end.ceil() as u16),
            );
            grid.text_run((x + pad, f32::from(y)), end, text, (color, false), font);
        }
        end
    }

    /// A chip's painted width, as `chip` lays it out.
    fn chip_wide(&self, text: &str) -> f32 {
        let pad = if self.cells() { 1.0 } else { 0.7 };
        self.measure.width(
            text,
            Font {
                size: NOTE,
                ..Font::default()
            },
        ) + pad * 2.0
    }

    /// Coloured words in a row of the page, one piece of a line: their ink starts at
    /// `ink_x` and is laid by the tier's own measure, their cells start at `cell_x`, a
    /// letter a column, complete and never overlapping the next piece's. On the cell
    /// tier the two are the same place; on the pixel tier the ink keeps its painted
    /// spacing while the cells read whole. Gives both ends, to start the next piece.
    fn say(
        &mut self,
        (ink_x, cell_x): (f32, u16),
        r: u16,
        words: &str,
        (fg, bold, size): (Rgb, bool, u8),
        right: u16,
    ) -> (f32, u16) {
        use unicode_width::UnicodeWidthStr;
        let font = Font {
            bold,
            size,
            ..Font::default()
        };
        let ink_end = ink_x + self.measure.width(words, font);
        let cell_end = cell_x + UnicodeWidthStr::width(words) as u16;
        let Some(y) = self.y(r) else {
            return (ink_end, cell_end);
        };
        let style = Style {
            painted: true,
            ..self.style(fg, bold)
        };
        if let Some(grid) = self.grid.as_deref_mut() {
            grid.put_str(cell_x, y, words, style, cell_end.min(right));
            grid.text_run(
                (ink_x, f32::from(y)),
                f32::from(right),
                words,
                (fg, false),
                font,
            );
        }
        (ink_end, cell_end)
    }

    /// A mark on a lane: its letter on cells, a shape where there are pictures.
    fn mark(&mut self, (x, y): (u16, u16), mark: Mark) {
        let theme = self.theme;
        let (letter, color) = mark.look(theme);
        let style = Style {
            painted: true,
            ..self.style(color, false)
        };
        let ground = self.ground;
        // A dot is `size` of the terminal's line across, from its left edge: in columns, that.
        let across =
            crate::measures::rows_to_columns(self.measure) / self.measure.row_air().max(1.0);
        let Some(grid) = self.grid.as_deref_mut() else {
            return;
        };
        let middle = f32::from(x) + 0.5;
        let level = f32::from(y) + 0.5;
        // A round mark is the still dot the bar's needs-you has, its middle in the cell's.
        let dot = |grid: &mut Grid, size: f32, fill: Rgb| {
            grid.dot_in((middle - size * across / 2.0, x), y, size, fill, style);
        };
        match mark {
            Mark::Decision => dot(grid, 0.6, color),
            Mark::Change => dot(grid, 0.66, color),
            Mark::Waiting => {
                dot(grid, 0.7, color);
                dot(grid, 0.4, ground);
            }
            Mark::Picked => {
                dot(grid, 0.9, theme.accent);
                dot(grid, 0.66, ground);
                dot(grid, 0.46, color);
            }
            Mark::Release => {
                let bounds = Bounds::cells(middle - 0.32, level - 0.16, 0.64, 0.32);
                grid.panel(bounds, 8, Some(color), None);
            }
        }
        // The letter the cell tier shows, over the dot's own.
        grid.put_str(x, y, letter, style, x + 1);
    }

    /// A lane's line from column `from` to `to` on screen row `y`, plain or quiet.
    fn line(&mut self, (from, to): (u16, u16), y: u16, quiet: bool, color: Rgb) {
        if to <= from {
            return;
        }
        let style = Style {
            painted: true,
            ..self.style(color, false)
        };
        let Some(grid) = self.grid.as_deref_mut() else {
            return;
        };
        let letter = if quiet { "┄" } else { "─" };
        let run: String = letter.repeat(usize::from(to - from));
        grid.put_str(from, y, &run, style, to);
        let level = f32::from(y) + 0.5;
        if quiet {
            let mut x = f32::from(from) + 0.25;
            while x < f32::from(to) {
                let dot = Bounds::cells(x, level - 0.03, 0.22, 0.06);
                grid.panel(dot, 0, Some(color), None);
                x += 0.6;
            }
        } else {
            let rule = Bounds::cells(f32::from(from), level - 0.03, f32::from(to - from), 0.06);
            grid.panel(rule, 0, Some(color), None);
        }
    }
}

/// A mark on a lane.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mark {
    Release,
    Decision,
    Change,
    /// An open decision, or a note waiting for a yes.
    Waiting,
    /// The one shown in detail.
    Picked,
}

impl Mark {
    fn of(event: &Event) -> Mark {
        if event.kind.is_change() && waits(event) {
            Mark::Waiting
        } else {
            match event.kind {
                EventKind::Release | EventKind::Milestone | EventKind::Run => Mark::Release,
                EventKind::Progress => Mark::Decision,
                EventKind::Decision => Mark::Decision,
                _ => Mark::Change,
            }
        }
    }

    fn look(self, theme: &Theme) -> (&'static str, Rgb) {
        match self {
            Mark::Release => ("◆", theme.accent),
            Mark::Decision => ("●", theme.text.fg),
            // Quiet: amber is what waits on you (#131), and the yellow was too near it.
            Mark::Change => ("▲", theme.secondary_words()),
            Mark::Waiting => ("○", theme.attention),
            Mark::Picked => ("◉", theme.text.fg),
        }
    }

    /// Which shows where two fall in one cell.
    fn rank(self) -> u8 {
        match self {
            Mark::Release => 0,
            Mark::Decision => 1,
            Mark::Change => 2,
            Mark::Waiting => 3,
            Mark::Picked => 4,
        }
    }
}

/// A span of time over columns: today at the right.
#[derive(Clone, Copy)]
struct Span {
    from: u64,
    to: u64,
    left: u16,
    right: u16,
}

impl Span {
    /// Weeks enough for every project's work, between five and thirteen, ending today.
    fn over(projects: &[&Project], now: u64, (left, right): (u16, u16)) -> Self {
        let first = projects
            .iter()
            .flat_map(|p| {
                p.events
                    .iter()
                    .map(|e| e.at)
                    .chain(p.commit_times.last().copied())
            })
            .filter(|at| *at > 0)
            .min()
            .unwrap_or(now);
        let weeks = (now.saturating_sub(first) / (7 * DAY) + 1).clamp(WEEKS.0, WEEKS.1);
        let to = (now / DAY + 1) * DAY;
        Self {
            from: to - weeks * 7 * DAY,
            to,
            left,
            right,
        }
    }

    fn column(&self, at: u64) -> Option<u16> {
        if at < self.from || self.right <= self.left {
            return None;
        }
        let share = (at.min(self.to - 1) - self.from) as f64 / (self.to - self.from) as f64;
        let room = f64::from(self.right - self.left - 1);
        Some(self.left + (share * room).round() as u16)
    }
}

/// The axis over lanes: a date each week, and Today at the right.
fn draw_axis(pen: &mut Pen, r: u16, span: Span) {
    let quiet = pen.theme.secondary_words();
    let mut week = span.to - DAY;
    let mut last_left = span.right;
    let today = "Today";
    let today_left = span.right.saturating_sub(today.len() as u16);
    pen.words(
        (today_left, r),
        today,
        (pen.theme.text.fg, true, NOTE),
        span.right + 1,
    );
    last_left = last_left.min(today_left);
    loop {
        week = week.saturating_sub(7 * DAY);
        if week < span.from {
            break;
        }
        let Some(x) = span.column(week) else {
            break;
        };
        let label = date_words(week);
        let wide = label.chars().count() as u16;
        let start = x.saturating_sub(wide / 2).max(span.left);
        if start + wide + 2 > last_left {
            continue;
        }
        pen.words((start, r), &label, (quiet, false, NOTE), start + wide + 1);
        last_left = start;
    }
}

/// Which events a lane or a group shows.
type Keep<'a> = &'a dyn Fn(&Event) -> bool;

/// One lane: the line where there was work, a quiet stretch to today, and the marks. Notes
/// each mark's place, for a press, when `press` is given.
fn draw_lane(
    pen: &mut Pen,
    r: u16,
    span: Span,
    project: &Project,
    (keep, picked, press): (Keep, Option<usize>, bool),
) {
    let Some(y) = pen.y(r) else {
        return;
    };
    let theme = pen.theme;
    let first = project
        .events
        .iter()
        .map(|e| e.at)
        .chain(project.commit_times.last().copied())
        .min();
    let last = project
        .last_commit
        .or_else(|| project.events.last().map(|e| e.at));
    let start = first
        .and_then(|at| span.column(at.max(span.from)))
        .unwrap_or(span.left);
    let worked = last.and_then(|at| span.column(at.max(span.from)));
    if let Some(worked) = worked {
        pen.line(
            (start, worked + 1),
            y,
            false,
            mix(pen.ground, theme.accent, 0.7),
        );
        if worked + 1 < span.right {
            pen.line((worked + 1, span.right), y, true, theme.secondary_words());
        }
    }
    // The marks, the one that says most in each cell.
    let mut cells: HashMap<u16, (Mark, usize)> = HashMap::new();
    for (index, event) in project.events.iter().enumerate() {
        if !keep(event) {
            continue;
        }
        let Some(x) = span.column(event.at) else {
            continue;
        };
        let mark = if picked == Some(index) {
            Mark::Picked
        } else {
            Mark::of(event)
        };
        let better = cells
            .get(&x)
            .is_none_or(|(kept, _)| mark.rank() >= kept.rank());
        if better {
            cells.insert(x, (mark, index));
        }
    }
    let mut marks: Vec<(u16, (Mark, usize))> = cells.into_iter().collect();
    marks.sort_by_key(|(x, _)| *x);
    for (x, (mark, index)) in marks {
        if press {
            let on = pen.spot((x, r), (1, 1), Hit::Event(index));
            if on {
                let hover = theme.row_hover;
                pen.band((x, r), (1, 1), hover);
            }
        }
        pen.mark((x, y), mark);
    }
}

// ---------------------------------------------------------------------------------------
// The sidebar's view

/// Draws the sidebar's Compass view of the workspace at `root`, and gives where its controls
/// are. With no grid, only where they are.
pub fn side(
    grid: Option<&mut Grid>,
    area: Rect,
    (compass, root, state): (&dyn Source, &Path, &Side),
    (hover, theme, measure): (Option<(u16, u16)>, &Theme, &dyn Measure),
) -> Vec<(Rect, Hit)> {
    let mut grid = grid;
    if let Some(grid) = grid.as_deref_mut() {
        grid.fill(area, theme.sidebar);
        crate::sidebar::title(grid, area, "Compass", theme);
    }
    let body = Rect::new(area.x, area.y + 1, area.w, area.h.saturating_sub(1));
    let from = grid.as_deref().map(Grid::painted_so_far);
    let mut pen = Pen {
        grid,
        theme,
        measure,
        hover,
        ground: theme.sidebar.bg,
        area: body,
        top: state.top,
        spots: Vec::new(),
        shown: None,
    };
    side_body(&mut pen, area, (compass, root, state));
    keep_in(pen.grid.as_deref_mut(), from, body);
    pen.spots
}

/// The sidebar's view, laid out by `pen` under its title.
fn side_body(pen: &mut Pen, area: Rect, (compass, root, state): (&dyn Source, &Path, &Side)) {
    let (theme, measure) = (pen.theme, pen.measure);
    let x = area.x + 2;
    let right = area.right().saturating_sub(1);
    let text = theme.text.fg;
    let quiet = theme.secondary_words();
    let mut r = 0;
    let Some(tracked) = compass.tracked(root) else {
        // Not tracked: what Compass is, and the way to track it.
        r += pen.para(
            (x, r),
            "Compass keeps where your projects stand in one place: what changed and why, and \
             what needs you. It reads what each project already keeps.",
            (quiet, NOTE),
            right,
        );
        r += 1;
        // The box first: it says how the button under it tracks.
        let on = pen.spot((x, r), (right - x, 1), Hit::Research);
        if on {
            let hover = theme.row_hover;
            pen.band((x, r), (right - x, 1), hover);
        }
        draw_box(pen, (x, r), state.research);
        pen.words((x + 2, r), "It's research", (text, false, 100), right);
        r += 1;
        pen.para(
            (x + 2, r),
            "Runs and a paper as well as releases.",
            (quiet, NOTE),
            right,
        );
        r += 2;
        pen.button((x, r), "Track this workspace", true, Hit::Track);
        r += 1;
        side_link(
            pen,
            (x, r, right),
            ("Preview project brief", ""),
            Hit::PreviewBrief,
        );
        r += 2;
        if !compass.tracked_folders().is_empty() {
            let tracked = count(compass.tracked_folders().len(), "tracked", "tracked");
            side_link(pen, (x, r, right), ("All projects", &tracked), Hit::All);
        }
        return;
    };
    let folder = tracked.folder.clone();
    let Some(project) = compass.project(&folder) else {
        pen.words((x, r), &folder_name(&folder), (text, true, 100), right);
        pen.words((x, r + 1), "Reading…", (quiet, false, NOTE), right);
        return;
    };
    // The project, its status and where it stands.
    let end = pen.words((x, r), &project.name, (text, true, 100), right);
    let status = status_words(project.status, project);
    let chip_wide = measure.width(
        &status,
        Font {
            size: NOTE,
            ..Font::default()
        },
    ) + 2.0;
    if end + 1.0 + chip_wide < f32::from(right) {
        pen.chip(
            (end + 0.8, r),
            &status,
            status_colour(project.status, theme),
        );
        r += 1;
    } else {
        r += 1;
        pen.chip(
            (f32::from(x), r),
            &status,
            status_colour(project.status, theme),
        );
        r += 1;
    }
    r += pen.para((x, r), &project.where_it_stands, (text, 95), right);
    r += 1;

    // What needs the person: an agent's note as a card they answer; an open decision as a
    // row that opens it. The heading says what the bar's item says, every tracked project's
    // count, and what's in other projects is a row that opens All projects: it said 2 and
    // listed one row and a card while the bar said 3 (to-do 65). That row comes last, after
    // this project's rows and cards, so the section is all that sits between its heading and
    // the next one: between a row and the card under it, it read as the section's end, and
    // the heading's 3 as one more than it held (the release review of 0.36.0).
    let mut needs: Vec<&cellix_wire::compass::Need> = project.needs_shown();
    let total = compass.needs_count();
    let others = total.saturating_sub(needs.len());
    if total > 0 {
        let n = total.to_string();
        pen.heading((x, r), "Needs you", Some(&n), right);
        r += 1;
        needs.sort_by_key(|need| need.kind != NeedKind::Decide);
        let mut after_row = true;
        let mut after_card = false;
        for need in needs {
            match need.kind {
                NeedKind::Review => {
                    r += u16::from(after_row);
                    r += card(
                        pen,
                        (area.x + 1, r, area.right().saturating_sub(1)),
                        &review_card(project, &need.id, theme),
                    );
                    after_row = true;
                    after_card = true;
                }
                NeedKind::Confirm => {
                    let event = project.events.iter().find(|e| e.id == need.id);
                    if let Some(event) = event {
                        r += u16::from(after_row);
                        r += note_card(
                            pen,
                            (area.x + 1, r, area.right().saturating_sub(1)),
                            &folder,
                            event,
                        );
                        after_row = true;
                        after_card = true;
                    }
                }
                NeedKind::Decide => {
                    let index = project.events.iter().rposition(|e| {
                        e.kind == EventKind::Decision && e.source.reference.ends_with(&need.id)
                    });
                    let hit = Hit::Open(folder.clone(), View::Decisions, index);
                    let on = pen.spot((x, r), (right - x, 1), hit);
                    if on {
                        let hover = theme.row_hover;
                        pen.band((x, r), (right - x, 1), hover);
                    }
                    if let Some(y) = pen.y(r) {
                        pen.mark((x, y), Mark::Waiting);
                    }
                    pen.words((x + 2, r), &need.title, (text, false, 100), right);
                    r += 1;
                    after_row = true;
                    after_card = false;
                }
            }
        }
        // What waits in other projects, a row after this project's.
        if others > 0 {
            r += u16::from(after_card);
            let said = match others {
                1 => "1 needs you".to_string(),
                n => format!("{n} need you"),
            };
            side_link(pen, (x, r, right), ("Other projects", &said), Hit::All);
            r += 1;
        }
        r += 1;
    }

    // The project's page, by its parts.
    pen.heading((x, r), "This project", None, right);
    r += 1;
    let changes = project.events.iter().filter(|e| e.kind.is_change()).count();
    for view in View::of(project.kind) {
        let view = *view;
        let note = match view {
            View::Decisions => changes.to_string(),
            View::Research => project
                .research
                .as_ref()
                .map_or_else(String::new, |research| {
                    let done = research.runs.iter().filter(|r| r.completed()).count();
                    format!("{done} of {} runs done", research.runs.len())
                }),
            _ => String::new(),
        };
        let hit = Hit::Open(folder.clone(), view, None);
        if view == View::Research && view.name().len() + note.len() + 1 > usize::from(right - x) {
            side_link(pen, (x, r, right), (view.name(), ""), hit.clone());
            r += 1;
            side_link(pen, (x, r, right), ("", &note), hit);
        } else {
            side_link(pen, (x, r, right), (view.name(), &note), hit);
        }
        r += 1;
    }
    // Catching up on the history: offered, running, or stopped, as a card where the row that
    // starts one would be. An offer is only ever optional, so it's this project's and not
    // under Needs you: a card just under that section read as one of what it counted.
    match catch_up_card(compass, project, theme) {
        Some(shown) => {
            r += 1;
            r += card(pen, (area.x + 1, r, area.right().saturating_sub(1)), &shown);
        }
        None => {
            let (name, note, hit) = catch_up_link(compass, project);
            side_link(pen, (x, r, right), (&name, &note), hit);
            r += 1;
        }
    }
    r += 1;

    // What was decided or changed lately.
    pen.heading((x, r), "Recent", None, right);
    r += 1;
    let now = crate::compass::now_ms();
    let recent: Vec<(usize, &Event)> = project
        .events
        .iter()
        .enumerate()
        .rev()
        .filter(|(_, e)| e.kind.is_change())
        .take(RECENT)
        .collect();
    if recent.is_empty() {
        pen.para(
            (x, r),
            "No decisions or changes of plan recorded yet.",
            (quiet, NOTE),
            right,
        );
    }
    for (index, event) in recent {
        let when = when_words(event.at, now);
        let wide = when.chars().count() as u16;
        let hit = Hit::Open(folder.clone(), View::Map, Some(index));
        let on = pen.spot((x, r), (right - x, 1), hit);
        if on {
            let hover = theme.row_hover;
            pen.band((x, r), (right - x, 1), hover);
        }
        if let Some(y) = pen.y(r) {
            pen.mark((x, y), Mark::of(event));
        }
        // The mark says what kind it is, so the row keeps its room for the words.
        let words = event
            .title
            .split_once(": ")
            .map_or(event.title.as_str(), |(_, rest)| rest);
        let words = upper_first(words);
        pen.words(
            (x + 2, r),
            &words,
            (text, false, 100),
            right.saturating_sub(wide + 1),
        );
        pen.words_right((right, r), &when, (quiet, NOTE));
        r += 1;
    }
}

/// The same words, starting with a capital.
fn upper_first(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map_or(String::new(), |c| {
        c.to_uppercase().collect::<String>() + chars.as_str()
    })
}

/// How many rows the sidebar's view takes, for scrolling: laid out without drawing.
pub fn side_rows(
    area: Rect,
    compass: &dyn Source,
    root: &Path,
    measure: &dyn Measure,
    theme: &Theme,
) -> u16 {
    let tall = Rect::new(area.x, area.y, area.w, 1000);
    let spots = side(
        None,
        tall,
        (compass, root, &Side::default()),
        (None, theme, measure),
    );
    spots
        .iter()
        .map(|(rect, _)| rect.bottom())
        .max()
        .unwrap_or(0)
        .saturating_sub(area.y)
        + 2
}

/// A row that opens something: its name, and a quiet note at its end.
fn side_link(pen: &mut Pen, (x, r, right): (u16, u16, u16), (name, note): (&str, &str), hit: Hit) {
    let on = pen.spot((x, r), (right - x, 1), hit);
    let theme = pen.theme;
    if on {
        pen.band((x, r), (right - x, 1), theme.row_hover);
    }
    let quiet = theme.secondary_words();
    let wide = note.chars().count() as u16;
    pen.words(
        (x, r),
        name,
        (theme.text.fg, false, 100),
        right.saturating_sub(wide + 1),
    );
    if !note.is_empty() {
        pen.words_right((right, r), note, (quiet, NOTE));
    }
}

/// A box that's ticked or not, as a to-do's is.
fn draw_box(pen: &mut Pen, (x, r): (u16, u16), on: bool) {
    let Some(y) = pen.y(r) else {
        return;
    };
    let theme = pen.theme;
    let ground = pen.ground;
    let style = Style {
        painted: true,
        ..pen.style(theme.text.fg, false)
    };
    let Some(grid) = pen.grid.as_deref_mut() else {
        return;
    };
    grid.put_str(x, y, if on { "☑" } else { "☐" }, style, x + 1);
    // A to-do's box: 16 px square on the canvas's 17 by 37 px cell.
    let (wide, tall) = (16.0 / 17.0, 16.0 / 37.0);
    let bounds = Bounds::cells(
        f32::from(x) + 0.5 - wide / 2.0,
        f32::from(y) + (1.0 - tall) / 2.0,
        wide,
        tall,
    );
    if on {
        grid.panel(bounds, 8, Some(theme.accent), None);
        grid.paint.push(Paint::Icon {
            bounds,
            icon: Icon::Check,
            color: theme.button_text,
        });
    } else {
        grid.panel(bounds, 8, Some(ground), Some(theme.secondary_words()));
    }
}

/// An agent's note as a card the person answers: what kind of thing it says, its sentence,
/// why, who wrote it, and Yes and No. Gives the rows it took.
fn note_card(pen: &mut Pen, (left, r, right): (u16, u16, u16), root: &Path, event: &Event) -> u16 {
    let theme = pen.theme;
    let inset = if pen.cells() { 1 } else { 2 };
    let x = left + inset;
    let inner = right.saturating_sub(inset);
    let text = theme.text.fg;
    let quiet = theme.secondary_words();
    // Laid out first, to know how tall the card is.
    let sentence = event
        .title
        .split_once(": ")
        .map_or(event.title.as_str(), |(_, rest)| rest);
    let sentence = {
        let mut chars = sentence.chars();
        chars.next().map_or(String::new(), |c| {
            c.to_uppercase().collect::<String>() + chars.as_str()
        })
    };
    let lead = match (event.captured.as_deref(), event.kind) {
        (Some("plan"), _) => "A plan you approved",
        (Some("answer"), _) => "Your answer",
        (_, kind) => match kind {
            EventKind::Change => "A change of plan",
            EventKind::Decision => "A decision",
            EventKind::Reversed => "A change back",
            EventKind::Dropped => "Something dropped",
            EventKind::Paused => "Something paused",
            EventKind::Added => "Something added",
            EventKind::Paper => "The paper is behind",
            _ => "A note",
        },
    };
    let said = pen.wrap(&sentence, inner - x, 100).len() as u16;
    let why = if event.why.is_empty() {
        0
    } else {
        pen.wrap(&cellix_wire::compass::sentence(&event.why), inner - x, NOTE)
            .len() as u16
    };
    // Taken where the person decided, it says so: it's theirs, waiting only to be kept.
    let by = match event.captured.as_deref() {
        Some("plan") => format!(
            "Noted as you approved {}'s plan · kept once you say yes",
            event.by
        ),
        Some("answer") => format!(
            "Noted from your answer to {} · kept once you say yes",
            event.by
        ),
        _ => format!("Written by {} · shown once you say yes", event.by),
    };
    let by_rows = pen.wrap(&by, inner - x, 80).len() as u16;
    let yes = "Yes, record it";
    let no = "Not a decision";
    let gap = crate::measures::BUTTON_GAP;
    let both = pen.button_width(yes) + gap + pen.button_width(no) <= inner - x;
    let buttons = if both { 1 } else { 2 };
    let rows = 1 + said + why + by_rows + buttons;
    // The card: the sheet's colour on the frame, with its line.
    pen.card_background(left, right, r, rows, theme.text.bg);
    if pen.y(r).is_some() || pen.y(r + rows - 1).is_some() {
        let ground = theme.text.bg;
        let line = theme.border;
        let first = f32::from(pen.area.y) + f32::from(r) - f32::from(pen.top);
        let height = f32::from(rows) + 0.45; // As much air at the foot as at the head.
        if let Some(grid) = pen.grid.as_deref_mut() {
            let card = Bounds::cells(
                f32::from(left),
                first - 0.15,
                f32::from(right - left),
                height,
            );
            grid.panel(card, 24, Some(ground), Some(line));
        }
    }
    let saved = pen.ground;
    pen.ground = theme.text.bg;
    let mut at = r;
    if let Some(y) = pen.y(at)
        && let Some(grid) = pen.grid.as_deref_mut()
    {
        let ground = theme.text.bg;
        let style = Style {
            fg: theme.attention,
            bg: ground,
            ..theme.text
        };
        grid.glyph(f32::from(x), y, Icon::Compass, theme.attention, "◈", style);
    }
    pen.words((x + 2, at), lead, (text, true, NOTE), inner);
    at += 1;
    at += pen.para((x, at), &sentence, (text, 100), inner);
    if !event.why.is_empty() {
        at += pen.para(
            (x, at),
            &cellix_wire::compass::sentence(&event.why),
            (quiet, NOTE),
            inner,
        );
    }
    at += pen.para((x, at), &by, (quiet, 80), inner);
    let after = pen.button(
        (x, at),
        yes,
        true,
        Hit::Confirm(root.to_path_buf(), event.id.clone()),
    );
    if both {
        pen.button(
            (after + gap, at),
            no,
            false,
            Hit::Dismiss(root.to_path_buf(), event.id.clone()),
        );
    } else {
        pen.button(
            (x, at + 1),
            no,
            false,
            Hit::Dismiss(root.to_path_buf(), event.id.clone()),
        );
    }
    pen.ground = saved;
    rows
}

/// A card in the sidebar about catching up: its mark and what it's about, a sentence, quieter
/// lines under it, and its buttons, the first the main one.
struct Card {
    mark: Rgb,
    lead: String,
    title: String,
    lines: Vec<(String, Rgb)>,
    buttons: Vec<(String, Hit)>,
}

/// Draws a card on the sheet's colour, as an agent's note's is: gives the rows it took.
fn card(pen: &mut Pen, (left, r, right): (u16, u16, u16), card: &Card) -> u16 {
    let theme = pen.theme;
    let inset = if pen.cells() { 1 } else { 2 };
    let x = left + inset;
    let inner = right.saturating_sub(inset);
    let text = theme.text.fg;
    let gap = crate::measures::BUTTON_GAP;
    // Laid out first, to know how tall the card is: buttons go on one row where they fit.
    let title = if card.title.is_empty() {
        0
    } else {
        pen.wrap(&card.title, inner - x, 100).len() as u16
    };
    let lines: u16 = card
        .lines
        .iter()
        .map(|(line, _)| pen.wrap(line, inner - x, NOTE).len() as u16)
        .sum();
    let widths: Vec<u16> = card
        .buttons
        .iter()
        .map(|(label, _)| pen.button_width(label))
        .collect();
    let together = widths.iter().sum::<u16>() + gap * widths.len().saturating_sub(1) as u16;
    let one_row = together <= inner - x;
    let buttons = match (card.buttons.len(), one_row) {
        (0, _) => 0,
        (_, true) => 1,
        (n, false) => n as u16,
    };
    // What it's about, beside its mark, wrapped rather than cut in a narrow sidebar.
    // Measured bold, as it's drawn, so a line that fits isn't cut short with an ellipsis.
    let bold = Font {
        bold: true,
        size: NOTE,
        ..Font::default()
    };
    let room = f32::from(inner.saturating_sub(x + 2).max(4));
    let mut lead = crate::wrap::wrap_in(&card.lead, room, bold, pen.measure);
    if lead.is_empty() {
        lead.push(String::new());
    }
    let rows = lead.len() as u16 + title + lines + buttons;
    pen.card_background(left, right, r, rows, theme.text.bg);
    if pen.y(r).is_some() || pen.y(r + rows - 1).is_some() {
        let ground = theme.text.bg;
        let line = theme.border;
        let first = f32::from(pen.area.y) + f32::from(r) - f32::from(pen.top);
        if let Some(grid) = pen.grid.as_deref_mut() {
            let bounds = Bounds::cells(
                f32::from(left),
                first - 0.15,
                f32::from(right - left),
                f32::from(rows) + 0.45,
            );
            grid.panel(bounds, 24, Some(ground), Some(line));
        }
    }
    let saved = pen.ground;
    pen.ground = theme.text.bg;
    let mut at = r;
    if let Some(y) = pen.y(at)
        && let Some(grid) = pen.grid.as_deref_mut()
    {
        let style = Style {
            fg: card.mark,
            bg: theme.text.bg,
            ..theme.text
        };
        grid.glyph(f32::from(x), y, Icon::Compass, card.mark, "◈", style);
    }
    for line in &lead {
        pen.words((x + 2, at), line, (text, true, NOTE), inner);
        at += 1;
    }
    if !card.title.is_empty() {
        at += pen.para((x, at), &card.title, (text, 100), inner);
    }
    for (line, color) in &card.lines {
        at += pen.para((x, at), line, (*color, NOTE), inner);
    }
    let mut column = x;
    for (i, (label, hit)) in card.buttons.iter().enumerate() {
        if i > 0 && !one_row {
            at += 1;
            column = x;
        }
        let end = pen.button((column, at), label, i == 0, hit.clone());
        column = end + gap;
    }
    pen.ground = saved;
    rows
}

/// The catch-up's card, where there's one to show: the offer, one running here, one that
/// stopped, or one that just finished with nothing to note. Waiting notes are a need, and
/// shown with what needs the person.
fn catch_up_card(compass: &dyn Source, project: &Project, theme: &Theme) -> Option<Card> {
    let runs = &project.catch_ups;
    let quiet = theme.secondary_words();
    let root = project.root.clone();
    let now = crate::compass::now_ms();
    if let Some(running) = compass.running().filter(|r| r.root == project.root) {
        let so_far = runs
            .runs
            .iter()
            .find(|run| run.id == running.id)
            .map_or(0, |run| run.left);
        let mut lines = vec![(
            match so_far {
                0 => "Nothing noted yet.".to_string(),
                1 => "1 note so far.".to_string(),
                n => format!("{n} notes so far."),
            },
            quiet,
        )];
        let agent = &running.agent;
        let mut buttons = vec![
            (format!("Go to {agent}"), Hit::CatchUpTab),
            ("Stop catching up".to_string(), Hit::CatchUpStop),
        ];
        // Not yet given its instructions, the card keeps the running card's height, so the
        // sidebar doesn't jump once it is, and its quiet line says what the person may need
        // to do. While the agent asks something, the red line says so instead, and sending
        // isn't the first button, since what's sent would land in its question.
        let mut lead = "Catching up".to_string();
        let title = match running.waiting {
            Waiting::No => {
                format!("{agent} is reading the project's history for the reasons behind it.")
            }
            Waiting::Ready => {
                lead = "Starting catch-up".to_string();
                lines = if running.asking {
                    Vec::new()
                } else {
                    vec![(
                        "If it asks you something first, answer it in its tab.".to_string(),
                        quiet,
                    )]
                };
                if running.task_arg {
                    format!("{agent} is starting.")
                } else {
                    format!("{agent} is starting. It gets its instructions once it's ready.")
                }
            }
            Waiting::Told => {
                lead = "Starting catch-up".to_string();
                lines = vec![(
                    if running.asking {
                        "It gets them once it waits for your input.".to_string()
                    } else {
                        "It gets them once it waits for your input. If it's asking you \
                         something, answer it in its tab."
                            .to_string()
                    },
                    quiet,
                )];
                let at = usize::from(running.asking);
                buttons.insert(at, ("Send instructions now".to_string(), Hit::CatchUpSend));
                format!("{agent} isn't ready for its instructions after a minute.")
            }
            Waiting::Lost => {
                lines = vec![(
                    "Send them again here, or look in its tab and see.".to_string(),
                    quiet,
                )];
                let at = usize::from(running.asking);
                buttons.insert(at, ("Send instructions now".to_string(), Hit::CatchUpSend));
                format!("{agent} may not have its instructions.")
            }
        };
        if running.asking {
            lines.insert(
                0,
                (
                    format!("{agent} is asking you something in its tab."),
                    theme.attention,
                ),
            );
        }
        return Some(Card {
            mark: theme.accent,
            lead,
            title,
            lines,
            buttons,
        });
    }
    let last = runs.last();
    let later = runs.later.unwrap_or(0);
    match last {
        None if runs.worth && runs.later.is_none() => Some(Card {
            mark: theme.accent,
            lead: "Catch up on this project's history".to_string(),
            title: "Your Default agent reads the history and notes each decision and change \
                    of plan, for you to confirm."
                .to_string(),
            lines: Vec::new(),
            buttons: vec![
                ("Start".to_string(), Hit::CatchUp(root.clone())),
                ("Not now".to_string(), Hit::CatchUpLater(root)),
            ],
        }),
        Some(run) if run.end != Some(CatchUpEnd::Finished) && later < run.at => {
            let detail = if run.detail.is_empty() {
                match run.end {
                    Some(CatchUpEnd::Stopped) => format!("{}'s tab was closed.", run.by),
                    _ => format!("{} stopped before it said it was done.", run.by),
                }
            } else {
                cellix_wire::compass::sentence(&run.detail)
            };
            let mut lines = vec![(detail, quiet)];
            if run.left > 0 {
                lines.push((count(run.left, "note was kept.", "notes were kept."), quiet));
            }
            Some(Card {
                // A failure, so red: amber is what needs you (#131).
                mark: theme.error,
                lead: "The catch-up didn't finish".to_string(),
                title: String::new(),
                lines,
                buttons: vec![
                    ("Try again".to_string(), Hit::CatchUp(root.clone())),
                    ("Not now".to_string(), Hit::CatchUpLater(root)),
                ],
            })
        }
        Some(run)
            if run.end == Some(CatchUpEnd::Finished)
                && run.left == 0
                && run.ended.is_some_and(|at| now.saturating_sub(at) < DAY) =>
        {
            Some(Card {
                mark: theme.secondary_words(),
                lead: "Caught up".to_string(),
                title: format!("{} read the history and found nothing to note.", run.by),
                lines: Vec::new(),
                buttons: Vec::new(),
            })
        }
        _ => None,
    }
}

/// The card for a catch-up's notes waiting, among what needs the person.
fn review_card(project: &Project, id: &str, theme: &Theme) -> Card {
    let run = project.catch_ups.runs.iter().find(|r| r.id == id);
    let waiting = project
        .events
        .iter()
        .filter(|e| !e.confirmed && e.catch_up.as_deref() == Some(id))
        .count();
    let mut lines = Vec::new();
    if let Some(run) = run {
        lines.push((
            format!("Read by {}, {}.", run.by, date_words(run.at)),
            theme.secondary_words(),
        ));
    }
    Card {
        mark: theme.attention,
        lead: "From the catch-up".to_string(),
        // The lead says where they're from, so the sentence needn't.
        title: format!(
            "{} for your yes.",
            match waiting {
                1 => "1 note waits".to_string(),
                n => format!("{n} notes wait"),
            }
        ),
        lines,
        buttons: vec![("Review them".to_string(), Hit::Review(project.root.clone()))],
    }
}

/// The catch-up's row under This project: start one, or again since the last, or, while one
/// runs here, its tab.
fn catch_up_link(compass: &dyn Source, project: &Project) -> (String, String, Hit) {
    if compass.running().is_some_and(|r| r.root == project.root) {
        return ("Catching up…".to_string(), String::new(), Hit::CatchUpTab);
    }
    let name = match project.catch_ups.last_finished() {
        Some(run) => format!("Catch up since {}", date_words(run.at)),
        None => "Catch up with an agent".to_string(),
    };
    (name, String::new(), Hit::CatchUp(project.root.clone()))
}

// ---------------------------------------------------------------------------------------
// The page

/// The page's text column: a margin in from each side, and no wider than a reading width.
pub fn column(area: Rect) -> (u16, u16) {
    let x = area.x + MARGIN;
    let right = area.right().saturating_sub(MARGIN).min(x + PAGE_MOST);
    (x, right.max(x + 10))
}

/// Draws the Compass page, and gives where its controls are; with no grid, only where they
/// are. `here` is the workspace's folder, for tracking it from the page.
pub fn page(
    grid: Option<&mut Grid>,
    area: Rect,
    state: (&dyn Source, &Page, &Path, bool),
    look: (Option<(u16, u16)>, &Theme, &dyn Measure),
) -> (Vec<(Rect, Hit)>, u16) {
    let (spots, rows, _) = lay_page(grid, area, state, look);
    (spots, rows)
}

/// The rows of what the page has open, the detail of an event or a results row, from its
/// first to the row after it, as it's laid out with the page scrolled as it is now.
pub fn opened(
    area: Rect,
    state: (&dyn Source, &Page, &Path, bool),
    (theme, measure): (&Theme, &dyn Measure),
) -> Option<(u16, u16)> {
    lay_page(None, area, state, (None, theme, measure)).2
}

/// How far down a page whose first `top` rows are scrolled past, `visible` rows of it in view,
/// goes for rows `from` up to `to` to be in view, moving no further than it has to: VS Code's
/// reveal. What's taller than the view shows its top.
pub fn reveal(top: u16, visible: u16, (from, to): (u16, u16)) -> u16 {
    if to.saturating_sub(from) >= visible || from < top {
        from
    } else if to > top + visible {
        to - visible
    } else {
        top
    }
}

/// A page laid out: where its controls are, how many rows it has, and the rows of what it has
/// open.
type Laid = (Vec<(Rect, Hit)>, u16, Option<(u16, u16)>);

fn lay_page(
    grid: Option<&mut Grid>,
    area: Rect,
    (compass, page, here, side): (&dyn Source, &Page, &Path, bool),
    (hover, theme, measure): (Option<(u16, u16)>, &Theme, &dyn Measure),
) -> Laid {
    let mut grid = grid;
    if let Some(grid) = grid.as_deref_mut() {
        grid.fill(area, theme.text);
    }
    let from = grid.as_deref().map(Grid::painted_so_far);
    let mut pen = Pen {
        grid,
        theme,
        measure,
        hover,
        ground: theme.text.bg,
        area,
        top: page.top,
        spots: Vec::new(),
        shown: None,
    };
    let rows = if page.brief.preview {
        let (x, right) = column(area);
        let root = page.project.as_deref().unwrap_or(here);
        pen.words(
            (x, 1),
            &folder_name(root),
            (theme.heading, true, NAME),
            right,
        );
        pen.words(
            (x, 2),
            "Read-only workspace preview",
            (theme.secondary_words(), false, NOTE),
            right,
        );
        let preview = compass.preview(root);
        if let Some(error) = preview.and_then(|p| p.error) {
            let end = 4 + pen.para((x, 4), error, (theme.text.fg, NOTE), right);
            pen.button((x, end), "Refresh", false, Hit::BriefRefresh);
            end + 1
        } else if let Some(local) = preview.and_then(|p| p.report) {
            project_brief(
                &mut pen,
                (compass, false),
                page,
                &local.project,
                (x, 4, right),
            )
        } else {
            pen.words(
                (x, 4),
                "Reading workspace evidence…",
                (theme.secondary_words(), false, NOTE),
                right,
            );
            5
        }
    } else {
        match page
            .project
            .as_deref()
            .and_then(|root| compass.project(root))
        {
            Some(project) => project_page(&mut pen, (compass, side), page, project),
            None => {
                let (x, right) = column(area);
                let name = page.project.as_deref().unwrap_or(here);
                let quiet = theme.secondary_words();
                pen.words(
                    (x, 1),
                    &folder_name(name),
                    (theme.heading, true, NAME),
                    right,
                );
                pen.words((x, 2), "Reading…", (quiet, false, 100), right);
                3
            }
        }
    };
    keep_in(pen.grid.as_deref_mut(), from, area);
    (pen.spots, rows, pen.shown)
}

/// Keeps what a surface painted since `from` to its rows: a panel that runs on past its foot,
/// as a card opened under a long list does, is cut there and not drawn over the bar under it.
fn keep_in(grid: Option<&mut Grid>, from: Option<usize>, area: Rect) {
    if let (Some(grid), Some(from)) = (grid, from) {
        grid.keep_to_rows(from, area.y, area.bottom());
    }
}

/// What All projects is told of the workspaces around it.
pub struct Around<'a> {
    /// The workspace the layer was opened from, which Track this workspace tracks.
    pub here: &'a Path,
    /// How many workspaces Cellix keeps on this machine.
    pub known: usize,
    /// In a window without a Compass sidebar, show the current workspace's preview controls.
    pub preview: Option<bool>,
    /// Those of them not tracked, by folder, offered at the foot.
    pub untracked: &'a [PathBuf],
}

/// All projects, in the layer above the workspaces: what changed since the person last
/// looked, then a project a row, its lane over one span of weeks; untracked workspaces at the
/// foot. `area` is the text's column. Gives where its controls are, and how many rows it has.
pub fn all(
    grid: Option<&mut Grid>,
    area: Rect,
    (compass, page, around): (&dyn Source, &Page, &Around),
    (hover, theme, measure): (Option<(u16, u16)>, &Theme, &dyn Measure),
) -> (Vec<(Rect, Hit)>, u16) {
    let from = grid.as_deref().map(Grid::painted_so_far);
    let mut pen = Pen {
        grid,
        theme,
        measure,
        hover,
        ground: theme.text.bg,
        area,
        top: page.top,
        spots: Vec::new(),
        shown: None,
    };
    let rows = all_projects(&mut pen, compass, page, around);
    keep_in(pen.grid.as_deref_mut(), from, area);
    (pen.spots, rows)
}

/// All projects: its title with how many workspaces are tracked, what changed since the
/// person last looked, then a row for each project beside its lane over one span of weeks,
/// and the workspaces not tracked at the foot.
fn all_projects(pen: &mut Pen, compass: &dyn Source, page: &Page, around: &Around) -> u16 {
    let theme = pen.theme;
    let (x, right) = (pen.area.x, pen.area.right());
    let text = theme.text.fg;
    let quiet = theme.secondary_words();
    let mut r = 0;
    let tracked = compass.tracked_folders().len();
    let end = pen.words((x, r), "All projects", (theme.heading, true, TITLE), right);
    let managing = "Manage";
    let manage_wide = pen.button_width(managing);
    let mut said = count(tracked, "project tracked", "projects tracked");
    if !around.untracked.is_empty() {
        let untracked = around.untracked.len();
        let open = count(untracked, "workspace isn't", "workspaces aren't");
        said.push_str(&format!(" · {open}"));
    }
    let after = (end + 2.0).ceil() as u16;
    pen.words(
        (after, r),
        &said,
        (quiet, false, 100),
        right.saturating_sub(manage_wide + 2),
    );
    if tracked > 0 {
        pen.button(
            (right.saturating_sub(manage_wide), r),
            managing,
            page.managing,
            Hit::Manage,
        );
    }
    r += 2;
    if let Some(research) = around.preview
        && compass.tracked(around.here).is_none()
    {
        let title = format!("Review {} without tracking it", folder_name(around.here));
        r += pen.para((x, r), &title, (text, 100), right);
        pen.spot((x, r), (right - x, 1), Hit::Research);
        draw_box(pen, (x, r), research);
        pen.words((x + 2, r), "It's research", (text, false, 100), right);
        pen.button(
            (x, r + 1),
            "Preview project brief",
            false,
            Hit::PreviewBrief,
        );
        r += 3;
    }
    if tracked == 0 {
        r += pen.para(
            (x, r),
            if around.untracked.is_empty() { "Track this workspace to follow its progress here." } else { "Open a workspace below to read its brief. Track a workspace to follow its progress here." },
            (quiet, 100),
            right,
        );
        r += 1;
        let after = pen.button((x, r), "Track this workspace", true, Hit::Track);
        pen.button(
            (after + 2, r),
            "Track as research",
            false,
            Hit::TrackResearch,
        );
        r += 2;
        return untracked(pen, (x, r, right), around);
    }
    if page.managing {
        r = manage(pen, compass, (x, r, right), around.here);
    }
    if compass.projects().is_empty() || !compass.fresh() && compass.projects().len() != tracked {
        pen.words((x, r), "Reading each project…", (quiet, false, 100), right);
        return r + 1;
    }

    // What changed since the person last looked, a project a line, after a column as wide as
    // the longest name.
    let bold = Font {
        bold: true,
        ..Font::default()
    };
    let names = (compass.projects().iter())
        .map(|p| pen.measure.width(&p.name, bold).ceil() as u16 + 3)
        .max()
        .unwrap_or(SINCE_NAMES)
        .min(SINCE_NAMES);
    pen.heading((x, r), "Since you last looked", None, right);
    r += 1;
    let mut any = false;
    for project in compass.projects() {
        let Some(Some(seen)) = page.seen_before.get(&project.root) else {
            continue;
        };
        any = true;
        let said = cellix_wire::compass::since(project, *seen).join(" ");
        let names = names.min(right - x);
        pen.words((x, r), &project.name, (text, true, 100), x + names - 1);
        // A reading width, as a page has.
        let end = right.min(x + names + READING);
        r += pen.para((x + names, r), &said, (text, 100), end);
    }
    if !any {
        pen.words(
            (x, r),
            "Your first look: from now on, what changes in each project shows here.",
            (quiet, false, 100),
            right,
        );
        r += 1;
    }
    r += 1;

    // Where each one is: a project a row, its lane, and what's next for it where there's
    // room for that after the lane.
    pen.heading((x, r), "Where each one is", None, right);
    let _ = legend(pen, (x, r, right));
    r += 1;
    let next = if right.saturating_sub(x) >= NAMES + NEXT + 50 {
        NEXT
    } else {
        0
    };
    let lane_right = right.saturating_sub(if next > 0 { next + 3 } else { 0 });
    let projects: Vec<&Project> = compass.projects().iter().collect();
    let now = crate::compass::now_ms();
    let span = Span::over(&projects, now, (x + NAMES, lane_right));
    draw_axis(pen, r, span);
    r += 1;
    for project in projects {
        r = project_row(pen, (x, r, right), (span, next), project);
    }
    r += 1;
    untracked(pen, (x, r, right), around)
}

/// The workspaces Compass doesn't track, each with its own project page and tracking action. Gives the row after.
fn untracked(pen: &mut Pen, (x, r, right): (u16, u16, u16), around: &Around) -> u16 {
    let quiet = pen.theme.secondary_words();
    let mut r = r;
    for folder in around.untracked {
        let said = format!("{} isn't tracked.", folder_name(folder));
        let open = Hit::Open(folder.clone(), View::Brief, None);
        let buttons = pen.button_width("Open brief") + pen.button_width("Track it") + 2;
        let wrap = right.saturating_sub(x) < buttons + 18;
        let text_right = if wrap {
            right
        } else {
            right.saturating_sub(buttons + 2)
        };
        let ink = pen.words((x, r), &said, (quiet, false, 100), text_right);
        let cells = unicode_width::UnicodeWidthStr::width(said.as_str()) as u16;
        let end = (ink.ceil() as u16)
            .max(x.saturating_add(cells))
            .min(text_right);
        pen.spot((x, r), (end.saturating_sub(x), 1), open.clone());
        let at = if wrap {
            r += 1;
            x
        } else {
            end + 2
        };
        let after = pen.button((at, r), "Open brief", false, open);
        let track = if right.saturating_sub(after) < pen.button_width("Track it") + 1 {
            r += 1;
            x
        } else {
            after + 1
        };
        pen.button(
            (track, r),
            "Track it",
            false,
            Hit::TrackFolder(folder.clone()),
        );
        r += 2;
    }
    r
}

/// The legend for lanes, at the right of the heading's row; none where there's no room for
/// it. Whether it was drawn.
fn legend(pen: &mut Pen, (x, r, right): (u16, u16, u16)) -> bool {
    let theme = pen.theme;
    let quiet = theme.secondary_words();
    let items = [
        (Mark::Release, "Release"),
        (Mark::Decision, "Decision"),
        (Mark::Change, "Change of plan"),
        (Mark::Waiting, "Waits on you"),
    ];
    let wide: u16 = items
        .iter()
        .map(|(_, w)| w.chars().count() as u16 + 4)
        .sum::<u16>()
        + 8;
    if right < x + 24 + wide {
        return false;
    }
    let mut at = right - wide;
    for (mark, words) in items {
        if let Some(y) = pen.y(r) {
            pen.mark((at, y), mark);
        }
        pen.words((at + 2, r), words, (quiet, false, 80), right);
        at += words.chars().count() as u16 + 4;
    }
    if let Some(y) = pen.y(r) {
        pen.line((at, at + 2), y, true, quiet);
    }
    pen.words((at + 3, r), "Quiet", (quiet, false, 80), right);
    true
}

/// One project on All projects, a row of its own: its name and status beside its lane, and
/// after it what's next for it; under them what it has, counted, and where it stands. Where
/// there's no room after the lane, what's next has a line under them. The whole row opens the
/// project's Compass in its workspace. Gives the row after it.
fn project_row(
    pen: &mut Pen,
    (x, r, right): (u16, u16, u16),
    (span, next): (Span, u16),
    project: &Project,
) -> u16 {
    let theme = pen.theme;
    let text = theme.text.fg;
    let quiet = theme.secondary_words();
    let rows = if next > 0 { 3 } else { 4 };
    let hit = Hit::Open(project.root.clone(), View::Brief, None);
    let on = pen.spot((x, r), (right - x, rows), hit);
    if on {
        pen.band((x, r), (right - x, rows), theme.page_hover);
    }
    let end = pen.words((x, r), &project.name, (text, true, 100), x + NAMES - 2);
    let status = status_words(project.status, project);
    pen.chip(
        (end + 0.8, r),
        &status,
        status_colour(project.status, theme),
    );
    let shown = |e: &Event| e.kind != EventKind::Progress;
    draw_lane(pen, r, span, project, (&shown, None, false));
    // What it has, counted, as far as its side paths leave room: they share the row.
    let first_path = project
        .side_paths
        .iter()
        .filter_map(|p| span.column(p.at.saturating_sub(3 * DAY).max(span.from)))
        .min();
    let counts_end = first_path.map_or(span.right, |at| at.saturating_sub(2));
    pen.words((x, r + 1), &counts(project), (quiet, false, 80), counts_end);
    side_paths(pen, r + 1, span, project);
    pen.words(
        (x, r + 2),
        &project.where_it_stands,
        (text, false, NOTE),
        right,
    );
    // What's next for it: what needs the person, with the dot that says so, or what Compass
    // makes of it, or that nothing waits.
    let (said, needs) = match project.needs_shown().as_slice() {
        [] => match project.flags.first() {
            Some(flag) => (flag.plain.clone(), false),
            None => ("Nothing waiting on you.".to_string(), false),
        },
        [one, rest @ ..] => {
            let mut said = one.title.clone();
            if !rest.is_empty() {
                said.push_str(&format!(" +{}\u{a0}more", rest.len()));
            }
            (said, true)
        }
    };
    let (at, line) = if next > 0 {
        (right - next, r)
    } else {
        (x, r + 3)
    };
    let mut words_at = at;
    if needs {
        if let Some(y) = pen.y(line) {
            let color = theme.attention;
            let style = pen.style(color, false);
            if let Some(grid) = pen.grid.as_deref_mut() {
                grid.dot(
                    f32::from(at) - 0.1,
                    y,
                    crate::measures::WAIT_SPIN,
                    color,
                    style,
                );
            }
        }
        words_at += 2;
    }
    // The dot says it needs the person; the words are plain.
    let color = if needs { text } else { quiet };
    if next > 0 {
        // The third row is the project's status. Don't silently cut
        // a sentence in the column above it.
        let mut lines = pen.wrap(&said, right - words_at, NOTE);
        if lines.len() > 2 {
            let rest = lines[1..].join(" ");
            lines[1] = elide_in(
                &rest,
                f32::from(right - words_at),
                Font {
                    size: NOTE,
                    ..Font::default()
                },
                pen.measure,
            );
        }
        for (i, words) in lines.iter().take(2).enumerate() {
            pen.words(
                (words_at, line + i as u16),
                words,
                (color, false, NOTE),
                right,
            );
        }
    } else {
        pen.words((words_at, line), &said, (color, false, NOTE), right);
    }
    pen.rule((x, r + rows), right, 0.5);
    r + rows + 1
}

/// Branches not merged, each a short dashed stretch ending at its last commit.
fn side_paths(pen: &mut Pen, r: u16, span: Span, project: &Project) {
    let Some(y) = pen.y(r) else {
        return;
    };
    let color = mix(pen.ground, pen.theme.warning(), 0.8);
    for path in &project.side_paths {
        let Some(end) = span.column(path.at) else {
            continue;
        };
        let start = span
            .column(path.at.saturating_sub(3 * DAY).max(span.from))
            .unwrap_or(end);
        pen.line((start, end + 1), y, true, color);
        if let Some(grid) = pen.grid.as_deref_mut() {
            let style = Style {
                fg: color,
                bg: pen.ground,
                painted: true,
                ..pen.theme.text
            };
            grid.dot_in((f32::from(end) - 0.5, end), y, 0.36, color, style);
            grid.put_str(end, y, "╯", style, end + 1);
        }
    }
}

/// Manage, under All projects' title: each project with its kind and a way to stop tracking
/// it, and this workspace's own way in when it isn't tracked. Gives the row after it.
fn manage(pen: &mut Pen, compass: &dyn Source, (x, r, right): (u16, u16, u16), here: &Path) -> u16 {
    let theme = pen.theme;
    let mut r = r;
    pen.heading((x, r), "Tracked", None, right);
    r += 1;
    for tracked in compass.tracked_folders() {
        let name = folder_name(&tracked.folder);
        pen.words((x, r), &name, (theme.text.fg, true, 100), x + 24);
        let (kind, other) = match tracked.kind {
            Kind::Product => ("Product", "Make it research"),
            Kind::Research => ("Research", "Make it a product"),
        };
        pen.words(
            (x + 24, r),
            kind,
            (theme.secondary_words(), false, NOTE),
            x + 36,
        );
        let stop = "Stop tracking";
        let stop_wide = pen.button_width(stop);
        let other_wide = pen.button_width(other);
        let at = right.saturating_sub(stop_wide + 2 + other_wide);
        let after = pen.button(
            (at, r),
            other,
            false,
            Hit::SwitchKind(tracked.folder.clone()),
        );
        pen.button(
            (after + 2, r),
            stop,
            false,
            Hit::Untrack(tracked.folder.clone()),
        );
        r += 2;
    }
    if compass.tracked(here).is_none() {
        let after = pen.button((x, r), "Track this workspace", true, Hit::Track);
        pen.button(
            (after + 2, r),
            "Track as research",
            false,
            Hit::TrackResearch,
        );
        r += 2;
    }
    r + 1
}

/// A project's page: its name, status and where it stands, the switch between its views,
/// and the view.
fn project_page(
    pen: &mut Pen,
    (compass, side): (&dyn Source, bool),
    page: &Page,
    project: &Project,
) -> u16 {
    let theme = pen.theme;
    let (x, right) = column(pen.area);
    let text = theme.text.fg;
    let quiet = theme.secondary_words();
    let mut r = 1;
    let back = "← All projects";
    let wide = back.chars().count() as u16;
    let on = pen.spot((x, r), (wide, 1), Hit::Back);
    let color = if on { text } else { quiet };
    pen.words((x, r), back, (color, false, NOTE), x + wide + 1);
    r += 1;
    let end = pen.words((x, r), &project.name, (theme.heading, true, NAME), right);
    let status = status_words(project.status, project);
    // Its kind leads the counts under where it stands.
    let chip_end = pen.chip(
        (end + 1.2, r),
        &status,
        status_colour(project.status, theme),
    );
    // Catching up on its history, at the right of its name, where there's room; not while
    // the sidebar beside it shows this project's catch-up card, which says the same.
    let (label, _, hit) = catch_up_link(compass, project);
    let label = match hit {
        Hit::CatchUpTab => "Open the catch-up".to_string(),
        _ => label,
    };
    let wide = pen.button_width(&label);
    let carded = side && catch_up_card(compass, project, pen.theme).is_some();
    if !carded && chip_end.ceil() as u16 + 3 + wide <= right {
        pen.button((right - wide, r), &label, false, hit);
    }
    r += 1;
    if page.view != View::Brief {
        r += pen.para((x, r), &project.where_it_stands, (text, 100), right);
    }
    pen.words((x, r), &counts(project), (quiet, false, NOTE), right);
    r += 2;
    // The views, as tabs along a line.
    let mut at = x;
    for view in View::of(project.kind).iter().copied() {
        let name = view.name();
        let wide = pen.measure.width(name, Font::default()).ceil() as u16 + 1;
        if at > x && at + wide > right {
            r += 1;
            at = x;
        }
        let on = pen.spot((at, r), (wide + 1, 1), Hit::View(view));
        let chosen = page.view == view;
        let focused = page.view == View::Brief && page.brief.focus == Some(Hit::View(view));
        let color = if focused {
            theme.accent
        } else if chosen || on {
            text
        } else {
            quiet
        };
        pen.words((at, r), name, (color, chosen, 100), at + wide + 1);
        if chosen
            && let Some(y) = pen.y(r)
            && let Some(grid) = pen.grid.as_deref_mut()
        {
            let line = Bounds::cells(
                f32::from(at),
                f32::from(y) + 0.9,
                f32::from(wide) - 0.6,
                0.08,
            );
            grid.panel(line, 0, Some(theme.accent), None);
        }
        at += wide + 3;
    }
    pen.rule((x, r), right, 1.0);
    r += 2;
    match page.view {
        View::Brief => project_brief(pen, (compass, side), page, project, (x, r, right)),
        View::Map => map(pen, page, project, (x, r, right)),
        View::Decisions => decisions(pen, page, project, (x, r, right)),
        View::Plan => plan(pen, compass, page, project, (x, r, right)),
        View::Research => research(pen, compass, page, project, (x, r, right)),
        View::Runs => runs(pen, page, project, (x, r, right)),
    }
}

/// Where the detail goes beside a view: its left column and the view's right edge, or none
/// where the page is too narrow and it goes under.
fn beside(x: u16, right: u16) -> Option<(u16, u16)> {
    (right >= x + DETAIL + 50).then(|| (right - DETAIL, right - DETAIL - 3))
}

/// The map: a lane for decisions and changes, one for releases, and the side paths, over
/// weeks; a press on a mark shows it in detail beside them.
fn map(pen: &mut Pen, page: &Page, project: &Project, (x, r, right): (u16, u16, u16)) -> u16 {
    let theme = pen.theme;
    let quiet = theme.secondary_words();
    let text = theme.text.fg;
    let (detail_x, lanes_right) = beside(x, right).unwrap_or((x, right));
    let mut r = r;
    let top = r;
    pen.words(
        (x, r),
        "Press a mark to read it.",
        (quiet, false, NOTE),
        lanes_right,
    );
    r += 2;
    let now = crate::compass::now_ms();
    let span = Span::over(&[project], now, (x + LANE_NAMES, lanes_right));
    draw_axis(pen, r, span);
    r += 1;
    let picked = page.selected;
    pen.words((x, r), "Decisions", (text, false, NOTE), x + LANE_NAMES - 1);
    draw_lane(
        pen,
        r,
        span,
        project,
        (&|e: &Event| e.kind.is_change(), picked, true),
    );
    r += 2;
    pen.words((x, r), "Releases", (text, false, NOTE), x + LANE_NAMES - 1);
    draw_lane(
        pen,
        r,
        span,
        project,
        (
            &|e: &Event| matches!(e.kind, EventKind::Release | EventKind::Milestone),
            picked,
            true,
        ),
    );
    r += 2;
    pen.words(
        (x, r),
        "Side paths",
        (text, false, NOTE),
        x + LANE_NAMES - 1,
    );
    if project.side_paths.is_empty() {
        pen.words(
            (x + LANE_NAMES, r),
            "None open.",
            (quiet, false, NOTE),
            lanes_right,
        );
        r += 1;
    } else {
        for path in project.side_paths.iter().take(4) {
            side_paths(
                pen,
                r,
                span,
                &Project {
                    side_paths: vec![path.clone()],
                    ..project_shell(project)
                },
            );
            let label_x = span.column(path.at).map_or(x + LANE_NAMES, |end| end + 2);
            if label_x + 6 < lanes_right {
                pen.words((label_x, r), &path.name, (quiet, false, 80), lanes_right);
            }
            r += 1;
        }
    }
    // The legend under the lanes, a row clear of them; where there's no room for it, the
    // detail under the lanes stands right under them rather than under its empty rows, which
    // pushed it three rows down and past a short window's foot.
    if legend(pen, (x, r + 1, lanes_right)) {
        r += 3;
    }
    match beside(x, right) {
        Some(_) => r.max(detail_beside(pen, page, project, (detail_x, top, r, right))),
        None => detail(pen, page, project, (x, r, right)),
    }
}

/// A project with nothing but what a lane of side paths needs, to draw one path at a time.
fn project_shell(project: &Project) -> Project {
    Project {
        events: Vec::new(),
        releases: Vec::new(),
        decisions: Vec::new(),
        activity_by_day: Vec::new(),
        side_paths: Vec::new(),
        flags: Vec::new(),
        needs_you: Vec::new(),
        commit_times: Vec::new(),
        research: None,
        ..project.clone()
    }
}

/// Every decision and change, newest first, in groups: what waits on the person, what was
/// changed back, what an agent wrote that isn't confirmed, and the rest.
fn decisions(pen: &mut Pen, page: &Page, project: &Project, (x, r, right): (u16, u16, u16)) -> u16 {
    if page.review {
        return review_list(pen, page, project, (x, r, right));
    }
    let theme = pen.theme;
    let quiet = theme.secondary_words();
    let text = theme.text.fg;
    let (detail_x, list_right) = beside(x, right).unwrap_or((x, right));
    let top = r;
    let mut r = r;
    let now = crate::compass::now_ms();
    let all: Vec<(usize, &Event)> = project
        .events
        .iter()
        .enumerate()
        .rev()
        .filter(|(_, e)| e.kind.is_change())
        .collect();
    let groups: [(&str, Keep); 4] = [
        ("Waiting on you", &|e: &Event| e.confirmed && waits(e)),
        ("Changed back", &|e: &Event| {
            e.kind == EventKind::Reversed && e.confirmed
        }),
        ("Not confirmed", &|e: &Event| !e.confirmed),
        ("Recent", &|e: &Event| {
            e.confirmed && !waits(e) && e.kind != EventKind::Reversed
        }),
    ];
    if all.is_empty() {
        pen.para(
            (x, r),
            "No decisions or changes of plan yet. Compass reads them from the decision file, \
             and agents note what can't be read anywhere.",
            (quiet, NOTE),
            list_right,
        );
        r += 2;
    }
    let under = beside(x, right).is_none();
    let mut opened = false;
    for (name, keep) in groups {
        let rows: Vec<&(usize, &Event)> = all.iter().filter(|(_, e)| keep(e)).collect();
        if rows.is_empty() {
            continue;
        }
        let n = rows.len().to_string();
        pen.heading((x, r), name, Some(&n), list_right);
        r += 1;
        for (index, event) in rows {
            let picked = page.selected == Some(*index);
            let on = pen.spot((x, r), (list_right - x, 1), Hit::Event(*index));
            if picked {
                pen.band((x, r), (list_right - x, 1), theme.tint);
            } else if on {
                pen.band((x, r), (list_right - x, 1), theme.page_hover);
            }
            if let Some(y) = pen.y(r) {
                pen.mark((x, y), Mark::of(event));
            }
            let mut meta = when_words(event.at, now);
            if !event.by.is_empty() {
                meta = format!("{} · {meta}", event.by);
            }
            let wide = meta.chars().count() as u16;
            pen.words(
                (x + 2, r),
                &event.title,
                (text, false, 100),
                list_right.saturating_sub(wide + 2),
            );
            pen.words_right((list_right, r), &meta, (quiet, NOTE));
            // The console has no panel behind the words. Apply the
            // highlight after drawing so the title keeps its ink.
            if (picked || on)
                && pen.cells()
                && let Some(y) = pen.y(r)
                && let Some(grid) = pen.grid.as_deref_mut()
            {
                let bg = if picked { theme.tint } else { theme.page_hover };
                grid.set_style(Rect::new(x, y, list_right - x, 1), |s| Style { bg, ..s });
            }
            r += 1;
            if picked && under {
                r = detail_under(pen, page, project, (x, r, right));
                opened = true;
            }
        }
        r += 1;
    }
    match beside(x, right) {
        Some(_) => r.max(detail_beside(pen, page, project, (detail_x, top, r, right))),
        None if opened => r,
        None => detail(pen, page, project, (x, r, right)),
    }
}

/// The detail opened in place under the row picked, `r` the row after it, where the page is
/// too narrow for it beside the list: under the whole list it opened out of sight below a long
/// one. What's shown when it opens is the row and its detail. Gives the row after it.
fn detail_under(
    pen: &mut Pen,
    page: &Page,
    project: &Project,
    (x, r, right): (u16, u16, u16),
) -> u16 {
    let end = detail(pen, page, project, (x, r, right));
    pen.shown = Some((r - 1, end));
    end
}

/// The notes a catch-up left that still wait, oldest first, by their place in the events.
pub fn review_notes(project: &Project) -> Vec<usize> {
    project
        .events
        .iter()
        .enumerate()
        .filter(|(_, e)| !e.confirmed && e.catch_up.is_some() && !e.id.is_empty())
        .map(|(i, _)| i)
        .collect()
}

/// Decisions with only the catch-up's notes still waiting: each with Yes and No, and Record
/// all and Dismiss all, which ask once before they're done. A note answered leaves at once.
fn review_list(
    pen: &mut Pen,
    page: &Page,
    project: &Project,
    (x, r, right): (u16, u16, u16),
) -> u16 {
    let theme = pen.theme;
    let quiet = theme.secondary_words();
    let text = theme.text.fg;
    let gap = crate::measures::BUTTON_GAP;
    let (detail_x, list_right) = beside(x, right).unwrap_or((x, right));
    let top = r;
    let mut r = r;
    let waiting = review_notes(project);
    let n = waiting.len();
    let back = "Show every decision";
    let note_font = Font {
        size: NOTE,
        ..Font::default()
    };
    let back_wide = pen.measure.width(back, note_font).ceil() as u16;
    pen.heading(
        (x, r),
        "From the catch-up",
        Some(&n.to_string()),
        list_right,
    );
    r += 1;
    let run = project
        .catch_ups
        .runs
        .iter()
        .rev()
        .find(|run| run.waiting > 0);
    if n == 0 {
        r += pen.para(
            (x, r),
            "Every note from the catch-up is answered: those you said yes to are on the map.",
            (quiet, NOTE),
            list_right,
        );
        r += 1;
        let on = pen.spot((x, r), (back_wide, 1), Hit::Unfilter);
        let color = if on { text } else { theme.accent };
        pen.words((x, r), back, (color, false, 100), list_right);
        return r + 2;
    }
    let intro = match run {
        Some(run) => format!(
            "{} read the history on {}. Each note waits for your yes; a no sets it aside.",
            run.by,
            date_words(run.at)
        ),
        None => "Each note waits for your yes; a no sets it aside.".to_string(),
    };
    r += pen.para((x, r), &intro, (quiet, NOTE), list_right);
    r += 1;
    match page.asking {
        Some(yes) => {
            let ask = match (yes, n) {
                (true, 1) => "Record the note?".to_string(),
                (true, n) => format!("Record all {n} notes?"),
                (false, 1) => "Dismiss the note?".to_string(),
                (false, n) => format!("Dismiss all {n} notes?"),
            };
            let end = pen.words((x, r), &ask, (text, true, 100), list_right);
            let mut at = end.ceil() as u16 + 2;
            let confirm = if yes {
                "Yes, record all"
            } else {
                "Yes, dismiss all"
            };
            if at + pen.button_width(confirm) + gap + pen.button_width("Cancel") > list_right {
                r += 1;
                at = x;
            }
            let after = pen.button((at, r), confirm, true, Hit::AnswerAll(yes));
            pen.button((after + gap, r), "Cancel", false, Hit::CancelAll);
        }
        None => {
            let record = if n == 1 {
                "Record it".to_string()
            } else {
                format!("Record all {n}")
            };
            let after = pen.button((x, r), &record, true, Hit::AskAll(true));
            let after = pen.button((after + gap, r), "Dismiss all", false, Hit::AskAll(false));
            if after + 3 + back_wide <= list_right {
                let at = list_right - back_wide;
                let on = pen.spot((at, r), (back_wide, 1), Hit::Unfilter);
                let color = if on { text } else { theme.accent };
                pen.words((at, r), back, (color, false, NOTE), list_right);
            }
        }
    }
    r += 2;
    let now = crate::compass::now_ms();
    // Yes and No the same width, as a pair.
    let slot = pen.button_width("Yes").max(pen.button_width("No"));
    let under = beside(x, right).is_none();
    let mut opened = false;
    for index in waiting {
        let event = &project.events[index];
        let picked = page.selected == Some(index);
        let on = pen.spot((x, r), (list_right - x, 1), Hit::Event(index));
        if picked {
            pen.band((x, r), (list_right - x, 1), theme.tint);
        } else if on {
            pen.band((x, r), (list_right - x, 1), theme.page_hover);
        }
        if let Some(y) = pen.y(r) {
            pen.mark((x, y), Mark::of(event));
        }
        // Its own Yes and No at the row's end, then the day it happened before them: buttons
        // on the row picked or under the pointer, quiet words on the rest, as a list's inline
        // actions are, so the column doesn't read as a sheet of buttons.
        let no_x = list_right - slot;
        let yes_x = no_x - gap - slot;
        let answers = [
            (
                yes_x,
                "Yes",
                Hit::Confirm(project.root.clone(), event.id.clone()),
            ),
            (
                no_x,
                "No",
                Hit::Dismiss(project.root.clone(), event.id.clone()),
            ),
        ];
        for (i, (at, label, hit)) in answers.into_iter().enumerate() {
            if picked || on {
                let wide = pen.button_width(label);
                pen.button((at + (slot - wide) / 2, r), label, picked && i == 0, hit);
            } else {
                pen.spot((at, r), (slot, 1), hit);
                let wide = pen.measure.width(label, Font::default());
                let left = f32::from(at) + (f32::from(slot) - wide) / 2.0;
                pen.words(
                    (left.round() as u16, r),
                    label,
                    (quiet, false, 100),
                    at + slot,
                );
            }
        }
        // Its sentence alone, as the sidebar's rows have it, and what kind it is with its day,
        // quietly: "Dropped: dropped text-message reminders" said the kind twice.
        let when = if event.at / DAY == now / DAY {
            "today".to_string()
        } else {
            date_words(event.at)
        };
        let meta = format!("{} · {when}", kind_words(event));
        let wide = meta.chars().count() as u16;
        let when_right = yes_x.saturating_sub(2);
        pen.words_right((when_right, r), &meta, (quiet, NOTE));
        let sentence = event
            .title
            .split_once(": ")
            .map_or(event.title.as_str(), |(_, rest)| rest);
        pen.words(
            (x + 2, r),
            &upper_first(sentence),
            (text, false, 100),
            when_right.saturating_sub(wide + 2),
        );
        r += 1;
        if picked && under {
            r = detail_under(pen, page, project, (x, r, right));
            opened = true;
        }
    }
    r += 1;
    match beside(x, right) {
        Some(_) => r.max(detail_beside(pen, page, project, (detail_x, top, r, right))),
        None if opened => r,
        None => detail(pen, page, project, (x, r, right)),
    }
}

/// The event picked, in three layers: its line, the plain words, and before and now; a
/// warning when it isn't confirmed or its reason is missing; and the evidence, folded. Gives
/// the row after it.
fn detail(pen: &mut Pen, page: &Page, project: &Project, (x, r, right): (u16, u16, u16)) -> u16 {
    let theme = pen.theme;
    let quiet = theme.secondary_words();
    let Some(event) = page.selected.and_then(|i| project.events.get(i)) else {
        // With events to pick, the list or the lanes beside it say to press one.
        if project.events.is_empty() {
            pen.words((x, r), "Nothing recorded yet.", (quiet, false, NOTE), right);
            return r + 1;
        }
        return r;
    };
    let now = crate::compass::now_ms();
    let inset = if pen.cells() { 1 } else { 2 };
    let (left, inner) = (x + inset, right.saturating_sub(inset));
    let rows = detail_rows(pen, page, project, (x, right));
    pen.card_background(x, right, r, rows, theme.popup);
    if let Some(grid) = pen.grid.as_deref_mut() {
        let first = f32::from(pen.area.y) + f32::from(r) - f32::from(pen.top);
        // As much under its last words as over its first.
        let panel = Bounds::cells(
            f32::from(x),
            first + 0.4,
            f32::from(right - x),
            f32::from(rows) - 0.8,
        );
        grid.panel(panel, 24, Some(theme.popup), Some(theme.border));
    }
    let saved = pen.ground;
    pen.ground = theme.popup;
    let at = detail_body(pen, page, project, event, (left, r + 1, inner), now);
    pen.ground = saved;
    pen.shown = Some((r, at + 1));
    at + 1
}

/// The rows the picked event's detail takes from `x` to `right`, none with nothing picked:
/// laid out once without drawing, to size the panel behind it and to find it a place.
fn detail_rows(pen: &Pen, page: &Page, project: &Project, (x, right): (u16, u16)) -> u16 {
    let Some(event) = page.selected.and_then(|i| project.events.get(i)) else {
        return 0;
    };
    let inset = if pen.cells() { 1 } else { 2 };
    let mut ghost = Pen {
        grid: None,
        theme: pen.theme,
        measure: pen.measure,
        hover: None,
        ground: pen.ground,
        area: Rect::new(pen.area.x, pen.area.y, pen.area.w, 1000),
        top: 0,
        spots: Vec::new(),
        shown: None,
    };
    let now = crate::compass::now_ms();
    let (left, inner) = (x + inset, right.saturating_sub(inset));
    detail_body(&mut ghost, page, project, event, (left, 1, inner), now) + 1
}

/// Where the detail beside a list goes: level with the list's top, `top`, and while the list is
/// scrolled past that, a row under the view's top, so it stays beside the rows in view; never
/// past the list's foot, `end`. A detail taller than the view keeps to the list's top.
fn beside_row(pen: &Pen, (top, end): (u16, u16), rows: u16) -> u16 {
    if rows + 2 > pen.area.h {
        return top;
    }
    (pen.top + 1).min(end.saturating_sub(rows)).max(top)
}

/// The detail beside a list from row `top` to `end`, from column `x` to `right`, where
/// `beside_row` puts it. Gives the row after it.
fn detail_beside(
    pen: &mut Pen,
    page: &Page,
    project: &Project,
    (x, top, end, right): (u16, u16, u16, u16),
) -> u16 {
    let rows = detail_rows(pen, page, project, (x, right));
    let at = beside_row(pen, (top, end), rows);
    detail(pen, page, project, (x, at, right))
}

fn detail_body(
    pen: &mut Pen,
    page: &Page,
    project: &Project,
    event: &Event,
    (x, r, right): (u16, u16, u16),
    now: u64,
) -> u16 {
    let theme = pen.theme;
    let quiet = theme.secondary_words();
    let text = theme.text.fg;
    let mut r = r;
    let kind = kind_words(event);
    let color = match Mark::of(event) {
        Mark::Waiting => theme.attention,
        Mark::Change => theme.secondary_words(),
        Mark::Release => theme.accent,
        _ => theme.secondary_words(),
    };
    pen.chip((f32::from(x), r), kind, color);
    pen.words_right((right, r), &when_words(event.at, now), (quiet, NOTE));
    r += 2;
    // The line.
    r += pen.para((x, r), &event.title, (text, 105), right);
    // The plain words, and the reason.
    let plain = [event.plain.as_str(), event.why.as_str()]
        .iter()
        .filter(|w| !w.is_empty())
        .map(|w| cellix_wire::compass::sentence(w))
        .collect::<Vec<_>>()
        .join(" ");
    if !plain.is_empty() {
        r += 1;
        r += pen.para((x, r), &plain, (text, NOTE), right);
    }
    // Before and now.
    if event.before.is_some() || event.after.is_some() {
        r += 1;
        for (label, words) in [("Before", &event.before), ("Now", &event.after)] {
            if let Some(words) = words {
                pen.words((x, r), label, (quiet, true, 80), x + 8);
                r += pen.para((x + 8, r), words, (text, NOTE), right);
            }
        }
    }
    // What to watch for.
    // A catch-up's note is among others that all wait, as the list over it says: said once,
    // quietly, rather than in the attention colour each time.
    if !event.confirmed && event.catch_up.is_some() {
        r += 1;
        r += pen.para(
            (x, r),
            "Not on the record until you say yes.",
            (quiet, NOTE),
            right,
        );
    }
    let warning = if !event.confirmed && event.catch_up.is_some() {
        None
    } else if !event.confirmed {
        Some(format!(
            "{} wrote this, and you haven't said yes to it: it isn't on the record yet.",
            if event.by.is_empty() {
                "An agent"
            } else {
                &event.by
            }
        ))
    } else if event.kind.is_change() && event.why.is_empty() && event.plain.is_empty() {
        Some("Why isn't written down anywhere Compass reads.".to_string())
    } else {
        None
    };
    if let Some(warning) = warning {
        r += 1;
        r += pen.para((x, r), &warning, (theme.attention, NOTE), right);
    }
    if !event.confirmed && !event.id.is_empty() {
        r += 1;
        let root = project.root.clone();
        let after = pen.button(
            (x, r),
            "Yes, record it",
            true,
            Hit::Confirm(root.clone(), event.id.clone()),
        );
        pen.button(
            (after + 2, r),
            "Not a decision",
            false,
            Hit::Dismiss(root, event.id.clone()),
        );
        r += 1;
    }
    // The evidence.
    r += 1;
    let fold = if page.more { "⌄" } else { "›" };
    let label = format!("{fold} More detail: where this comes from");
    let wide = label.chars().count() as u16;
    let on = pen.spot((x, r), (wide.min(right - x), 1), Hit::More);
    pen.words(
        (x, r),
        &label,
        (if on { text } else { quiet }, false, NOTE),
        right,
    );
    r += 1;
    if page.more {
        let mut rows = vec![(
            source_words(event.source.kind),
            event.source.reference.clone(),
        )];
        if let Some(from) = &event.from {
            rows.push(("Found in", from.clone()));
        }
        if !event.by.is_empty() {
            let by = if event.catch_up.is_some() {
                format!("{}, catching up", event.by)
            } else {
                event.by.clone()
            };
            rows.push(("Written by", by));
        }
        if !event.id.is_empty() && event.source.kind != SourceKind::Note {
            rows.push(("Note", event.id.clone()));
        }
        // A decision taken where it was made: what the work after it changed.
        let some = |all: &[String]| -> String {
            let shown: Vec<&str> = all.iter().take(3).map(String::as_str).collect();
            match all.len().saturating_sub(3) {
                0 => shown.join(", "),
                more => format!("{} and {more} more", shown.join(", ")),
            }
        };
        if !event.files.is_empty() {
            rows.push(("Changed", some(&event.files)));
        }
        if !event.commits.is_empty() {
            rows.push(("Commits", some(&event.commits)));
        }
        rows.push(("When", date_words(event.at)));
        for (name, reference) in rows {
            pen.words((x + 2, r), name, (quiet, false, 80), x + 16);
            pen.words((x + 16, r), &reference, (text, false, NOTE), right);
            r += 1;
        }
    }
    r
}

/// The plan then and now: compared from the start or from when the person last looked, its
/// headings kept, added and gone, and the changes between with their reasons.
fn plan(
    pen: &mut Pen,
    compass: &dyn Source,
    page: &Page,
    project: &Project,
    (x, r, right): (u16, u16, u16),
) -> u16 {
    let theme = pen.theme;
    let quiet = theme.secondary_words();
    let text = theme.text.fg;
    let mut r = r;
    if let Some(report) = &project.harness {
        use cellix_wire::compass::HarnessReport;
        let heading = match report {
            HarnessReport::Approved { .. } => "Approved harness",
            HarnessReport::ApprovalUnavailable => "Harness approval",
            _ => "Harness proposal",
        };
        pen.words((x, r), heading, (text, true, 105), right);
        r += 1;
        if let HarnessReport::Approved { runtime, .. } = report {
            #[cfg(unix)]
            {
                pen.button(
                    (x, r),
                    "Manage harness",
                    false,
                    Hit::ManageHarness(project.root.clone()),
                );
                r += 1;
            }
            r += pen.para(
                (x, r),
                runtime.draft.detail(),
                (quiet, NOTE),
                right.min(x + READING),
            );
        }
        match report {
            HarnessReport::Proposed {
                objective,
                acceptance_criteria,
                required_gates,
                ..
            }
            | HarnessReport::Approved {
                objective,
                acceptance_criteria,
                required_gates,
                ..
            } => {
                r += pen.para((x, r), objective, (text, 100), right.min(x + READING));
                for (title, items) in [
                    ("Acceptance criteria", acceptance_criteria),
                    ("Required gates", required_gates),
                ] {
                    r += 1;
                    pen.words((x, r), title, (text, true, NOTE), right);
                    r += 1;
                    if items.is_empty() {
                        pen.words((x, r), "None specified.", (quiet, false, NOTE), right);
                        r += 1;
                    }
                    for item in items {
                        pen.words((x, r), "•", (quiet, false, NOTE), right);
                        r += pen.para((x + 2, r), item, (text, NOTE), right.min(x + READING));
                    }
                }
            }
            HarnessReport::ApprovalUnavailable => {
                r += pen.para(
                    (x, r),
                    "Compass could not verify the local approval record.",
                    (theme.error, NOTE),
                    right,
                );
            }
            HarnessReport::Unavailable => {
                r += pen.para(
                    (x, r),
                    "Compass could not read a valid harness proposal.",
                    (theme.error, NOTE),
                    right,
                );
            }
        }
        let source = match report {
            HarnessReport::Approved { runtime, .. } => &runtime.revision,
            HarnessReport::ApprovalUnavailable => "Operator approval record",
            _ => cellix_wire::compass::HARNESS_FILE,
        };
        pen.words((x, r), source, (quiet, false, NOTE), right);
        r += 2;
    }
    // The point it's compared from.
    pen.words((x, r), "Compare", (quiet, false, NOTE), x + 9);
    let mut at = x + 9;
    let seen = page.seen_before.get(&project.root).copied().flatten();
    let mut points = vec![(Since::Start, "The start".to_string())];
    if let Some(seen) = seen {
        points.push((
            Since::Time(seen),
            format!("Last time you looked, {}", date_words(seen)),
        ));
    }
    for (since, label) in points {
        let primary = page.since == since;
        at = pen.button((at, r), &label, primary, Hit::Since(since)) + 2;
    }
    pen.words((at, r), "with now", (quiet, false, NOTE), right);
    r += 2;
    let Some(found) = compass.drift(&project.root, page.since) else {
        pen.words((x, r), "Reading the plan…", (quiet, false, 100), right);
        return r + 1;
    };
    let Some(drift) = found else {
        r += pen.para(
            (x, r),
            "There's no plan file to compare: Compass looks for docs/PLAN.md, PLAN.md, \
             docs/ROADMAP.md, ROADMAP.md or docs/DESIGN.md. Catch up on the project's \
             history, and one is written from it.",
            (quiet, 100),
            right,
        );
        return r + 1;
    };
    plan_body(pen, drift, (x, r, right), (text, quiet))
}

fn plan_body(
    pen: &mut Pen,
    drift: &Drift,
    (x, r, right): (u16, u16, u16),
    (text, quiet): (Rgb, Rgb),
) -> u16 {
    let theme = pen.theme;
    let mut r = r;
    r += pen.para((x, r), &drift.summary, (text, 105), right);
    let from = format!(
        "{}, as it was on {}, and as it is now.",
        drift.file,
        date_words(drift.then)
    );
    pen.words((x, r), &from, (quiet, false, NOTE), right);
    r += 2;
    let (list_right, events_x) = match beside(x, right) {
        Some((detail_x, list_right)) => (list_right, Some(detail_x)),
        None => (right, None),
    };
    let top = r;
    for (name, items, mark, color) in [
        ("Added", &drift.added, "+", theme.git_added),
        ("Gone", &drift.gone, "−", theme.deleted()),
        ("Kept", &drift.kept, "=", quiet),
    ] {
        let n = items.len().to_string();
        pen.heading((x, r), name, Some(&n), list_right);
        r += 1;
        if items.is_empty() {
            pen.words((x + 2, r), "None.", (quiet, false, NOTE), list_right);
            r += 1;
        }
        for item in items {
            pen.words((x, r), mark, (color, true, 100), x + 2);
            pen.words((x + 2, r), item, (text, false, 100), list_right);
            r += 1;
        }
        r += 1;
    }
    let (ex, mut er) = match events_x {
        Some(ex) => (ex, top),
        None => (x, r),
    };
    let n = drift.events.len().to_string();
    pen.heading((ex, er), "Changes in between", Some(&n), right);
    er += 1;
    if drift.events.is_empty() {
        pen.words(
            (ex, er),
            "No changes of plan recorded.",
            (quiet, false, NOTE),
            right,
        );
        er += 1;
    }
    for event in drift.events.iter().rev() {
        if let Some(y) = pen.y(er) {
            pen.mark((ex, y), Mark::of(event));
        }
        er += pen.para((ex + 2, er), &event.title, (text, 100), right);
        if !event.why.is_empty() {
            er += pen.para(
                (ex + 2, er),
                &cellix_wire::compass::sentence(&event.why),
                (quiet, NOTE),
                right,
            );
        }
        if !event.confirmed {
            pen.words(
                (ex + 2, er),
                "Not confirmed by you",
                (theme.attention, false, NOTE),
                right,
            );
            er += 1;
        }
        er += 1;
    }
    r.max(er)
}

// ---------------------------------------------------------------------------------------
// Research

/// The widest a figure's picture is drawn, in columns, and the tallest, in rows.
pub const FIGURE_SIZE: (f32, f32) = (64.0, 12.0);

/// A metric's value as a paper's table writes it: four places under one, two under a hundred.
fn number(value: f64) -> String {
    let size = value.abs();
    if size == 0.0 {
        "0".to_string()
    } else if size < 1.0 {
        format!("{value:.4}")
    } else if size < 100.0 {
        format!("{value:.2}")
    } else {
        format!("{value:.0}")
    }
}

/// A row of the results table.
enum Row<'a> {
    Published(&'a Reference),
    Run(&'a Run),
}

/// What a run's status says in the table's last column.
fn run_state(run: &Run) -> String {
    match (run.status, run.progress) {
        (Some(RunStatus::Running), Some(progress)) => {
            format!("Running · {}%", (progress * 100.0).round())
        }
        (Some(RunStatus::Running), None) => "Running".to_string(),
        (Some(RunStatus::Finished), _) => match run.finished {
            Some(at) => format!("Done {}", date_words(at)),
            None => "Done".to_string(),
        },
        (Some(status), _) => status.words().to_string(),
        (None, _) => "Status unknown".to_string(),
    }
}

/// A section's state as its chip says it, and the chip's colour.
fn section_state(section: &Section, theme: &Theme) -> (&'static str, Rgb) {
    if section.out_of_date {
        return ("Out of date", theme.attention);
    }
    match section.state() {
        SectionState::Written => ("Written", theme.accent),
        SectionState::Draft => ("Draft", theme.warning()),
        SectionState::NotStarted => ("Not started", theme.secondary_words()),
    }
}

/// What lays out a box's inside: given the pen and its columns and first row, its next row.
type Body<'a> = &'a dyn Fn(&mut Pen, (u16, u16, u16)) -> u16;

/// Draws what `body` lays out on a panel of the popup's colour, sized to it by laying it out
/// once without drawing. Gives the row after it.
fn boxed(pen: &mut Pen, (x, r, right): (u16, u16, u16), body: Body) -> u16 {
    let theme = pen.theme;
    let inset = if pen.cells() { 1 } else { 2 };
    let (left, inner) = (x + inset, right.saturating_sub(inset));
    let rows = {
        let mut ghost = Pen {
            grid: None,
            theme,
            measure: pen.measure,
            hover: None,
            ground: theme.popup,
            area: Rect::new(pen.area.x, pen.area.y, pen.area.w, 1000),
            top: 0,
            spots: Vec::new(),
            shown: None,
        };
        body(&mut ghost, (left, 1, inner)) - 1
    };
    pen.card_background(x, right, r, rows + 2, theme.popup);
    if let Some(grid) = pen.grid.as_deref_mut() {
        let first = f32::from(pen.area.y) + f32::from(r) - f32::from(pen.top);
        let panel = Bounds::cells(
            f32::from(x),
            first + 0.4,
            f32::from(right - x),
            f32::from(rows) + 1.2,
        );
        grid.panel(panel, 24, Some(theme.popup), Some(theme.border));
    }
    let saved = pen.ground;
    pen.ground = theme.popup;
    let end = body(pen, (left, r + 1, inner));
    pen.ground = saved;
    pen.shown = Some((r, end + 1));
    end + 1
}

/// A research project's view: whatever says the paper is behind, the results table, the
/// manuscript's sections and its figures.
fn research(
    pen: &mut Pen,
    compass: &dyn Source,
    page: &Page,
    project: &Project,
    (x, r, right): (u16, u16, u16),
) -> u16 {
    let theme = pen.theme;
    let quiet = theme.secondary_words();
    let Some(research) = &project.research else {
        pen.words(
            (x, r),
            "Only a research project has results, a paper and figures.",
            (quiet, false, 100),
            right,
        );
        return r + 1;
    };
    let mut r = r;
    for why in &research.out_of_date {
        if let Some(y) = pen.y(r) {
            let color = theme.attention;
            let style = pen.style(color, false);
            if let Some(grid) = pen.grid.as_deref_mut() {
                grid.dot(
                    f32::from(x) - 0.1,
                    y,
                    crate::measures::WAIT_SPIN,
                    color,
                    style,
                );
            }
        }
        let said = format!("The paper is behind the work: {}", lower_start(why));
        pen.words((x + 2, r), &said, (theme.attention, false, NOTE), right);
        r += 1;
    }
    if !research.out_of_date.is_empty() {
        r += 1;
    }
    r = standing::scoreboard(pen, research, (x, r, right));
    r += 1;
    if research.paper_check.is_some() {
        r = standing::paper_check(pen, research, (x, r, right));
        r += 1;
    }
    r = standing::suggestions(pen, project, research, (x, r, right));
    r += 1;
    if !research.ledger.is_empty() {
        r = standing::ledger(pen, research, (x, r, right));
        r += 1;
    }
    r = results_table(pen, page, project, research, (x, r, right));
    r += 1;
    r = paper_sections(pen, research, (x, r, right));
    r += 1;
    figures(pen, compass, project, research, (x, r, right))
}

/// The same words, starting in lower case unless they start with a name.
fn lower_start(text: &str) -> String {
    let mut chars = text.chars();
    match (chars.next(), chars.clone().next()) {
        (Some(first), Some(second)) if first.is_uppercase() && !second.is_uppercase() => {
            first.to_lowercase().collect::<String>() + chars.as_str()
        }
        _ => text.to_string(),
    }
}

/// The results table, as a paper's Table 1: the published rows and then the person's runs,
/// a column for each metric, the best of each in bold, and where each row is from. A row
/// pressed shows its detail under the table.
fn results_table(
    pen: &mut Pen,
    page: &Page,
    project: &Project,
    research: &Research,
    (x, r, right): (u16, u16, u16),
) -> u16 {
    let theme = pen.theme;
    let quiet = theme.secondary_words();
    let text = theme.text.fg;
    let mut r = r;
    pen.words((x, r), "Table 1 · Results", (text, true, 100), right);
    r += 1;
    if research.reference.is_empty() && research.runs.is_empty() {
        r += pen.para(
            (x, r),
            "No results yet. Each run writes runs/<name>/results.json, and published numbers \
             to compare with go in runs/reference.json.",
            (quiet, NOTE),
            right,
        );
        return r;
    }
    let rows: Vec<Row> = (research.reference.iter().map(Row::Published))
        .chain(research.runs.iter().map(Row::Run))
        .collect();
    // The widths: names as wide as the widest, each metric as its name or a number, and
    // the rest for where each row is from. Columns that don't fit are left for the detail.
    let longest = rows
        .iter()
        .map(|row| match row {
            Row::Published(p) => p.name.chars().count(),
            Row::Run(run) => run.name.chars().count(),
        })
        .max()
        .unwrap_or(0) as u16;
    let available = right.saturating_sub(x);
    let names = (longest + 4)
        .clamp(14, 32)
        .min(available.saturating_sub(19).max(5));
    let mut columns: Vec<(&String, u16)> = Vec::new();
    let mut at = x + names;
    // Every metric's column as wide as the widest needs, so they stand evenly apart.
    let wide = research
        .columns
        .iter()
        .map(|m| m.chars().count() as u16 + if lower_is_better(m) { 2 } else { 0 })
        .max()
        .unwrap_or(0)
        .max(8)
        + 3;
    for metric in &research.columns {
        if at + wide + 16 > right {
            break;
        }
        at += wide;
        columns.push((metric, at));
    }
    let from = at + 3;
    let hidden = research.columns.len() - columns.len();
    let header = r;
    let area = pen.area;
    let top = pen.top;
    let pin = top > header && area.h > 1;
    let paint = pen.grid.as_deref().map(Grid::painted_so_far);
    if pin {
        // Reserve the first visible row for the column labels. Moving the clip and
        // scroll origin together leaves every other row, including its hit, in place.
        pen.area.y += 1;
        pen.area.h -= 1;
        pen.top += 1;
    }
    r += 1;
    let published = research.reference.len();
    for (index, row) in rows.iter().enumerate() {
        if index == 0 && published > 0 {
            pen.words((x, r), "FROM THE PAPERS", (quiet, true, 75), right);
            r += 1;
        }
        if index == published {
            if published > 0 {
                // A line across the row between the two, so the gap reads as a divide.
                pen.rule((x, r), right, 0.5);
                r += 1;
            }
            pen.words((x, r), "YOUR RUNS", (theme.accent, true, 75), right);
            r += 1;
        }
        // A collapsed offscreen result takes exactly one row. Skip measuring its
        // shortened name and comparing its metrics when only the position matters.
        if page.row != Some(index) && pen.y(r).is_none() {
            r += 1;
            continue;
        }
        let on = pen.spot((x, r), (right - x, 1), Hit::Row(index));
        if page.row == Some(index) {
            pen.band((x, r), (right - x, 1), theme.tint);
        } else if on {
            pen.band((x, r), (right - x, 1), theme.page_hover);
        }
        let (name, metrics, final_row) = match row {
            Row::Published(p) => (&p.name, &p.metrics, true),
            Row::Run(run) => (&run.name, &run.metrics, run.completed()),
        };
        let fold = if page.row == Some(index) {
            "⌄"
        } else {
            "›"
        };
        pen.words((x, r), fold, (quiet, true, 100), x + 2);
        let label = run_label(name, names.saturating_sub(3), Font::default(), pen.measure);
        pen.words((x + 2, r), &label, (text, false, 100), x + names - 1);
        for (metric, end) in &columns {
            match metrics.get(*metric) {
                Some(value) => {
                    let best = final_row && research.best(metric) == Some(*value);
                    let color = if final_row { text } else { quiet };
                    pen.words_right_bold((*end, r), &number(*value), (color, best, 100));
                }
                None => pen.words_right((*end, r), "—", (quiet, 100)),
            }
        }
        match row {
            Row::Published(p) => {
                let source = if p.source.is_empty() {
                    "Published"
                } else {
                    &p.source
                };
                pen.words((from, r), source, (quiet, false, NOTE), right);
            }
            Row::Run(run) => {
                let state = run_state(run);
                let color = match run.status {
                    // Under way in the keywords' violet, as the board has it: not the accent a
                    // written section's chip and the picked row's band have.
                    Some(RunStatus::Running) => theme.keyword,
                    Some(RunStatus::Failed) => theme.error,
                    _ => quiet,
                };
                if run.going() {
                    pen.chip_with_room((f32::from(from) - 0.7, r), &state, color, Some(right));
                } else {
                    pen.words((from, r), &state, (color, false, NOTE), right);
                }
            }
        }
        r += 1;
        // The row pressed has its detail right under it.
        if page.row == Some(index) {
            let root = project.root.clone();
            let columns = research.columns.clone();
            r = boxed(pen, (x, r, right), &move |pen: &mut Pen, at| {
                row_detail(pen, row, &columns, &root, at)
            });
        }
    }
    if pin {
        keep_in(pen.grid.as_deref_mut(), paint, pen.area);
        pen.area = area;
        pen.top = top;
    }
    if header >= top || (pin && top < r) {
        let r = header.max(top);
        pen.words((x, r), "Model", (quiet, true, 85), x + names);
        for (metric, end) in &columns {
            let label = if lower_is_better(metric) {
                format!("{metric} ↓")
            } else {
                (*metric).clone()
            };
            pen.words_right_bold((*end, r), &label, (quiet, true, 85));
        }
        let where_from = if hidden > 0 {
            format!("Where from · +{hidden}")
        } else {
            "Where from".to_string()
        };
        pen.words((from, r), &where_from, (quiet, true, 85), right);
        pen.rule((x, r), right, 1.0);
    }
    r += 1;
    let mut note = String::from(
        "Published rows come from the reference file. Each run supplies its own results file. \
         Bold marks the best value among published rows and completed runs.",
    );
    if hidden > 0 {
        note.push_str(" Open a row to see all its metrics.");
    }
    r += pen.para((x, r), &note, (quiet, 85), right.min(x + 100));
    r
}

/// A row of the table in plain words: what it is, when it ran, its note, every number it
/// has, and the file it's read from, with what can be done with it.
fn row_detail(
    pen: &mut Pen,
    row: &Row,
    columns: &[String],
    _root: &Path,
    (x, r, right): (u16, u16, u16),
) -> u16 {
    let theme = pen.theme;
    let quiet = theme.secondary_words();
    let text = theme.text.fg;
    let mut r = r;
    let (name, metrics) = match row {
        Row::Published(p) => (&p.name, &p.metrics),
        Row::Run(run) => (&run.name, &run.metrics),
    };
    let title_font = Font {
        bold: true,
        size: 105,
        ..Font::default()
    };
    for line in crate::wrap::wrap_in(
        name,
        f32::from(right.saturating_sub(x).max(1)),
        title_font,
        pen.measure,
    ) {
        pen.words((x, r), &line, (text, true, 105), right);
        r += 1;
    }
    let said = match row {
        Row::Published(p) => {
            let mut said = "Published numbers".to_string();
            if let Some(dataset) = &p.dataset {
                said.push_str(&format!(" on {dataset}"));
            }
            if !p.source.is_empty() {
                said.push_str(&format!(", copied from {}", p.source));
            }
            said.push('.');
            said
        }
        Row::Run(run) => {
            let mut said = match run.status {
                Some(RunStatus::Running) => match run.progress {
                    Some(p) => format!("Your run, {}% of the way", (p * 100.0).round()),
                    None => "Your run, still going".to_string(),
                },
                Some(RunStatus::Queued) => "Your run, waiting to start".to_string(),
                Some(RunStatus::Failed) => "Your run, which failed".to_string(),
                Some(RunStatus::Finished) => "Your run, finished".to_string(),
                None => "Your run".to_string(),
            };
            if let Some(dataset) = &run.dataset {
                said.push_str(&format!(", on {dataset}"));
            }
            said.push('.');
            if let Some(started) = run.started {
                said.push_str(&format!(" Started {}", date_words(started)));
                match run.finished {
                    Some(finished) => {
                        said.push_str(&format!(", finished {}.", date_words(finished)))
                    }
                    None => said.push('.'),
                }
            } else if let Some(finished) = run.finished {
                said.push_str(&format!(" Finished {}.", date_words(finished)));
            }
            said
        }
    };
    r += pen.para((x, r), &said, (text, NOTE), right);
    if let Row::Run(run) = row
        && !run.note.is_empty()
    {
        r += pen.para(
            (x, r),
            &cellix_wire::compass::sentence(&run.note),
            (text, NOTE),
            right,
        );
    }
    // Every number, the ones the table had no room for too.
    let numbers: Vec<String> = columns
        .iter()
        .filter_map(|c| metrics.get(c).map(|v| format!("{c} {}", number(*v))))
        .collect();
    if !numbers.is_empty() {
        r += pen.para((x, r), &numbers.join(" · "), (quiet, NOTE), right);
    }
    let file = match row {
        Row::Published(_) => "runs/reference.json".to_string(),
        Row::Run(run) => run.file.clone(),
    };
    pen.words(
        (x, r),
        &format!("Read from {file}"),
        (quiet, false, 85),
        right,
    );
    r += 1;
    let name = Path::new(&file)
        .file_name()
        .map_or_else(|| file.clone(), |n| n.to_string_lossy().into_owned());
    let after = pen.button(
        (x, r),
        &format!("Open {name}"),
        false,
        Hit::OpenAt(file, None),
    );
    if let Row::Run(run) = row {
        // The run's steps chart in the Runs view, its pick found by the folder.
        let after = pen.button(
            (after + 2, r),
            "View history",
            false,
            Hit::RunsOf(run.folder.clone()),
        );
        if run.going() {
            let words = format!("Check the run \"{}\" once it finishes", run.name);
            pen.button((after + 2, r), "Add a To-do", false, Hit::Todo(words));
        }
    }
    r + 1
}

/// The manuscript's sections, each with how far it has got; a press opens its file at its
/// heading, and a draft or one not started offers a to-do for it.
fn paper_sections(pen: &mut Pen, research: &Research, (x, r, right): (u16, u16, u16)) -> u16 {
    let theme = pen.theme;
    let quiet = theme.secondary_words();
    let text = theme.text.fg;
    let mut r = r;
    let written = research
        .manuscript
        .iter()
        .filter(|s| s.state() == SectionState::Written && !s.out_of_date)
        .count();
    let n = research.manuscript.len().to_string();
    let heading = "The manuscript";
    let heading_end = pen.words((x, r), heading, (text, true, 100), right);
    let Some(paper) = &research.paper else {
        r += 1;
        r += pen.para(
            (x, r),
            "No paper yet: Compass reads paper/main.tex, and what it brings in with \\input \
             and \\include.",
            (quiet, NOTE),
            right,
        );
        return r;
    };
    let label = if Path::new(paper) == Path::new("paper/main.tex") {
        "Open manuscript"
    } else {
        "Open source"
    };
    // Both the painted title and its cell fallback must fit beside the action.
    let mut button_x = (heading_end.ceil() as u16).max(x + heading.len() as u16) + 2;
    if button_x.saturating_add(pen.button_width(label)) > right {
        r += 1;
        button_x = x;
    }
    pen.button(
        (button_x, r),
        label,
        false,
        Hit::OpenAt(paper.clone(), None),
    );
    r += 1;
    let about = format!("{paper} · {written} of {n} sections written");
    pen.words((x, r), &about, (quiet, false, NOTE), right);
    r += 1;
    let titles = 34.min(right.saturating_sub(x + 40));
    for section in &research.manuscript {
        let (state, color) = section_state(section, theme);
        let wanted = match section.state() {
            SectionState::NotStarted => Some(format!("Write the {} section", section.title)),
            SectionState::Draft => Some(format!("Finish the {} section", section.title)),
            SectionState::Written => None,
        };
        let button = "Add a To-do";
        // A fixed way after the words, near what it acts on, not at the far edge.
        let words_at = x + titles + 16;
        let button_x = (words_at + 26).min(right.saturating_sub(pen.button_width(button)));
        let hit = Hit::OpenAt(section.file.clone(), Some(section.line));
        let on = pen.spot((x, r), (right - x, 1), hit);
        if on {
            pen.band((x, r), (right - x, 1), theme.page_hover);
        }
        pen.words((x, r), "›", (quiet, true, 100), x + titles.min(2));
        pen.words((x + 2, r), &section.title, (text, false, 100), x + titles);
        let end = pen.chip((f32::from(x + titles + 1), r), state, color);
        let words = match section.words {
            0 if section.todo => "a TODO, no words yet".to_string(),
            0 => String::new(),
            1 => "1 word".to_string(),
            n => format!("{n} words"),
        };
        let words = if section.todo && section.words > 0 {
            format!("{words}, and a TODO")
        } else {
            words
        };
        let words_x = (end.ceil() as u16 + 2).max(x + titles + 16);
        pen.words(
            (words_x, r),
            &words,
            (quiet, false, NOTE),
            button_x.saturating_sub(2),
        );
        if let Some(wanted) = wanted {
            pen.button((button_x, r), button, false, Hit::Todo(wanted));
        }
        r += 1;
    }
    r
}

/// Render each path from declared connections. Nodes stand in columns by their depth
/// along the declared edges, each column as wide as its widest chip, with the arrows in
/// equal gutters between, so a node shared by several paths lines up under itself. A
/// cycle, or a figure wider than the page, falls back to each path as words with its
/// arrows intact, so the narrow cell view keeps the same direction as the pixel view.
fn architecture_figure(
    pen: &mut Pen,
    figure: &cellix_wire::compass::architecture::Figure,
    (x, mut r, right): (u16, u16, u16),
) -> u16 {
    use std::collections::BTreeMap;
    const GUTTER: u16 = 3;
    let (text, accent, quiet) = (
        pen.theme.text.fg,
        pen.theme.accent,
        pen.theme.secondary_words(),
    );
    let title = format!("Configured model architecture · {}", figure.source);
    pen.words((x, r), &title, (text, false, 100), right);
    r += 1;
    // The longest chain of declared edges that leads to each node. Paths never imply
    // an edge, so consecutive names in one are exactly the declared connections.
    let mut depth: BTreeMap<&str, u16> = BTreeMap::new();
    for path in &figure.paths {
        for name in path {
            depth.entry(name.as_str()).or_insert(0);
        }
    }
    let mut settled = false;
    for _ in 0..=depth.len() {
        let mut changed = false;
        for path in &figure.paths {
            for pair in path.windows(2) {
                let next = depth[pair[0].as_str()] + 1;
                let at = depth.get_mut(pair[1].as_str()).unwrap();
                if *at < next {
                    *at = next;
                    changed = true;
                }
            }
        }
        if !changed {
            settled = true;
            break;
        }
    }
    let wide = |pen: &Pen, name: &str| {
        let cells = unicode_width::UnicodeWidthStr::width(name) as u16 + 2;
        cells.max(pen.chip_wide(name).ceil() as u16)
    };
    let columns = depth.values().max().map_or(0, |d| d + 1);
    let mut width = vec![0u16; usize::from(columns)];
    for (name, d) in &depth {
        let w = wide(pen, name);
        width[usize::from(*d)] = width[usize::from(*d)].max(w);
    }
    let mut column_x = Vec::with_capacity(width.len());
    let mut at = x;
    for w in &width {
        column_x.push(at);
        at = at.saturating_add(*w + GUTTER);
    }
    let fits = at.saturating_sub(GUTTER) <= right;
    for path in &figure.paths {
        if !settled || !fits {
            r += pen.para((x, r), &path.join(" → "), (text, NOTE), right);
            continue;
        }
        let mut end = f32::from(x);
        for (index, node) in path.iter().enumerate() {
            let d = usize::from(depth[node.as_str()]);
            if index > 0 {
                // A line from where the previous chip ends, through any column this edge
                // skips, to its head in the gutter before the node. Cells draw it as
                // box lines; pixels as a hairline, since the painted chip ends short of
                // its cells.
                let head = column_x[d] - 2;
                if pen.cells() {
                    let start = (end.ceil() as u16 + 1).min(head);
                    let line = "─".repeat(usize::from(head - start));
                    pen.words((start, r), &format!("{line}→"), (quiet, true, NOTE), right);
                } else {
                    pen.connector(r, (end + 0.6, f32::from(head) + 0.15), quiet);
                    pen.words((head, r), "→", (quiet, true, NOTE), right);
                }
            }
            let left = column_x[d];
            end = pen.chip_with_room((f32::from(left), r), node, accent, Some(left + width[d]));
        }
        r += 1;
    }
    // A row apart, so the button doesn't read as one more path of the figure.
    r += 1;
    let label = format!("Open {}", figure.source);
    pen.button(
        (x, r),
        &label,
        false,
        Hit::OpenArchitecture(figure.source.clone()),
    );
    r + 2
}

/// The paper's figures: each picture where there are pixels, else its caption and a way to
/// open it, and its caption under it either way.
fn figures(
    pen: &mut Pen,
    compass: &dyn Source,
    project: &Project,
    research: &Research,
    (x, r, right): (u16, u16, u16),
) -> u16 {
    let theme = pen.theme;
    let quiet = theme.secondary_words();
    let text = theme.text.fg;
    let mut r = r;
    pen.words((x, r), "Figures", (text, true, 100), right);
    r += 1;
    for figure in &research.architecture {
        r = architecture_figure(pen, figure, (x, r, right));
    }
    if research.figures.is_empty() && research.architecture.is_empty() {
        pen.words(
            (x, r),
            "No figures in the paper yet.",
            (quiet, false, NOTE),
            right,
        );
        return r + 1;
    }
    for (index, figure) in research.figures.iter().enumerate() {
        let caption = if figure.caption.is_empty() {
            format!("Figure {}", index + 1)
        } else {
            format!("Figure {} · {}", index + 1, figure.caption)
        };
        let Some(path) = &figure.path else {
            r += pen.para((x, r), &caption, (text, 100), right);
            let missing = format!(
                "No picture found for {} in paper/: looked for it as named, and with .png, \
                 .pdf and .jpg.",
                figure.named
            );
            r += pen.para((x, r), &missing, (quiet, NOTE), right);
            r += 1;
            continue;
        };
        let picture = compass
            .picture(&project.root.join(path))
            .filter(|_| !pen.cells());
        match picture {
            Some(picture) => {
                let room = f32::from(right - x);
                let scale = (room / picture.width).min(1.0);
                let (wide, tall) = (picture.width * scale, picture.height * scale);
                let rows = tall.ceil() as u16;
                let on = pen.spot(
                    (x, r),
                    (wide.ceil() as u16, rows),
                    Hit::OpenAt(path.clone(), None),
                );
                let first = f32::from(pen.area.y) + f32::from(r) - f32::from(pen.top);
                let area = pen.area;
                let border = if on { theme.accent } else { theme.border };
                if let Some(grid) = pen.grid.as_deref_mut() {
                    let clip = Bounds::cells(
                        f32::from(area.x),
                        f32::from(area.y),
                        f32::from(area.w),
                        f32::from(area.h),
                    );
                    let bounds = Bounds::cells(f32::from(x), first, wide, tall);
                    grid.paint.push(Paint::Image {
                        bounds,
                        clip,
                        bitmap: picture.bitmap.clone(),
                        color: text,
                    });
                    // Its frame only while all of it is in view: a panel isn't clipped, and
                    // one cut by the pane's foot ran on over the bar under it.
                    let whole =
                        first >= f32::from(area.y) && first + tall <= f32::from(area.bottom());
                    if whole {
                        grid.panel(bounds, 0, None, Some(border));
                    }
                }
                r += rows;
                r += pen.para((x, r), &caption, (text, 95), right);
            }
            None => {
                r += pen.para((x, r), &caption, (text, 95), right);
                pen.words((x, r), path, (quiet, false, 85), right);
                r += 1;
                pen.button((x, r), "Open", false, Hit::OpenAt(path.clone(), None));
                r += 1;
            }
        }
        r += 1;
    }
    r
}

// Runs

/// Keep both ends of a result name when the status column leaves too little room.
fn run_label<'a>(
    name: &'a str,
    columns: u16,
    font: Font,
    measure: &dyn Measure,
) -> std::borrow::Cow<'a, str> {
    use unicode_segmentation::UnicodeSegmentation;
    use unicode_width::UnicodeWidthStr;

    let fits = |text: &str| {
        text.width() <= usize::from(columns) && measure.width(text, font) <= f32::from(columns)
    };
    if fits(name) {
        return name.into();
    }
    if !fits("…") {
        return "".into();
    }
    let mut letters = name.grapheme_indices(true);
    let (mut prefix, mut suffix) = (0, name.len());
    let mut shown = "…".to_string();
    let mut take_front = true;
    loop {
        if take_front {
            let Some((at, letter)) = letters.next() else {
                break;
            };
            prefix = at + letter.len();
        } else {
            let Some((at, _)) = letters.next_back() else {
                break;
            };
            suffix = at;
        }
        let candidate = format!(
            "{}…{}",
            name[..prefix].trim_end(),
            name[suffix..].trim_start()
        );
        if !fits(&candidate) {
            break;
        }
        shown = candidate;
        take_front = !take_front;
    }
    shown.into()
}

/// Who holds a metric's best final value, the published rows first: its name, and the
/// value.
fn best_owner<'a>(
    research: &'a cellix_wire::compass::Research,
    metric: &'a str,
) -> Option<(&'a str, f64)> {
    let best = research.best(metric)?;
    research
        .reference
        .iter()
        .find_map(|r| (r.metrics.get(metric) == Some(&best)).then_some((r.name.as_str(), best)))
        .or_else(|| {
            research
                .runs
                .iter()
                .filter(|r| r.completed())
                .find_map(|r| {
                    (r.metrics.get(metric) == Some(&best)).then_some((r.name.as_str(), best))
                })
        })
}

/// A run's name, by its folder.
fn run_name<'a>(project: &'a Project, folder: &'a str) -> &'a str {
    project
        .research
        .as_ref()
        .and_then(|research| research.runs.iter().find(|run| run.folder == folder))
        .map_or("", |run| run.name.as_str())
}

/// A picked run's history, as the app read it, by its folder.
fn picked_history<'a>(
    page: &'a Page,
    folder: &Option<String>,
) -> Option<&'a cellix_wire::compass::RunHistory> {
    folder
        .as_ref()
        .and_then(|folder| page.runs.history.get(folder))
        .map(|(_, history)| history)
}

/// The chart's two runs: the picked run's history and the pinned one's, each with its
/// folder, so the legend and the readout name the runs themselves.
fn chart_histories(
    page: &Page,
) -> (
    Option<&cellix_wire::compass::RunHistory>,
    Option<(&str, &cellix_wire::compass::RunHistory)>,
) {
    let picked = picked_history(page, &page.runs.run);
    let pinned = page.runs.pinned.as_deref().and_then(|folder| {
        page.runs
            .history
            .get(folder)
            .map(|(_, history)| (folder, history))
    });
    (picked, pinned)
}

/// A run's view, as W&B's workspace charts a run: the rows on the left (or above, where the
/// page is narrow), a metric's chips, and the chart of the picked run, step by step, with a
/// second pinned on the same axes. The pointer on the chart says the exact sample it's over.
fn runs(pen: &mut Pen, page: &Page, project: &Project, (x, r, right): (u16, u16, u16)) -> u16 {
    let mut r = r;
    let theme = pen.theme;
    let quiet = theme.secondary_words();
    let text = theme.text.fg;
    let Some(research) = &project.research else {
        return r;
    };
    let reference_len = research.reference.len();
    let research_runs = &research.runs;
    let count = reference_len + research_runs.len();
    if count == 0 {
        r += pen.para(
            (x, r),
            "No results yet. Each run writes runs/<name>/results.json and, as it trains, \
             runs/<name>/history.jsonl: a sample a line, {\"step\": 40, \"metrics\": \
             {\"val/loss\": 0.31}}, whose charts stand here.",
            (quiet, NOTE),
            right,
        );
        return r;
    }
    // A plain line on where the charted runs stand, since a chart isn't always read at
    // a glance: the picked run leads in its line's colour, the pinned one follows in
    // its own, each clause starting with the chart's own metric, then the run's final
    // numbers against the best. The pieces wrap at their own ends, never cutting a
    // metric in two.
    let (picked, pinned) = chart_histories(page);
    if let Some((run, history)) = page.runs.run.as_deref().and_then(|folder| {
        project
            .research
            .as_ref()
            .and_then(|research| research.runs.iter().find(|run| run.folder == folder))
            .zip(picked)
    }) {
        let mut pieces: Vec<(Rgb, bool, String)> = Vec::new();
        // A series' clause: its trend between its first and last sample, or the one
        // sample it has, never a "holds" over a single point.
        let clause = |series: &cellix_wire::compass::Series,
                      pieces: &mut Vec<(Rgb, bool, String)>| {
            match (series.points.first(), series.points.last()) {
                (Some((_, first)), Some((_, last))) if series.points.len() > 1 => {
                    let trend = if last < first {
                        "falls"
                    } else if last > first {
                        "rises"
                    } else {
                        "holds"
                    };
                    pieces.push((
                        text,
                        false,
                        format!(
                            " {} {} {} → {}",
                            series.metric,
                            trend,
                            trim_number(*first),
                            trim_number(*last)
                        ),
                    ));
                }
                (Some((_, value)), _) => {
                    pieces.push((
                        text,
                        false,
                        format!(" {} {}", series.metric, trim_number(*value)),
                    ));
                }
                (None, _) => {}
            }
        };
        if unicode_width::UnicodeWidthStr::width(run.name.as_str()) + 2 >= usize::from(right - x) {
            r += pen.para((x, r), &run.name, (theme.accent, 100), right);
        } else {
            pieces.push((theme.accent, true, format!("{}:", run.name)));
        }
        // The chart's own metric leads; then one more of the run's series, at most. A
        // run with no steps says the view's own words, never an empty metric's.
        let mut said_series: Vec<&str> = Vec::new();
        if history.series.is_empty() {
            pieces.push((text, false, " no step history".to_string()));
        } else {
            match history.metric(&page.runs.metric) {
                Some(series) => {
                    said_series.push(&series.metric);
                    clause(series, &mut pieces);
                }
                None => {
                    pieces.push((text, false, format!(" no {} steps", page.runs.metric)));
                }
            }
        }
        for series in history
            .series
            .iter()
            .filter(|series| series.metric != page.runs.metric)
        {
            if said_series.len() >= 2 {
                break;
            }
            said_series.push(&series.metric);
            clause(series, &mut pieces);
        }
        if let (Some((pinned_folder, pinned_history)), Some(research)) = (pinned, &project.research)
            && let Some(pinned_run) = research.runs.iter().find(|run| run.folder == pinned_folder)
        {
            pieces.push((theme.string, true, format!(" {}:", pinned_run.name)));
            match pinned_history.metric(&page.runs.metric) {
                Some(series) => clause(series, &mut pieces),
                None => {
                    pieces.push((text, false, format!(" no {} steps", page.runs.metric)));
                }
            }
        }
        // The run's numbers, against the best: the direction by the metric's own rule,
        // so a going run ahead of the best is never said to be behind it.
        if let Some(research) = &project.research
            && (run.going() || run.completed())
        {
            struct Gap {
                metric: String,
                value: f64,
                word: &'static str,
                owner: String,
                best: f64,
            }
            let mut behind: Vec<Gap> = Vec::new();
            let mut bests: Vec<(&String, f64)> = Vec::new();
            // The charted metric's own final number stands first, however the table
            // orders the columns.
            let mut columns: Vec<&String> = research.columns.iter().collect();
            if let Some(at) = columns
                .iter()
                .position(|metric| **metric == page.runs.metric)
            {
                let metric = columns.remove(at);
                columns.insert(0, metric);
            }
            for metric in columns {
                if behind.len() + bests.len() >= 3 {
                    break;
                }
                let Some(value) = run.metrics.get(metric) else {
                    continue;
                };
                let Some((owner, best)) = best_owner(research, metric) else {
                    continue;
                };
                if *value == best && run.completed() {
                    bests.push((metric, *value));
                } else {
                    let better = if lower_is_better(metric) {
                        *value < best
                    } else {
                        *value > best
                    };
                    behind.push(Gap {
                        metric: metric.clone(),
                        value: *value,
                        word: if *value == best {
                            "level with"
                        } else if better {
                            "ahead of"
                        } else {
                            "behind"
                        },
                        owner: owner.to_string(),
                        best,
                    });
                }
            }
            if !bests.is_empty() || !behind.is_empty() {
                let label = if run.going() { " numbers:" } else { " finals:" };
                pieces.push((text, false, label.to_string()));
            }
            // The charted metric's own comparison, best or behind, leads the rest.
            let selected = page.runs.metric.as_str();
            if let Some(at) = bests.iter().position(|(metric, _)| *metric == selected) {
                let (metric, value) = bests.remove(at);
                pieces.push((
                    text,
                    false,
                    format!(" {} {} best", metric, trim_number(value)),
                ));
            } else if let Some(at) = behind.iter().position(|gap| gap.metric == selected) {
                let gap = behind.remove(at);
                let of = if gap.owner.ends_with('s') { "'" } else { "'s" };
                pieces.push((
                    quiet,
                    false,
                    format!(
                        " {} {} {} {}{} {}",
                        gap.metric,
                        trim_number(gap.value),
                        gap.word,
                        gap.owner,
                        of,
                        trim_number(gap.best)
                    ),
                ));
            }
            for (metric, value) in bests {
                pieces.push((
                    text,
                    false,
                    format!(" {} {} best", metric, trim_number(value)),
                ));
            }
            if !behind.is_empty() {
                // The owner said once when every gap is the same run's, in the same
                // direction.
                let one = behind.first().is_some_and(|first| {
                    behind
                        .iter()
                        .all(|gap| gap.word == first.word && gap.owner == first.owner)
                });
                if one && behind.len() > 1 {
                    let first = &behind[0];
                    let of = if first.owner.ends_with('s') {
                        "'"
                    } else {
                        "'s"
                    };
                    pieces.push((
                        quiet,
                        false,
                        format!(
                            " {} metrics {} {}{}:",
                            behind.len(),
                            first.word,
                            first.owner,
                            of
                        ),
                    ));
                    for gap in &behind {
                        pieces.push((
                            quiet,
                            false,
                            format!(
                                " {} {} vs {}",
                                gap.metric,
                                trim_number(gap.value),
                                trim_number(gap.best)
                            ),
                        ));
                    }
                } else {
                    for gap in &behind {
                        let of = if gap.owner.ends_with('s') { "'" } else { "'s" };
                        pieces.push((
                            quiet,
                            false,
                            format!(
                                " {} {} {} {}{} {}",
                                gap.metric,
                                trim_number(gap.value),
                                gap.word,
                                gap.owner,
                                of,
                                trim_number(gap.best)
                            ),
                        ));
                    }
                }
            }
        }
        if run.going() {
            pieces.push((quiet, false, " so far".to_string()));
        }
        // Laid out piece by piece, wrapping at the pieces' own ends, two rows at most;
        // what still won't fit is said as a count, never cut.
        let mut row = r;
        let mut ink_at = f32::from(x);
        let mut cell_at = x;
        let mut skipped = 0;
        for (index, (colour, bold, words)) in pieces.into_iter().enumerate() {
            let cells = unicode_width::UnicodeWidthStr::width(words.as_str()) as u16;
            // The second row keeps room for the "+N more" tail, so the tail always
            // says itself whole; a clause that lands there is re-checked against it.
            let room: u16 = if row > r { 10 } else { 0 };
            let fits = index == 0 || cell_at + cells + room <= right;
            if !fits {
                if row == r {
                    row += 1;
                    ink_at = f32::from(x);
                    cell_at = x;
                    if cell_at + cells + 10 > right {
                        skipped += 1;
                        continue;
                    }
                } else {
                    skipped += 1;
                    continue;
                }
            }
            (ink_at, cell_at) = pen.say((ink_at, cell_at), row, &words, (colour, bold, 100), right);
        }
        if skipped > 0 {
            let words = format!(" +{skipped} more");
            pen.say((ink_at, cell_at), row, &words, (quiet, false, 100), right);
        }
        r = row + 2;
    }
    let beside = x + LIST_WIDE <= right.saturating_sub(CHART_LEAST);
    let list = if beside { x + LIST_WIDE } else { right };
    let chart_x = if beside { list + 2 } else { x };
    // The list: each row's name, how it stands, and a fixed action column at the end,
    // so a Pin appearing never moves the row's other words.
    let action_room: u16 = 7;
    let top = r;
    let mut at = r;
    let selected = match &page.runs.run {
        Some(folder) => research_runs
            .iter()
            .position(|run| run.folder == *folder)
            .map(|i| reference_len + i),
        None => page
            .runs
            .reference
            .as_ref()
            .and_then(|row| research.reference.iter().position(|p| p == row)),
    };
    let capacity = usize::from(if beside {
        pen.area.h.saturating_sub(12).clamp(6, 16)
    } else {
        (pen.area.h / 6).clamp(5, 8)
    });
    let last_start = count.saturating_sub(capacity);
    let first = page
        .runs
        .top
        .unwrap_or_else(|| selected.unwrap_or(0).saturating_sub(capacity / 2))
        .min(last_start);
    let end = (first + capacity).min(count);
    if last_start > 0 {
        pen.spot(
            (x, top),
            (list - x, (end - first) as u16 + 3),
            Hit::RunList { first, last_start },
        );
        let back = pen.button_width("Previous");
        if first > 0 {
            pen.button(
                (x, at),
                "Previous",
                false,
                Hit::RunPage(first.saturating_sub(capacity)),
            );
        }
        let next = pen.button_width("Next");
        if end < count {
            pen.button(
                (list - next, at),
                "Next",
                false,
                Hit::RunPage((first + capacity).min(last_start)),
            );
        }
        pen.words(
            (x + back + 1, at),
            &format!("{}–{} of {}", first + 1, end, count),
            (quiet, false, NOTE),
            list.saturating_sub(next + 1),
        );
        at += 1;
    }
    for index in first..end {
        let run = index
            .checked_sub(reference_len)
            .and_then(|i| research_runs.get(i));
        let name = match (run, research.reference.get(index)) {
            (Some(run), _) => &run.name,
            (None, Some(reference)) => &reference.name,
            (None, None) => continue,
        };
        // The published rows and the runs told apart, as the table does, so a row
        // without steps is never mistaken for one with them.
        if index == first || index == reference_len {
            let words = if index < reference_len {
                "FROM THE PAPERS"
            } else {
                "YOUR RUNS"
            };
            pen.words((x, at), words, (quiet, false, 80), list);
            at += 1;
        }
        // A pick or a pin is a run; None never matches a published row.
        let lit = selected == Some(index);
        let pinned = page
            .runs
            .pinned
            .as_deref()
            .is_some_and(|pin| run.is_some_and(|run| run.folder == pin));
        let on = pen.spot((x, at), (list - x, 1), Hit::RunPick(index, first));
        if lit {
            // The pick's wash, the blue at 16% over the sheet as the results table has
            // it; the hover stays the fainter white.
            pen.band(
                (x, at),
                (list - x, 1),
                crate::theme::mix(pen.ground, theme.accent, 0.16),
            );
        } else if on {
            pen.band((x, at), (list - x, 1), theme.row_hover);
        }
        let state_right = list.saturating_sub(action_room + 1);
        // A mark gutter on every row keeps one name edge; a pinned row carries the
        // pinned line's mark, in that line's colour.
        if pinned {
            pen.words((x, at), "◆", (theme.string, false, NOTE), x + 2);
        }
        let name_x = x + 2;
        let state = run.map_or_else(|| "Published".to_string(), run_state);
        let chip = run.is_some_and(|run| run.going());
        let width = if chip {
            pen.chip_wide(&state)
        } else {
            pen.measure.width(
                &state,
                Font {
                    size: NOTE,
                    ..Font::default()
                },
            )
        };
        let state_width = width
            .ceil()
            .max(state.chars().count() as f32 + if chip { 2.0 } else { 0.0 })
            as u16;
        let show_state = state_right.saturating_sub(name_x) > state_width + 4;
        let name_end = if show_state {
            state_right - state_width - 1
        } else {
            state_right
        };
        let font = Font {
            bold: lit,
            size: NOTE,
            ..Font::default()
        };
        let label = run_label(name, name_end.saturating_sub(name_x), font, pen.measure);
        pen.words(
            (name_x, at),
            &label,
            (
                if lit {
                    theme.accent
                } else if on {
                    text
                } else {
                    quiet
                },
                lit,
                NOTE,
            ),
            name_end,
        );
        if show_state && chip {
            pen.chip_with_room(
                (f32::from(state_right - state_width), at),
                &state,
                theme.keyword,
                Some(state_right),
            );
        } else if show_state {
            pen.words_right((state_right, at), &state, (quiet, NOTE));
        }
        // A published row has no steps, so it's never offered a Pin; a pinned one
        // keeps its Unpin, so a stray pin can always be let go.
        if (on && !lit && index >= reference_len) || pinned {
            let pin = if pinned { "Unpin" } else { "Pin" };
            let pin_cell = list.saturating_sub(action_room);
            pen.spot((pin_cell, at), (list - pin_cell, 1), Hit::RunPin(index));
            pen.words((pin_cell, at), pin, (text, false, NOTE), list);
        }
        at += 1;
    }
    // The metric chips: the picked run's series, and the pinned's own names too. They
    // are buttons, the picked one filled, and wrap onto rows of their own.
    let metrics: Vec<&String> = picked
        .map(|history| history.series.iter().map(|series| &series.metric).collect())
        .unwrap_or_default();
    let no_history = picked.is_none_or(|h| h.is_empty());
    let chart_r = if beside { top } else { at + 1 };
    let mut chip_row = chart_r;
    let mut chip_at = chart_x;
    for metric in metrics {
        let chosen = page.runs.metric == *metric;
        let wide = pen.button_width(metric);
        if chip_at > chart_x && chip_at + wide > right {
            chip_at = chart_x;
            chip_row += 1;
        }
        pen.button(
            (chip_at, chip_row),
            metric,
            chosen,
            Hit::RunMetric(metric.clone()),
        );
        chip_at += wide + 1;
    }
    // The row after the chips names the chart's lines in their colours, and says the
    // chart's top value at its far end, over the plot.
    let legend_row = chip_row + 1;
    if !no_history {
        let mut ink_at = f32::from(chart_x);
        let mut cell_at = chart_x;
        if let Some(folder) = page.runs.run.as_deref() {
            let name = run_name(project, folder);
            (ink_at, cell_at) = pen.say(
                (ink_at, cell_at),
                legend_row,
                name,
                (theme.accent, false, NOTE),
                right,
            );
        }
        if let Some((pinned_folder, _)) = pinned
            && let Some(name) = {
                let name = run_name(project, pinned_folder);
                (!name.is_empty()).then_some(name)
            }
        {
            ink_at += 1.0;
            cell_at += 1;
            (ink_at, cell_at) = pen.say(
                (ink_at, cell_at),
                legend_row,
                "·",
                (quiet, false, NOTE),
                right,
            );
            ink_at += 1.0;
            cell_at += 1;
            pen.say(
                (ink_at, cell_at),
                legend_row,
                name,
                (theme.string, false, NOTE),
                right,
            );
        }
        // The series' most, said where the plot's top is, so the axis isn't guessed.
        let picked_hi = picked
            .and_then(|h| h.metric(&page.runs.metric))
            .map(|series| {
                series
                    .points
                    .iter()
                    .map(|(_, v)| *v)
                    .fold(f64::NEG_INFINITY, f64::max)
            });
        let pinned_hi = pinned.and_then(|(_, h)| {
            h.metric(&page.runs.metric).map(|series| {
                series
                    .points
                    .iter()
                    .map(|(_, v)| *v)
                    .fold(f64::NEG_INFINITY, f64::max)
            })
        });
        let hi = picked_hi
            .into_iter()
            .chain(pinned_hi)
            .fold(f64::NEG_INFINITY, f64::max);
        if hi.is_finite() {
            pen.words_right((right, legend_row + 1), &trim_number(hi), (quiet, NOTE));
        }
    }
    let chart_top = legend_row + 2;
    if beside {
        // The list fills the left; the chart the right, the two apart by a faint line
        // down their rows, followed with the page as it scrolls.
        let divider_top = f32::from(pen.y_loose(top));
        let divider_bottom = f32::from(pen.y_loose(chart_top + CHART_TALL + 4));
        if let Some(grid) = pen.grid.as_deref_mut() {
            grid.hairline(
                Bounds::cells(
                    f32::from(chart_x - 2),
                    divider_top,
                    0.0,
                    (divider_bottom - divider_top).max(1.0),
                ),
                theme.guide,
            );
        }
    }
    if no_history {
        let mut detail = chart_r;
        if let Some(reference) = selected.and_then(|i| research.reference.get(i)) {
            detail += pen.para((chart_x, detail), &reference.name, (text, 105), right);
            if !reference.source.is_empty() {
                detail += pen.para((chart_x, detail), &reference.source, (quiet, NOTE), right);
            }
            if let Some(dataset) = &reference.dataset {
                detail += pen.para((chart_x, detail), dataset, (quiet, NOTE), right);
            }
            for (metric, value) in &reference.metrics {
                detail += pen.para(
                    (chart_x, detail),
                    &format!("{metric} {value}"),
                    (text, NOTE),
                    right,
                );
            }
            detail += pen.para(
                (chart_x, detail),
                "Published values from runs/reference.json.",
                (quiet, NOTE),
                right,
            );
            detail += pen.para(
                (chart_x, detail),
                "No step history recorded.",
                (quiet, NOTE),
                right,
            );
            if !research_runs.is_empty() {
                detail += pen.para(
                    (chart_x, detail),
                    "Pick a run to chart its history.",
                    (quiet, NOTE),
                    right,
                );
            }
        } else {
            detail += pen.para(
                (chart_x, detail),
                if page.runs.too_large {
                    "Too many samples to chart here."
                } else {
                    "No step history recorded: this row's numbers stand in results.json alone."
                },
                (quiet, NOTE),
                right,
            );
        }
        pen.shown = Some((chart_r, detail));
        return at.max(detail + 1);
    }
    pen.shown = Some((chart_r, chart_top + CHART_TALL + 3));
    let pointed = chart(pen, page, (chart_x, chart_top, right));
    // The exact sample under the pointer, and the pinned run's value at the same step:
    // the readout, at body size, its numbers bold and the pinned words in their line's
    // colour.
    let sample = pointed.or_else(|| hovered_sample(page));
    let read_row = chart_top + CHART_TALL + 2;
    let mut ink_at = f32::from(chart_x);
    let mut cell_at = chart_x;
    if let (Some(history), Some(step)) = (picked, sample)
        && let Some((at_step, value)) = history
            .metric(&page.runs.metric)
            .and_then(|series| series.points.get(step))
    {
        (ink_at, cell_at) = pen.say(
            (ink_at, cell_at),
            read_row,
            &format!("Step {} · {} ", trim_number(*at_step), page.runs.metric),
            (quiet, false, 100),
            right,
        );
        (ink_at, cell_at) = pen.say(
            (ink_at, cell_at),
            read_row,
            &trim_number(*value),
            (text, true, 100),
            right,
        );
    }
    if let Some((pinned_folder, history)) = pinned
        && let Some(sample) = sample
    {
        let name = run_name(project, pinned_folder);
        let primary_step = picked
            .and_then(|h| h.metric(&page.runs.metric))
            .and_then(|series| series.points.get(sample))
            .map(|(step, _)| *step);
        let (words, value) = match primary_step.and_then(|step| {
            history
                .metric(&page.runs.metric)
                .and_then(|series| series.points.iter().find(|(s, _)| *s == step))
        }) {
            // The pinned run's value at the picked run's step, said once, since
            // the step is the primary's; a run without that step says so rather than
            // inventing one.
            Some((_, value)) => (format!("{name} "), Some(trim_number(*value))),
            None => (format!("{name}: no value at this step"), None),
        };
        if cell_at > chart_x {
            ink_at += 1.0;
            cell_at += 1;
            (ink_at, cell_at) =
                pen.say((ink_at, cell_at), read_row, "·", (quiet, false, 100), right);
            ink_at += 1.0;
            cell_at += 1;
        }
        (ink_at, cell_at) = pen.say(
            (ink_at, cell_at),
            read_row,
            &words,
            (theme.string, false, 100),
            right,
        );
        if let Some(value) = value {
            pen.say(
                (ink_at, cell_at),
                read_row,
                &value,
                (theme.string, true, 100),
                right,
            );
        }
    }
    // What the keys do here, so the chart never has to be guessed.
    pen.words(
        (chart_x, chart_top + CHART_TALL + 3),
        "← → a sample  ·  ↑ ↓ the ends  ·  Tab the next run",
        (quiet, false, NOTE),
        right,
    );
    at.max(chart_top + CHART_TALL + 4)
}

/// How many columns the list takes, and the least the chart gets.
const LIST_WIDE: u16 = 42;
const CHART_LEAST: u16 = 44;
/// The chart's rows, its frame's included.
const CHART_TALL: u16 = 12;

/// The sample the pointer is on, by its place in the picked run's series: the pointer's,
/// or the last one, as W&B's chart reads the latest until the pointer says otherwise.
/// The read sample, by its place in the picked run's series: the held step's point,
/// or the last one, as W&B's chart reads the latest until the pointer says otherwise.
fn hovered_sample(page: &Page) -> Option<usize> {
    let history = picked_history(page, &page.runs.run)?;
    let series = history.metric(&page.runs.metric)?;
    let last = series.points.len().saturating_sub(1);
    Some(
        page.runs
            .step
            .and_then(|step| nearest(series, step))
            .unwrap_or(last),
    )
}

/// A number as a chart says it: no more places than it needs, and never fewer than it
/// has: 100 stays 100, and 0 stays 0.
fn trim_number(number: f64) -> String {
    let said = format!("{number}");
    if said.contains('.') {
        let trimmed = said.trim_end_matches('0').trim_end_matches('.');
        if trimmed != "-0" && !trimmed.is_empty() {
            return trimmed.to_string();
        }
    }
    said
}

/// Draws the picked run's chart, step along the bottom, the metric up the side, and the
/// pinned run's on the same axes in its own colour. The pointer's column stands under the
/// nearest sample.
fn chart(pen: &mut Pen, page: &Page, (x, top, right): (u16, u16, u16)) -> Option<usize> {
    let theme = pen.theme;
    let quiet = theme.secondary_words();
    let (picked, pinned) = chart_histories(page);
    let history = picked?;
    let series = history.metric(&page.runs.metric)?;
    // Both runs' extents, so the pinned one stands on the picked one's axes.
    let mut lo = f64::INFINITY;
    let mut hi = f64::NEG_INFINITY;
    let mut first_step = f64::INFINITY;
    let mut last_step = f64::NEG_INFINITY;
    for history in [Some(history), pinned.map(|(_, h)| h)]
        .into_iter()
        .flatten()
    {
        if let Some(s) = history.metric(&page.runs.metric) {
            for (step, value) in &s.points {
                lo = lo.min(*value);
                hi = hi.max(*value);
                first_step = first_step.min(*step);
                last_step = last_step.max(*step);
            }
        }
    }
    if !lo.is_finite() {
        return None;
    }
    // Only a degenerate range is expanded: a real one keeps its own scale, so its ends
    // say the truth and the pointer's place maps back the same way.
    let span = if hi > lo { hi - lo } else { 1e-6 };
    let step_span = if last_step > first_step {
        last_step - first_step
    } else {
        1.0
    };
    let height = f32::from(CHART_TALL);
    let width = f32::from(right.saturating_sub(x).max(4));
    // The chart's rows on the screen: the plot's own origin, wherever the page has
    // scrolled it, signed and unclamped, so its geometry never moves with the scroll.
    let screen_top = (pen.area.y as i32 + i32::from(top) - i32::from(pen.top)) as f32;
    let area_top = f32::from(pen.area.y);
    let area_bottom = f32::from(pen.area.bottom());
    // The part of the plot the page shows; nothing outside it is drawn.
    let shown_top = screen_top.max(area_top);
    let shown_bottom = (screen_top + height).min(area_bottom);
    let baseline = screen_top + height;
    if shown_bottom > shown_top
        && let Some(grid) = pen.grid.as_deref_mut()
    {
        // The frame a step up from the page's hairlines; the gridlines at the
        // page's own, so an empty plot isn't a ladder.
        let frame = crate::theme::mix(theme.sidebar.fg, theme.sidebar.bg, 0.5);
        for y in [screen_top, baseline] {
            if (area_top..=area_bottom).contains(&y) {
                grid.hairline(Bounds::cells(x as f32, y, width, 0.0), frame);
            }
        }
        for part in 1..4 {
            let y = screen_top + height * part as f32 / 4.0;
            if (area_top..=area_bottom).contains(&y) {
                grid.hairline(Bounds::cells(x as f32, y, width, 0.0), theme.guide);
            }
        }
    }
    let y_of = |value: f64| -> f32 { screen_top + height * (1.0 - ((value - lo) / span) as f32) };
    // The plot's columns stand half a cell in from its edges, so the end samples are
    // seen whole.
    let x_of = |step: f64| -> f32 {
        x as f32 + 0.5 + (width - 1.0) * ((step - first_step) / step_span) as f32
    };
    // Each run's line, in its own colour; the picked one full, the pinned one faint. The
    // samples bucket into the chart's columns, each column keeping its least and most, so
    // a short spike survives the narrowest grid, and a line never paints as the filled
    // wedge two corners would bound.
    // Each run's line, in its own colour, the picked one the accent, the pinned one the
    // keywords' violet, both full-strength. Consecutive samples join through every
    // column between them, each column keeping the least and most the line reaches in
    // it, so a line is a line however sparse or steep, and a short spike survives the
    // narrowest grid.
    let buckets = |points: &[(f64, f64)], cols: usize| -> Vec<(f64, f64)> {
        let mut buckets = vec![(f64::INFINITY, f64::NEG_INFINITY); cols];
        let col_of = |step: f64| -> usize {
            (((step - first_step) / step_span) * (cols - 1) as f64).round() as usize
        };
        for pair in points.windows(2) {
            let (s0, v0) = pair[0];
            let (s1, v1) = pair[1];
            let c0 = col_of(s0).min(cols - 1);
            let c1 = col_of(s1).min(cols - 1);
            if c0 == c1 {
                let bucket = &mut buckets[c0];
                bucket.0 = bucket.0.min(v0.min(v1));
                bucket.1 = bucket.1.max(v0.max(v1));
                continue;
            }
            for (col, bucket) in buckets
                .iter_mut()
                .enumerate()
                .take(c0.max(c1) + 1)
                .skip(c0.min(c1))
            {
                // The value where the segment crosses the column's middle.
                let t = (col as f64 - c0 as f64) / (c1 as f64 - c0 as f64);
                let v = v0 + (v1 - v0) * t;
                bucket.0 = bucket.0.min(v);
                bucket.1 = bucket.1.max(v);
            }
        }
        for (step, value) in points {
            let bucket = &mut buckets[col_of(*step).min(cols - 1)];
            bucket.0 = bucket.0.min(*value);
            bucket.1 = bucket.1.max(*value);
        }
        buckets
    };
    if pen.cells() {
        // The cell tier fills each of the chart's own columns between the least and most
        // of its samples.
        let cols = (right - x).max(1) as usize;
        let fill =
            |grid: &mut Grid, points: &[(f64, f64)], glyph: &str, colour: Rgb, ground: Style| {
                for (col, (least, most)) in buckets(points, cols).into_iter().enumerate() {
                    if !most.is_finite() {
                        continue;
                    }
                    let style = Style {
                        fg: colour,
                        painted: true,
                        ..ground
                    };
                    // The rows the bucket's span touches, quantized the same way at
                    // both ends so even a sliver of a row still lands, and clipped to
                    // the plot and to the page.
                    // The rows the bucket's span touches, quantized the same way at
                    // both ends so even a sliver of a row still lands, intersected with
                    // the plot's shown rows.
                    let plot_first = screen_top as i32;
                    let plot_last = screen_top as i32 + i32::from(CHART_TALL) - 1;
                    // Into the plot's rows first, then into the page's: the bounds stay
                    // signed through the empty check, so a plot just above the viewport
                    // writes nothing, not into the header.
                    let first_row = (y_of(most).floor() as i32).clamp(plot_first, plot_last);
                    let last_row = (y_of(least).ceil() as i32).clamp(plot_first, plot_last);
                    let first_row = first_row.max(i32::from(pen.area.y));
                    let last_row = last_row.min(i32::from(pen.area.bottom()) - 1);
                    if last_row < first_row {
                        continue;
                    }
                    for row in first_row as u16..=last_row as u16 {
                        grid.put_str(x + col as u16, row, glyph, style, x + col as u16 + 1);
                    }
                }
            };
        let ground = pen.style(theme.accent, false);
        if let Some(grid) = pen.grid.as_deref_mut() {
            fill(grid, &series.points, "█", theme.accent, ground);
        }
        if let Some((_, pinned_history)) = pinned
            && let Some(pinned_series) = pinned_history.metric(&page.runs.metric)
        {
            let ground = pen.style(theme.string, false);
            if let Some(grid) = pen.grid.as_deref_mut() {
                fill(grid, &pinned_series.points, "▒", theme.string, ground);
            }
        }
    } else if let Some(grid) = pen.grid.as_deref_mut() {
        // The pixel tier draws a strip a column, eight strips a cell, each from the
        // column's least to its most: about a pixel wide, so the line stays a line
        // however steep the slope.
        let strips = |grid: &mut Grid, points: &[(f64, f64)], colour: cellix_render::Rgb| {
            let cols = (right - x).saturating_mul(8).max(8) as usize;
            let strip = (width - 1.0) / cols as f32;
            for (col, (least, most)) in buckets(points, cols).into_iter().enumerate() {
                if !most.is_finite() {
                    continue;
                }
                // The strip in the plot's own space, at least a point's height so an
                // interpolated column is still seen; then the part the page shows.
                let plot_bottom = screen_top + height - 0.04;
                let top_y = y_of(most).min(plot_bottom - 0.16);
                let bottom_y = y_of(least).max(top_y + 0.16).min(plot_bottom);
                let seen_top = top_y.max(shown_top - 0.2);
                let seen_bottom = bottom_y.min(shown_bottom);
                if seen_bottom <= seen_top {
                    continue;
                }
                grid.panel(
                    Bounds::cells(
                        x as f32 + 0.5 + strip * col as f32,
                        seen_top,
                        strip.max(0.1),
                        seen_bottom - seen_top,
                    ),
                    0,
                    Some(colour),
                    None,
                );
            }
        };
        strips(grid, &series.points, theme.accent);
        if let Some((_, pinned_history)) = pinned
            && let Some(pinned_series) = pinned_history.metric(&page.runs.metric)
        {
            strips(grid, &pinned_series.points, theme.string);
        }
        // A series with a few samples gets a mark at each point, so a single point is
        // seen, and the pinned one's samples are told from the picked one's.
        let marks = |grid: &mut Grid, points: &[(f64, f64)], colour: cellix_render::Rgb| {
            if (points.len() as u16) <= (right - x) * 2 {
                for (step, value) in points {
                    let (hx, hy) = (x_of(*step), y_of(*value));
                    // A mark outside the shown plot is left out, not pinned to its
                    // edge.
                    if hy < shown_top + 0.08 || hy > shown_bottom - 0.08 {
                        continue;
                    }
                    grid.panel(
                        Bounds::cells(hx - 0.08, hy - 0.08, 0.16, 0.16),
                        4,
                        Some(colour),
                        None,
                    );
                }
            }
        };
        marks(grid, &series.points, theme.accent);
        if let Some((_, pinned_history)) = pinned
            && let Some(pinned_series) = pinned_history.metric(&page.runs.metric)
        {
            marks(grid, &pinned_series.points, theme.string);
        }
    }
    // The pointer's column, quietly, on the sample nearest it; the keys' held step's
    // column too. Without either, the readout still says the last sample, but no cursor
    // stands.
    let pointed = pen.hover.and_then(|(hx, hy)| {
        (f32::from(hy) >= shown_top && f32::from(hy) <= shown_bottom && hx >= x && hx <= right)
            .then(|| {
                // The pointer's place maps back through the plot's own transform, so a
                // press and a hover say the same sample.
                let along = (f32::from(hx.saturating_sub(x)) - 0.5) / (width - 1.0);
                let step = first_step + step_span * f64::from(along.clamp(0.0, 1.0));
                nearest(series, step)
            })
            .flatten()
    });
    let cursor = pointed
        .or_else(|| page.runs.step.and_then(|step| nearest(series, step)))
        .filter(|h| *h < series.points.len());
    if let (Some(grid), Some((step, value))) = (
        pen.grid.as_deref_mut(),
        cursor.and_then(|h| series.points.get(h)),
    ) {
        let hx = x_of(*step);
        if shown_bottom > shown_top {
            grid.hairline(
                Bounds::cells(hx, shown_top, 0.0, shown_bottom - shown_top),
                crate::theme::mix(theme.accent, theme.sidebar.bg, 0.55),
            );
        }
        // The read sample's mark stands on the line, so the cursor never hides it;
        // outside the shown plot it isn't drawn.
        let hy = y_of(*value);
        if hy >= shown_top + 0.08 && hy <= shown_bottom - 0.08 {
            grid.panel(
                Bounds::cells(hx - 0.08, hy - 0.08, 0.16, 0.16),
                4,
                Some(theme.accent),
                None,
            );
        }
    }
    // The axes: the least said at the baseline's end, the steps under it, each at its
    // own edge.
    pen.words_right((right, top + CHART_TALL), &trim_number(lo), (quiet, NOTE));
    pen.words(
        (x, top + CHART_TALL + 1),
        &format!("Step {}", trim_number(first_step)),
        (quiet, false, NOTE),
        right,
    );
    pen.words_right(
        (right, top + CHART_TALL + 1),
        &format!("Step {}", trim_number(last_step)),
        (quiet, NOTE),
    );
    cursor
        .or_else(|| Some(series.points.len().saturating_sub(1)))
        .filter(|h| *h < series.points.len())
}

/// The sample nearest `step`, by its step, among a series sorted by step.
pub fn nearest(series: &cellix_wire::compass::Series, step: f64) -> Option<usize> {
    let at = series.points.partition_point(|(s, _)| *s < step);
    match (
        series.points.get(at),
        at.checked_sub(1).and_then(|b| series.points.get(b)),
    ) {
        (Some(after), Some(before)) => {
            if (after.0 - step).abs() <= (before.0 - step).abs() {
                Some(at)
            } else {
                Some(at - 1)
            }
        }
        (Some(_), None) => Some(at),
        (None, Some(_)) => Some(at - 1),
        (None, None) => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A chart's numbers keep what they have: integers stay whole, 0 stays 0.
    #[test]
    fn a_charts_numbers_keep_their_places_and_their_zeros() {
        assert_eq!(trim_number(100.0), "100");
        assert_eq!(trim_number(0.0), "0");
        assert_eq!(trim_number(0.65), "0.65");
        assert_eq!(trim_number(1.5), "1.5");
    }

    #[test]
    fn dates_read_as_a_day_and_a_month() {
        // 2 December 2026, at noon.
        let at = 20_789 * DAY + DAY / 2;
        assert_eq!(date_words(at), "2 Dec");
        assert_eq!(when_words(at, at + 3_600_000), "today");
        assert_eq!(when_words(at, at + DAY), "yesterday");
        assert_eq!(when_words(at, at + 3 * DAY), "2 Dec");
        assert_eq!(date_words(0), "1 Jan");
    }
}
