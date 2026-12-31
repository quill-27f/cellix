//! The page of a window with nothing open: Start's actions, what was opened lately, and the
//! walkthrough of what makes Cellix different. Frames and state windows lay it out, draw it
//! and find what a press means here.

use cellix_input::Command;
use cellix_render::{Bounds, Font, Grid, Icon, Rect, Style};
use cellix_wire::start_page::Page;

use crate::look::Look;
use crate::support::{Client, Support};

/// Start's width alone, and with the column beside it: the two as wide.
const WIDTH: u16 = 44;
const COLUMN: u16 = 36;
/// How far that column stands from Start.
const GAP: u16 = 6;
/// The rows over Start's heading, and the height the page needs.
const LEAD_ROWS: u16 = 4;
const MIN_HEIGHT: u16 = 20;
/// How far a walkthrough step's words stand in from its number, in cells.
const STEP_INDENT: u16 = 2;

/// What a press does: an agent and a folder or file by their places in what was sent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Do {
    Run(Command),
    Agent(usize),
    Recent(usize),
}

/// A row of the walkthrough.
#[derive(Debug)]
pub struct Row {
    pub y: u16,
    /// Its left and right.
    pub span: (u16, u16),
    /// What stands before a step's words: its number, or ✓ once it's done. The rows under a
    /// step, and the guide at the foot, have none.
    pub mark: Option<String>,
    pub words: String,
    pub keys: Option<&'static str>,
    pub done: bool,
    pub what: Do,
    /// The agent a row under a step starts, whose mark stands before its words.
    pub like: Option<String>,
}

/// Start's action: its words, keys and command.
pub type Action = (&'static str, Option<&'static str>, Command);

/// The page in `main`, the room the files have, their tabs' row included.
#[derive(Clone, Copy, Debug)]
pub struct StartPage<'a> {
    pub page: &'a Page,
    pub main: Rect,
    /// A terminal or an agent stands in this window's side pane.
    pub beside: bool,
    /// The files are behind the button at the top left, not beside.
    pub compact: bool,
    /// Whether the client has its own way to a command, so no row repeats it.
    pub elsewhere: fn(Command) -> bool,
}

/// Desktop has the workspaces in a list of its own.
pub fn in_switcher(command: Command) -> bool {
    let desktop = Client::Desktop { browser: true };
    desktop.command(command) == Support::WorkspaceSwitcher
}

impl StartPage<'_> {
    /// What to do next with nothing open, which depends on what's already going.
    pub fn lead(&self) -> String {
        let files = if self.compact {
            "Pick a file from ☰ at the top left"
        } else {
            "Click a file on the left"
        };
        match &self.page.running {
            Some(agent) => format!("{agent} is running. {files} to work on it together."),
            None if self.beside => format!("{files} to open it beside the terminal."),
            None => "Open a file, or start an agent to work beside it.".to_string(),
        }
    }

    /// Start's actions, in order.
    fn actions(&self) -> Vec<Action> {
        let mut rows = vec![
            ("Open a File", Some("Ctrl+P"), Command::QuickOpen),
            ("Open Folder…", None, Command::OpenWorkspace),
            ("New Document", Some("Ctrl+N"), Command::NewDocument),
        ];
        if self.page.running.is_none() {
            rows.push(("Start an Agent", None, Command::ShowAgents));
        }
        rows.push(("Open a Terminal", Some("Ctrl+J"), Command::ToggleTerminal));
        // Coming from VS Code: its settings and keys come across in a press, offered until
        // they have.
        if self.page.vscode {
            rows.push(("Import VS Code Settings", None, Command::ImportVsCode));
        }
        let project = crate::commands::bare(crate::commands::RUN_PROJECT_COMMAND);
        rows.extend([
            (project, None, Command::RunTask),
            ("Review Changes", Some("Ctrl+G"), Command::OpenDiff),
            (
                "Search the Project",
                Some("Ctrl+Shift+F"),
                Command::FindInProject,
            ),
            (
                "All Commands",
                Some("Ctrl+Shift+P"),
                Command::CommandPalette,
            ),
        ]);
        rows.retain(|(_, _, command)| !(self.elsewhere)(*command));
        rows
    }

    /// Start's actions, as a row of the screen and what each does.
    pub fn rows(&self) -> Vec<(u16, &'static str, Option<&'static str>, Command)> {
        if self.main.h < MIN_HEIGHT {
            return Vec::new();
        }
        // Under the START heading.
        let top = self.top() + LEAD_ROWS + 1;
        (self.actions().into_iter().enumerate())
            .map(|(i, (name, keys, command))| (top + i as u16, name, keys, command))
            .collect()
    }

    /// The title's row. The page stands a little over the middle of the window, from its own
    /// height: a third more room under it than over it. At a quarter down whatever its
    /// height, the shorter page left twice the room under it.
    pub fn top(&self) -> u16 {
        let main = self.main;
        let start = self.actions().len() as u16;
        let walk = self.steps().len() as u16;
        let column = if self.side_width() > 0 {
            let recent = self.recent_count();
            let over = if recent > 0 { recent + 2 } else { 0 };
            start.max(over + walk)
        } else {
            start + 2 + walk
        };
        let tall = LEAD_ROWS + 1 + column;
        // Never higher than a quarter down, where it stood: a tall page in a short window
        // keeps its place under what opens over it.
        main.y + (main.h.saturating_sub(tall) * 3 / 7).max(main.h / 4)
    }

    /// Columns the right-hand column takes beside Start, gap included, or none where there's
    /// no room. Recent stands there, and the walkthrough under it, as VS Code's Walkthroughs
    /// do. Start is as wide as it then, and the two want as much again as the gap between
    /// them on each side.
    fn side_width(&self) -> u16 {
        if self.main.w >= COLUMN + GAP + COLUMN + 2 * GAP {
            GAP + COLUMN
        } else {
            0
        }
    }

    /// How many rows Recent takes, More… included: none where nothing was opened lately.
    fn recent_count(&self) -> u16 {
        match self.page.recent.len() {
            0 => 0,
            shown => shown as u16 + 1,
        }
    }

    /// Where Start stands.
    pub fn start(&self) -> Rect {
        let main = self.main;
        // The column beside it stands to its right when there's room, as wide, and the two
        // are centred together.
        let beside = self.side_width();
        let width = if beside > 0 {
            COLUMN
        } else {
            WIDTH.min(main.w.saturating_sub(4))
        };
        let x = main.x + main.w.saturating_sub(width + beside) / 2;
        Rect::new(x, main.y, width, main.h)
    }

    /// The right-hand column's left and right, where there's room for it.
    fn side(&self) -> Option<(u16, u16)> {
        (self.side_width() > 0).then(|| {
            let x = self.start().right() + GAP;
            (x, x + COLUMN)
        })
    }

    /// Recent's rows, the last More…. None where nothing was opened lately, or there's no
    /// room beside Start.
    fn recent(&self) -> Vec<(Rect, Do)> {
        let first = self.rows().first().map(|row| row.0);
        let (Some((x, _)), Some(first)) = (self.side(), first) else {
            return Vec::new();
        };
        let shown = self.page.recent.len();
        (0..self.recent_count())
            .map(|i| {
                let what = match usize::from(i) {
                    at if at < shown => Do::Recent(at),
                    _ => Do::Run(Command::OpenRecent),
                };
                (Rect::new(x, first + i, COLUMN, 1), what)
            })
            .collect()
    }

    /// Where the walkthrough stands: its left, its right, and its heading's row. Beside
    /// Start where there's room, as VS Code's Walkthroughs are, under Recent when there's
    /// Recent and level with Start's heading when there isn't; under Start otherwise.
    fn walk_place(&self) -> Option<(u16, u16, u16)> {
        let rows = self.rows();
        let (first, last) = (rows.first()?.0, rows.last()?.0);
        match self.side() {
            Some((x, right)) => {
                let recent = self.recent();
                let heading = recent.last().map_or(first - 1, |(row, _)| row.y + 2);
                Some((x, right, heading))
            }
            None => {
                let start = self.start();
                Some((start.x, start.right(), last + 2))
            }
        }
    }

    /// The walkthrough, placed: each row where it stands. Rows that don't fit the window's
    /// height are left out.
    pub fn walk(&self) -> Vec<Row> {
        let Some((x, right, heading)) = self.walk_place() else {
            return Vec::new();
        };
        let floor = self.main.bottom().saturating_sub(1);
        (self.steps().into_iter().enumerate())
            .map(|(i, row)| Row {
                y: heading + 1 + i as u16,
                span: (x, right),
                ..row
            })
            .filter(|row| row.y < floor)
            .collect()
    }

    /// The walkthrough: what makes Cellix different, as steps that are buttons, each done
    /// one greyed with a ✓. A step Start already has a row for isn't repeated: working with
    /// an agent is a step for its rows that start each agent found on this machine, or once
    /// one runs, as done. The guide closes it.
    fn steps(&self) -> Vec<Row> {
        let page = self.page;
        let running = page.running.is_some();
        let mut steps: Vec<(&'static str, Option<&'static str>, bool, Command)> = Vec::new();
        if running || !page.agents.is_empty() {
            let words = "Work with an agent on your files";
            steps.push((words, None, running, Command::ShowAgents));
        }
        steps.extend([
            (
                "Comment on what you select",
                Some("Alt+C"),
                page.commented,
                Command::ShowComments,
            ),
            (
                "Set up a harness for the agents",
                None,
                page.harness,
                Command::SetupProjectHarness,
            ),
            (
                "Track this project in Compass",
                None,
                page.tracked,
                Command::ShowCompass,
            ),
        ]);
        steps.retain(|step| !(self.elsewhere)(step.3));
        let row = |mark: Option<String>, words: String, keys, done, what| Row {
            y: 0,
            span: (0, 0),
            mark,
            words,
            keys,
            done,
            what,
            like: None,
        };
        let mut all = Vec::new();
        for (number, (words, keys, done, command)) in steps.into_iter().enumerate() {
            let mark = if done {
                "✓".to_string()
            } else {
                (number + 1).to_string()
            };
            all.push(row(
                Some(mark),
                words.to_string(),
                keys,
                done,
                Do::Run(command),
            ));
            if command != Command::ShowAgents || done {
                continue;
            }
            for (at, (name, like)) in page.agents.iter().enumerate() {
                all.push(Row {
                    like: Some(like.clone()),
                    ..row(None, format!("Start {name}"), None, false, Do::Agent(at))
                });
            }
        }
        let guide = "Read the Getting Started guide".to_string();
        let what = Do::Run(Command::ShowGuide);
        all.push(row(None, guide, None, false, what));
        all
    }

    /// Where a press does something, and what.
    pub fn places(&self) -> Vec<(Rect, Do)> {
        let mut places = self.recent();
        places.extend((self.walk().into_iter()).map(|row| {
            let (left, right) = row.span;
            (Rect::new(left, row.y, right - left, 1), row.what)
        }));
        let start = self.start();
        places.extend((self.rows().into_iter()).map(|(y, _, _, command)| {
            let at = Rect::new(start.x, y, start.w, 1);
            (at, Do::Run(command))
        }));
        places
    }

    pub fn hit(&self, x: u16, y: u16) -> Option<Do> {
        let mut places = self.places().into_iter();
        places
            .find(|(at, _)| at.contains(x, y))
            .map(|(_, what)| what)
    }

    /// Draws it. `hint` gives the keys a command has here, in place of its own.
    pub fn draw(
        &self,
        look: Look,
        hover: Option<(u16, u16)>,
        hint: impl Fn(Command, &str) -> Option<String>,
        grid: &mut Grid,
    ) {
        let main = self.main;
        if main.h < MIN_HEIGHT {
            return;
        }
        let Look { theme, measure } = look;
        let area = self.start();
        let y = self.top();
        let x = area.x;
        let title = Style {
            bold: true,
            ..theme.text
        };
        grid.label_at(x as f32, x, y, "Cellix", title, area.right(), 180);
        let quiet = Style {
            fg: theme.gutter.fg,
            ..theme.text
        };
        let mut lead = self.lead();
        if measure.in_cells() {
            let room = main.right().saturating_sub(x + 1);
            lead = crate::tip::two_lines(&lead, f32::from(room), |text| {
                measure.width(text, Font::default())
            });
        }
        for (row, line) in (y + 2..y + LEAD_ROWS).zip(lead.lines()) {
            grid.label_at(x as f32, x, row, line, quiet, main.right(), 95);
        }
        let heading = Style {
            bold: true,
            ..quiet
        };
        let first = self.rows().first().map_or(y + 5, |row| row.0);
        grid.label_at(x as f32, x, first - 1, "START", heading, area.right(), 80);
        let link = Style {
            fg: theme.accent,
            ..theme.text
        };
        let wash = |grid: &mut Grid, (left, right): (u16, u16), line: u16| {
            let row = Rect::new(left, line, right - left, 1);
            if hover.is_some_and(|h| row.contains(h.0, h.1)) {
                let wash = Bounds::cells(
                    left as f32 - 0.6,
                    line as f32 + 0.04,
                    f32::from(right - left) + 1.2,
                    0.92,
                );
                grid.panel(wash, 16, Some(theme.row_hover), None);
            }
        };
        let recent = self.recent();
        if let Some((top, _)) = recent.first() {
            let (x, right) = (top.x, top.right());
            grid.label_at(x as f32, x, first - 1, "RECENT", heading, right, 80);
        }
        // Each folder or file by name, where it is in grey.
        for (row, what) in &recent {
            let (x, right) = (row.x, row.right());
            wash(grid, (x, right), row.y);
            let Do::Recent(at) = what else {
                grid.label_at(x as f32, x, row.y, "More…", quiet, right, 95);
                continue;
            };
            let entry = &self.page.recent[*at];
            grid.label_at(x as f32, x, row.y, &entry.name, link, right, 95);
            // A cell after the name as drawn, its first folders giving way to fit.
            let font = Font {
                size: 95,
                ..Default::default()
            };
            let from = x as f32 + measure.width(&entry.name, font) + 1.0;
            if !entry.within.is_empty() {
                let room = f32::from(right) - from;
                let folder = crate::palette::path_cut(&entry.within, room, measure);
                grid.label_at(from, from as u16, row.y, &folder, quiet, right, 85);
            }
        }
        for (line, name, keys, command) in self.rows() {
            wash(grid, (area.x, area.right()), line);
            grid.label_at(x as f32, x, line, name, link, area.right(), 95);
            if let Some(keys) = keys.and_then(|k| hint(command, k))
                && name.len() + keys.len() + 2 <= usize::from(area.w)
            {
                grid.label_right(area.right(), line, &keys, quiet, 90);
            }
        }
        let walk = self.walk();
        if let Some(top) = walk.first() {
            let (left, right) = top.span;
            let words = "GET STARTED";
            grid.label_at(left as f32, left, top.y - 1, words, heading, right, 80);
        }
        for row in &walk {
            let (left, right) = row.span;
            wash(grid, row.span, row.y);
            // Every step's words start in one place: after the number, they had started where
            // a 1 or a 4 ended. An agent's row under a step has its mark there, as the Agents
            // tab does, and its words as far in again.
            let mut words_at = left;
            if let Some(mark) = &row.mark {
                words_at = left + STEP_INDENT;
                if row.done {
                    let tick = crate::icons::fallback(Icon::Check);
                    let at = left as f32;
                    grid.glyph(at, row.y, Icon::Check, theme.accent, tick, theme.text);
                } else {
                    grid.label_at(left as f32, left, row.y, mark, quiet, words_at, 95);
                }
            }
            if let Some(like) = &row.like {
                let at = left + STEP_INDENT;
                let (icon, colour) = crate::agents::mark(like, theme);
                let fallback = crate::icons::fallback(icon);
                grid.glyph(at as f32, row.y, icon, colour, fallback, theme.text);
                words_at = at + STEP_INDENT;
            }
            // The guide closes the walkthrough as More… closes Recent: quiet, at its left.
            let guide = row.what == Do::Run(Command::ShowGuide);
            let style = if row.done || guide { quiet } else { link };
            let words = &row.words;
            grid.label_at(words_at as f32, words_at, row.y, words, style, right, 95);
            if let Some(keys) = row.keys.and_then(|k| hint(Command::AddComment, k))
                && words.len() + keys.len() + 2 <= usize::from(right.saturating_sub(words_at))
            {
                grid.label_right(right, row.y, &keys, quiet, 90);
            }
        }
    }
}
