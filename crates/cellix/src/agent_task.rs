//! The Task page: one piece of agent work as a timeline you can step through and act on. Its
//! plan with every version and how it was answered, each prompt with when and which agent,
//! what each turn changed, the tests run during it and the comments made on it. What a task is
//! comes from `cellix_review::tasks`; this only shows it.

use std::cell::Cell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::Receiver;
use std::time::SystemTime;

use cellix_agent::{AgentEvent, AgentState};
use cellix_render::{Bounds, Font, Grid, Icon, Measure, Paint, Rect, Style};
use cellix_review::tasks::{
    self, DecisionStep, Event, Outcome, PlanStep, Step, Task, TestStep, TurnStep,
};
use cellix_review::{Thread, changed_between, changed_since, numstat, numstat_between};
use unicode_width::UnicodeWidthStr;

use crate::measures::BUTTON_GAP;
use crate::theme::Theme;

/// Below this the timeline and the step can't stand side by side, so the page shows the step
/// with arrows to the others.
const NARROW: u16 = 76;
const TIMELINE_MIN: u16 = 34;
const TIMELINE_MAX: u16 = 50;
/// Rows a step takes in the timeline: two of text and one of air.
const STEP_ROWS: u16 = 3;
/// Leave room for the selected step even when a task was given a very long name.
const TITLE_ROWS: usize = 3;
/// How far over the columns the header's rule stands, in rows, and so how far short of the
/// page's foot the line between the columns stops.
const RULE_GAP: f32 = 0.7;
/// The buttons that step through a narrow page's steps: their letter on cells, and the icon
/// drawn where there are pictures.
const PREVIOUS: (&str, Icon) = ("◂", Icon::ChevronLeft);
const NEXT: (&str, Icon) = ("▸", Icon::ChevronRight);
/// Lines of a prompt shown before the rest is cut.
const PROMPT_LINES: usize = 6;
const SMALL: u8 = 85;
const RADIUS: u8 = 20;

/// What a click on the page lands on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Hit {
    Step(usize),
    /// The arrow after the name, which lists the other tasks.
    Switch(u16),
    ReviewAll,
    ReviewTurn,
    /// Takes back what the chosen turn wrote, and keeps what came after.
    UndoTurn,
    /// Puts the whole tree back to before the chosen turn, later turns with it.
    UndoFromHere,
    /// A file the turn changed, to review in it.
    File(PathBuf),
    /// A test run of the turn, by its place in the turn.
    Test(usize),
    Thread(u32),
    Approve,
    SendBack,
    OpenPlan,
    ComparePlan,
    Previous,
    Next,
    /// The agent's transcript, as a page.
    Transcript,
}

/// One file a turn changed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Changed {
    pub path: PathBuf,
    pub status: char,
    pub added: usize,
    pub removed: usize,
}

/// What the page needs from the rest of the app to draw and to be clicked.
pub struct Context<'a> {
    pub threads: &'a [Thread],
    pub running: &'a [AgentEvent],
    /// The plan Cellix is holding for an agent, which Approve and Send Back answer.
    pub pending_plan: Option<&'a Path>,
    /// How wide text is drawn, so a cut ends in "…" where the room really runs out.
    pub measure: &'a dyn Measure,
}

/// A session's prompts in order, by the name they'd give a task, with the context before and
/// after where the transcript says it.
type Prompts = Vec<(String, Option<(u64, u64)>)>;

/// The Task page, which stands where the file would.
pub struct TaskPage {
    root: PathBuf,
    pub tasks: Vec<Task>,
    /// The task in view, by index into `tasks`.
    pub shown: usize,
    /// The step chosen in it.
    pub step: usize,
    /// The first step in view in the timeline.
    top: usize,
    /// Rows the step's side is scrolled by.
    detail_top: usize,
    /// When the log was read.
    seen: Option<SystemTime>,
    /// What each turn changed, by `turn_key`, read off the main thread.
    changes: HashMap<String, Vec<Changed>>,
    reading: Option<Receiver<HashMap<String, Vec<Changed>>>>,
    /// Each session's prompts with how full the context was across each, from its transcript.
    contexts: HashMap<String, Prompts>,
    reading_context: Option<Receiver<(String, Prompts)>>,
    hover: Cell<Option<(u16, u16)>>,
}

/// The key a turn's changes are kept under.
/// A task's name wrapped to `room` columns, by what the words paint and by their letters:
/// a pixel measure can give a line fewer columns than it has letters, and the cells then
/// drop the line's tail.
fn wrap_name(
    name: &str,
    room: u16,
    font: Font,
    measure: &dyn cellix_render::Measure,
) -> Vec<String> {
    let room = usize::from(room.max(1));
    let mut lines: Vec<String> = Vec::new();
    let mut line = String::new();
    for word in name.split_whitespace() {
        let joined = if line.is_empty() {
            word.to_string()
        } else {
            format!("{line} {word}")
        };
        let fits = joined.chars().count() <= room && measure.width(&joined, font) <= room as f32;
        if fits {
            line = joined;
            continue;
        }
        if !line.is_empty() {
            lines.push(std::mem::take(&mut line));
        }
        line = word.to_string();
    }
    if !line.is_empty() || lines.is_empty() {
        lines.push(line);
    }
    // Two lines are balanced: the greedy wrap filled the first and could leave one word
    // alone on the second, with half the band unused beside it. The split whose longer line
    // is the shortest keeps both readable (the ui-expert, 28 November).
    if lines.len() == 2 {
        let words: Vec<&str> = name.split_whitespace().collect();
        let mut best: Option<(f32, Vec<String>)> = None;
        for cut in 1..words.len() {
            let (a, b) = (words[..cut].join(" "), words[cut..].join(" "));
            let (wide_a, wide_b) = (measure.width(&a, font), measure.width(&b, font));
            if wide_a > room as f32 || wide_b > room as f32 {
                continue;
            }
            let worst = wide_a.max(wide_b);
            if best.as_ref().is_none_or(|(held, _)| worst < *held) {
                best = Some((worst, vec![a, b]));
            }
        }
        if let Some((_, even)) = best {
            lines = even;
        }
    }
    lines
}

fn turn_key(turn: &TurnStep) -> String {
    format!(
        "{}..{}",
        turn.commit.as_deref().unwrap_or(""),
        turn.until.as_deref().unwrap_or("now")
    )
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

/// A time of day as the clock shows it here, or the day for one before today.
pub fn clock(ms: u64) -> String {
    let (day, minutes) = local(ms / 1000);
    let (today, _) = local(tasks::now() / 1000);
    if day == today {
        format!("{:02}:{:02}", minutes / 60, minutes % 60)
    } else {
        let (month, date) = day;
        format!("{date} {}", MONTHS[month as usize % 12])
    }
}

/// A moment in full, as a to-do's dialog says when it was made: "1 Dec 2026, 14:05", in the
/// local time.
pub fn date_time(ms: u64) -> String {
    let (year, (month, date), minutes) = local_year(ms / 1000);
    let month = MONTHS[month as usize % 12];
    format!(
        "{date} {month} {year}, {:02}:{:02}",
        minutes / 60,
        minutes % 60
    )
}

const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

/// The local month, day and minute of the day for a time in seconds.
fn local(seconds: u64) -> ((u32, u32), u32) {
    let (_, day, minutes) = local_year(seconds);
    (day, minutes)
}

/// The local year, month and day, and minute of the day, for a time in seconds.
#[cfg(unix)]
fn local_year(seconds: u64) -> (i32, (u32, u32), u32) {
    let time = libc::time_t::try_from(seconds).unwrap_or_default();
    // SAFETY: `localtime_r` writes only into `parts`, which lives for the call.
    let mut parts: libc::tm = unsafe { std::mem::zeroed() };
    unsafe { libc::localtime_r(&time, &mut parts) };
    let minutes = (parts.tm_hour * 60 + parts.tm_min) as u32;
    let day = (parts.tm_mon as u32, parts.tm_mday as u32);
    (parts.tm_year + 1900, day, minutes)
}

/// Without the local zone, UTC, from the days since 1970 (Howard Hinnant's `civil_from_days`).
#[cfg(not(unix))]
fn local_year(seconds: u64) -> (i32, (u32, u32), u32) {
    let days = (seconds / 86_400) as i64 + 719_468;
    let minutes = ((seconds % 86_400) / 60) as u32;
    let era = days.div_euclid(146_097);
    let of_era = days.rem_euclid(146_097);
    let year_of_era = (of_era - of_era / 1460 + of_era / 36_524 - of_era / 146_096) / 365;
    let of_year = of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let shifted = (5 * of_year + 2) / 153;
    let date = (of_year - (153 * shifted + 2) / 5 + 1) as u32;
    let month = if shifted < 10 {
        shifted + 2
    } else {
        shifted - 10
    } as u32;
    let year = year_of_era + era * 400 + i64::from(month < 2);
    (year as i32, (month, date), minutes)
}

/// How long something took, said briefly.
fn took(ms: u64) -> String {
    let seconds = ms / 1000;
    match seconds {
        0..60 => format!("{seconds}s"),
        60..3600 => format!("{}m {:02}s", seconds / 60, seconds % 60),
        _ => format!("{}h {:02}m", seconds / 3600, seconds % 3600 / 60),
    }
}

/// Words broken into lines `width` cells wide as they're drawn: measured where there are
/// pixels, so proportional words fill the room, and counted in cells where every letter is
/// one.
fn measured(text: &str, width: usize, context: &Context) -> Vec<String> {
    if context.measure.in_cells() {
        return wrap(text, width);
    }
    let mut lines = crate::threads::wrap(text, width.max(8) as f32, context.measure);
    while lines.last().is_some_and(String::is_empty) {
        lines.pop();
    }
    lines
}

/// A plan's lines with no empty one straight under a heading: its words belong to what it
/// heads, so it stands nearer that than what's over it. With the empty line it stood two
/// rows from the paragraph over it and two from the list it heads.
fn under_headings(lines: Vec<String>) -> Vec<String> {
    let heading = |line: &str| {
        let bare = line.trim_start_matches('#');
        bare.len() < line.len() && bare.starts_with(' ')
    };
    let mut kept: Vec<String> = Vec::with_capacity(lines.len());
    for line in lines {
        let after_heading = kept.last().is_some_and(|l| heading(l));
        if line.trim().is_empty() && after_heading {
            continue;
        }
        kept.push(line);
    }
    kept
}

/// Words broken into lines of at most `width` cells. A word longer than a line goes on in the
/// next: cut, a long address lost its end.
fn wrap(text: &str, width: usize) -> Vec<String> {
    let width = width.max(8);
    let mut lines = Vec::new();
    for paragraph in text.lines() {
        let mut line = String::new();
        for word in paragraph.split_whitespace().flat_map(|w| pieces(w, width)) {
            if !line.is_empty() && line.width() + 1 + word.width() > width {
                lines.push(std::mem::take(&mut line));
            }
            if !line.is_empty() {
                line.push(' ');
            }
            line.push_str(&word);
        }
        lines.push(line);
    }
    while lines.last().is_some_and(String::is_empty) {
        lines.pop();
    }
    lines
}

/// `word` in pieces no wider than `width` cells, broken between letters.
fn pieces(word: &str, width: usize) -> Vec<String> {
    use unicode_width::UnicodeWidthChar;
    let mut out = vec![String::new()];
    for letter in word.chars() {
        let last = out.last().map_or(0, |piece| piece.width());
        if last > 0 && last + letter.width().unwrap_or(0) > width {
            out.push(String::new());
        }
        if let Some(piece) = out.last_mut() {
            piece.push(letter);
        }
    }
    out
}

/// Text cut to fit `room`, as `width` measures it, ending in "…" where it was cut, so
/// nothing stops mid-letter.
pub(crate) fn fit(text: &str, room: f32, width: impl Fn(&str) -> f32) -> std::borrow::Cow<'_, str> {
    if width(text) <= room {
        return std::borrow::Cow::Borrowed(text);
    }
    let mut cut: String = text.to_string();
    while !cut.is_empty() && width(&format!("{}…", cut.trim_end())) > room {
        cut.pop();
    }
    let cut = cut.trim_end();
    if cut.is_empty() {
        return std::borrow::Cow::Owned(String::new());
    }
    std::borrow::Cow::Owned(format!("{cut}…"))
}

/// One row on the step's side.
enum Line<'a> {
    Gap,
    Heading(String),
    Prompt(String),
    /// A note from the reviewer, as on a plan sent back.
    Said(String),
    Text(String),
    Dim(String),
    File(&'a Changed),
    Test(usize, &'a TestStep),
    Thread(&'a Thread),
    /// The reviewer's answer to a rewrite proposed in the comment above it.
    Decision(&'a DecisionStep),
}

struct Header {
    title: Vec<String>,
    title_right: u16,
    buttons: Vec<(u16, &'static str, Hit)>,
    /// The actions stand on a row under the title, not beside it.
    actions_own_row: bool,
    status: Option<(String, Style)>,
    status_on_own_row: bool,
    metadata: Vec<String>,
}

impl Header {
    fn rows(&self) -> u16 {
        self.title.len() as u16 + u16::from(self.status_on_own_row) + self.metadata.len() as u16 + 1
    }
}

/// Draws while it lays out, or only lays out when there's no grid, so a click always lands
/// on what was drawn.
struct Pen<'g> {
    grid: Option<&'g mut Grid>,
    measure: &'g dyn Measure,
    hover: Option<(u16, u16)>,
    spots: Vec<(Rect, Hit)>,
}

impl Pen<'_> {
    fn hovered(&self, rect: Rect) -> bool {
        self.hover.is_some_and(|(x, y)| rect.contains(x, y))
    }

    /// Writes a label, and gives the column after it.
    fn label(&mut self, x: u16, y: u16, text: &str, style: Style, max_x: u16) -> u16 {
        self.label_sized(x, y, text, style, max_x, 100)
    }

    fn label_sized(
        &mut self,
        x: u16,
        y: u16,
        text: &str,
        style: Style,
        max_x: u16,
        size: u8,
    ) -> u16 {
        let font = Font {
            bold: style.bold,
            size,
            ..Font::default()
        };
        let text = fit(text, max_x.saturating_sub(x) as f32, |t| {
            self.measure.width(t, font)
        });
        match self.grid.as_deref_mut() {
            Some(grid) => grid.label_at(x as f32, x, y, &text, style, max_x, size),
            None => x.saturating_add(text.width() as u16).min(max_x),
        }
    }

    fn label_right(&mut self, right: u16, y: u16, text: &str, style: Style) {
        if let Some(grid) = self.grid.as_deref_mut() {
            grid.label_right(right, y, text, style, SMALL);
        }
    }

    /// A button whose right edge is at `right`, giving the column it starts at.
    fn button(
        &mut self,
        right: u16,
        y: u16,
        label: &str,
        primary: bool,
        theme: &Theme,
        hit: Hit,
    ) -> u16 {
        let cells = crate::measures::button_cells(label, self.measure);
        let x = right.saturating_sub(cells.width() as u16);
        let spot = Rect::new(x, y, cells.width() as u16, 1);
        let hovered = self.hovered(spot);
        if let Some(grid) = self.grid.as_deref_mut() {
            // The one quiet fill every button on the sheet has.
            let (fill, fg) = if primary {
                (theme.button, theme.button_text)
            } else {
                (theme.quiet_button(theme.text.bg), theme.text.fg)
            };
            let fill = if hovered {
                theme.quiet_button(fill)
            } else {
                fill
            };
            let style = Style { fg, ..theme.text };
            grid.button(x, y, &cells, label, fill, style);
        }
        self.spots.push((spot, hit));
        x
    }

    /// A quiet button that steps along: where there are pictures its chevron is an icon of
    /// an icon's size in its middle, where the arrow, a letter of the button's words, was
    /// 8 px across a 68 px chip and stood low in it. On cells it's the letter.
    fn arrow(
        &mut self,
        right: u16,
        y: u16,
        (glyph, icon): (&str, Icon),
        live: bool,
        theme: &Theme,
        hit: Hit,
    ) -> u16 {
        let x = self.button(right, y, glyph, false, theme, hit);
        let measure = self.measure;
        // At the first or last step there's nowhere to go: the mark is quiet then. The
        // disabled ink, not the status words' colour: in light the two were 7 RGB apart and
        // the end read as live (the ui-expert, 28 November).
        let colour = if live { theme.text.fg } else { theme.disabled };
        if !measure.in_cells()
            && !live
            && let Some(grid) = self.grid.as_deref_mut()
        {
            let cells = crate::measures::button_cells(glyph, measure).width() as u16;
            let dim = Style {
                fg: colour,
                ..theme.text
            };
            grid.put_str(x, y, glyph, dim, x + cells);
        }
        let Some(grid) = self.grid.as_deref_mut().filter(|_| !measure.in_cells()) else {
            return x;
        };
        // The letter's paint gives way to the icon.
        let letter = grid.paint.iter_mut().rev().find_map(|p| match p {
            Paint::Text { text, .. } if text == glyph => Some(text),
            _ => None,
        });
        if let Some(text) = letter {
            text.clear();
        }
        let cells = crate::measures::button_cells(glyph, measure).width() as f32;
        let middle = f32::from(x) + cells / 2.0;
        let tall = cellix_render::GLYPH;
        let across = tall * crate::measures::rows_to_columns(measure);
        grid.paint.push(Paint::Icon {
            bounds: Bounds::cells(
                middle - across / 2.0,
                f32::from(y) + (1.0 - tall) / 2.0,
                across,
                tall,
            ),
            icon,
            color: colour,
        });
        x
    }

    /// A row that can be clicked, washed when the pointer is on it or it's chosen.
    fn row(&mut self, rect: Rect, chosen: bool, theme: &Theme, hit: Hit) {
        let hovered = self.hovered(rect);
        if let Some(grid) = self.grid.as_deref_mut()
            && (chosen || hovered)
        {
            let fill = if chosen {
                theme.row_active
            } else {
                theme.row_hover
            };
            let style = Style {
                bg: fill,
                ..theme.text
            };
            grid.fill(rect, style);
            grid.panel(Bounds::inset(rect, 0.0, 0.0), 0, Some(theme.text.bg), None);
            grid.panel(Bounds::inset(rect, 0.3, 0.06), RADIUS, Some(fill), None);
        }
        self.spots.push((rect, hit));
    }
}

impl TaskPage {
    pub fn new(root: PathBuf) -> Self {
        let mut page = Self {
            root,
            tasks: Vec::new(),
            shown: 0,
            step: 0,
            top: 0,
            detail_top: 0,
            seen: None,
            changes: HashMap::new(),
            reading: None,
            contexts: HashMap::new(),
            reading_context: None,
            hover: Cell::new(None),
        };
        page.reload();
        page.show_latest();
        page
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Reads the log again, keeping the task and step in view where they still are.
    pub fn reload(&mut self) {
        let keep = self.task().map(|t| (t.id.clone(), self.step));
        self.seen = tasks::changed(&self.root);
        self.tasks = tasks::tasks(&tasks::load(&self.root), tasks::plan_title);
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
        if tasks::changed(&self.root) != self.seen {
            self.reload();
            changed = true;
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

    /// How full the context was as a turn began and as it ended, where the transcript says.
    /// Prompts such as "continue" or "yes" come again and again, so a turn is matched to the
    /// transcript's by its words and by which time in the session those words were said: the
    /// third "continue" logged is the transcript's third "continue".
    pub fn context_of(&self, task: &Task, turn: &TurnStep) -> Option<(u64, u64)> {
        let name = tasks::name_from(&turn.text);
        let said_before = self
            .tasks
            .iter()
            .filter(|t| t.session == task.session)
            .flat_map(|t| &t.steps)
            .filter(|step| match step {
                Step::Turn(other) => other.at < turn.at && tasks::name_from(&other.text) == name,
                Step::Plan(_) => false,
            })
            .count();
        self.contexts
            .get(&task.session)?
            .iter()
            .filter(|(prompt, _)| *prompt == name)
            .nth(said_before)?
            .1
    }

    /// Whether a read of the changes is still out.
    pub fn is_reading(&self) -> bool {
        self.reading.is_some()
    }

    /// Shows the task worked on last, at what needs the reviewer: a waiting plan, or else
    /// its latest step.
    pub fn show_latest(&mut self) {
        let latest = (0..self.tasks.len()).max_by_key(|&i| self.tasks[i].latest());
        if let Some(index) = latest {
            self.show_task(index);
        }
    }

    pub fn show_task(&mut self, index: usize) {
        let Some(task) = self.tasks.get(index) else {
            return;
        };
        self.shown = index;
        let waiting = task
            .steps
            .iter()
            .rposition(|s| matches!(s, Step::Plan(p) if p.outcome == Outcome::Waiting));
        self.step = waiting.unwrap_or(task.steps.len().saturating_sub(1));
        // From the start: the timeline scrolls itself to keep the chosen step in view.
        self.top = 0;
        self.detail_top = 0;
        self.read_context_later();
    }

    pub fn task(&self) -> Option<&Task> {
        self.tasks.get(self.shown)
    }

    pub fn chosen(&self) -> Option<&Step> {
        self.task()?.steps.get(self.step)
    }

    pub fn chosen_turn(&self) -> Option<&TurnStep> {
        match self.chosen()? {
            Step::Turn(turn) => Some(turn),
            Step::Plan(_) => None,
        }
    }

    pub fn chosen_plan(&self) -> Option<&PlanStep> {
        match self.chosen()? {
            Step::Plan(plan) => Some(plan),
            Step::Turn(_) => None,
        }
    }

    /// How many turns of the task come after the chosen one.
    pub fn turns_after(&self) -> usize {
        let Some(turn) = self.chosen_turn() else {
            return 0;
        };
        self.task()
            .map_or(0, |t| t.turns().filter(|o| o.at > turn.at).count())
    }

    /// Other sessions' turns in the project since the chosen turn began, by agent: undoing
    /// it puts the whole tree back, so their work goes too.
    pub fn others_after(&self) -> Vec<(String, usize)> {
        let (Some(turn), Some(task)) = (self.chosen_turn(), self.task()) else {
            return Vec::new();
        };
        let mut counts: Vec<(String, usize)> = Vec::new();
        let later = self
            .tasks
            .iter()
            .filter(|other| other.session != task.session)
            .flat_map(|other| {
                other
                    .turns()
                    .filter(|t| t.at > turn.at)
                    .map(|_| &other.agent)
            });
        for agent in later {
            match counts.iter_mut().find(|(name, _)| name == agent) {
                Some((_, count)) => *count += 1,
                None => counts.push((agent.clone(), 1)),
            }
        }
        counts
    }

    pub fn choose(&mut self, step: usize) {
        if self.task().is_some_and(|t| step < t.steps.len()) {
            self.step = step;
            self.detail_top = 0;
            if step < self.top {
                self.top = step;
            }
        }
    }

    /// Moves to the step before or after.
    pub fn step_by(&mut self, delta: isize) {
        let count = self.task().map_or(0, |t| t.steps.len());
        if count == 0 {
            return;
        }
        let step = (self.step as isize + delta).clamp(0, count as isize - 1) as usize;
        self.choose(step);
    }

    /// The first turn of the task, where reviewing all of it starts.
    pub fn first_commit(&self) -> Option<String> {
        self.task()?.turns().find_map(|t| t.commit.clone())
    }

    /// Where the chosen version of a plan is.
    pub fn plan_path(&self, task: &Task, plan: &PlanStep) -> Option<PathBuf> {
        let same: Vec<&PlanStep> = task.plans().filter(|p| p.file == plan.file).collect();
        let index = same.iter().position(|p| p.at == plan.at)?;
        tasks::plan_versions(task, plan).get(index).cloned()
    }

    /// The event that starts a new task at the chosen turn, unless it starts one already.
    pub fn split_here(&self) -> Option<Event> {
        let (task, turn) = (self.task()?, self.chosen_turn()?);
        (turn.number > 1).then(|| Event::Split {
            at: turn.at,
            session: task.session.clone(),
        })
    }

    /// The event that names the task in view.
    pub fn rename(&self, name: &str) -> Option<Event> {
        let name = name.trim();
        let task = self.task()?.id.clone();
        (!name.is_empty()).then(|| Event::Rename {
            at: tasks::now(),
            task,
            name: name.to_string(),
        })
    }

    /// What a turn changed, once read.
    pub fn changes_of(&self, turn: &TurnStep) -> Option<&Vec<Changed>> {
        self.changes.get(&turn_key(turn))
    }

    /// Its columns, for Find: each one's place in `area`, how far it's scrolled and the
    /// furthest it goes. The step's side has no end of its own, so it's given `rows`.
    pub fn scrolling(
        &self,
        area: Rect,
        rows: usize,
        context: &Context,
        theme: &Theme,
    ) -> Vec<(Rect, usize, usize)> {
        let (header, steps) = self.task().map_or((0, 0), |task| {
            (
                self.header(area, task, context, theme).rows(),
                task.steps.len(),
            )
        });
        let (timeline, detail) = Self::columns(area, header);
        let mut parts = Vec::new();
        if let Some(timeline) = timeline {
            parts.push((timeline, self.top, steps.saturating_sub(1)));
        }
        parts.push((detail, self.detail_top, rows));
        parts
    }

    /// Scrolls one of those columns to `top`.
    pub fn scroll_to(&mut self, area: Rect, part: usize, top: usize) {
        if area.w >= NARROW && part == 0 {
            self.top = top;
        } else {
            self.detail_top = top;
        }
    }

    pub fn scroll_by(&mut self, area: Rect, x: u16, delta: isize) {
        let (timeline, _) = Self::columns(area, 0);
        if timeline.is_some_and(|t| x < t.right()) {
            let count = self.task().map_or(0, |t| t.steps.len());
            self.top =
                (self.top as isize + delta).clamp(0, count.saturating_sub(1) as isize) as usize;
        } else {
            self.detail_top = (self.detail_top as isize + delta).max(0) as usize;
        }
    }

    /// The timeline's column, if there's room for one, and the step's.
    fn columns(area: Rect, header: u16) -> (Option<Rect>, Rect) {
        let top = area.y + header.min(area.h);
        let height = area.bottom().saturating_sub(top);
        if area.w < NARROW {
            return (None, Rect::new(area.x, top, area.w, height));
        }
        let width = (area.w * 2 / 5).clamp(TIMELINE_MIN, TIMELINE_MAX);
        let timeline = Rect::new(area.x, top, width, height);
        let detail = Rect::new(
            area.x + width + 1,
            top,
            area.w.saturating_sub(width + 1),
            height,
        );
        (Some(timeline), detail)
    }

    pub fn hit(&self, area: Rect, x: u16, y: u16, context: &Context, theme: &Theme) -> Option<Hit> {
        let mut pen = Pen {
            grid: None,
            measure: context.measure,
            hover: None,
            spots: Vec::new(),
        };
        self.walk(&mut pen, area, context, theme);
        pen.spots
            .into_iter()
            .rev()
            .find(|(rect, _)| rect.contains(x, y))
            .map(|(_, hit)| hit)
    }

    pub fn draw(
        &self,
        grid: &mut Grid,
        area: Rect,
        hover: Option<(u16, u16)>,
        context: &Context,
        theme: &Theme,
    ) {
        self.hover.set(hover);
        grid.fill(area, theme.text);
        let mut pen = Pen {
            grid: Some(grid),
            measure: context.measure,
            hover,
            spots: Vec::new(),
        };
        self.walk(&mut pen, area, context, theme);
    }

    fn walk(&self, pen: &mut Pen, area: Rect, context: &Context, theme: &Theme) {
        if area.h == 0 {
            return;
        }
        let Some(task) = self.task() else {
            self.walk_empty(pen, area, theme);
            return;
        };
        let header = self.header(area, task, context, theme);
        self.walk_header(pen, area, &header, theme);
        let (timeline, detail) = Self::columns(area, header.rows());
        if detail.h == 0 {
            return;
        }
        if let Some(timeline) = timeline {
            self.walk_timeline(pen, timeline, task, context, theme);
            if let Some(grid) = pen.grid.as_deref_mut() {
                // A hairline, stopping as far short of the page's foot as it starts under
                // the header's rule. Its cells' bar is the cell tier's alone: drawn in
                // pixels too, beside the hairline, the two were a line 4 px wide, and it ran
                // on into the foot.
                let line = Bounds::cells(
                    timeline.right() as f32 + 0.5,
                    detail.y as f32,
                    0.0,
                    detail.h as f32 - RULE_GAP,
                );
                grid.hairline(line, theme.border);
                for y in detail.y..detail.bottom() {
                    let style = Style {
                        fg: theme.border,
                        painted: true,
                        ..theme.text
                    };
                    grid.put_str(timeline.right(), y, "│", style, timeline.right() + 1);
                }
            }
        }
        self.walk_detail(pen, detail, timeline.is_none(), task, context, theme);
    }

    fn walk_empty(&self, pen: &mut Pen, area: Rect, theme: &Theme) {
        let mid = area.y + area.h / 2;
        let heading = Style {
            bold: true,
            fg: theme.heading,
            ..theme.text
        };
        let dim = Style {
            fg: theme.status.fg,
            ..theme.text
        };
        let title = "No agent work in this folder yet";
        let x = area.x + area.w.saturating_sub(title.width() as u16) / 2;
        pen.label(x, mid.saturating_sub(2), title, heading, area.right());
        let words = "A task starts with your first prompt to an agent, and a new one with each \
                     plan after an approved one. Its plan, turns, tests and comments gather here.";
        let width = area.w.saturating_sub(8).min(72) as usize;
        for (i, line) in wrap(words, width).iter().enumerate() {
            let x = area.x + area.w.saturating_sub(line.width() as u16) / 2;
            pen.label(x, mid + i as u16, line, dim, area.right());
        }
    }

    fn status(&self, task: &Task, context: &Context, theme: &Theme) -> Option<(String, Style)> {
        let style = |fg| Style { fg, ..theme.text };
        if task.waiting_plan().is_some() {
            return Some(("● Plan waiting for you".to_string(), style(theme.attention)));
        }
        let newest = self
            .tasks
            .iter()
            .filter(|t| t.session == task.session)
            .max_by_key(|t| t.started())
            .is_some_and(|t| t.id == task.id);
        let event = context
            .running
            .iter()
            .find(|e| e.session == task.session && !task.session.is_empty());
        match (newest, event.map(|e| e.state)) {
            (true, Some(AgentState::Working)) => {
                let turn = task.turns().count();
                Some((format!("● Working on turn {turn}"), style(theme.accent)))
            }
            (true, Some(AgentState::NeedsYou)) => {
                Some(("● Needs you".to_string(), style(theme.attention)))
            }
            _ => None,
        }
    }

    fn header(&self, area: Rect, task: &Task, context: &Context, theme: &Theme) -> Header {
        let measure = context.measure;
        let left = area.x + 2;
        let right = area.right().saturating_sub(2);
        // The actions are always there: beside the title when there's room for both, and on
        // a row of their own under it when the page is narrow, rather than vanishing.
        let mut actions = Vec::new();
        for (show, label, hit) in [
            (
                self.first_commit().is_some(),
                "Review All Changes",
                Hit::ReviewAll,
            ),
            (!task.session.is_empty(), "Open Transcript", Hit::Transcript),
        ] {
            if show {
                let width = crate::measures::button_cells(label, measure).width() as u16;
                actions.push((label, hit, width));
            }
        }
        let actions_width: u16 = actions
            .iter()
            .map(|(_, _, width)| *width + BUTTON_GAP)
            .sum::<u16>()
            .saturating_sub(BUTTON_GAP);
        let switch_room = if self.tasks.len() > 1 { 3 } else { 0 };
        let own_row =
            area.w < NARROW || actions_width + 16 > right.saturating_sub(left + switch_room);
        let mut buttons = Vec::new();
        let mut title_edge = right;
        if own_row {
            // From the same right edge, on the row the title's lines leave next.
            for (label, hit, width) in &actions {
                buttons.push((title_edge, *label, hit.clone()));
                title_edge = title_edge.saturating_sub(width + BUTTON_GAP);
            }
            title_edge = right;
        } else {
            for (label, hit, width) in &actions {
                buttons.push((title_edge, *label, hit.clone()));
                title_edge = title_edge.saturating_sub(width + BUTTON_GAP);
            }
        }
        let title_right = title_edge.saturating_sub(switch_room);
        let title_font = Font {
            bold: true,
            ..Font::default()
        };
        let mut title = wrap_name(
            &task.name,
            title_right.saturating_sub(left),
            title_font,
            measure,
        );
        if title.is_empty() {
            title.push(String::new());
        } else if title.len() > TITLE_ROWS {
            let rest = title.split_off(TITLE_ROWS - 1).join(" ");
            title.push(rest);
        }
        let status = self.status(task, context, theme);
        let status_edge = if own_row { title_right } else { title_edge };
        let status_on_own_row = status.as_ref().is_some_and(|(text, _)| {
            let name = title.first().map_or("", String::as_str);
            let title_width = measure
                .width(name, title_font)
                .ceil()
                .max(name.width() as f32);
            let status_width = measure.width(
                text,
                Font {
                    size: SMALL,
                    ..Font::default()
                },
            );
            title.len() > 1
                || title_width + switch_room as f32 + 2.0 + status_width
                    > status_edge.saturating_sub(left) as f32
        });

        let turns = task.turns().count();
        let tests: usize = task.turns().map(|t| t.tests.len()).sum();
        let mut meta = vec![task.agent.clone()];
        meta.push(format!("since {}", clock(task.started())));
        let plans = task.plans().count();
        if let Some(approved) = task
            .plans()
            .find(|p| matches!(p.outcome, Outcome::Approved(_)))
        {
            let at = approved.answered.map(clock).unwrap_or_default();
            meta.push(format!("plan v{} approved {at}", approved.version));
        } else if plans > 0 {
            meta.push(format!(
                "{plans} plan version{}",
                if plans == 1 { "" } else { "s" }
            ));
        }
        meta.push(format!("{turns} turn{}", if turns == 1 { "" } else { "s" }));
        if tests > 0 {
            meta.push(format!(
                "{tests} test run{}",
                if tests == 1 { "" } else { "s" }
            ));
        }
        // Break between metadata fields so an approval time stays with its status.
        let mut metadata: Vec<String> = Vec::new();
        let room = right.saturating_sub(left) as f32;
        for item in meta {
            if let Some(line) = metadata.last_mut() {
                let joined = format!("{line}  ·  {item}");
                // Both the paint and its cells must hold the line: a pixel measure can leave
                // letters that the cell text then drops at the sheet's edge.
                if measure.width(&joined, Font::default()) <= room
                    && joined.chars().count() <= usize::from(right.saturating_sub(left))
                {
                    *line = joined;
                    continue;
                }
            }
            metadata.push(item);
        }
        Header {
            title,
            title_right,
            buttons,
            actions_own_row: own_row,
            status,
            status_on_own_row,
            metadata,
        }
    }

    fn walk_header(&self, pen: &mut Pen, area: Rect, header: &Header, theme: &Theme) {
        let heading = Style {
            bold: true,
            fg: theme.heading,
            ..theme.text
        };
        let dim = Style {
            fg: theme.status.fg,
            ..theme.text
        };
        let left = area.x + 2;
        let right = area.right().saturating_sub(2);
        let mut y = area.y;
        let mut end = left;
        if !header.actions_own_row {
            for (right, label, hit) in &header.buttons {
                pen.button(*right, y, label, false, theme, hit.clone());
            }
        }
        for line in &header.title {
            if y >= area.bottom() {
                return;
            }
            end = pen.label(left, y, line, heading, header.title_right);
            let font = Font {
                bold: true,
                ..Font::default()
            };
            let painted_end = left.saturating_add(pen.measure.width(line, font).ceil() as u16);
            end = end.max(painted_end.min(header.title_right));
            y += 1;
        }
        if self.tasks.len() > 1 {
            let row = y.saturating_sub(1).max(area.y);
            pen.row(
                Rect::new(end + 1, row, 2, 1),
                false,
                theme,
                Hit::Switch(row),
            );
            pen.label(end + 1, row, "▾", dim, end + 3);
            end += 2;
        }
        if header.actions_own_row && !header.buttons.is_empty() {
            if y >= area.bottom() {
                return;
            }
            for (right, label, hit) in &header.buttons {
                pen.button(*right, y, label, false, theme, hit.clone());
            }
            y += 1;
        }
        if let Some((text, style)) = &header.status {
            if header.status_on_own_row {
                if y >= area.bottom() {
                    return;
                }
                pen.label_sized(left, y, text, *style, right, SMALL);
                y += 1;
            } else {
                let edge = header.title_right + if self.tasks.len() > 1 { 3 } else { 0 };
                pen.label_sized(end + 2, area.y, text, *style, edge, SMALL);
            }
        }
        for line in &header.metadata {
            if y >= area.bottom() {
                return;
            }
            pen.label(left, y, line, dim, right);
            y += 1;
        }
        if y >= area.bottom() {
            return;
        }
        if let Some(grid) = pen.grid.as_deref_mut() {
            let line = Bounds::cells(area.x as f32, (y + 1) as f32 - RULE_GAP, area.w as f32, 0.0);
            grid.hairline(line, theme.border);
        }
    }

    /// The two lines a step shows in the timeline.
    fn summary(&self, step: &Step, context: &Context) -> (String, String) {
        match step {
            Step::Plan(plan) => {
                let state = match &plan.outcome {
                    Outcome::Waiting => "waiting for you".to_string(),
                    Outcome::SentBack(_) => "sent back".to_string(),
                    Outcome::Approved(_) => {
                        format!("approved {}", plan.answered.map(clock).unwrap_or_default())
                    }
                };
                let below = match &plan.outcome {
                    Outcome::SentBack(note) if !note.trim().is_empty() => {
                        format!("You: \u{201c}{}\u{201d}", tasks::name_from(note))
                    }
                    Outcome::Approved(_) => "The turns after it follow this version".to_string(),
                    _ => String::new(),
                };
                (format!("Plan v{}  {state}", plan.version), below)
            }
            Step::Turn(turn) => {
                let mut parts = Vec::new();
                match self.changes_of(turn) {
                    Some(files) if !files.is_empty() => {
                        let added: usize = files.iter().map(|f| f.added).sum();
                        let removed: usize = files.iter().map(|f| f.removed).sum();
                        let n = files.len();
                        parts.push(format!(
                            "{n} file{} +{added} -{removed}",
                            if n == 1 { "" } else { "s" }
                        ));
                    }
                    Some(_) => parts.push("no changes".to_string()),
                    None if turn.commit.is_none() => {}
                    None => parts.push("…".to_string()),
                }
                if let Some(last) = turn.tests.last() {
                    parts.push(
                        if last.passed {
                            "tests passed"
                        } else {
                            "tests failed"
                        }
                        .to_string(),
                    );
                }
                let comments = context
                    .threads
                    .iter()
                    .filter(|t| turn.holds_thread(t.id))
                    .count();
                if comments > 0 {
                    parts.push(format!(
                        "{comments} comment{}",
                        if comments == 1 { "" } else { "s" }
                    ));
                }
                (tasks::name_from(&turn.text), parts.join(" · "))
            }
        }
    }

    fn walk_timeline(
        &self,
        pen: &mut Pen,
        column: Rect,
        task: &Task,
        context: &Context,
        theme: &Theme,
    ) {
        let dim = Style {
            fg: theme.status.fg,
            ..theme.text
        };
        let quiet = Style {
            fg: theme.gutter.fg,
            ..theme.text
        };
        let fits = (column.h.saturating_sub(1) / STEP_ROWS).max(1) as usize;
        // Keep the chosen step in view.
        let top = if self.step >= self.top + fits {
            self.step + 1 - fits
        } else {
            self.top.min(self.step)
        };
        for (index, step) in task.steps.iter().enumerate().skip(top).take(fits) {
            let y = column.y + 1 + (index - top) as u16 * STEP_ROWS;
            let rect = Rect::new(column.x + 1, y, column.w.saturating_sub(2), 2);
            let chosen = index == self.step;
            pen.row(rect, chosen, theme, Hit::Step(index));
            let bg = if chosen {
                theme.row_active
            } else if pen.hovered(rect) {
                theme.row_hover
            } else {
                theme.text.bg
            };
            let on = |style: Style| Style { bg, ..style };
            let time = clock(step.at());
            pen.label_sized(rect.x + 1, y, &time, on(quiet), rect.x + 7, SMALL);
            let (mark, color) = match step {
                Step::Plan(plan) => match plan.outcome {
                    Outcome::Waiting => ("◆", theme.attention),
                    Outcome::SentBack(_) => ("◇", theme.status.fg),
                    Outcome::Approved(_) => ("✓", theme.git_added),
                },
                Step::Turn(turn) if turn.tests_failing() => ("●", theme.error),
                Step::Turn(_) => ("●", theme.accent),
            };
            let marker = Style {
                fg: color,
                ..on(theme.text)
            };
            pen.label(rect.x + 8, y, mark, marker, rect.x + 10);
            let (title, below) = self.summary(step, context);
            let title = match step {
                Step::Turn(turn) => format!("{}  {title}", turn.number),
                Step::Plan(_) => title,
            };
            let strong = Style {
                bold: chosen,
                ..on(theme.text)
            };
            pen.label(
                rect.x + 10,
                y,
                &title,
                strong,
                rect.right().saturating_sub(1),
            );
            pen.label_sized(
                rect.x + 10,
                y + 1,
                &below,
                on(dim),
                rect.right().saturating_sub(1),
                SMALL,
            );
            // One rail from each step's mark down to the next one's.
            if index + 1 < task.steps.len()
                && let Some(grid) = pen.grid.as_deref_mut()
            {
                let rail = Style {
                    fg: theme.border,
                    ..theme.text
                };
                grid.put_str(rect.x + 8, y + 1, "│", on(rail), rect.x + 9);
                grid.put_str(rect.x + 8, y + 2, "│", rail, rect.x + 9);
                let line = Bounds::cells(rect.x as f32 + 8.5, y as f32 + 0.8, 0.0, 2.4);
                grid.hairline(line, theme.border);
            }
        }
    }

    fn lines<'a>(
        &'a self,
        task: &'a Task,
        step: &'a Step,
        width: usize,
        context: &'a Context,
    ) -> Vec<Line<'a>> {
        let mut lines = Vec::new();
        match step {
            Step::Turn(turn) => {
                // Measured as it's drawn, so a proportional font fills the box before it wraps.
                let room = width.saturating_sub(8) as f32;
                let mut prompt = crate::threads::wrap(&turn.text, room, context.measure);
                if prompt.len() > PROMPT_LINES {
                    prompt.truncate(PROMPT_LINES);
                    if let Some(last) = prompt.last_mut() {
                        last.push('…');
                    }
                }
                lines.extend(prompt.into_iter().map(Line::Prompt));
                lines.push(Line::Gap);
                match self.changes_of(turn) {
                    Some(files) => {
                        let n = files.len();
                        lines.push(Line::Heading(format!(
                            "CHANGED  {n} file{}",
                            if n == 1 { "" } else { "s" }
                        )));
                        if files.is_empty() {
                            lines.push(Line::Dim("Nothing changed in this turn.".to_string()));
                        }
                        lines.extend(files.iter().map(Line::File));
                    }
                    None if turn.commit.is_none() => {
                        lines.push(Line::Heading("CHANGED".to_string()));
                        lines.push(Line::Dim(
                            "No checkpoint: this folder isn't in git.".to_string(),
                        ));
                    }
                    None => {
                        lines.push(Line::Heading("CHANGED".to_string()));
                        lines.push(Line::Dim("Reading…".to_string()));
                    }
                }
                if !turn.tests.is_empty() {
                    lines.push(Line::Gap);
                    let n = turn.tests.len();
                    lines.push(Line::Heading(format!(
                        "TESTS  {n} run{}",
                        if n == 1 { "" } else { "s" }
                    )));
                    lines.extend(turn.tests.iter().enumerate().map(|(i, t)| Line::Test(i, t)));
                }
                let threads: Vec<&Thread> = context
                    .threads
                    .iter()
                    .filter(|t| turn.holds_thread(t.id))
                    .collect();
                if !threads.is_empty() {
                    lines.push(Line::Gap);
                    let open = threads.iter().filter(|t| !t.resolved).count();
                    lines.push(Line::Heading(format!("COMMENTS  {open} open")));
                    for thread in threads {
                        lines.push(Line::Thread(thread));
                        // What the reviewer answered, under the comment that proposed it.
                        lines.extend(
                            turn.decisions
                                .iter()
                                .filter(|d| d.thread == thread.id)
                                .map(Line::Decision),
                        );
                    }
                }
            }
            Step::Plan(plan) => {
                if let Outcome::SentBack(note) = &plan.outcome
                    && !note.trim().is_empty()
                {
                    // Measured as it's drawn: counted in cells, a proportional font wrapped at
                    // about 670 px of 1,200 and left "decide." alone on its line.
                    let room = width.saturating_sub(7);
                    lines.extend(measured(note, room, context).into_iter().map(Line::Said));
                    lines.push(Line::Gap);
                }
                match self
                    .plan_path(task, plan)
                    .and_then(|p| std::fs::read_to_string(p).ok())
                {
                    Some(text) => lines.extend(
                        under_headings(measured(&text, width, context))
                            .into_iter()
                            .map(Line::Text),
                    ),
                    None => lines.push(Line::Dim(
                        "This version is no longer on disk; it went with the agent's session."
                            .to_string(),
                    )),
                }
            }
        }
        lines
    }

    fn walk_detail(
        &self,
        pen: &mut Pen,
        column: Rect,
        narrow: bool,
        task: &Task,
        context: &Context,
        theme: &Theme,
    ) {
        let Some(step) = task.steps.get(self.step) else {
            return;
        };
        let left = column.x + 2;
        let right = column.right().saturating_sub(2);
        let heading = Style {
            bold: true,
            fg: theme.heading,
            ..theme.text
        };
        let dim = Style {
            fg: theme.status.fg,
            ..theme.text
        };
        let mut y = column.y + 1;
        if narrow {
            let place = format!("Step {} of {}", self.step + 1, task.steps.len());
            // From the page's text edge: a button, its gap, where it is, the gap, a button,
            // the words as wide as they're drawn, so they stand in the middle between the
            // two: by their cells they stood 34 px from one and 90 from the other.
            let wide = crate::measures::button_cells(PREVIOUS.0, pen.measure).width() as u16;
            let after = pen.arrow(
                left + wide,
                y,
                PREVIOUS,
                self.step > 0,
                theme,
                Hit::Previous,
            );
            let words = after + wide + BUTTON_GAP;
            let end = if pen.measure.in_cells() {
                pen.label(words, y, &place, dim, right)
            } else {
                // Its cells' end is past its painted end: the words move along by half what's
                // over, so they're as far from either button.
                let drawn = pen.measure.width(&place, Font::default());
                // The cells hold one letter each: the arrow must clear the longer of the
                // paint and the letters, or it writes over the label's tail.
                let cells = drawn.ceil().max(place.chars().count() as f32);
                let from = pen.grid.as_deref().map(Grid::painted_so_far);
                pen.label(words, y, &place, dim, right);
                if let (Some(grid), Some(from)) = (pen.grid.as_deref_mut(), from) {
                    grid.nudge_since(from, (cells - drawn) / 2.0);
                }
                words + cells as u16
            };
            let last = self.step + 1 >= task.steps.len();
            pen.arrow(end + BUTTON_GAP + wide, y, NEXT, !last, theme, Hit::Next);
            y += 2;
        }
        // The step's own title, and what can be done with it.
        let mut buttons = right;
        let title = match step {
            Step::Turn(turn) => {
                buttons = pen.button(buttons, y, "Review Turn", true, theme, Hit::ReviewTurn);
                // Undo Turn takes back this turn's own writing, whatever came after; putting
                // the whole tree back is the step menu's Undo From Here.
                if turn.commit.is_some() {
                    buttons = pen.button(
                        buttons.saturating_sub(BUTTON_GAP),
                        y,
                        "Undo Turn",
                        false,
                        theme,
                        Hit::UndoTurn,
                    );
                }
                let mut said = vec![clock(turn.at)];
                if let Some(ended) = turn.ended {
                    said.push(took(ended.saturating_sub(turn.at)));
                }
                if let Some((from, to)) = self.context_of(task, turn) {
                    let tokens = crate::transcript::tokens;
                    said.push(format!("context {} → {}", tokens(from), tokens(to)));
                }
                said.push(task.agent.clone());
                (format!("Turn {}", turn.number), said.join(" · "))
            }
            Step::Plan(plan) => {
                let waiting = plan.outcome == Outcome::Waiting
                    && context
                        .pending_plan
                        .is_some_and(|p| p.display().to_string() == plan.file);
                if waiting {
                    buttons = pen.button(buttons, y, "Approve", true, theme, Hit::Approve);
                    buttons = pen.button(
                        buttons.saturating_sub(BUTTON_GAP),
                        y,
                        "Send Back",
                        false,
                        theme,
                        Hit::SendBack,
                    );
                    if plan.version > 1 {
                        buttons = pen.button(
                            buttons.saturating_sub(BUTTON_GAP),
                            y,
                            "Compare",
                            false,
                            theme,
                            Hit::ComparePlan,
                        );
                    }
                }
                if self.plan_path(task, plan).is_some_and(|p| p.exists()) {
                    let at = if buttons == right {
                        right
                    } else {
                        buttons.saturating_sub(BUTTON_GAP)
                    };
                    buttons = pen.button(at, y, "Open Plan", !waiting, theme, Hit::OpenPlan);
                }
                let state = match &plan.outcome {
                    Outcome::Waiting => format!("sent {} · waiting for you", clock(plan.at)),
                    Outcome::SentBack(_) => format!(
                        "sent {} · sent back {}",
                        clock(plan.at),
                        plan.answered.map(clock).unwrap_or_default()
                    ),
                    Outcome::Approved(_) => format!(
                        "sent {} · approved {}",
                        clock(plan.at),
                        plan.answered.map(clock).unwrap_or_default()
                    ),
                };
                (format!("Plan v{}", plan.version), state)
            }
        };
        let end = pen.label(left, y, &title.0, heading, buttons.saturating_sub(2));
        // One column for what it is, whatever the title's length. What it says moves to a
        // row of its own when the buttons leave it no room beside them, rather than cutting
        // the agent's name at 72 columns with the buttons' own padding still free.
        let meta = (left + 10).max(end + 2);
        let small = Font {
            size: SMALL,
            ..Font::default()
        };
        let room = buttons.saturating_sub(2).saturating_sub(meta);
        let (meta_x, meta_y, meta_max) = if pen.measure.width(&title.1, small) <= f32::from(room) {
            (meta, y, buttons.saturating_sub(2))
        } else {
            (left + 10, y + 1, right)
        };
        pen.label_sized(meta_x, meta_y, &title.1, dim, meta_max, SMALL);
        y += 2;
        let width = right.saturating_sub(left) as usize;
        let lines = self.lines(task, step, width, context);
        let prompt_rows = lines
            .iter()
            .take_while(|l| matches!(l, Line::Prompt(_)))
            .count();
        if prompt_rows > 0
            && self.detail_top == 0
            && let Some(grid) = pen.grid.as_deref_mut()
        {
            // The prompt stands in a box of its own, as the agent got it.
            let rows = (prompt_rows as u16).min(column.bottom().saturating_sub(y));
            let rect = Rect::new(left, y, right.saturating_sub(left), rows);
            grid.fill(rect, theme.sidebar);
            grid.panel(Bounds::inset(rect, 0.0, 0.0), 0, Some(theme.text.bg), None);
            grid.panel(
                Bounds::inset(rect, 0.0, (1.0 - crate::measures::BAND_HEIGHT) / 2.0),
                RADIUS,
                Some(theme.sidebar.bg),
                None,
            );
        }
        for line in lines.iter().skip(self.detail_top) {
            if y >= column.bottom() {
                break;
            }
            let row = Rect::new(left, y, right.saturating_sub(left), 1);
            match line {
                Line::Gap => {}
                Line::Heading(text) => {
                    let style = Style {
                        fg: theme.gutter.fg,
                        bold: true,
                        ..theme.text
                    };
                    pen.label_sized(left, y, text, style, right, 80);
                }
                Line::Prompt(text) => {
                    let who = Style {
                        fg: theme.status.fg,
                        ..theme.sidebar
                    };
                    if line_is_first(&lines, line) {
                        pen.label(left + 1, y, "You", who, left + 5);
                    }
                    pen.label(left + 6, y, text, theme.sidebar, right.saturating_sub(1));
                }
                Line::Said(text) => {
                    let who = Style {
                        fg: theme.status.fg,
                        ..theme.text
                    };
                    if line_is_first(&lines, line) {
                        pen.label(left + 1, y, "You", who, left + 5);
                    }
                    pen.label(left + 6, y, text, theme.text, right);
                }
                Line::Text(text) => {
                    let bare = text.trim_start_matches('#');
                    if bare.len() < text.len() && bare.starts_with(' ') {
                        pen.label(left, y, bare.trim(), heading, right);
                    } else {
                        pen.label(left, y, text, theme.text, right);
                    }
                }
                Line::Dim(text) => {
                    pen.label(left, y, text, dim, right);
                }
                Line::File(file) => {
                    pen.row(row, false, theme, Hit::File(file.path.clone()));
                    let name = file
                        .path
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_default();
                    let folder = file
                        .path
                        .parent()
                        .map(|p| p.display().to_string())
                        .unwrap_or_default();
                    let mut end = right.saturating_sub(1);
                    let (letter, color) = match file.status {
                        'A' | '?' => ("A", theme.git_added),
                        'D' => ("D", theme.error),
                        _ => ("M", theme.git_modified),
                    };
                    pen.label_right(
                        end,
                        y,
                        letter,
                        Style {
                            fg: color,
                            ..theme.text
                        },
                    );
                    end = end.saturating_sub(3);
                    let removed = format!("-{}", file.removed);
                    pen.label_right(
                        end,
                        y,
                        &removed,
                        Style {
                            fg: theme.error,
                            ..theme.text
                        },
                    );
                    end = end.saturating_sub(removed.width() as u16 + 1);
                    let added = format!("+{}", file.added);
                    pen.label_right(
                        end,
                        y,
                        &added,
                        Style {
                            fg: theme.git_added,
                            ..theme.text
                        },
                    );
                    end = end.saturating_sub(added.width() as u16 + 2);
                    let after = pen.label(left + 1, y, &name, theme.text, end);
                    pen.label_sized(after + 2, y, &folder, dim, end, SMALL);
                }
                Line::Test(index, run) => {
                    pen.row(row, false, theme, Hit::Test(*index));
                    let (mark, color, word) = if run.passed {
                        ("✓", theme.git_added, "passed")
                    } else {
                        ("✗", theme.error, "failed")
                    };
                    pen.label(
                        left + 1,
                        y,
                        mark,
                        Style {
                            fg: color,
                            ..theme.text
                        },
                        left + 3,
                    );
                    let end = pen.label(
                        left + 3,
                        y,
                        &run.command,
                        theme.text,
                        right.saturating_sub(16),
                    );
                    pen.label_sized(
                        end + 2,
                        y,
                        word,
                        Style {
                            fg: color,
                            ..theme.text
                        },
                        right,
                        SMALL,
                    );
                    pen.label_right(right.saturating_sub(1), y, &clock(run.at), dim);
                }
                Line::Thread(thread) => {
                    pen.row(row, false, theme, Hit::Thread(thread.id));
                    let place = format!("{}:{}", thread.file, thread.line);
                    let style = if thread.resolved { dim } else { theme.text };
                    let end = pen.label_sized(left + 1, y, &place, dim, right, SMALL);
                    let words = tasks::name_from(&thread.text);
                    pen.label(end + 2, y, &words, style, right.saturating_sub(12));
                    let state = if thread.resolved {
                        "Resolved".to_string()
                    } else if thread.replies.is_empty() {
                        String::new()
                    } else {
                        format!(
                            "{} repl{}",
                            thread.replies.len(),
                            if thread.replies.len() == 1 {
                                "y"
                            } else {
                                "ies"
                            }
                        )
                    };
                    pen.label_right(right.saturating_sub(1), y, &state, dim);
                }
                Line::Decision(decision) => {
                    // The reviewer's answer, named as their prompt and notes are, and when:
                    // the task's history says what was accepted and what was only suggested.
                    pen.label(
                        left + 1,
                        y,
                        "You",
                        Style {
                            fg: theme.status.fg,
                            ..theme.text
                        },
                        left + 5,
                    );
                    let said = if decision.accepted {
                        "Accepted the rewrite"
                    } else {
                        "Applied the rewrite as a suggestion"
                    };
                    pen.label(left + 6, y, said, theme.text, right.saturating_sub(10));
                    pen.label_right(right.saturating_sub(1), y, &clock(decision.at), dim);
                }
            }
            y += 1;
        }
    }
}

/// Whether a line is the first of its kind in a run, where its label goes.
fn line_is_first(lines: &[Line], line: &Line) -> bool {
    let at = lines
        .iter()
        .position(|l| std::ptr::eq(l, line))
        .unwrap_or(0);
    at == 0 || std::mem::discriminant(&lines[at - 1]) != std::mem::discriminant(line)
}

#[cfg(test)]
mod tests {
    use super::*;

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

#[cfg(test)]
mod wrap_tests {
    use cellix_render::{Font, FontMeasure, Measure};

    use super::wrap_name;

    /// Two lines are balanced around the middle rather than the first filled to its edge.
    #[test]
    fn a_two_line_title_is_balanced() {
        let measure = FontMeasure::new(10, 20);
        let font = Font {
            bold: true,
            ..Font::default()
        };
        let name = "Bound the queue so a fast producer can't outrun its consumer during a \
                    burst of writes";
        let lines = wrap_name(name, 45, font, &measure);
        assert_eq!(lines.len(), 2, "{lines:?}");
        let (a, b) = (
            measure.width(&lines[0], font),
            measure.width(&lines[1], font),
        );
        assert!(a <= 45.0 && b <= 45.0, "{a} and {b}: {lines:?}");
        assert!((a - b).abs() < 4.0, "{a} and {b}: {lines:?}");
    }
}
