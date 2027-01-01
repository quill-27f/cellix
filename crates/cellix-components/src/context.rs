//! Agent Context in the sidebar, as both renderers draw it: what an agent works from in this
//! project. Its instructions in the order it reads them, its skills, subagents, commands, hooks
//! and MCP servers, what its last session read and how full its context got, and gentle checks
//! on all of it. Every row opens the file it comes from; nothing here writes.

use std::cell::Cell;
use std::collections::HashSet;
use std::time::{Duration, SystemTime};

use cellix_render::{ALL_CORNERS, Bounds, Font, Grid, Icon, Measure, Rect, Rgb, Style};
use cellix_wire::context::{Check, File, Instruction, Kind, Page, Row, Usage};

use crate::agent_task::tokens;
use crate::measures::elide;
use crate::theme::Theme;
use crate::wrap::wrap;

const SIDE: u16 = 2;
/// Rows a section shows before "Show all".
const SHORT_LIST: usize = 8;
/// Checks wrap over several rows each, so fewer show before "Show N more".
const SHORT_CHECKS: usize = 3;
/// Rows a check's words take at most; the rest ends in "…". Three, which holds the longest
/// of them in a sidebar at words of 13 pt; two held them at 11.
const CHECK_ROWS: usize = 3;
/// Cells a quiet detail needs free beside a name before any of it is shown.
const ROOM: f32 = 3.0;
/// Letters a quiet detail cut short keeps at least, or none of it is shown.
const KEPT: usize = 12;
/// The space between a name and its quiet detail, as Source Control sets it.
const GAP: f32 = 0.8;
/// Where the context bar sits in its row, and how tall it is, in rows.
const BAR_TOP: f32 = 0.33;
const BAR_HEIGHT: f32 = 0.34;
/// Columns the row numbers of instructions take, so names line up with checks' words.
const NUMBER: u16 = 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Section {
    Checks,
    Instructions,
    Skills,
    Commands,
    Hooks,
    Mcp,
    Read,
}

impl Section {
    fn title(self) -> &'static str {
        match self {
            Section::Checks => "CHECKS",
            Section::Instructions => "INSTRUCTIONS",
            Section::Skills => "SKILLS AND SUBAGENTS",
            Section::Commands => "COMMANDS",
            Section::Hooks => "HOOKS",
            Section::Mcp => "MCP SERVERS",
            Section::Read => "READ LAST SESSION",
        }
    }

    /// What an empty section says, so each names what would fill it.
    fn empty(self, agent: &str) -> String {
        match self {
            Section::Checks => "Nothing to look at".into(),
            Section::Instructions => format!("No instructions for {}", agent),
            Section::Skills => "None here or in your settings".into(),
            Section::Commands => "No commands of your own".into(),
            Section::Hooks => "No hooks".into(),
            Section::Mcp => "No MCP servers".into(),
            Section::Read => "No session yet".into(),
        }
    }
}

/// What a click in the panel lands on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hit {
    /// The agent picker: show the next agent.
    Agent,
    Fold(Section),
    More(Section),
    /// A row, to open the file it comes from.
    Open(Row),
}

#[derive(Clone, Debug, PartialEq)]
enum Line {
    Title,
    Agent,
    Meter,
    Bar,
    Note,
    Gap,
    Heading(Section, usize),
    /// One row of a check's words, which wrap rather than run off the panel.
    Check(usize, usize),
    Instruction(usize),
    Item(usize),
    /// A skill the session was told of that isn't in a file here, as a plugin's.
    Listed(usize),
    File(usize),
    More(Section, usize),
    Empty(Section),
}

/// The panel as one window has it: what was read, and what's folded, scrolled to and picked.
#[derive(Debug)]
pub struct View {
    pub page: Page,
    folded: HashSet<Section>,
    open: HashSet<Section>,
    top: usize,
    /// The panel's width when last drawn or clicked, which checks wrap to.
    width: Cell<u16>,
    /// The row last opened, which stays marked, and its name.
    selected: Option<(Row, String)>,
}

impl Default for View {
    fn default() -> Self {
        let folded = [Section::Commands, Section::Hooks, Section::Mcp];
        Self {
            page: Page::default(),
            folded: folded.into_iter().collect(),
            open: HashSet::new(),
            top: 0,
            width: Cell::new(30),
            selected: None,
        }
    }
}

impl View {
    /// Takes what was read in place of what's shown. Another agent's starts at its top, and a
    /// row that's another file's now is marked no longer.
    pub fn take(&mut self, page: Page) {
        if page.agent != self.page.agent {
            self.top = 0;
        }
        self.page = page;
        if self.page.loaded
            && let Some((row, name)) = &self.selected
            && self.name_of(*row) != Some(name)
        {
            self.selected = None;
        }
    }

    fn name_of(&self, row: Row) -> Option<&String> {
        match row {
            Row::Instruction(i) => self.page.instructions.get(i as usize).map(|f| &f.name),
            Row::Item(i) => self.page.items.get(i as usize).map(|f| &f.name),
            Row::File(i) => self.page.files.get(i as usize).map(|f| &f.name),
            _ => None,
        }
    }

    /// The row a line is, where it's one of a list.
    fn row_of_line(&self, line: &Line) -> Option<Row> {
        Some(match line {
            Line::Check(i, _) => Row::Check(*i as u32),
            Line::Instruction(i) => Row::Instruction(*i as u32),
            Line::Item(i) => Row::Item(*i as u32),
            Line::Listed(i) => Row::Listed(*i as u32),
            Line::File(i) => Row::File(*i as u32),
            _ => return None,
        })
    }

    pub fn scroll_by(&mut self, delta: isize, measure: &dyn Measure) {
        let most = self.lines(measure).len().saturating_sub(1);
        self.top = self.top.saturating_add_signed(delta).min(most);
    }

    /// Cells a check's words have: the panel less its sides and the mark.
    fn check_width(&self) -> f32 {
        self.width.get().saturating_sub(SIDE * 2 + 3).max(12) as f32
    }

    /// A check's words in rows as wide as they're drawn, at most `CHECK_ROWS` of them.
    fn check_text(&self, measure: &dyn Measure, check: &Check) -> Vec<String> {
        let width = self.check_width();
        let mut rows = wrap(&check.message, width, measure);
        if rows.len() > CHECK_ROWS {
            let rest = rows[CHECK_ROWS - 1..].join(" ");
            rows.truncate(CHECK_ROWS - 1);
            rows.push(elide(&rest, width, measure));
        }
        rows
    }

    fn check_rows(&self, measure: &dyn Measure) -> Vec<Line> {
        let each = self.page.checks.iter().enumerate();
        let rows = each
            .map(|(i, c)| (0..self.check_text(measure, c).len()).map(move |p| Line::Check(i, p)));
        rows.flatten().collect()
    }

    /// Whether a section shows only its heading. One with nothing in it does until opened.
    fn is_folded(&self, section: Section, count: usize) -> bool {
        if count == 0 && section != Section::Checks {
            !self.open.contains(&section)
        } else {
            self.folded.contains(&section)
        }
    }

    fn items(&self, section: Section) -> Vec<usize> {
        let wanted = |kind: Kind| match section {
            Section::Skills => matches!(kind, Kind::Skill | Kind::Subagent | Kind::Extension),
            Section::Commands => kind == Kind::Command,
            Section::Hooks => kind == Kind::Hook,
            Section::Mcp => kind == Kind::Mcp,
            _ => false,
        };
        let items = self.page.items.iter().enumerate();
        items
            .filter(|(_, i)| wanted(i.kind))
            .map(|(n, _)| n)
            .collect()
    }

    fn lines(&self, measure: &dyn Measure) -> Vec<Line> {
        let mut lines = vec![Line::Title, Line::Agent];
        if self.page.usage.is_some() {
            lines.extend([Line::Meter, Line::Bar]);
        }
        lines.extend([Line::Note, Line::Gap]);
        if !self.page.loaded {
            return lines;
        }
        let section = |lines: &mut Vec<Line>, section: Section, rows: Vec<Line>| {
            if section == Section::Checks && rows.is_empty() {
                return;
            }
            // A check wrapped over rows is still one check: count and cut whole ones.
            let starts = |line: &Line| !matches!(line, Line::Check(_, part) if *part > 0);
            let count = rows.iter().filter(|l| starts(l)).count();
            let folded = self.is_folded(section, count);
            // Folded headings stack, as VS Code's do.
            if folded
                && matches!(lines.as_slice(), [.., Line::Heading(s, c), Line::Gap] if self.is_folded(*s, *c))
            {
                lines.pop();
            }
            lines.push(Line::Heading(section, count));
            if !folded {
                if rows.is_empty() {
                    lines.push(Line::Empty(section));
                }
                let short = if section == Section::Checks {
                    SHORT_CHECKS
                } else {
                    SHORT_LIST
                };
                let all = self.open.contains(&section) || count <= short + 1;
                let shown = if all { count } else { short };
                let mut seen = 0;
                lines.extend(rows.into_iter().take_while(|line| {
                    seen += usize::from(starts(line));
                    seen <= shown
                }));
                if count > shown {
                    lines.push(Line::More(section, count - shown));
                }
            }
            lines.push(Line::Gap);
        };
        section(&mut lines, Section::Checks, self.check_rows(measure));
        let instructions = (0..self.page.instructions.len())
            .map(Line::Instruction)
            .collect();
        section(&mut lines, Section::Instructions, instructions);
        let mut skills: Vec<Line> = self
            .items(Section::Skills)
            .into_iter()
            .map(Line::Item)
            .collect();
        skills.extend((0..self.page.listed.len()).map(Line::Listed));
        section(&mut lines, Section::Skills, skills);
        if self.page.sessions {
            let files = (0..self.page.files.len()).map(Line::File).collect();
            section(&mut lines, Section::Read, files);
        }
        // Folded by default, so last: open sections don't sit between closed ones.
        for kind in [Section::Commands, Section::Hooks, Section::Mcp] {
            section(
                &mut lines,
                kind,
                self.items(kind).into_iter().map(Line::Item).collect(),
            );
        }
        lines
    }

    pub fn hit(&self, area: Rect, y: u16, measure: &dyn Measure) -> Option<Hit> {
        self.width.set(area.w);
        let row = y.checked_sub(area.y)? as usize + self.top;
        match self.lines(measure).into_iter().nth(row)? {
            Line::Agent => Some(Hit::Agent),
            Line::Heading(section, _) => Some(Hit::Fold(section)),
            Line::More(section, _) => Some(Hit::More(section)),
            line => self.row_of_line(&line).map(Hit::Open),
        }
    }

    /// Acts on a click that changes only the panel. Returns what's left to do.
    pub fn click(&mut self, hit: Hit, measure: &dyn Measure) -> Option<Hit> {
        match hit {
            Hit::Fold(section) => {
                let count = (self.lines(measure).into_iter()).find_map(|line| match line {
                    Line::Heading(s, count) if s == section => Some(count),
                    _ => None,
                });
                let set = if count == Some(0) && section != Section::Checks {
                    &mut self.open
                } else {
                    &mut self.folded
                };
                if !set.remove(&section) {
                    set.insert(section);
                }
                None
            }
            Hit::More(section) => {
                self.open.insert(section);
                None
            }
            Hit::Open(row) => {
                let there = match row {
                    Row::Instruction(i) => {
                        (self.page.instructions.get(i as usize)).is_some_and(|f| f.exists)
                    }
                    Row::Listed(_) => false,
                    _ => true,
                };
                if there {
                    self.selected = self.name_of(row).map(|name| (row, name.clone()));
                }
                Some(hit)
            }
            Hit::Agent => Some(hit),
        }
    }

    pub fn draw(
        &self,
        grid: &mut Grid,
        area: Rect,
        hover: Option<(u16, u16)>,
        measure: &dyn Measure,
        theme: &Theme,
    ) {
        self.width.set(area.w);
        grid.fill(area, theme.sidebar);
        let quiet = Style {
            fg: theme.gutter.fg,
            ..theme.sidebar
        };
        let tone = |fg: Rgb| Style {
            fg,
            ..theme.sidebar
        };
        let left = area.x + SIDE;
        let right = area.right().saturating_sub(SIDE);
        let shown: Vec<Line> = self
            .lines(measure)
            .into_iter()
            .skip(self.top)
            .take(area.h as usize)
            .collect();
        let hover_row = hover
            .filter(|h| area.contains(h.0, h.1))
            .map(|h| (h.1 - area.y) as usize);
        // A check wrapped over rows lights as one, as it opens as one.
        let hovered_check = hover_row.and_then(|r| match shown.get(r) {
            Some(Line::Check(i, _)) => Some(*i),
            _ => None,
        });
        for (row, line) in shown.iter().enumerate() {
            let y = area.y + row as u16;
            let whole = Rect::new(area.x, y, area.w, 1);
            let hovered = hover_row == Some(row);
            let clickable = !matches!(
                line,
                Line::Title
                    | Line::Meter
                    | Line::Bar
                    | Line::Note
                    | Line::Gap
                    | Line::Empty(_)
                    | Line::Agent
                    | Line::Check(..)
            );
            // The row it was opened from, not every row that lists the same file.
            let selected = self.selected.is_some()
                && self.row_of_line(line) == self.selected.as_ref().map(|(row, _)| *row);
            if (hovered && clickable) || selected {
                let wash = if selected {
                    theme.row_active
                } else {
                    theme.row_hover
                };
                grid.panel(
                    crate::measures::band(whole, 0.0, 0.06, measure),
                    14,
                    Some(wash),
                    None,
                );
            }
            match line {
                Line::Title => {
                    crate::sidebar::title(grid, whole, "Agent Context", theme);
                }
                Line::Agent => self.draw_agent(grid, (left, right, y), (measure, theme)),
                Line::Meter => {
                    let Some(usage) = self.page.usage else {
                        continue;
                    };
                    let (total, window) = (usage.total, usage.window);
                    let figure = format!(
                        "{} of {} · {}%",
                        tokens(total),
                        tokens(window),
                        total * 100 / window.max(1)
                    );
                    // The figure matters more than its name: drop "Context" when both don't fit.
                    let font = Font::default();
                    let named = measure.width("Context", font) + GAP + measure.width(&figure, font);
                    if named <= (right - left) as f32 {
                        grid.label(left, y, "Context", quiet, right);
                        let at = left as f32 + measure.width("Context", font) + GAP;
                        grid.label_at(at, at.ceil() as u16, y, &figure, theme.sidebar, right, 100);
                    } else {
                        grid.label(left, y, &figure, theme.sidebar, right);
                    }
                }
                Line::Bar => {
                    let Some(usage) = self.page.usage else {
                        continue;
                    };
                    self.draw_bar(
                        grid,
                        Rect::new(left, y, right.saturating_sub(left), 1),
                        usage,
                        theme,
                    );
                }
                Line::Note => {
                    let note = match &self.page.usage {
                        Some(usage) => {
                            let before = tokens(usage.before);
                            let conversation = tokens(usage.since);
                            if measure.in_cells() {
                                format!("{before} start · {conversation} since")
                            } else {
                                format!("{before} at the start · {conversation} since")
                            }
                        }
                        _ if !self.page.loaded => "Reading…".into(),
                        _ if measure.in_cells() => format!("What {} would load", self.page.agent),
                        _ => format!("What {} would load here", self.page.agent),
                    };
                    let note = elide(&note, f32::from(right.saturating_sub(left)), measure);
                    grid.label(left, y, &note, quiet, right);
                }
                Line::Gap => {}
                Line::Heading(section, count) => {
                    let warn =
                        *section == Section::Checks && self.page.checks.iter().any(|c| c.warns);
                    let number = if warn {
                        theme.warning()
                    } else {
                        theme.gutter.fg
                    };
                    let shown = count.to_string();
                    crate::sidebar::section_heading(
                        grid,
                        (left + 1, right, y),
                        (section.title(), Some((&shown, number))),
                        Some(self.is_folded(*section, *count)),
                        theme,
                    );
                }
                Line::Empty(section) => {
                    grid.label(left + 1, y, &section.empty(&self.page.agent), quiet, right);
                }
                Line::More(_, more) => {
                    let link = tone(theme.accent);
                    grid.label(left + 1, y, &format!("Show {more} more"), link, right);
                }
                Line::Check(i, part) => {
                    let Some(check) = self.page.checks.get(*i) else {
                        continue;
                    };
                    let starts_here = *part == 0 || row == 0;
                    if hovered_check == Some(*i) && starts_here {
                        let rows = shown[row..]
                            .iter()
                            .take_while(|l| matches!(l, Line::Check(j, _) if j == i))
                            .count() as f32;
                        let wash = Bounds::cells(
                            area.x as f32 + 0.4,
                            y as f32 + 0.06,
                            area.w as f32 - 0.8,
                            rows - 0.12,
                        );
                        grid.panel(wash, 14, Some(theme.row_hover), None);
                    }
                    if *part == 0 {
                        let (mark, colour) = if check.warns {
                            ("▲", theme.warning())
                        } else {
                            ("●", theme.accent)
                        };
                        grid.label(left + 1, y, mark, tone(colour), right);
                    }
                    let rows = self.check_text(measure, check);
                    let words = rows.get(*part).map_or("", String::as_str);
                    // The first row reads as the check's title, the rest as its detail.
                    let look = if *part == 0 { theme.sidebar } else { quiet };
                    grid.label(left + 3, y, words, look, right);
                }
                Line::Instruction(i) => {
                    let Some(file) = self.page.instructions.get(*i) else {
                        continue;
                    };
                    self.draw_instruction(grid, (left, right, y), file, (measure, theme));
                }
                Line::Item(i) => {
                    let Some(item) = self.page.items.get(*i) else {
                        continue;
                    };
                    let scope = match item.kind {
                        Kind::Subagent => format!("agent · {}", item.scope),
                        _ => item.scope.clone(),
                    };
                    let name = (item.name.as_str(), theme.sidebar);
                    row_of(
                        grid,
                        measure,
                        (left + 1, right, y),
                        name,
                        &item.about,
                        (&scope, quiet),
                        theme,
                    );
                }
                Line::Listed(i) => {
                    let Some((name, about)) = self.page.listed.get(*i) else {
                        continue;
                    };
                    let name = (name.as_str(), theme.sidebar);
                    row_of(
                        grid,
                        measure,
                        (left + 1, right, y),
                        name,
                        about,
                        ("plugin", quiet),
                        theme,
                    );
                }
                Line::File(i) => {
                    let Some(file) = self.page.files.get(*i) else {
                        continue;
                    };
                    draw_read(grid, measure, (left, right, y), file, theme);
                }
            }
            let check_on = matches!(line, Line::Check(i, _) if hovered_check == Some(*i));
            if measure.in_cells() && ((hovered && clickable) || selected || check_on) {
                let bg = if selected {
                    theme.row_active
                } else {
                    theme.row_hover
                };
                grid.set_style(whole, |s| Style { bg, ..s });
            }
        }
    }

    /// The agent shown, in a field that says it can be changed.
    fn draw_agent(
        &self,
        grid: &mut Grid,
        (left, right, y): (u16, u16, u16),
        (measure, theme): (&dyn Measure, &Theme),
    ) {
        let field = Rect::new(left - 1, y, right + 2 - left, 1);
        grid.field(field, theme.sidebar.bg, theme.input, theme.popup_border);
        let inside = Style {
            bg: theme.input,
            ..theme.sidebar
        };
        let quiet = Style {
            fg: theme.gutter.fg,
            ..inside
        };
        // The agent's own mark, as its tab and the Agents list have it: a blue dot stood
        // before every agent alike (0.11.0's final review, 81-context).
        let icon = crate::icons::program_icon(&self.page.agent, false, false);
        let colour = crate::icons::icon_colour(icon, theme);
        let fallback = crate::icons::fallback(icon);
        grid.small_glyph(left as f32, y, icon, colour, fallback, inside);
        let source = match self.page.wrote {
            Some(wrote) => ago(std::time::UNIX_EPOCH + Duration::from_secs(wrote)),
            None if self.page.sessions => "no session yet".into(),
            _ => "files only".into(),
        };
        let edge = right.saturating_sub(2);
        let name = (self.page.agent.as_str(), inside);
        let words = grid.painted_so_far();
        row_of(
            grid,
            measure,
            (left + 2, edge, y),
            name,
            &source,
            ("", quiet),
            theme,
        );
        // Raised in the box, as every text box's words are: "just now" has a tail.
        grid.lift_since(words, crate::measures::field_lift(measure));
        let chevron = (right - 2) as f32 + 0.2;
        grid.glyph(chevron, y, Icon::ChevronDown, theme.gutter.fg, "⌄", inside);
    }

    /// Name, then whose it is, then its size: the same columns on every row.
    fn draw_instruction(
        &self,
        grid: &mut Grid,
        (left, right, y): (u16, u16, u16),
        file: &Instruction,
        (measure, theme): (&dyn Measure, &Theme),
    ) {
        let quiet = Style {
            fg: theme.gutter.fg,
            ..theme.sidebar
        };
        // An import's arrow sits under its parent's name.
        let indent = file.depth * NUMBER;
        let x = left + 1 + indent;
        if let Some(n) = file.number {
            grid.label(x, y, &n.to_string(), quiet, right);
        }
        if file.imported {
            let arrow = Style {
                fg: theme.accent,
                ..theme.sidebar
            };
            if measure.in_cells() {
                grid.put_str(
                    x,
                    y,
                    "↳",
                    Style {
                        painted: true,
                        ..arrow
                    },
                    right,
                );
            } else {
                grid.label(x, y, "↳", arrow, right);
            }
        }
        let warn = file.over;
        let (look, tail) = if !file.exists {
            (quiet, "not there".to_string())
        } else {
            let size = match file.lines {
                1 => "1 line".to_string(),
                lines => format!("{lines} lines"),
            };
            (theme.sidebar, size)
        };
        let detail = if file.later {
            "read later"
        } else if file.imported {
            ""
        } else {
            file.scope.as_str()
        };
        let tail_look = Style {
            fg: if warn {
                theme.warning()
            } else {
                theme.gutter.fg
            },
            ..theme.sidebar
        };
        row_of(
            grid,
            measure,
            (x + NUMBER, right, y),
            (&file.name, look),
            detail,
            (&tail, tail_look),
            theme,
        );
    }

    fn draw_bar(&self, grid: &mut Grid, area: Rect, usage: Usage, theme: &Theme) {
        let window = usage.window.max(1) as f32;
        let colours = [
            theme.gutter.fg,
            theme.accent,
            theme.kind,
            theme.function,
            theme.string,
        ];
        // Paint, as the cell tier has the figure above it to go by.
        let width = area.w as f32;
        let (top, tall) = (area.y as f32 + BAR_TOP, BAR_HEIGHT);
        let track = Bounds::cells(area.x as f32, top, width, tall);
        grid.panel(track, 0, Some(theme.border), None);
        let mut x = area.x as f32;
        for (cells, colour) in bar_widths(&usage.parts, window, width)
            .into_iter()
            .zip(colours)
        {
            let cells = cells.min(area.right() as f32 - x);
            if cells > 0.0 {
                grid.panel(Bounds::cells(x, top, cells, tall), 0, Some(colour), None);
            }
            x += cells;
        }
        // Rounded ends, cut from whatever reaches them.
        grid.corners(track, 30, theme.sidebar.bg, ALL_CORNERS);
    }
}

/// The narrowest a part of the context bar is drawn, in cells, so a small part, as a few
/// hundred lines of instructions in a window of a million, still shows as itself.
const LEAST_PART: f32 = 0.35;
/// What the bar's round left end takes from its first part.
const ROUND_END: f32 = 0.3;

/// How wide each part of the bar is, in cells: its share of the window, but every part there
/// is at least `LEAST_PART` wide, and the first one more for the round end that cuts into it.
/// What that adds comes off the widest part, so the bar still ends where the context does.
fn bar_widths(tokens: &[u64], window: f32, width: f32) -> Vec<f32> {
    let mut cells: Vec<f32> = tokens
        .iter()
        .map(|t| *t as f32 / window.max(1.0) * width)
        .collect();
    let first = tokens.iter().position(|t| *t > 0);
    let mut added = 0.0;
    for (i, part) in cells.iter_mut().enumerate() {
        if tokens[i] == 0 {
            continue;
        }
        let least = LEAST_PART + if Some(i) == first { ROUND_END } else { 0.0 };
        if *part < least {
            added += least - *part;
            *part = least;
        }
    }
    let widest = (0..cells.len()).max_by(|a, b| cells[*a].total_cmp(&cells[*b]));
    if let Some(widest) = widest {
        let least = LEAST_PART
            + if Some(widest) == first {
                ROUND_END
            } else {
                0.0
            };
        cells[widest] = (cells[widest] - added).max(least);
    }
    cells
}

/// One list row: a name, a quiet detail a space after it where there's room, and a tail at
/// the right. Each gives way, cut with "…", before the tail does.
fn row_of(
    grid: &mut Grid,
    measure: &dyn Measure,
    (x, right, y): (u16, u16, u16),
    (name, look): (&str, Style),
    detail: &str,
    (tail, tail_look): (&str, Style),
    theme: &Theme,
) {
    let font = Font::default();
    let tail_width = if tail.is_empty() {
        0.0
    } else {
        measure.width(tail, font) + 1.0
    };
    let edge = right as f32 - tail_width;
    // Cut to the room by what it measures, so the label's own edge is the cell that room
    // ends in: at the cell before, a name that fit lost the end of its last letter.
    let name = elide(name, edge - x as f32, measure);
    grid.label(x, y, &name, look, edge.ceil() as u16);
    let at = x as f32 + measure.width(&name, font) + GAP;
    let cut = (!detail.is_empty() && edge - at >= ROOM).then(|| elide(detail, edge - at, measure));
    // Cut to a stub ("Revi…") a detail says nothing, so it's shown whole or with enough kept.
    let kept = |cut: &String| cut == detail || cut.trim_end_matches('…').chars().count() >= KEPT;
    if let Some(detail) = cut.filter(kept) {
        let quiet = Style {
            fg: theme.gutter.fg,
            ..look
        };
        grid.label_at(
            at,
            at.ceil() as u16,
            y,
            &detail,
            quiet,
            edge.ceil() as u16,
            100,
        );
    }
    if !tail.is_empty() {
        grid.label_right(right, y, tail, tail_look, 100);
    }
}

/// A file the session read: its name, its folder a space after, how it was used at the right.
fn draw_read(
    grid: &mut Grid,
    measure: &dyn Measure,
    (left, right, y): (u16, u16, u16),
    file: &File,
    theme: &Theme,
) {
    let mut how = Vec::new();
    if file.reads > 0 {
        how.push(format!("{}×", file.reads));
    }
    if file.edited {
        how.push("edited".to_string());
    }
    if file.stale {
        how.push("changed".to_string());
    }
    if file.tokens > 0 {
        how.push(format!("≈{}", tokens(file.tokens)));
    }
    let tail = how.join(" · ");
    let colour = if file.stale || file.reads > 2 {
        theme.warning()
    } else {
        theme.gutter.fg
    };
    let tail_look = Style {
        fg: colour,
        ..theme.sidebar
    };
    let name = (file.name.as_str(), theme.sidebar);
    row_of(
        grid,
        measure,
        (left + 1, right, y),
        name,
        &file.folder,
        (&tail, tail_look),
        theme,
    );
}

/// How long ago `when` was, as a person says it.
pub fn ago(when: SystemTime) -> String {
    let secs = SystemTime::now()
        .duration_since(when)
        .map_or(0, |d| d.as_secs());
    match secs {
        0..60 => "just now".into(),
        60..3600 => format!("{} min ago", secs / 60),
        3600..86_400 => format!("{} h ago", secs / 3600),
        _ => format!("{} days ago", secs / 86_400),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cellix_render::CellMeasure;

    #[test]
    fn every_part_of_the_context_bar_shows_in_a_window_of_a_million() {
        // System and tools, instructions, listings, files, conversation: 118k of 1M.
        let tokens = [8_000, 3_000, 0, 14_000, 93_000];
        let cells = bar_widths(&tokens, 1_000_000.0, 23.0);
        assert_eq!(cells[2], 0.0, "nothing there, nothing drawn");
        for i in [0, 1, 3, 4] {
            assert!(cells[i] >= LEAST_PART, "part {i}: {cells:?}");
        }
        assert!(
            cells[0] >= LEAST_PART + ROUND_END,
            "clear of the round end: {cells:?}"
        );
        let total: f32 = cells.iter().sum();
        let share = 118_000.0 / 1_000_000.0 * 23.0;
        assert!(
            (total - share).abs() < 0.01,
            "ends where the context does: {total} {share}"
        );
    }

    /// A check has three rows at most, where it had two: at words of 13 pt two rows of a
    /// sidebar cut "never in AGENTS.md" and "nothing is loaded there" off the two checks a
    /// project most often has. One too long for three still ends in "…".
    #[test]
    fn a_long_check_takes_three_rows_at_most_and_ends_in_an_ellipsis() {
        let panel = View::default();
        panel.width.set(24);
        let check = |message: &str| Check {
            message: message.into(),
            warns: false,
        };
        let long = "CLAUDE.md is 61,000 characters, which the agent reads in full every turn";
        let rows = panel.check_text(&CellMeasure, &check(long));
        assert_eq!(rows.len(), 3, "{rows:?}");
        assert!(rows[2].ends_with('…'), "{rows:?}");
        assert!(rows.iter().all(|r| r.chars().count() <= 24 - 7), "{rows:?}");
        // One that three rows hold is whole.
        let rows = panel.check_text(&CellMeasure, &check("CLAUDE.md is 61,000 characters long"));
        assert_eq!(rows.len(), 3, "{rows:?}");
        assert_eq!(rows.join(" "), "CLAUDE.md is 61,000 characters long");
    }

    /// A check that warns is marked in the warning colour, not in what changed's, which is
    /// blue now (the person's pick).
    #[test]
    fn a_warning_check_is_marked_in_the_warning_colour() {
        for theme in [Theme::default(), Theme::named(Some("light"))] {
            let mut panel = View::default();
            panel.page.checks = vec![Check {
                message: "AGENTS.md is cut off".into(),
                warns: true,
            }];
            panel.page.loaded = true;
            let mut grid = Grid::new(40, 30, theme.sidebar);
            panel.draw(
                &mut grid,
                Rect::new(0, 0, 40, 30),
                None,
                &CellMeasure,
                &theme,
            );
            let marks: Vec<_> = (0..30)
                .flat_map(|y| (0..40).map(move |x| (x, y)))
                .map(|(x, y)| grid.cell(x, y))
                .filter(|c| c.symbol == "▲")
                .collect();
            assert_eq!(marks.len(), 1, "one warning mark");
            assert_eq!(marks[0].style.fg, theme.warning(), "the mark");
            assert_ne!(theme.warning(), theme.git_modified, "not what changed");
        }
    }

    #[test]
    fn a_name_too_long_for_its_row_ends_in_an_ellipsis() {
        assert_eq!(elide("docs/STYLE.md", 13.0, &CellMeasure), "docs/STYLE.md");
        assert_eq!(elide("docs/STYLE.md", 8.0, &CellMeasure), "docs/ST…");
    }

    /// 0.11.0's tour (81-context): skills' descriptions cut to "Revi…" and "Rea…" beside their
    /// names said nothing. A quiet detail is shown whole, or cut with twelve letters or more
    /// kept, or not at all.
    #[test]
    fn a_detail_is_shown_whole_or_with_twelve_letters_kept_or_not_at_all() {
        let theme = Theme::default();
        let look = theme.text;
        let row = |right: u16| {
            let mut grid = Grid::new(60, 1, look);
            let detail = "Reviews a change for its bugs";
            let name = ("reviewer", look);
            let tail = ("agent", look);
            row_of(
                &mut grid,
                &CellMeasure,
                (0, right, 0),
                name,
                detail,
                tail,
                &theme,
            );
            grid.row_text(0)
        };
        let whole = row(60);
        assert!(whole.contains("Reviews a change for its bugs"), "{whole}");
        let cut = row(32);
        assert!(
            cut.contains("Reviews a change") && cut.contains('…'),
            "{cut}"
        );
        let stub = row(22);
        assert!(!stub.contains("Rev") && !stub.contains('…'), "{stub}");
        assert!(
            stub.contains("reviewer") && stub.contains("agent"),
            "{stub}"
        );
    }

    #[test]
    fn counts_read_short() {
        assert_eq!(tokens(940), "940");
        assert_eq!(tokens(118_400), "118k");
        assert_eq!(tokens(1_000_000), "1M");
    }
}
