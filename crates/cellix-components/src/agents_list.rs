//! The Agents tab's list: who runs here and what each wants, what can be started, the roles
//! and the worktrees. Today's window and one drawn from data lay it out, draw it and find
//! what a press lands on here; only where its rows come from differs.
use std::cell::RefCell;
use std::time::Instant;

use cellix_render::{Bounds, Font, Grid, Icon, Measure, Paint, Rect, Rgb, Style};
pub use cellix_wire::agents_list::{
    Family, HarnessRow, List, Role, Row, Starter, Tree, Urgency, Usage,
};

use crate::agent_task::tokens;
use crate::pane_tabs::{CONTEXT_FULL as FULL, CONTEXT_WARN as WARN};
use crate::program_tabs::lead_bar;
use crate::theme::Theme;
use crate::want::Want;

const SECTION_SIZE: u8 = 80;
const DETAIL_SIZE: u8 = 85;
/// Room between a section's heading and how many are in it, in cells.
const COUNT_GAP: f32 = 0.6;
/// Room at a row's end for a turning or done mark, and between what's doing and how long ago.
const STATE_WIDTH: f32 = 2.0;
const AGO_GAP: f32 = 0.8;
/// How far the mark of the row a helper stands under reaches down into its own row, in rows:
/// its line bent round starts 8 px under that, where it ran into the mark's foot.
const ELBOW_TOP: f32 = 0.04;
/// How far short of a helper's mark that line ends, in columns, about 9 px.
const ELBOW_END: f32 = 0.55;
/// How strong the line is, toward the words' colour: about #45474a on the dark sheet, where
/// the sheet's own hairline, 1.3 to 1, could hardly be seen.
const ELBOW_SHARE: f32 = 0.21;
/// What a worktree's row says a click on it opens, once the pointer is on it.
const REVIEW: &str = "Review";
/// How tall the icon before that word is, in rows, and the room between the two, in cells.
const REVIEW_ICON: (f32, f32) = (0.6, 0.4);
/// Cells between that word and the count of changes after it.
const REVIEW_GAP: f32 = 1.0;
/// What the side pane is for, in the order it happens. With nothing listed the steps lead,
/// over Start; with agents listed they stand at the foot, under it. The first names Start,
/// which is true in both: "below" was wrong at the foot, and "above" there, twenty rows up
/// past the roles' own marks, pointed nowhere in particular.
const STEPS: [&str; 3] = [
    "Pick an agent under Start. It runs here.",
    "Click a file on the left to open it here.",
    "Ask in the agent, or comment on what you select.",
];
/// The same, docked beside a chat with the file above: two lines, and no explorer to
/// point at.
const DOCKED_STEPS: [&str; 2] = [
    "An agent you start runs here, under the file.",
    "Select text in the file to comment or ask it.",
];

/// What the box under START says, and under it what that means.
pub const OWN_WORKTREE: &str = "Each in its own worktree";
const OWN_WORKTREE_NOTE: &str = "A branch of its own, merged back after review";

/// What the row with no harness approved says, what its end says, and what's under it.
pub const SET_UP_HARNESS: &str = "Set up a harness";
const NO_HARNESS: &str = "none yet";
const HARNESS_NOTE: &str = "How the agents work here and finish tasks";
/// The button at the end of an approved harness's row.
pub const MANAGE: &str = "Manage";

const URGENCIES: [Urgency; 4] = [
    Urgency::NeedsYou,
    Urgency::Done,
    Urgency::Working,
    Urgency::Idle,
];

/// What the section of the agents that want the person this much is called.
pub fn heading_of(urgency: Urgency) -> &'static str {
    match urgency {
        Urgency::NeedsYou => "NEEDS YOU",
        Urgency::Done => "DONE",
        Urgency::Working => "WORKING",
        Urgency::Idle => "IDLE",
    }
}

/// A two-row item's second row, quiet and small, from `x` to the trailing words' edge
/// `right`, drawn up toward its first row where there are pixels.
fn note_row(
    grid: &mut Grid,
    (x, right): (u16, u16),
    y: u16,
    note: &str,
    style: Style,
    measure: &dyn Measure,
) {
    let from = grid.painted_so_far();
    let fitted;
    let note = if measure.in_cells() {
        let compact = match note {
            HARNESS_NOTE => "How the agents work here",
            OWN_WORKTREE_NOTE => "Merge its branch after review",
            other => other,
        };
        fitted = crate::agent_task::fit(compact, f32::from(right.saturating_sub(x)), |text| {
            measure.width(text, Font::default())
        });
        &*fitted
    } else {
        note
    };
    grid.label_at(x as f32, x, y, note, style, right, DETAIL_SIZE);
    grid.lift_since(from, NOTE_LIFT);
}

/// What the end of the row saying no agent was found offers: a press copies it.
const COPY: &str = "copy";

/// `text` as it fits in `cells` at `font`: whole, or cut with a "…" where it ends.
fn fit(text: &str, cells: f32, measure: &dyn Measure, font: Font) -> String {
    if measure.width(text, font) <= cells {
        return text.to_string();
    }
    let mut kept: Vec<char> = text.chars().collect();
    while kept.pop().is_some() {
        let cut = format!("{}…", kept.iter().collect::<String>().trim_end());
        if measure.width(&cut, font) <= cells {
            return cut;
        }
    }
    "…".to_string()
}

/// What the id of the line over an ended lead's helpers starts with.
pub const ENDED_ROW: &str = "ended:";

/// What that line offers at its end.
pub const PUT_UNDER: &str = "Put Under…";

/// Whether `row` is an agent nothing here is shown over: one the person started, or one whose
/// starter isn't here, which only a heading stands over.
pub fn on_its_own(row: &Row, rows: &[Row]) -> bool {
    !row.family.heading && parent_of(row, rows).is_none_or(|over| over.family.heading)
}

/// Every row under `row`, at any depth.
pub fn all_under<'a>(row: &Row, rows: &'a [Row]) -> Vec<&'a Row> {
    let mut found: Vec<&Row> = Vec::new();
    let mut over = vec![row.session.as_str()];
    while let Some(id) = over.pop() {
        for child in rows.iter().filter(|c| c.parent.as_deref() == Some(id)) {
            if child.session != row.session && !found.iter().any(|f| f.session == child.session) {
                over.push(&child.session);
                found.push(child);
            }
        }
    }
    found
}

/// The row as it's drawn: folded, a lead says the most urgent of what it and those under it
/// say, and whose words those are where it's one of theirs.
pub fn as_shown(row: &Row, rows: &[Row]) -> Row {
    let mut shown = row.clone();
    if row.family.folded == Some(true)
        && let Some(most) = all_under(row, rows).into_iter().min_by_key(|r| r.urgency)
        && most.urgency < row.urgency
    {
        shown.urgency = most.urgency;
        shown.warn = most.warn;
        shown.family.question =
            (most.urgency == Urgency::NeedsYou).then(|| want_of(most) == Want::Question);
        shown.detail = match most.detail.as_str() {
            _ if !most.tells() => String::new(),
            "" => most.name.clone(),
            said => format!("{}: {said}", most.name),
        };
    }
    shown
}

/// The most steps in a helper stands: one deeper stands at this step, under its own starter
/// still. In a list narrower than `NARROW_LIST` columns every helper stands one step in.
const STEPS_IN: u8 = 2;
const NARROW_LIST: u16 = 28;

/// How many steps in a row `depth` deep is drawn in a list `width` columns wide.
pub fn steps_in(depth: u8, width: u16) -> u8 {
    depth.min(if width < NARROW_LIST { 1 } else { STEPS_IN })
}

/// For each step over the row at `at` of a list drawn `steps` in, first to last, whether the
/// line at that step goes on under it to a row further down.
pub fn threads(steps: &[u8], at: usize) -> Vec<bool> {
    (1..=steps[at])
        .map(|step| {
            (steps[at + 1..].iter())
                .take_while(|s| **s >= step)
                .any(|s| *s == step)
        })
        .collect()
}

/// The agent a row's agent was started by, where that one is in the list too.
pub fn parent_of<'a>(row: &Row, rows: &'a [Row]) -> Option<&'a Row> {
    let parent = row.parent.as_deref()?;
    rows.iter().find(|other| other.session == parent)
}

/// Whether a helper stands under the agent that started it: always, where that one is in the
/// list too, with its own state's mark at its row's end, as peek's header says it. Stood in a
/// section of its own whenever it was doing something else than its agent, a helper read as
/// one more agent, and the list no longer showed what started it (0.11.0's release review,
/// 172 to 174).
fn nested(row: &Row, rows: &[Row]) -> bool {
    parent_of(row, rows).is_some()
}

/// The section an agent and its helpers stand in: its own state's, or where a helper of it
/// needs the person, "NEEDS YOU", so what asks is never under a quieter heading. The line over
/// an ended lead's helpers is no agent and has no state: they stand where the one that wants
/// the person most would.
fn family_urgency(row: &Row, rows: &[Row]) -> Urgency {
    let under = all_under(row, rows);
    if row.family.heading {
        let most = under.iter().map(|r| r.urgency).min();
        most.unwrap_or(row.urgency)
    } else if under.iter().any(|r| r.urgency == Urgency::NeedsYou) {
        Urgency::NeedsYou
    } else {
        row.urgency
    }
}

/// The rows in the list's order: by urgency, the most first, and in the order they came
/// within that; each row's helpers straight under it, deeper by one, in the same order, so a
/// section holds agents and their helpers stand with them. Returns each row with how deep it
/// stands. Each is there once, however deep, but one folded away under its lead: only how far
/// in a row is drawn has an end (`steps_in`). Past a depth, rows were left out (codex-review
/// on #250).
pub fn ordered(rows: &[Row]) -> Vec<(&Row, u8)> {
    let mut seen = vec![false; rows.len()];
    let mut families: Vec<Vec<(&Row, u8)>> = Vec::new();
    // Those nothing stands over, then any the records have under one another in a ring.
    let tops = (0..rows.len()).filter(|i| !nested(&rows[*i], rows));
    for top in tops.chain(0..rows.len()) {
        let mut family = Vec::new();
        let mut next = vec![(top, 0u8, false)];
        while let Some((at, depth, hidden)) = next.pop() {
            if std::mem::replace(&mut seen[at], true) {
                continue;
            }
            let row = &rows[at];
            if !hidden {
                family.push((row, depth));
            }
            let hidden = hidden || row.family.folded == Some(true);
            let under = (0..rows.len()).rev();
            next.extend(
                under
                    .filter(|i| rows[*i].parent.as_deref() == Some(&row.session))
                    .map(|i| (i, depth.saturating_add(1), hidden)),
            );
        }
        if !family.is_empty() {
            families.push(family);
        }
    }
    families.sort_by_key(|family| family_urgency(family[0].0, rows));
    families.into_iter().flatten().collect()
}

/// What an agent's row under USAGE says: how full its context is, and what its session took in
/// and gave out. "62% · 1.2M in · 84k out".
pub fn usage_words(usage: &Usage) -> String {
    let flow = format!("{} in · {} out", tokens(usage.input), tokens(usage.output));
    match usage.percent() {
        Some(p) if p >= WARN => format!("{p}%, compacts soon · {flow}"),
        Some(p) => format!("{p}% · {flow}"),
        None => flow,
    }
}

/// How long ago, as the list says it: under a minute, then minutes, hours and days.
pub fn ago(at: Instant) -> String {
    let seconds = at.elapsed().as_secs();
    match seconds {
        0..60 => "<1m".to_string(),
        60..3600 => format!("{}m", seconds / 60),
        3600..86_400 => format!("{}h", seconds / 3600),
        _ => format!("{}d", seconds / 86_400),
    }
}

/// A row or two of the panel.
pub enum Line {
    Section(&'static str),
    /// A section of agents, by how much they want the person, with how many are in it.
    Group(Urgency, usize),
    Gap,
    /// The note that takes the running list's place.
    Step(usize),
    /// An index into the rows in their order.
    Agent(usize),
    /// An index into `worktrees`.
    Tree(usize),
    /// An index into `installed`.
    Start(usize),
    /// A row with a line across its middle, between the terminal and the agents to start, as
    /// the + menu has; a blank row on cells, which have no hairline.
    Rule,
    /// Nothing to start but the terminal: every agent is off or uninstalled, and this says
    /// where to turn them on.
    NoneOn,
    /// No agent Cellix knows is on PATH: what it looked for and where, which a press copies.
    NoneFound,
    /// The login shell's PATH couldn't be read, so agents it alone has may be missing.
    ShellNote,
    /// An index into `roles`.
    Role(usize),
    /// The row that makes a new role, after the roles.
    NewRole,
    /// The harness: one to set up, or the one approved, to manage.
    Harness,
    /// Whether an agent started here gets a worktree of its own, ticked or not.
    OwnWorktree,
    /// How much of its context an agent has used and what its session took in and gave out,
    /// by its index in the rows' order.
    Usage(usize),
    /// What every agent listed here has used together: the project's.
    UsageTotal,
}

/// What the row that makes a role says.
pub const NEW_ROLE: &str = "New Role…";
/// How far a two-row item's second row is drawn up toward its first, in rows: halfway
/// between its own name and the next, "keeps the docs true" read as the next role's as easily
/// as its own (the review of the ROLES group, 1). About 22 px under its name, 44 over the next.
const NOTE_LIFT: f32 = 0.2;

/// What a press in the list lands on, by its place in what the list was drawn from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Hit {
    Start(usize),
    Tree(usize),
    /// An agent's row, by its session's id.
    Agent(String),
    Role(usize),
    NewRole,
    Harness,
    OwnWorktree,
    /// The row saying no agent was found: what was looked for, to copy.
    Copy,
}

/// The list as it's drawn.
pub struct View<'a> {
    pub list: &'a List,
    /// Whether a row may offer Allow, which is what its pill says then.
    pub allows: bool,
    /// Where each lead's chevron was last drawn, and the lead's row's id.
    pub folds: RefCell<Vec<(Rect, String)>>,
}

impl<'a> View<'a> {
    pub fn new(list: &'a List, allows: bool) -> Self {
        Self {
            list,
            allows,
            folds: RefCell::default(),
        }
    }

    /// The panel, top to bottom. Drawing and clicking share this. With nothing running, it
    /// says what this is for and how it goes; either way a way to start comes next.
    pub fn lines(&self, rows: &[Row]) -> Vec<Line> {
        // The pane's tab already says what this is.
        let mut lines = vec![Line::Gap];
        if rows.is_empty() {
            lines.push(Line::Section("HOW IT WORKS"));
            let steps = if self.list.docked {
                DOCKED_STEPS.len()
            } else {
                STEPS.len()
            };
            lines.extend((0..steps).map(Line::Step));
        }
        // Who wants the person most comes first, a section each with how many agents are in
        // it, and a section with nobody in it isn't there. A helper stands under its agent, in
        // that one's section, and isn't counted in it: "WORKING 2" over one agent and the
        // helper under it read as two agents at work.
        let order = ordered(rows);
        let mut sections = Vec::with_capacity(order.len());
        let mut current = Urgency::Idle;
        for (row, depth) in &order {
            if *depth == 0 {
                current = family_urgency(row, rows);
            }
            sections.push(current);
        }
        for urgency in URGENCIES {
            let section: Vec<usize> = (0..order.len())
                .filter(|at| sections[*at] == urgency)
                .collect();
            if section.is_empty() {
                continue;
            }
            if lines.len() > 1 {
                lines.push(Line::Gap);
            }
            let agents = (section.iter().filter(|at| on_its_own(order[**at].0, rows))).count();
            lines.push(Line::Group(urgency, agents));
            lines.extend(section.into_iter().map(Line::Agent));
        }
        // What each agent's context holds and its session has used, and the project's all
        // told, where their transcripts say: a quota or a compaction came as a surprise
        // (to-do 27). A press on one brings its tab forward, as its row above does.
        let used: Vec<usize> = (0..order.len())
            .filter(|at| on_its_own(order[*at].0, rows) && order[*at].0.usage.is_some())
            .collect();
        if !used.is_empty() {
            lines.push(Line::Gap);
            lines.push(Line::Section("USAGE"));
            let many = used.len() > 1;
            lines.extend(used.into_iter().map(Line::Usage));
            if many {
                lines.push(Line::UsageTotal);
            }
        }
        // How the agents here work comes first of what can be started: setting a harness up,
        // or the one approved, to manage.
        if !self.list.starters.is_empty() {
            lines.push(Line::Gap);
            lines.push(Line::Section("HARNESS"));
            lines.push(Line::Harness);
        }
        // Starting one comes before the worktrees, which can be a long list to scroll past.
        // In the + menu's order, one row each: the terminal first, which isn't an agent, then
        // a rule, then the agents.
        if !self.list.starters.is_empty() {
            lines.push(Line::Gap);
            lines.push(Line::Section("START"));
            let shell = |(_, offered): &(usize, &Starter)| offered.shell;
            let (terminal, agents): (Vec<_>, Vec<_>) =
                self.list.starters.iter().enumerate().partition(shell);
            lines.extend(terminal.iter().map(|(index, _)| Line::Start(*index)));
            if agents.is_empty() && self.list.none_found.is_some() {
                lines.push(Line::NoneFound);
            } else if agents.is_empty() {
                lines.push(Line::NoneOn);
            } else {
                if !terminal.is_empty() {
                    lines.push(Line::Rule);
                }
                lines.extend(agents.iter().map(|(index, _)| Line::Start(*index)));
                // Whether what's started here works apart, under what it applies to,
                // apart from them by a rule: it is a choice, not one more thing to start.
                if self.list.own_worktree.is_some() {
                    lines.extend([Line::Rule, Line::OwnWorktree]);
                }
            }
            // Said where the agents are, not left to look like none are installed.
            if self.list.shell_failed {
                lines.push(Line::ShellNote);
            }
        }
        // Roles start agents too, so they come next, with where each lives, and a row that
        // makes one more.
        if !self.list.starters.is_empty() {
            lines.push(Line::Gap);
            lines.push(Line::Section("ROLES"));
            lines.extend((0..self.list.roles.len()).map(Line::Role));
            // Apart from the roles, as the + menu sets New Worktree… apart: it read as one more.
            lines.push(Line::Rule);
            lines.push(Line::NewRole);
        }
        if !self.list.trees.is_empty() {
            lines.push(Line::Gap);
            lines.push(Line::Section("WORKTREES"));
            lines.extend((0..self.list.trees.len()).map(Line::Tree));
        }
        // With agents listed, how it goes still stands at the foot, where it's found again:
        // with none it leads, above.
        if !rows.is_empty() {
            lines.push(Line::Gap);
            lines.push(Line::Section("HOW IT WORKS"));
            let steps = if self.list.docked {
                DOCKED_STEPS.len()
            } else {
                STEPS.len()
            };
            lines.extend((0..steps).map(Line::Step));
        }
        lines
    }

    /// The furthest the panel scrolls, in lines of it: where the last of them just fits in
    /// `height` rows.
    pub fn last_top(&self, height: u16, agents: &[Row]) -> usize {
        let lines = self.lines(agents);
        let order = ordered(agents);
        let mut room = height;
        let mut fit = 0;
        for line in lines.iter().rev() {
            let rows = self.height(line, &order, agents);
            if rows > room {
                break;
            }
            room -= rows;
            fit += 1;
        }
        lines.len() - fit
    }

    /// Whether (`x`, `y`) is on the chevron of the lead whose row is `id`, as last drawn.
    pub fn on_fold(&self, x: u16, y: u16, id: &str) -> bool {
        (self.folds.borrow().iter()).any(|(cells, of)| of == id && cells.contains(x, y))
    }

    /// What's at row `y`, with the first `scrolled` lines of the panel above its top.
    pub fn hit(&self, area: Rect, y: u16, scrolled: usize, agents: &[Row]) -> Option<Hit> {
        let mut top = area.y;
        let scrolled = scrolled.min(self.last_top(area.h, agents));
        let order = ordered(agents);
        for line in self.lines(agents).into_iter().skip(scrolled) {
            let rows = self.height(&line, &order, agents);
            if y >= top && y < top + rows {
                return match line {
                    Line::Start(index) => Some(Hit::Start(index)),
                    Line::Tree(index) => Some(Hit::Tree(index)),
                    Line::Agent(at) | Line::Usage(at) => {
                        Some(Hit::Agent(order[at].0.session.clone()))
                    }
                    Line::Role(index) => Some(Hit::Role(index)),
                    Line::NewRole => Some(Hit::NewRole),
                    Line::Harness => Some(Hit::Harness),
                    Line::OwnWorktree => Some(Hit::OwnWorktree),
                    Line::NoneFound => Some(Hit::Copy),
                    _ => None,
                };
            }
            top += rows;
        }
        None
    }

    fn height(&self, line: &Line, order: &[(&Row, u8)], rows: &[Row]) -> u16 {
        if self.list.docked {
            return 1;
        }
        match line {
            // What one that needs you is asking is on the row under it, and so is anything
            // else one says that's more than its state's own word.
            Line::Agent(at) if as_shown(order[*at].0, rows).tells() => 2,
            Line::Agent(_) => 1,
            // One worktree is just this folder, so it needs no second line to tell them apart.
            Line::Tree(_) if self.list.trees.len() > 1 => 2,
            // What a role is for, under its name, where it says.
            Line::Role(index) if !self.list.roles[*index].note.is_empty() => 2,
            Line::Harness | Line::OwnWorktree => 2,
            Line::ShellNote => 2,
            _ => 1,
        }
    }

    /// Draws the panel with its first `scrolled` lines above the top.
    pub fn draw(
        &self,
        grid: &mut Grid,
        area: Rect,
        (scrolled, agents, edge): (usize, &[Row], f32),
        hover: Option<(u16, u16)>,
        (measure, theme): (&dyn Measure, &Theme),
    ) {
        grid.fill(area, theme.sidebar);
        // The band behind a pointed row, as far in from the sheet's line on both sides.
        let band = |row: Rect| crate::measures::band(row, edge, 0.055, measure);
        let end = crate::measures::row_end(area, edge, measure);
        let scrolled = scrolled.min(self.last_top(area.h, agents));
        let order = ordered(agents);
        // Whether any row shows a state at its end, so the rows keep that column's room.
        let states = agents.iter().any(|row| row.urgency != Urgency::Idle);
        let steps: Vec<u8> = (order.iter().map(|(_, depth)| steps_in(*depth, area.w))).collect();
        // Only this list's: Desktop's agents layout draws another beside it.
        (self.folds.borrow_mut()).retain(|(cells, _)| !area.contains(cells.x, cells.y));
        let dim = Style {
            fg: theme.gutter.fg,
            ..theme.sidebar
        };
        let side = area.x + 2;
        let mut y = area.y;
        for line in self.lines(agents).into_iter().skip(scrolled) {
            let rows = self.height(&line, &order, agents);
            if y + rows > area.bottom() {
                break;
            }
            let row = Rect::new(area.x, y, area.w, rows);
            let hovered = hover.is_some_and(|h| row.contains(h.0, h.1));
            match line {
                Line::Gap => {}
                Line::Section(text) => {
                    // Small, bold and quiet, as a section's heading is in every panel.
                    let heading = Style { bold: true, ..dim };
                    grid.label_at(
                        side as f32,
                        side,
                        y,
                        text,
                        heading,
                        area.right(),
                        SECTION_SIZE,
                    );
                }
                // Captions in the quiet colour, smaller, as a role's note is: in the rows'
                // white they read as more rows to press.
                Line::Step(index) if self.list.docked => {
                    let words = DOCKED_STEPS[index];
                    let right = area.right();
                    grid.label_at(side as f32, side, y, words, dim, right, DETAIL_SIZE);
                }
                Line::Step(index) => {
                    let number = (index + 1).to_string();
                    let at = side + 2;
                    grid.label_at(side as f32, side, y, &number, dim, at, DETAIL_SIZE);
                    let right = area.right();
                    let steps = if measure.in_cells() {
                        [
                            "Pick an agent under Start.",
                            "Click a file on the left.",
                            "Ask or comment on selected text.",
                        ]
                    } else {
                        STEPS
                    };
                    grid.label_at(at as f32, at, y, steps[index], dim, right, DETAIL_SIZE);
                }
                Line::Group(urgency, count) => {
                    // Small, bold and quiet, as a section's heading is in every panel, with
                    // how many are in it after it, plain.
                    let heading = Style { bold: true, ..dim };
                    let text = heading_of(urgency);
                    grid.label_at(
                        side as f32,
                        side,
                        y,
                        text,
                        heading,
                        area.right(),
                        SECTION_SIZE,
                    );
                    let font = Font {
                        bold: true,
                        size: SECTION_SIZE,
                        ..Font::default()
                    };
                    let after = side as f32 + measure.width(text, font) + COUNT_GAP;
                    let cell = side + text.chars().count() as u16 + 1;
                    let count = count.to_string();
                    grid.label_at(after, cell, y, &count, dim, area.right(), SECTION_SIZE);
                }
                Line::Agent(at) => {
                    use cellix_render::{RegionKind, region};
                    let start = grid.painted_so_far();
                    let (row, depth) = order[at];
                    if hovered {
                        let wash = band(Rect::new(area.x, y, area.w, 1));
                        grid.panel(wash, 18, Some(theme.row_hover), None);
                    }
                    // A helper stands under its agent while it's doing what that one does;
                    // doing something else, it stands in its own section and says who
                    // started it.
                    let from = parent_of(row, agents).filter(|_| depth == 0);
                    let from = from.map(|parent| parent.name.as_str());
                    let goes = threads(&steps, at);
                    let depth = steps[at];
                    let under = Family {
                        hangs: row.family.hangs,
                        ..Family::default()
                    };
                    let places = |step: u8| {
                        let cell = area.x + 2 + 2 * u16::from(step);
                        ((f32::from(cell) + 0.9, f32::from(cell + 2)), cell)
                    };
                    let look = (measure, theme);
                    paint_thread(
                        grid,
                        (y, rows),
                        &places,
                        (&goes, under),
                        look,
                        theme.sidebar,
                    );
                    let shown = as_shown(row, agents);
                    if row.family.heading {
                        draw_heading(grid, (area, y, end), &row.name, look);
                    } else {
                        if let Some(slot) = row.family.leads {
                            let x = f32::from(area.x) + 1.1;
                            lead_bar(grid, (x, area.x + 1), y, slot, look, theme.sidebar);
                        }
                        let count =
                            (row.family.folded == Some(true)).then(|| all_under(row, agents).len());
                        let at = (area, y, end, states);
                        let fold =
                            draw_row(grid, at, (&shown, depth, from), (count, self.allows), look);
                        if let Some(cells) = fold {
                            self.folds.borrow_mut().push((cells, row.session.clone()));
                        }
                    }
                    grid.tag(
                        start,
                        RegionKind::ListRow,
                        band(Rect::new(area.x, y, area.w, 1)),
                        region::key(("agents", &row.session, &row.name)),
                        if hovered { region::HOVER } else { 0 },
                        Some(&row.name),
                    );
                    if rows > 1 {
                        let x = side + 2 + 2 * u16::from(depth);
                        let at = x as f32;
                        // Where it meets another agent is said in the warning colour, as the
                        // attention lines are.
                        let style = if shown.warn {
                            Style {
                                fg: theme.warning(),
                                ..dim
                            }
                        } else {
                            dim
                        };
                        let font = Font {
                            size: DETAIL_SIZE,
                            ..Font::default()
                        };
                        let room = f32::from(area.right()) - at;
                        let met = fit_clash(&shown.detail, room, font, measure);
                        grid.label_at(
                            at,
                            x,
                            y + 1,
                            met.as_deref().unwrap_or(&shown.detail),
                            style,
                            area.right(),
                            DETAIL_SIZE,
                        );
                    }
                }
                Line::Tree(index) => {
                    if hovered {
                        let wash = band(row);
                        grid.panel(wash, 18, Some(theme.row_hover), None);
                    }
                    let row = (y, rows, hovered);
                    self.draw_worktree(grid, (area, end), row, index, (measure, theme));
                }
                Line::Start(index) => {
                    if hovered {
                        let wash = band(row);
                        grid.panel(wash, 18, Some(theme.row_hover), None);
                    }
                    // As the + menu has it: the program's own mark, its name, and what it
                    // runs at the end of its one row.
                    let offered = &self.list.starters[index];
                    let (icon, color) = crate::agents::mark(&offered.like, theme);
                    let fallback = crate::icons::fallback(icon);
                    grid.glyph(side as f32, y, icon, color, fallback, theme.sidebar);
                    let shown = offered.runs.as_str();
                    let right = area.right().saturating_sub(2);
                    let font = Font {
                        size: DETAIL_SIZE,
                        ..Font::default()
                    };
                    let wide = measure.width(shown, font).ceil() as u16;
                    let stop = right.saturating_sub(wide + 1).max(side + 3);
                    grid.label(side + 2, y, &offered.name, theme.sidebar, stop);
                    grid.label_right_at(end, right, y, shown, dim, DETAIL_SIZE);
                }
                Line::Role(index) => {
                    if hovered {
                        let wash = band(row);
                        grid.panel(wash, 18, Some(theme.row_hover), None);
                    }
                    self.draw_role(grid, (area, end), (y, rows), index, (measure, theme));
                }
                Line::Harness => {
                    if hovered {
                        let wash = band(row);
                        grid.panel(wash, 18, Some(theme.row_hover), None);
                    }
                    let row = (y, rows, hovered);
                    self.draw_harness(grid, (area, end), row, (measure, theme));
                }
                Line::OwnWorktree => {
                    if hovered {
                        let wash = band(row);
                        grid.panel(wash, 18, Some(theme.row_hover), None);
                    }
                    let on = self.list.own_worktree == Some(true);
                    self.draw_own_worktree(grid, area, (y, rows), on, (measure, theme));
                }
                Line::NewRole => {
                    if hovered {
                        let wash = band(row);
                        grid.panel(wash, 18, Some(theme.row_hover), None);
                    }
                    // Where a role's mark stands, a page's, quiet, and a + on cells, where a
                    // page is the tree's bullet; then what it does.
                    grid.glyph(side as f32, y, Icon::File, dim.fg, "+", theme.sidebar);
                    grid.label(side + 2, y, NEW_ROLE, theme.sidebar, area.right());
                }
                Line::NoneFound => {
                    if hovered {
                        let wash = band(row);
                        grid.panel(wash, 18, Some(theme.row_hover), None);
                    }
                    // What was looked for and where, in the notes' grey, as the fact the
                    // section has to tell; cut with a "…" where the rows' ends end, and
                    // "copy" at its end where Terminal's says "shell": a press copies it
                    // whole, for a report.
                    let path = (self.list.none_found.as_ref()).map_or("", |(path, _)| path);
                    let words = format!("No claude, codex or other agent in {path}");
                    let right = area.right().saturating_sub(2);
                    let font = Font {
                        size: DETAIL_SIZE,
                        ..Font::default()
                    };
                    let wide = measure.width(COPY, font).ceil() as u16;
                    let stop = right.saturating_sub(wide + 2).max(side + 3);
                    let room = f32::from(stop - side);
                    let words = if measure.in_cells() && room < 39.0 {
                        "No agents found on PATH".into()
                    } else {
                        words
                    };
                    let words = fit(&words, room, measure, Font::default());
                    grid.label(side, y, &words, dim, stop);
                    grid.label_right_at(end, right, y, COPY, dim, DETAIL_SIZE);
                }
                Line::ShellNote => {
                    // A warning, in the colour of what's changed, not an error's: agents
                    // may be missing. Its consequence under it, as close as a role's note.
                    let note = Style {
                        fg: theme.warning(),
                        ..theme.sidebar
                    };
                    let right = area.right().saturating_sub(2);
                    let (first, second) = SHELL_NOTE.split_once(": ").unwrap_or((SHELL_NOTE, ""));
                    if rows > 1 {
                        grid.label_at(side as f32, side, y, first, note, right, DETAIL_SIZE);
                        let mut letters = second.chars();
                        let second: String = (letters.next().into_iter())
                            .flat_map(char::to_uppercase)
                            .chain(letters)
                            .collect();
                        let room = f32::from(right.saturating_sub(side));
                        let font = Font {
                            size: DETAIL_SIZE,
                            ..Font::default()
                        };
                        let words = [
                            second.as_str(),
                            "Agents from nvm may be missing",
                            "Some agents may be missing",
                        ]
                        .into_iter()
                        .find(|words| measure.width(words, font) <= room)
                        .unwrap_or("Agents may be missing");
                        note_row(grid, (side, right), y + 1, words, dim, measure);
                    } else {
                        let all = SHELL_NOTE;
                        grid.label_at(side as f32, side, y, all, note, right, DETAIL_SIZE);
                    }
                }
                Line::NoneOn => {
                    // Small and quiet, as a hint is, naming where the switches are.
                    let hint = Style {
                        fg: crate::theme::mix(theme.gutter.fg, theme.sidebar.bg, 0.35),
                        ..theme.sidebar
                    };
                    grid.label(
                        side,
                        y,
                        "No agents turned on · Settings › Integrations",
                        hint,
                        area.right(),
                    );
                }
                Line::Usage(at) => {
                    if hovered {
                        let wash = band(Rect::new(area.x, y, area.w, 1));
                        grid.panel(wash, 18, Some(theme.row_hover), None);
                    }
                    let (row, _) = order[at];
                    let usage = row.usage.clone().unwrap_or_default();
                    let said = usage_words(&usage);
                    let colour = match usage.percent() {
                        Some(p) if p >= FULL => theme.error,
                        Some(p) if p >= WARN => theme.attention,
                        _ => dim.fg,
                    };
                    let quiet = Style { fg: colour, ..dim };
                    let right = area.right().saturating_sub(2);
                    let font = Font {
                        size: DETAIL_SIZE,
                        ..Font::default()
                    };
                    let wide = measure.width(&said, font).ceil() as u16;
                    let stop = right.saturating_sub(wide + 1).max(side + 3);
                    let fallback = crate::icons::fallback(row.icon);
                    let mark = crate::icons::icon_colour(row.icon, theme);
                    grid.glyph(side as f32, y, row.icon, mark, fallback, theme.sidebar);
                    grid.label(side + 2, y, &row.name, theme.sidebar, stop);
                    grid.label_right_at(end, right, y, &said, quiet, DETAIL_SIZE);
                }
                Line::UsageTotal => {
                    let (input, output) = (order.iter())
                        .filter(|(row, depth)| *depth == 0 && row.usage.is_some())
                        .filter_map(|(row, _)| row.usage.as_ref())
                        .fold((0, 0), |(i, o), u| (i + u.input, o + u.output));
                    let said = format!("{} in · {} out", tokens(input), tokens(output));
                    let right = area.right().saturating_sub(2);
                    grid.label(side + 2, y, "This project", dim, right);
                    grid.label_right_at(end, right, y, &said, dim, DETAIL_SIZE);
                }
                Line::Rule => {
                    // In the middle of its own row, from where the rows' marks start to where
                    // what stands at their ends ends, so nothing comes within 8 px of it: it
                    // stopped 6 px short of the rows (the release review of 0.12.0, 14).
                    let across = end - f32::from(side);
                    let rule = Bounds::cells(side as f32, y as f32 + 0.5, across, 0.0);
                    grid.hairline(rule, theme.border);
                }
            }
            // The pixel panel is behind the labels. On a console their
            // backgrounds are opaque, so change the sidebar ground last.
            if hovered && measure.in_cells() && self.hit(area, y, scrolled, agents).is_some() {
                grid.set_style(row, |mut style| {
                    if style.bg == theme.sidebar.bg {
                        style.bg = theme.row_hover;
                    }
                    style
                });
            }
            y += rows;
        }
    }

    /// One role: its agent's mark, its name, where it lives at the row's end, and what it's
    /// for under them. One whose agent isn't installed is dimmed, mark and all, as the +
    /// menu has it.
    fn draw_role(
        &self,
        grid: &mut Grid,
        (area, end): (Rect, f32),
        (y, rows): (u16, u16),
        index: usize,
        (measure, theme): (&dyn Measure, &Theme),
    ) {
        let dim = Style {
            fg: theme.gutter.fg,
            ..theme.sidebar
        };
        let side = area.x + 2;
        let role = &self.list.roles[index];
        let installed = role.installed;
        let (icon, color) = (role.like.as_deref()).map_or((Icon::File, theme.disabled), |p| {
            crate::agents::mark(p, theme)
        });
        // One not installed is dimmed: its mark, its name and where it lives. What's under it
        // stays quiet but readable, as the + menu's "not installed" is, since it says why a
        // press does nothing: dimmed too, it was 2.6 to 1 on the light sheet.
        let (color, words, lives) = if installed {
            (color, theme.sidebar, dim)
        } else {
            let quiet = Style {
                fg: theme.disabled,
                ..theme.sidebar
            };
            (theme.disabled, quiet, quiet)
        };
        let fallback = crate::icons::fallback(icon);
        grid.glyph(side as f32, y, icon, color, fallback, theme.sidebar);
        let right = area.right().saturating_sub(2);
        let font = Font {
            size: DETAIL_SIZE,
            ..Font::default()
        };
        let place = role.place.as_str();
        let wide = measure.width(place, font).ceil() as u16;
        let stop = right.saturating_sub(wide + 1).max(side + 3);
        grid.label(side + 2, y, &role.name, words, stop);
        grid.label_right_at(end, right, y, place, lives, DETAIL_SIZE);
        if rows > 1 {
            note_row(grid, (side + 2, right), y + 1, &role.note, dim, measure);
        }
    }

    /// The box that gives each agent started here a worktree of its own, where its mark would
    /// be, its words where an agent's name is, and what it means under them, quietly.
    fn draw_own_worktree(
        &self,
        grid: &mut Grid,
        area: Rect,
        (y, rows): (u16, u16),
        on: bool,
        (measure, theme): (&dyn Measure, &Theme),
    ) {
        let dim = Style {
            fg: theme.gutter.fg,
            ..theme.sidebar
        };
        let side = area.x + 2;
        let right = area.right().saturating_sub(2);
        let colour = if on { theme.accent } else { theme.gutter.fg };
        let shown = Style {
            fg: colour,
            painted: true,
            ..theme.sidebar
        };
        grid.put_str(side, y, if on { "☑" } else { "☐" }, shown, side + 1);
        if !measure.in_cells() {
            // A rounded box a mark's size, as a to-do's is, with a tick in it when it's on.
            let mark = 16.0 / 37.0;
            let top = y as f32 + (1.0 - mark) / 2.0;
            let size = 16.0 / 17.0;
            grid.panel(
                Bounds::cells(side as f32, top, size, mark),
                8,
                None,
                Some(colour),
            );
            if on {
                grid.paint.push(Paint::Icon {
                    bounds: Bounds::cells(side as f32, top, size, mark),
                    icon: Icon::Check,
                    color: colour,
                });
            }
        }
        grid.label(side + 2, y, OWN_WORKTREE, theme.sidebar, right);
        if rows > 1 {
            note_row(
                grid,
                (side + 2, right),
                y + 1,
                OWN_WORKTREE_NOTE,
                dim,
                measure,
            );
        }
    }

    /// The harness's row: with none approved, setting one up, "none yet" at its end; with one,
    /// its workflow in words, whether it runs, and a Manage button. What's under it says what
    /// a harness is, or who leads and the revision approved.
    fn draw_harness(
        &self,
        grid: &mut Grid,
        (area, end): (Rect, f32),
        (y, rows, hovered): (u16, u16, bool),
        (measure, theme): (&dyn Measure, &Theme),
    ) {
        let dim = Style {
            fg: theme.gutter.fg,
            ..theme.sidebar
        };
        let side = area.x + 2;
        let right = area.right().saturating_sub(2);
        let font = Font {
            size: DETAIL_SIZE,
            ..Font::default()
        };
        let fallback = crate::icons::fallback(Icon::Harness);
        grid.glyph(
            side as f32,
            y,
            Icon::Harness,
            theme.activity.fg,
            fallback,
            theme.sidebar,
        );
        let (title, note) = match &self.list.harness {
            None => {
                let wide = measure.width(NO_HARNESS, font).ceil() as u16;
                let stop = right.saturating_sub(wide + 1).max(side + 3);
                grid.label(side + 2, y, SET_UP_HARNESS, theme.sidebar, stop);
                grid.label_right_at(end, right, y, NO_HARNESS, dim, DETAIL_SIZE);
                return self.harness_note_row(grid, area, (y, rows), HARNESS_NOTE, dim, measure);
            }
            Some(harness) => (&harness.title, &harness.note),
        };
        // The button at the row's end, a quiet one, lighter under the pointer, as every
        // button at the end of a row is.
        let cells = crate::measures::button_cells(MANAGE, measure);
        let wide = cells.chars().count() as u16;
        let x = right.saturating_sub(wide);
        let ground = if hovered {
            theme.row_hover
        } else {
            theme.sidebar.bg
        };
        let quiet = theme.quiet_button(ground);
        let fill = if hovered {
            theme.quiet_button(quiet)
        } else {
            quiet
        };
        let style = Style {
            fg: theme.sidebar.fg,
            bg: if measure.in_cells() {
                fill
            } else {
                theme.sidebar.bg
            },
            ..theme.sidebar
        };
        let from = grid.painted_so_far();
        grid.row_button((x, y), &cells, MANAGE, fill, style);
        grid.lift_since(from, crate::measures::row_button_foot_lift(measure));
        // Whether it runs, quiet, before the button.
        let state = match &self.list.harness {
            Some(h) if h.paused => "paused",
            _ => "running",
        };
        let state_end = x.saturating_sub(crate::measures::BUTTON_GAP);
        let state_wide = measure.width(state, font).ceil() as u16;
        grid.label_right_at(state_end as f32, state_end, y, state, dim, DETAIL_SIZE);
        let stop = state_end.saturating_sub(state_wide + 1).max(side + 3);
        grid.label(side + 2, y, title, theme.sidebar, stop);
        self.harness_note_row(grid, area, (y, rows), note, dim, measure);
    }

    /// The harness row's second line, quiet, under its words.
    fn harness_note_row(
        &self,
        grid: &mut Grid,
        area: Rect,
        (y, rows): (u16, u16),
        note: &str,
        dim: Style,
        measure: &dyn Measure,
    ) {
        if rows > 1 {
            let right = area.right().saturating_sub(2);
            note_row(grid, (area.x + 4, right), y + 1, note, dim, measure);
        }
    }

    /// One worktree: its branch, how much has changed in it, and under the pointer what a
    /// click on it opens, before that count.
    fn draw_worktree(
        &self,
        grid: &mut Grid,
        (area, row_end): (Rect, f32),
        (y, rows, hovered): (u16, u16, bool),
        index: usize,
        (measure, theme): (&dyn Measure, &Theme),
    ) {
        let dim = Style {
            fg: theme.gutter.fg,
            ..theme.sidebar
        };
        let side = area.x + 2;
        let worktree = &self.list.trees[index];
        let folder = worktree.folder.clone();
        let detached = worktree.branch == "detached";
        let title = if detached {
            folder.clone().unwrap_or_else(|| worktree.branch.clone())
        } else {
            worktree.branch.clone()
        };
        let right = area.right().saturating_sub(2);
        // Where what stands at the row's end starts, which the branch's name stops short of.
        let mut end = row_end;
        if worktree.changes > 0 {
            let count = format!("{} changed", worktree.changes);
            let badge = Style {
                fg: theme.git_modified,
                ..theme.sidebar
            };
            grid.label_right_at(row_end, right, y, &count, badge, DETAIL_SIZE);
            let font = Font {
                size: DETAIL_SIZE,
                ..Font::default()
            };
            end -= measure.width(&count, font) + REVIEW_GAP;
        }
        if hovered {
            let ground = theme.sidebar;
            let (tall, gap) = REVIEW_ICON;
            let words = end - measure.width(REVIEW, Font::default());
            let icon = words - gap - tall * 2.0;
            if icon > side as f32 + 4.0 {
                let top = y as f32 + (1.0 - tall) / 2.0;
                grid.paint.push(Paint::Icon {
                    bounds: Bounds::cells(icon, top, tall * 2.0, tall),
                    icon: Icon::Diff,
                    color: theme.sidebar.fg,
                });
                let cell = words.floor() as u16;
                let shown = Style {
                    painted: true,
                    ..ground
                };
                grid.put_str(cell.saturating_sub(2), y, "±", shown, cell);
                grid.label_at(words, cell, y, REVIEW, ground, right, 100);
                end = icon;
            }
        }
        let stop = (end.floor() as u16).saturating_sub(1).max(side);
        grid.label(side, y, &title, theme.sidebar, stop);
        if rows > 1 {
            let place = if detached {
                "Detached HEAD".to_string()
            } else {
                folder.unwrap_or_default()
            };
            let x = side as f32;
            grid.label_at(x, side, y + 1, &place, dim, area.right(), DETAIL_SIZE);
        }
    }
}

/// One agent's row: its program's mark, its name, and at the row's end how long since what
/// it's doing changed and what that is: turning while it works, a chip while it needs you, a
/// green dot when it's done and nobody has looked, and nothing while it's idle. How long ago
/// stands in one column down the list, before room as wide as the "needs you" chip. A helper
/// stands two columns in for each agent over it, with a line bent round from that one's mark;
/// one in a section of its own says who started it, `from`. What stands at its end ends at
/// `row_end` (`row_end`).
fn draw_row(
    grid: &mut Grid,
    (area, y, row_end, states): (Rect, u16, f32, bool),
    (row, depth, from): (&Row, u8, Option<&str>),
    (folded, allows): (Option<usize>, bool),
    (measure, theme): (&dyn Measure, &Theme),
) -> Option<Rect> {
    let side = area.x + 2 + 2 * u16::from(depth);
    let color = crate::icons::icon_colour(row.icon, theme);
    // Any other program's square has its initial, the letter itself on cells.
    if let Some(letter) = crate::icons::initial(row.icon, &row.name) {
        let size = cellix_render::GLYPH;
        let bounds = Bounds::cells(
            side as f32 - cellix_render::GLYPH_LEAD,
            y as f32 + (1.0 - size) / 2.0,
            2.0,
            size,
        );
        crate::icons::paint_program_mark(
            grid,
            bounds,
            (row.icon, color, Some(letter)),
            theme.sidebar.bg,
        );
        let style = Style {
            painted: true,
            ..theme.sidebar
        };
        grid.put_str(
            side,
            y,
            letter.encode_utf8(&mut [0; 4]),
            style,
            grid.width(),
        );
    } else {
        grid.glyph(
            side as f32,
            y,
            row.icon,
            color,
            crate::icons::fallback(row.icon),
            theme.sidebar,
        );
    }
    let right = area.right().saturating_sub(2);
    // The state at the very end, and how long ago before it. Where there are pictures, its
    // ink ends where the row's end is, as the "needs you" chip does: the green dot ended
    // 11 px short of the chip, 36 px from the band under the pointer (m2).
    let size = crate::program_tabs::MARK_SIZE;
    let square = size * crate::measures::rows_to_columns(measure) / measure.row_air();
    let at = |ink: f32| {
        if measure.in_cells() {
            right as f32 - STATE_WIDTH + 0.3
        } else {
            row_end - square * ink / 24.0
        }
    };
    match row.urgency {
        Urgency::Working => {
            // The ring's ink ends 1.4 of its square's 24 parts before the square does.
            grid.spinner(at(22.6), y, size, theme.accent, theme.sidebar);
        }
        Urgency::Done => {
            // A dot's ink is 12 of the 24, from the 6th.
            grid.dot(at(18.0), y, size, theme.git_added, theme.sidebar);
        }
        Urgency::NeedsYou | Urgency::Idle => {}
    }
    if row.urgency == Urgency::NeedsYou {
        let look = (measure, theme);
        draw_needs_you(
            grid,
            (row_end, y),
            (want_of(row), allows),
            look,
            theme.sidebar.bg,
        );
    }
    // Every row keeps the chip's room for its state, an idle row's empty, so how long ago is
    // one column down the list: one kind of value to a column. At an idle row's end, its time
    // stood 139 px right of every other row's, in the column the states are in (the release
    // review of 0.12.0, m2-agents-urgency). Its letters keep the cells they had, before the
    // chip's own. Where no row shows a state, there's no such column, and the times end at
    // the row's end with every other row's last word: they stood 130 px short of it (#126,
    // 14-agents).
    let room = if states {
        chip_width(measure) + AGO_GAP
    } else {
        0.0
    };
    let end = row_end - room;
    let mut cells = f32::from(right) - room;
    let dim = Style {
        fg: theme.gutter.fg,
        ..theme.sidebar
    };
    if let Some(said) = row.ago.clone().or_else(|| row.since.map(ago)) {
        let font = Font {
            size: DETAIL_SIZE,
            ..Font::default()
        };
        let wide = measure.width(&said, font);
        grid.label_right_at(end, cells.floor() as u16, y, &said, dim, DETAIL_SIZE);
        cells -= wide + AGO_GAP;
    }
    // A name is in the words' own colour, for a press on its row brings its tab forward: in
    // the quiet colour an idle one's read as the menus' "not installed", which does nothing.
    // How long ago is what's quiet. An agent doing something is bold; one idle, and a helper,
    // which stands under the agent it works for, aren't: a helper as bold as its agent read
    // as its equal (0.11.0's review of `next`, m2 and 172).
    let helper = depth > 0 || from.is_some();
    let name = Style {
        bold: row.urgency != Urgency::Idle && !helper,
        ..theme.sidebar
    };
    let stop = (cells.floor() as u16).max(side + 3);
    let text = crate::measures::elide(&row.name, f32::from(stop - side - 2), measure);
    // On the line of the quieter words after it and of how long ago.
    let named = grid.painted_so_far();
    let mut after = grid.label(side + 2, y, &text, name, stop);
    grid.lift_since(named, crate::measures::rise_to(DETAIL_SIZE, measure));
    let bold = Font {
        bold: name.bold,
        ..Font::default()
    };
    let mut x = (side + 2) as f32 + measure.width(&text, bold) + HELPER_GAP;
    let mut fold = None;
    if row.family.folded.is_some() {
        let at = (x - 0.4, after);
        let (cells, next) = draw_fold(grid, at, y, (folded, stop), measure, dim);
        (x, after) = next;
        fold = Some(cells);
    }
    // After its name, quietly: what its tab is called, its conversation's title or the
    // name the person gave it, cut to the room there is and gone first in a narrow pane,
    // so the name stays whole (#199). A helper with no such title says it is one, under its
    // agent "helper", and in a section of its own who started it, as peek's header says.
    let said = match from {
        _ if !row.title.is_empty() => row.title.clone(),
        Some(parent) => format!("from {parent}"),
        None if depth > 0 => HELPER.to_string(),
        None => return fold,
    };
    if text != row.name {
        return fold;
    }
    let font = Font {
        size: DETAIL_SIZE,
        ..Font::default()
    };
    let room = f32::from(stop) - x;
    // As `elide_in` cuts, to the room or less: on cells a title cut to fit fills the room
    // exactly, and taking only what's narrower than it dropped every cut title there.
    let fits = |words: &str| measure.width(words, font) <= room;
    let shown = if fits(&said) {
        said
    } else if row.title.is_empty() {
        return fold;
    } else {
        // Cut where it's said in the smaller letters, and only where enough stays to read.
        let cut = crate::measures::elide_in(&said, room, font, measure);
        if cut.chars().count() < TITLE_LEAST || !fits(&cut) {
            return fold;
        }
        cut
    };
    grid.label_at(x, after + 1, y, &shown, dim, stop, DETAIL_SIZE);
    fold
}

/// The fewest letters of an agent's title its row shows, its "…" among them: fewer read as
/// nothing, and it gives way whole (#199).
const TITLE_LEAST: usize = 6;

/// The lines a helper's row hangs from, on the `rows` rows from `y`: at its own step, down from
/// under its agent's mark and across to its own, and on down where another stands under the
/// same agent; at each step over that, down past it where that agent has more. `places` gives a
/// step's line's column and where it ends across, and its cell. In the lead's colour, or the
/// quiet one under a heading; "├", "└" and "│" on cells. Both lists of agents draw it so.
pub fn paint_thread(
    grid: &mut Grid,
    (y, rows): (u16, u16),
    places: &dyn Fn(u8) -> ((f32, f32), u16),
    (goes, family): (&[bool], Family),
    (measure, theme): (&dyn Measure, &Theme),
    ground: Style,
) {
    let line = match family.hangs {
        Some(slot) => theme.lead(slot),
        None => mix(theme.text.fg, ground.bg, ELBOW_SHARE),
    };
    for (i, on) in goes.iter().enumerate() {
        let own = i + 1 == goes.len();
        let ((from, to), cell) = places(i as u8);
        if measure.in_cells() {
            let style = Style { fg: line, ..ground };
            let mark = match (own, on) {
                (true, true) => "├",
                (true, false) => "└",
                (false, true) => "│",
                (false, false) => continue,
            };
            grid.put_str(cell, y, mark, style, cell + 1);
            for under in (y + 1..y + rows).filter(|_| *on) {
                grid.put_str(cell, under, "│", style, cell + 1);
            }
            continue;
        }
        if !own && !on {
            continue;
        }
        let top = f32::from(y) - ELBOW_TOP;
        let middle = f32::from(y) + 0.5;
        let foot = if *on { f32::from(y + rows) } else { middle };
        grid.hairline(Bounds::cells(from, top, 0.0, foot - top), line);
        if own {
            let across = (to - ELBOW_END - from).max(0.2);
            grid.hairline(Bounds::cells(from, middle, across, 0.0), line);
        }
    }
}

/// The chevron after a lead's name, pointing right with how many are under it while they're
/// folded away. Gives the cells a press on it finds, and where what follows stands.
pub fn draw_fold(
    grid: &mut Grid,
    (x, cell): (f32, u16),
    y: u16,
    (folded, stop): (Option<usize>, u16),
    measure: &dyn Measure,
    dim: Style,
) -> (Rect, (f32, u16)) {
    let (icon, fallback) = if folded.is_some() {
        (Icon::ChevronRight, "▸")
    } else {
        (Icon::ChevronDown, "▾")
    };
    // Its letter stands a column after the name's own cells: from where it's painted, it took
    // the place of one of the name's letters, and on cells it read as its last.
    let letter = cell + 1;
    let at = if measure.in_cells() {
        f32::from(letter)
    } else {
        x
    };
    if letter < stop {
        let painted = Style {
            painted: !measure.in_cells(),
            ..dim
        };
        grid.put_str(letter, y, fallback, painted, stop);
    }
    if !measure.in_cells() && at.ceil() as u16 + 2 <= stop {
        let size = cellix_render::SMALL_GLYPH;
        grid.paint.push(cellix_render::Paint::Icon {
            bounds: Bounds::cells(at, f32::from(y) + (1.0 - size) / 2.0, 2.0, size),
            icon,
            color: dim.fg,
        });
    }
    let press = Rect::new((at.floor() as u16).saturating_sub(1), y, 4, 1);
    let (mut next, mut next_cell) = (at + 2.2, letter + 2);
    if let Some(count) = folded {
        let said = count.to_string();
        let font = Font {
            size: DETAIL_SIZE,
            ..Font::default()
        };
        if measure.in_cells() {
            next = f32::from(next_cell);
        }
        next_cell = grid.label_at(next, next_cell, y, &said, dim, stop, DETAIL_SIZE) + 1;
        next += measure.width(&said, font) + HELPER_GAP;
    }
    (press, (next, next_cell))
}

/// The quiet line over an ended lead's helpers, with what it offers at its end where there's
/// room for both.
fn draw_heading(
    grid: &mut Grid,
    (area, y, end): (Rect, u16, f32),
    name: &str,
    (measure, theme): (&dyn Measure, &Theme),
) {
    let dim = Style {
        fg: theme.gutter.fg,
        ..theme.sidebar
    };
    let accent = Style {
        fg: theme.accent,
        ..theme.sidebar
    };
    let font = Font {
        size: DETAIL_SIZE,
        ..Font::default()
    };
    let side = area.x + 2;
    let offer = measure.width(PUT_UNDER, font);
    let room = end - f32::from(side);
    let both = measure.width(name, font) + offer + 2.0 <= room;
    let stop = if both { end - offer - 1.0 } else { end };
    let said = crate::measures::elide_in(name, stop - f32::from(side), font, measure);
    grid.label_at(
        f32::from(side),
        side,
        y,
        &said,
        dim,
        stop.ceil() as u16,
        DETAIL_SIZE,
    );
    if both {
        grid.label_right_at(end, end.floor() as u16, y, PUT_UNDER, accent, DETAIL_SIZE);
    }
}

/// The word after a helper's name, and the room before it, in cells.
pub const HELPER: &str = "helper";
pub const HELPER_GAP: f32 = 1.0;

/// What an agent that needs the person wants: an answer where it asks a question ("Claude
/// asks: ..."), an approval otherwise; the pill a notification of it wears (#154).
pub fn want_of(row: &Row) -> Want {
    let question = row.family.question.unwrap_or_else(|| {
        // "Claude asks: ...", by its own name.
        (row.detail.find(" asks: ")).is_some_and(|at| at <= 24)
    });
    if question {
        Want::Question
    } else {
        Want::Approval
    }
}

/// How wide the pill that says an agent needs the person is, in columns: a notification's.
fn chip_width(measure: &dyn Measure) -> f32 {
    crate::want::want_pill_at(measure, 0.0, Want::Approval).width()
}

/// How wide that pill is at a row's end, saying what `want` does. On cells it's what it says,
/// so it ends where the row's other words do: a notification's stands from the left of the
/// longest verb's room, and "ASKS" from there ended three cells short.
pub fn said_width(want: Want, measure: &dyn Measure, allows: bool) -> f32 {
    if measure.in_cells() {
        crate::want::said_pill(measure, 0.0, want, allows).said_cells()
    } else {
        chip_width(measure)
    }
}

/// The pill that says what an agent needs of the person, at the end of its row: the one a
/// notification of it has, with its shape, its verb and the approval amber.
pub fn draw_needs_you(
    grid: &mut Grid,
    (end, y): (f32, u16),
    (want, allows): (Want, bool),
    (measure, theme): (&dyn Measure, &Theme),
    ground: Rgb,
) {
    let left = end - said_width(want, measure, allows);
    crate::want::said_pill(measure, left, want, allows).draw(grid, y, theme, ground);
}

/// `color` over `ground` at `share` of its strength.
fn mix(color: Rgb, ground: Rgb, share: f32) -> Rgb {
    let one = |a: u8, b: u8| (f32::from(a) * share + f32::from(b) * (1.0 - share)).round() as u8;
    Rgb(
        one(color.0, ground.0),
        one(color.1, ground.1),
        one(color.2, ground.2),
    )
}

/// An agent's line that says it meets another (`line_for`, and how many more there are) as it
/// fits in `room`: the file's name is cut first, then whom it's shared with goes, and how many
/// more there are is never cut, or one file is all it seems. None for any other words. Read
/// from the words, which are all a window attached to a workspace is sent.
pub fn fit_clash(line: &str, room: f32, font: Font, measure: &dyn Measure) -> Option<String> {
    let counted = line.strip_suffix(" more").and_then(|said| {
        let (said, count) = said.rsplit_once(" and ")?;
        (count.parse::<usize>().ok()).map(|_| line.split_at(said.len()))
    });
    let (said, more) = counted.unwrap_or((line, ""));
    let (does, who) = if said.ends_with(" does") {
        said.split_at(said.rfind(", as ")?)
    } else if said.ends_with(" wants") || said.ends_with(" holds") {
        said.split_at(said.rfind(", which ")?)
    } else {
        return None;
    };
    // A port is said whole; what's written is a file, whose name may be any length.
    let (does, file) = match does.find("Writes ") {
        Some(at) => does.split_at(at + "Writes ".len()),
        None => (does, ""),
    };
    let fits = |said: &String| measure.width(said, font) <= room;
    let cut = |who: &str| {
        let ends = (file.char_indices().rev().map(|(at, _)| at)).take_while(|at| *at > 0);
        ends.map(|at| format!("{does}{}…{who}{more}", file[..at].trim_end()))
            .find(fits)
    };
    let least = || {
        let left = (room - measure.width(more, font)).max(0.0);
        let does = crate::measures::elide_in(does.trim_end(), left, font, measure);
        format!("{does}{more}")
    };
    Some(
        (Some(line.to_string()).filter(fits))
            .or_else(|| cut(who))
            .or_else(|| Some(format!("{does}{file}{more}")).filter(fits))
            .or_else(|| cut(""))
            .unwrap_or_else(least),
    )
}

/// What a list of agents says where the shell's PATH couldn't be read.
pub const SHELL_NOTE: &str =
    "Couldn't read your shell's PATH: agents installed by nvm or similar may be missing";
