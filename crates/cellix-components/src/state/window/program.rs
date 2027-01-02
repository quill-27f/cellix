//! A program's part of a state window (1.30): one program of the side pane drawn into the
//! area it's given, from the lines the replica holds of it, with this window's own viewport
//! and selection. What it's typed and pressed goes to the program as actions, encoded on the
//! server against the program's live modes; nothing it sends is predicted. The window places
//! it (the side pane is claude-surfaces') and turns what it says into messages.

mod conversation;
use std::sync::Arc;

use cellix_render::{Bitmap, Bounds, Grid, Paint, Pixels, Rect, Style};
use cellix_wire::state::program::{Found, Row, Shape, Span};
use cellix_wire::state::{Action, Lines, ObjectId, ProgramTab, Watch};
use cellix_wire::{Input, Key, Mods, MouseKind};

use crate::look::Look;
use crate::state::replica::{Prog, Replica};
use crate::terminal;
use crate::theme::Theme;

/// Lines a wheel notch scrolls back, as the frame route's pane does.
const WHEEL_LINES: u32 = 3;

/// What the part asks of the window.
#[derive(Clone, Debug, PartialEq)]
pub enum Said {
    /// An action on the program.
    Act(Action),
    /// A watch of what it shows now.
    Watch(Watch),
    /// Text for the person's clipboard.
    Clipboard(String),
}

/// What Find found in a program, if it was found in the numbering it has now.
fn found_of(prog: &Prog) -> &[Found] {
    match &prog.found {
        Some((epoch, found)) if *epoch == prog.head.epoch => found,
        _ => &[],
    }
}

/// Whether a program's tab is an agent's, drawn as the frame route draws one
/// (`Session::drawn_as_agent`): an agent run in the pane, or one in front in a shell.
pub(super) fn drawn_as_agent(tab: &ProgramTab) -> bool {
    (!tab.exited && !tab.shell && !tab.browser) || tab.agent.is_some()
}

/// A place in the program's text: a column and a line by its number.
type Place = (u16, u32);

/// What a program's output names where it's pressed with Ctrl or Cmd.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Named {
    /// A web address, or where a program's link (OSC 8) leads.
    Web(String),
    /// A file, and the line it names when it names one, counting from one.
    File(String, Option<u32>),
}

impl Named {
    /// Whether it looks like something a press opens, for the hand: a web address, or a word
    /// with a folder, a line or a file's ending. Whether the file is there is the server's to
    /// say, as it finds it.
    pub fn looks_openable(&self) -> bool {
        match self {
            Named::Web(_) => true,
            Named::File(file, line) => {
                line.is_some()
                    || file.contains('/')
                    || (file.rsplit_once('.'))
                        .is_some_and(|(stem, end)| !stem.is_empty() && !end.is_empty())
            }
        }
    }
}

/// Whether a row runs on to the next, as a line the program printed past the screen's width
/// does: the wire has no mark for it, so a row that fills every column is taken to.
fn runs_on(row: &Row, columns: u16) -> bool {
    row.spans.iter().map(Span::columns).sum::<usize>() >= usize::from(columns)
}

/// A row's chars, one to a cell, a wide cell's right half left out, and the index among them
/// of the cell at `column`, if the row reaches it.
fn row_chars(row: &Row, column: usize) -> (Vec<char>, Option<usize>) {
    let mut chars = Vec::new();
    let mut found = None;
    let mut at = 0;
    for span in &row.spans {
        let width = if span.wide { 2 } else { 1 };
        for c in span.text.chars() {
            if column >= at && column < at + width {
                found = Some(chars.len());
            }
            chars.push(c);
            at += width;
        }
    }
    (chars, found)
}

/// Input method text has the same keys before and after the program appears.
pub(super) fn typed_keys(text: &str) -> impl Iterator<Item = Key> + '_ {
    text.chars().filter_map(|c| match c {
        '\n' | '\r' => Some(Key::Enter),
        '\t' => Some(Key::Tab),
        c if c.is_control() => None,
        c => Some(Key::Char(c)),
    })
}

#[derive(Debug, Default)]
pub struct ProgramPart {
    pub id: ObjectId,
    /// Lines scrolled back from its screen: 0 shows the screen.
    pub back: u32,
    pub(super) conversation: conversation::Talk,
    /// Where a selection started and where it ends now, in the order made.
    selection: Option<(Place, Place)>,
    selecting: bool,
    /// The size last asked of the server, and the lines last watched.
    sized: Option<(u16, u16)>,
    watched: Option<(u32, Vec<Lines>)>,
    /// What was let go of is copied once all its lines have come.
    copying: bool,
    /// The match Find is on, of those the replica holds.
    found_at: Option<usize>,
    /// That match, and whether it was the newest then.
    on: Option<(Found, bool)>,
}

impl ProgramPart {
    /// The command rows of the permission currently drawn in this window.
    pub fn permission_well(&self) -> Option<Rect> {
        self.conversation.permission_well()
    }

    /// Whether its card, with no row of what it asks in view, would show one in a wider pane.
    pub fn permission_shows_if_wider(
        &self,
        ask: &cellix_wire::state::program::Permission,
        by: u16,
        measure: &dyn cellix_render::Measure,
    ) -> bool {
        self.conversation.shows_if_wider(ask, by, measure)
    }

    pub fn new(id: ObjectId) -> Self {
        Self {
            id,
            ..Self::default()
        }
    }

    /// The line at the area's top.
    fn top(&self, prog: &Prog) -> u32 {
        let screen = prog.screen();
        screen
            .start
            .saturating_sub(self.back)
            .max(prog.numbered().start)
    }

    /// Where `(x, y)` of `area` is in the program's text.
    fn place(&self, prog: &Prog, area: Rect, x: f32, y: f32) -> Place {
        let column = (x.max(0.0) as u16).saturating_sub(area.x);
        let row = (y.max(0.0) as u16).saturating_sub(area.y);
        let column = column.min(prog.head.columns.saturating_sub(1));
        let row = row.min(area.h.saturating_sub(1));
        (column, self.top(prog) + u32::from(row))
    }

    fn ordered(&self) -> Option<(Place, Place)> {
        let (a, b) = self.selection?;
        let key = |p: Place| (p.1, p.0);
        Some(if key(a) <= key(b) { (a, b) } else { (b, a) }).filter(|(a, b)| a != b)
    }

    /// Draws the program into `area`: its lines from the top of the viewport, the cursor
    /// where it is on the screen while `focused` and showing the screen, the selection marked.
    /// Lines not held yet are drawn blank. It stands on the side pane's ground, as on the
    /// frame route, and an agent's chat is drawn as one there.
    pub fn draw(&self, look: Look, replica: &Replica, area: Rect, focused: bool, grid: &mut Grid) {
        let theme = look.theme;
        let ground = theme.sidebar.bg;
        grid.fill(
            area,
            Style {
                bg: ground,
                ..terminal::pane_of(theme)
            },
        );
        let Some(prog) = replica.program(self.id) else {
            return;
        };
        if let Some(chat) = &prog.head.conversation {
            let tab = replica.shell.programs.iter().find(|t| t.id == self.id);
            self.conversation
                .draw(grid, look, area, focused, (tab, chat), self.back);
            return;
        }
        let agent = (replica.shell.programs.iter())
            .find(|t| t.id == self.id)
            .is_some_and(drawn_as_agent);
        let look = terminal::Look {
            theme,
            ground,
            agent,
        };
        let top = self.top(prog);
        let rows: Vec<_> = (0..u32::from(area.h))
            .map(|y| prog.line(top + y).cloned().unwrap_or_default())
            .collect();
        let selection = self.ordered();
        let found = found_of(prog);
        let found_at = self.found_at;
        let mark = |x: u16, y: u16| {
            let line = top + u32::from(y);
            let on = |f: &&Found| f.line == line && x >= f.column && x < f.column + f.columns;
            if let Some(index) = found.iter().position(|f| on(&f)) {
                return Some(if Some(index) == found_at {
                    theme.current_match()
                } else {
                    theme.found
                });
            }
            let (from, to) = selection?;
            let at = (line, x);
            (at >= (from.1, from.0) && at <= (to.1, to.0)).then_some(theme.selection)
        };
        let screen_top = prog.screen().start;
        let cursor = (prog.head.cursor)
            .filter(|_| focused && !prog.head.exited && self.back == 0 && top == screen_top)
            .map(|c| terminal::Cursor {
                at: (c.column, c.row),
                shape: match c.shape {
                    Shape::Bar => cellix_render::CursorShape::Bar,
                    Shape::Underline => cellix_render::CursorShape::Underline,
                    _ => cellix_render::CursorShape::Block,
                },
                blinks: c.blinks,
            });
        terminal::draw_rows(grid, area, prog.head.columns, &rows, &look, mark, cursor);
        if let Some(on) = found_at.and_then(|at| found.get(at)) {
            let row = i64::from(on.line) - i64::from(top);
            let row = i32::try_from(row).unwrap_or(-1);
            terminal::ring_match(grid, area, (row, on.column, on.columns), theme);
        }
        self.draw_pictures(prog, theme, area, top, grid);
    }

    /// The pictures placed in its view, by line number, as the frame route draws them; the
    /// client puts in their pixels as it holds them. One the server withheld is a dashed
    /// box of its size, saying why on its first row in view.
    fn draw_pictures(&self, prog: &Prog, theme: &Theme, area: Rect, top: u32, grid: &mut Grid) {
        let bottom = top + u32::from(area.h);
        for placed in &prog.placed {
            let rows = placed.rows.ceil().max(1.0) as u32;
            if placed.line >= bottom || placed.line + rows <= top {
                continue;
            }
            let row = i64::from(placed.line) - i64::from(top);
            let bounds = Bounds::cells(
                f32::from(area.x + placed.column) + placed.offset.0,
                f32::from(area.y) + row as f32 + placed.offset.1,
                placed.columns,
                placed.rows,
            );
            let Some(why) = &placed.withheld else {
                grid.paint.push(Paint::Image {
                    bounds,
                    clip: Bounds::inset(area, 0.0, 0.0),
                    bitmap: Bitmap {
                        id: placed.bitmap,
                        width: 0,
                        height: 0,
                        kind: Pixels::Rgba,
                        pixels: Arc::new(Vec::new()),
                    },
                    color: theme.text.fg,
                });
                continue;
            };
            grid.paint.push(Paint::Panel {
                bounds,
                radius: 0,
                fill: None,
                border: Some(theme.gutter.fg),
                shadow: false,
                dashed: true,
                inset: false,
            });
            let y = area.y + row.max(0) as u16;
            let style = Style {
                fg: theme.gutter.fg,
                bg: theme.sidebar.bg,
                ..terminal::pane_of(theme)
            };
            grid.put_str(area.x + placed.column, y, why, style, area.right());
        }
    }

    /// What the window watches of the program to show `area`: its viewport, and the screen,
    /// which the server always sends. None while that's what it watches already.
    pub fn watch(&mut self, replica: &mut Replica, area: Rect) -> Option<Watch> {
        let (epoch, lines) = match replica.program(self.id) {
            Some(prog) => {
                let top = self.top(prog);
                let shown = Lines::new(top, top + u32::from(area.h));
                // And what's selected past it, so that all of it can be copied.
                let selected = (self.ordered())
                    .map(|(from, to)| Lines::new(from.1.max(prog.numbered().start), to.1 + 1))
                    .filter(|s| !s.is_empty() && (s.start < shown.start || s.end > shown.end));
                let lines = match selected {
                    Some(s) if s.start <= shown.end && shown.start <= s.end => {
                        vec![Lines::new(s.start.min(shown.start), s.end.max(shown.end))]
                    }
                    Some(s) if s.start < shown.start => vec![s, shown],
                    Some(s) => vec![shown, s],
                    None => vec![shown],
                };
                (prog.head.epoch, lines)
            }
            None if self.watched.is_some() => return None,
            None => (0, vec![Lines::new(0, 0)]),
        };
        if (self.watched.as_ref()).is_some_and(|(at, held)| (*at, held) == (epoch, &lines)) {
            return None;
        }
        self.watched = Some((epoch, lines.clone()));
        Some(replica.watch_program(self.id, lines))
    }

    /// Lets go of the program while it isn't shown: once, until it's watched again.
    pub fn unwatch(&mut self, replica: &mut Replica) -> Option<Watch> {
        self.watched.take()?;
        Some(replica.unwatch_program(self.id))
    }

    /// The size the program is to be given to fill `area`, once each time it changes.
    pub fn resize(&mut self, area: Rect) -> Option<Action> {
        let size = (area.w, area.h);
        if size.0 == 0 || size.1 == 0 || self.sized == Some(size) {
            return None;
        }
        self.sized = Some(size);
        Some(Action::Resize {
            columns: size.0,
            rows: size.1,
        })
    }

    /// Takes the person's input over `area`.
    pub fn input(&mut self, replica: &mut Replica, input: &Input, area: Rect) -> Vec<Said> {
        let mut said = Vec::new();
        // The tab identifies the running program before its first picture
        // arrives. Only a pointer event needs that picture's mouse modes.
        if !replica
            .shell
            .programs
            .iter()
            .any(|tab| tab.id == self.id && !tab.exited)
        {
            return said;
        }
        if replica
            .program(self.id)
            .is_some_and(|p| p.head.conversation.is_some())
        {
            if let Input::Mouse {
                kind: MouseKind::Left,
                x,
                y,
                ..
            } = input
                && self
                    .conversation
                    .stop
                    .get()
                    .is_some_and(|place| place.contains(*x as u16, *y as u16))
                && replica
                    .program(self.id)
                    .and_then(|p| p.head.conversation.as_ref())
                    .is_some_and(|chat| chat.can_stop)
            {
                return vec![Said::Act(Action::Key {
                    key: Key::Esc,
                    mods: Mods::default(),
                })];
            }
            let up = match input {
                Input::Mouse {
                    kind: MouseKind::ScrollUp,
                    steps,
                    ..
                } => Some((true, WHEEL_LINES * u32::from((*steps).max(1)))),
                Input::Mouse {
                    kind: MouseKind::ScrollDown,
                    steps,
                    ..
                } => Some((false, WHEEL_LINES * u32::from((*steps).max(1)))),
                Input::Key {
                    key: Key::PageUp, ..
                } => Some((true, 10)),
                Input::Key {
                    key: Key::PageDown, ..
                } => Some((false, 10)),
                _ => None,
            };
            if let Some((up, amount)) = up {
                let max = self.conversation.max.get();
                self.back = if up {
                    self.back.saturating_add(amount).min(max)
                } else {
                    self.back.min(max).saturating_sub(amount)
                };
                return said;
            }
            if matches!(input, Input::Mouse { .. }) {
                return said;
            }
        }
        match input {
            Input::Key { key, mods, .. } => {
                if let Some(text) = self.copy_key(replica, *key, *mods) {
                    said.push(Said::Clipboard(text));
                    return said;
                }
                self.at_screen();
                said.push(Said::Act(Action::Key {
                    key: *key,
                    mods: *mods,
                }));
            }
            Input::Text(text) => {
                self.at_screen();
                said.extend(typed_keys(text).map(|key| {
                    Said::Act(Action::Key {
                        key,
                        mods: Mods::default(),
                    })
                }));
            }
            Input::Mouse {
                kind,
                steps,
                x,
                y,
                mods,
            } => {
                let Some(prog) = replica.program(self.id) else {
                    return said;
                };
                let (mouse, alternate) = (prog.head.mouse, prog.head.alternate);
                let wheel = matches!(kind, MouseKind::ScrollUp | MouseKind::ScrollDown);
                let to_program = if wheel {
                    mouse || alternate
                } else {
                    mouse && !mods.shift && !self.selecting
                };
                if to_program {
                    let column = (x.max(0.0) as u16).saturating_sub(area.x);
                    let row = (y.max(0.0) as u16).saturating_sub(area.y);
                    let fine = (
                        (x - f32::from(area.x)).max(0.0),
                        (y - f32::from(area.y)).max(0.0),
                    );
                    for _ in 0..(*steps).max(1) {
                        said.push(Said::Act(Action::Mouse {
                            kind: *kind,
                            column,
                            row,
                            fine,
                            mods: *mods,
                        }));
                    }
                    if !wheel {
                        return said;
                    }
                } else if wheel {
                    let lines = WHEEL_LINES * u32::from((*steps).max(1));
                    let most = prog.screen().start - prog.numbered().start;
                    self.back = match kind {
                        MouseKind::ScrollUp => (self.back + lines).min(most),
                        _ => self.back.saturating_sub(lines),
                    };
                } else {
                    let at = self.place(prog, area, *x, *y);
                    match kind {
                        MouseKind::Left => {
                            self.selecting = true;
                            self.copying = false;
                            // Shift ends the one there is where it lands, as in any terminal.
                            let from = self.selection.filter(|_| mods.shift);
                            self.selection = Some((from.map_or(at, |(from, _)| from), at));
                        }
                        MouseKind::Drag if self.selecting => {
                            if let Some((_, end)) = &mut self.selection {
                                *end = at;
                            }
                        }
                        MouseKind::Up if self.selecting => {
                            self.selecting = false;
                            if let Some((_, end)) = &mut self.selection {
                                *end = at;
                            }
                            // What's selected here is copied as it's let go of.
                            let picked = self.picked(prog, replica);
                            self.copying =
                                picked.is_none() && self.ordered().is_some_and(|(a, b)| a != b);
                            said.extend(picked.map(Said::Clipboard));
                        }
                        _ => {}
                    }
                }
            }
        }
        said.extend(self.watch(replica, area).map(Said::Watch));
        said
    }

    /// Whether a press here is selecting its output.
    pub fn selecting(&self) -> bool {
        self.selecting
    }

    /// Moves what's shown by `rows`, down where positive, as far as its output goes.
    pub fn scroll(&mut self, replica: &Replica, rows: i64) {
        let Some(prog) = replica.program(self.id) else {
            return;
        };
        let most = prog.screen().start - prog.numbered().start;
        self.back = (i64::from(self.back) - rows).clamp(0, i64::from(most)) as u32;
    }

    /// What the output names at `(x, y)` of `area`: where the program linked the cell to,
    /// else a web address or a file and line in the words there, read as one line across
    /// rows it ran on to, as the frame route reads a terminal's.
    pub fn named_at(&self, replica: &Replica, area: Rect, x: f32, y: f32) -> Option<Named> {
        let prog = replica.program(self.id)?;
        if !area.contains(x.max(0.0) as u16, y.max(0.0) as u16) {
            return None;
        }
        let (column, line) = self.place(prog, area, x, y);
        let row = prog.line(line)?;
        if let Some((span, _, _)) = row.cell(usize::from(column))
            && let Some(link) = &span.style.link
        {
            return Some(match link.strip_prefix("file://") {
                // A file link names its host first, empty or this machine's.
                Some(rest) => Named::File(
                    rest.find('/').map_or(rest, |i| &rest[i..]).to_string(),
                    None,
                ),
                None => Named::Web(link.clone()),
            });
        }
        let columns = prog.head.columns;
        let numbered = prog.numbered();
        let (mut first, mut last) = (line, line);
        while first > numbered.start && prog.line(first - 1).is_some_and(|r| runs_on(r, columns)) {
            first -= 1;
        }
        while runs_on(prog.line(last)?, columns) && prog.line(last + 1).is_some() {
            last += 1;
        }
        let mut text = Vec::new();
        let mut at = None;
        for n in first..=last {
            let (chars, found) = row_chars(prog.line(n)?, usize::from(column));
            if n == line {
                at = found.map(|i| text.len() + i);
            }
            text.extend(chars);
        }
        let at = at?;
        let text: String = text.iter().collect();
        let byte = text.char_indices().nth(at).map(|(i, _)| i)?;
        if let Some((start, end)) = (crate::links::web_spans(&text).into_iter())
            .find(|(start, end)| (*start..*end).contains(&byte))
        {
            return Some(Named::Web(text[start..end].to_string()));
        }
        let (file, line) = crate::links::place_in(&text, at)?;
        Some(Named::File(file, line.and_then(|n| u32::try_from(n).ok())))
    }

    /// Asks the server to find `query` in the program; what it finds comes to the replica.
    pub fn find(&mut self, query: &str) -> Vec<Said> {
        self.found_at = None;
        vec![Said::Act(Action::Find(query.to_string()))]
    }

    /// Steps to the next match Find found, or the one before, from the newest at first, and
    /// scrolls it into view a line below the area's top, asking for its lines.
    pub fn step_found(&mut self, replica: &mut Replica, area: Rect, forward: bool) -> Vec<Said> {
        let Some(prog) = replica.program(self.id) else {
            return Vec::new();
        };
        let found = found_of(prog);
        if found.is_empty() {
            self.found_at = None;
            return Vec::new();
        }
        let last = found.len() - 1;
        let at = match (self.found_at, forward) {
            (None, _) => last,
            (Some(at), true) if at >= last => 0,
            (Some(at), true) => at + 1,
            (Some(0), false) => last,
            (Some(at), false) => at.min(last + 1) - 1,
        };
        self.show_found(prog, area, at);
        self.watch(replica, area)
            .map(Said::Watch)
            .into_iter()
            .collect()
    }

    /// Goes to the match `at`, scrolled to where it's out of view.
    fn show_found(&mut self, prog: &Prog, area: Rect, at: usize) {
        let Some(found) = found_of(prog).get(at) else {
            self.found_at = None;
            self.on = None;
            return;
        };
        self.found_at = Some(at);
        self.on = Some((*found, at + 1 == found_of(prog).len()));
        let (line, top) = (found.line, self.top(prog));
        if line < top || line >= top + u32::from(area.h) {
            let screen = prog.screen().start;
            let wanted = line
                .saturating_sub(u32::from(area.h) / 3)
                .clamp(prog.numbered().start, screen);
            self.back = screen - wanted;
        }
    }

    /// Takes what Find found now: on the newest for words just typed, else still on the match it
    /// was on, or on the newest now where that was. Gives how many there are, and which it's on.
    pub(super) fn take_found(
        &mut self,
        replica: &Replica,
        area: Rect,
        fresh: bool,
    ) -> Option<(usize, usize)> {
        let prog = replica.program(self.id)?;
        let found = found_of(prog);
        let last = found.len().saturating_sub(1);
        let on = self.on.as_ref().filter(|(_, newest)| !fresh && !newest);
        match on.and_then(|(on, _)| found.iter().position(|f| f == on)) {
            // Where it was, and so is the view, which the person may have scrolled since.
            Some(at) => self.found_at = Some(at),
            None if !fresh
                && self
                    .on
                    .as_ref()
                    .is_some_and(|(f, _)| found.last() == Some(f)) =>
            {
                self.found_at = Some(last);
            }
            None => self.show_found(prog, area, last),
        }
        Some((found.len(), self.found_at.unwrap_or(0)))
    }

    /// The match Find is on, as how many it found and which it is.
    pub(super) fn found_now(&self, replica: &Replica) -> (usize, usize) {
        let count = replica.program(self.id).map_or(0, |p| found_of(p).len());
        (count, self.found_at.unwrap_or(0))
    }

    /// The row of the area that match stands in.
    pub(super) fn found_row(&self, replica: &Replica) -> Option<u32> {
        let prog = replica.program(self.id)?;
        let line = found_of(prog).get(self.found_at?)?.line;
        line.checked_sub(self.top(prog))
    }

    /// Lets go of the match Find was on.
    pub(super) fn leave_found(&mut self) {
        self.found_at = None;
        self.on = None;
    }

    /// Back at the screen, nothing selected: as a key to the program leaves a terminal.
    pub(super) fn at_screen(&mut self) {
        self.back = 0;
        self.selection = None;
        self.copying = false;
        self.selecting = false;
    }

    /// The selected text, for Ctrl+Shift+C or Cmd+C with something selected.
    fn copy_key(&self, replica: &Replica, key: Key, mods: Mods) -> Option<String> {
        let copy = key == Key::Char('c') || key == Key::Char('C');
        if !copy || !(mods.cmd || (mods.ctrl && mods.shift)) {
            return None;
        }
        self.selected(replica)
    }

    /// Lets go of what's selected, as its buttons do once pressed.
    pub(super) fn clear_selection(&mut self) {
        self.selection = None;
        self.copying = false;
        self.selecting = false;
    }

    /// What's selected, once the button is up, where some of it shows in `area`: its words,
    /// and its ends on the screen, held to its edges where it runs past them.
    pub(super) fn selected_output(
        &self,
        replica: &Replica,
        area: Rect,
    ) -> Option<(cellix_wire::ask::Output, [(u16, u16); 2])> {
        let prog = replica.program(self.id)?;
        let (from, to) = self.ordered().filter(|_| !self.selecting)?;
        let (top, rows) = (self.top(prog), u32::from(area.h));
        if prog.head.conversation.is_some() || from.1 >= top + rows || to.1 < top {
            return None;
        }
        let text = self.selected(replica).filter(|t| !t.trim().is_empty())?;
        let right = prog.head.columns.min(area.w).saturating_sub(1);
        let shown = |(x, line): Place| match line.checked_sub(top) {
            None => (0, 0),
            Some(y) if y >= rows => (right, area.h.saturating_sub(1)),
            Some(y) => (x, y as u16),
        };
        let output = cellix_wire::ask::Output {
            text,
            line: from.1,
            epoch: prog.head.epoch,
        };
        Some((output, [shown(from), shown(to)]))
    }

    /// The rows it shows in `area`, as words.
    pub(super) fn shown_rows(&self, replica: &Replica, area: Rect) -> Vec<String> {
        let Some(prog) = replica.program(self.id) else {
            return Vec::new();
        };
        let top = self.top(prog);
        (0..u32::from(area.h))
            .map(|y| {
                let text = prog.line(top + y).map(|r| r.text()).unwrap_or_default();
                text.trim_end().to_string()
            })
            .collect()
    }

    /// What a release copies: more than the one letter a click leaves, and all of it held.
    fn picked(&self, prog: &Prog, replica: &Replica) -> Option<String> {
        let (from, to) = self.ordered()?;
        let start = from.1.max(prog.numbered().start);
        let held = (start..=to.1).all(|line| prog.line(line).is_some());
        (from != to && held).then(|| self.selected(replica))?
    }

    /// What was let go of before all of it had come, once it has.
    pub fn late_copy(&mut self, replica: &Replica) -> Option<String> {
        if !self.copying {
            return None;
        }
        let text = self.picked(replica.program(self.id)?, replica)?;
        self.copying = false;
        Some(text)
    }

    /// The text selected, as far as it's held: one line to a line, each without what its
    /// last cell leaves blank.
    pub fn selected(&self, replica: &Replica) -> Option<String> {
        let prog = replica.program(self.id)?;
        let (from, to) = self.ordered()?;
        let mut lines = Vec::new();
        for at in from.1.max(prog.numbered().start)..=to.1 {
            let text: Vec<char> = prog
                .line(at)
                .map(|r| r.text())
                .unwrap_or_default()
                .chars()
                .collect();
            let start = if at == from.1 { usize::from(from.0) } else { 0 };
            let end = if at == to.1 {
                usize::from(to.0) + 1
            } else {
                text.len()
            };
            let end = end.min(text.len());
            let line: String = text
                .get(start.min(end)..end)
                .unwrap_or_default()
                .iter()
                .collect();
            lines.push(line.trim_end().to_string());
        }
        Some(lines.join("\n"))
    }
}

#[cfg(test)]
mod tests;
