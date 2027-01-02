//! A state window's foot (#153), drawn as the frame route's is, with `crate::foot`: the
//! branch and the count of problems at its start, from the workspace's shell (1.16, 1.42),
//! and at its end Workspaces, Compass's item, the bell, Settings and the button that quits,
//! placed by the same pixels. What the bell counts, and whether the window has the button that
//! quits and the items of a framed window, its client says (`Window::foot`), as it says the
//! workspaces' chips' room. Workspaces, the bell and Quit are the client's to act on, where
//! it has a layer to open and a way to quit; the window says where it stands (`foot_at`).

use cellix_render::{Grid, Measure, Rect, Rgb};
use cellix_wire::AboveTab;
use cellix_wire::state::{Action, Match, ObjectId, Words};

use super::{Hit, Look, Out, Window};
use crate::compass::Source;
use crate::foot::{self as shared, Bell, EndItems, Ends};
use crate::state::replica::Replica;

/// What a state window's client tells it of its foot.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Foot {
    /// Requests still waiting in this workspace alone, independent of the shared bell.
    pub waiting: usize,
    /// What the bell shows.
    pub bell: Bell,
    /// The first of what waits: its words, the workspace it's in, and whether that's this
    /// one, for a press on the bell where nothing opens the list.
    pub first: Option<(String, String, bool)>,
    /// Whether the window has the button that quits, and Settings beside it.
    pub quit: bool,
    /// Whether it's framed: not Desktop's and not inside an agent's pane, so it has the bell
    /// and Workspaces.
    pub framed: bool,
    /// Whether it's Desktop's, which lights what's under its own pointer.
    pub desktop: bool,
    /// What the layer over the workspaces shows, which lights its item.
    pub above: Option<AboveTab>,
    /// Whether the bar of workspaces has a row of its own under the status bar: the foot is
    /// two rows then, and its chips the two-row foot's height (`foot_chip`).
    pub bar_row: bool,
}

/// An item of the foot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FootItem {
    /// The words that a proposed change waits: a press shows it.
    Change,
    /// The offer to restart the server for a newer Cellix installed (#116).
    Update,
    Branch,
    Problems,
    Machine,
    Workspaces,
    Compass,
    Bell,
    Settings,
    Quit,
}

/// Where the foot's items stand, as (start, end) columns, as the window last drew them.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Spots {
    pub branch: Option<(u16, u16)>,
    pub problems: Option<(u16, u16)>,
    pub update: Option<(u16, u16)>,
    pub sign: Option<(u16, u16)>,
    pub workspaces: Option<(u16, u16)>,
    pub compass: Option<(u16, u16)>,
    pub bell: Option<(u16, u16)>,
    pub settings: Option<(u16, u16)>,
    /// The button that quits' cell, and where a press finds it.
    pub quit: Option<(Rect, (u16, u16))>,
    /// The items placed where there are pixels.
    pub placed: Option<EndItems>,
}

impl Spots {
    /// Where the items at the end start: Workspaces', else Compass's, the bell's or Settings'.
    pub fn tail(&self) -> Option<u16> {
        (self
            .update
            .or(self.sign)
            .or(self.workspaces)
            .or(self.compass)
            .or(self.bell)
            .or(self.settings))
        .map(|(at, _)| at)
    }

    /// Where the words before the items end, in columns, where they're placed by pixels.
    pub fn words_end(&self) -> Option<f32> {
        self.placed.map(|e| e.words_end)
    }
}

/// What a press on the bell says where it can't open the list of what waits.
pub fn bell_said(first: Option<&(String, String, bool)>) -> String {
    match first {
        None => "Nothing waits for you".into(),
        Some((words, _, true)) => {
            format!(
                "{words}: in its agent's tab in the side pane (the list isn't in this window yet)"
            )
        }
        Some((words, place, false)) => {
            format!(
                "{words}: in {place}, on the workspaces' bar (the list isn't in this window yet)"
            )
        }
    }
}

/// What the status bar says of document `id` past the caret's place, as the frame route's
/// says it (#195): its lines, its language, its encoding, and its indent or that its changes
/// are tracked. Nothing from a server before 1.89, which doesn't send them; the lines once
/// the document's head has come.
pub(super) fn facts(replica: &Replica, id: ObjectId, request: Option<&Request>) -> Vec<String> {
    let Some(facts) = (replica.shell.tabs.iter())
        .find(|tab| tab.id == id)
        .and_then(|tab| tab.facts.as_ref())
    else {
        return Vec::new();
    };
    let mut said = Vec::new();
    if let Some(doc) = replica.doc(id).filter(|doc| doc.known) {
        // A final newline ends the last line rather than starting another.
        let lines = doc
            .head
            .lines
            .saturating_sub(u32::from(facts.final_newline));
        said.push(match lines {
            1 => "1 line".to_string(),
            lines => format!("{lines} lines"),
        });
    }
    said.push(facts.language.clone());
    said.push("UTF-8".into());
    if facts.writing {
        if let Some(words) = request.filter(|r| r.id == id).and_then(|r| r.answer)
            && replica
                .doc(id)
                .is_some_and(|doc| doc.head.revision == words.revision)
        {
            said.push(shared::word_label(
                words.total,
                words.selected,
                words.paper,
                facts.tracking,
            ));
        } else if facts.tracking {
            said.push("Tracking changes".into());
        }
        return said;
    }
    said.push(if facts.tracking {
        "Tracking changes".into()
    } else if facts.tabs {
        format!("Tab Size: {}", facts.indent)
    } else {
        format!("Spaces: {}", facts.indent)
    });
    said
}

/// Whether what Cellix waits on has room between the foot's start and end. It gives way to a
/// message, and where an agent needs the person, to the file's details whole, as on frames.
pub(super) fn waits_fit(
    measure: &dyn Measure,
    words: &str,
    (said, details, attention): (&str, &[String], bool),
    (from, to): (u16, u16),
) -> bool {
    let span = |words: &str| measure.width(words, shared::STATUS_FONT).ceil() as u16;
    let mut wide = span(words).max(words.chars().count() as u16) + shared::WAIT_ROOM;
    if !said.is_empty() {
        wide += span(said) + 3;
    }
    if attention {
        wide += span(&details.join("   ")) + 2;
    }
    from.saturating_add(wide) <= to
}

/// Only selection changes require a request. Without a selection the server
/// follows edits itself, even changes in other files of a paper.
#[derive(Debug)]
pub(super) struct Request {
    id: ObjectId,
    selection_revision: Option<u64>,
    spans: Option<Vec<Match>>,
    pub serial: u64,
    pub answer: Option<Words>,
}

impl Window {
    pub(super) fn watch_words(&mut self, replica: &Replica) -> Vec<Out> {
        let Some(id) = self.active().filter(|id| {
            replica
                .shell
                .tabs
                .iter()
                .find(|tab| tab.id == *id)
                .and_then(|tab| tab.facts.as_ref())
                .is_some_and(|facts| facts.writing)
        }) else {
            self.words = None;
            return Vec::new();
        };
        let Some(doc) = replica.doc(id).filter(|doc| doc.known) else {
            self.words = None;
            return Vec::new();
        };
        if !self.prediction.is_empty() {
            return Vec::new();
        }
        let pane = &self.panes[self.focus];
        let revision = doc.head.revision;
        let spans = if pane.view().whole == Some(revision) {
            None
        } else {
            let point =
                |(line, column): (u32, usize)| (line, u32::try_from(column).unwrap_or(u32::MAX));
            let mut ranges: Vec<_> = pane
                .additional
                .iter()
                .copied()
                .chain(pane.selection())
                .filter(|(a, b)| a != b)
                .map(|(a, b)| Match {
                    from: point(a.min(b)),
                    to: point(a.max(b)),
                })
                .collect();
            ranges.sort_unstable_by_key(|r| r.from);
            Some(ranges)
        };
        let selection_revision = (!spans.as_ref().is_some_and(Vec::is_empty)).then_some(revision);
        if self.words.as_ref().is_some_and(|request| {
            request.id == id
                && request.selection_revision == selection_revision
                && request.spans == spans
        }) {
            return Vec::new();
        }
        let out = self.act_on(replica, id, Action::CountWords(spans.clone()));
        self.words = Some(Request {
            id,
            selection_revision,
            spans,
            serial: self.serial,
            answer: None,
        });
        out
    }

    /// Compass's item's words, while anything is tracked, as on frames, where the server sends
    /// Compass and the window isn't Desktop's.
    pub fn compass_words(
        &self,
        replica: &Replica,
    ) -> Option<(Option<&'static str>, Option<String>)> {
        // Desktop's foot has none, as its frames' hasn't: its menu shows Compass.
        let compass = (replica.compass.as_ref())
            .filter(|compass| !self.foot.desktop && !compass.tracked_folders().is_empty())?;
        Some(shared::compass_words(self.size.0, compass.needs_count()))
    }

    /// Places the foot's items on a window `self.size` wide, as the frame route's App places
    /// its own, and keeps where they are for presses and the client.
    pub(super) fn place_foot(&mut self, replica: &Replica, measure: &dyn Measure) {
        let (w, h) = self.size;
        let foot = &self.foot;
        let quit = foot.quit.then(|| shared::quit_cell((w, h))).flatten();
        let last = shared::last(w, quit);
        let words = self.compass_words(replica);
        let span = |words: &str| {
            if measure.in_cells() {
                words.chars().count() as u16
            } else {
                measure.width(words, shared::STATUS_FONT).ceil() as u16
            }
        };
        let compass_chip = words.as_ref().and_then(|(name, needs)| {
            shared::compass_chip(measure, 0.0, (*name, needs.as_deref())).map(|(a, b)| b - a)
        });
        let digits = foot.bell.digits.clone();
        let dotted = foot.bell.dotted(&self.theme);
        let ends = Ends {
            sign: (foot.framed && replica.shell.memory_tip.is_some())
                .then(|| shared::sign_width(measure)),
            width: w,
            last,
            quit: quit.is_some(),
            framed: foot.framed,
            bell: (digits.as_deref(), dotted),
            compass: compass_chip,
        };
        let mut spots = Spots::default();
        // The start: the branch, then the count of problems, after the workspaces' chips.
        let start = 1 + u16::from(foot.desktop) + self.chrome.room.0;
        let shell = &replica.shell;
        if let Some(branch) = &shell.branch {
            spots.branch = Some(shared::branch_spot(start, branch, measure));
        }
        let (errors, rest) = shell.problems;
        let count = (errors + rest) as usize;
        // A narrow window goes without it, as a compact frame does.
        if count > 0 && w >= crate::tree::COMPACT_WIDTH {
            let at = spots.branch.map_or(start, |(_, end)| end + 1);
            spots.problems = Some(shared::problems_spot(at, (count, errors > 0)));
        }
        match shared::place(measure, &ends) {
            Some(placed) => {
                spots.placed = Some(placed);
                spots.sign = placed.sign.map(shared::cells_of);
                spots.settings = placed.settings.map(shared::cells_of);
                spots.bell = placed.bell.map(shared::cells_of);
                spots.compass = placed.compass.map(shared::cells_of);
                spots.workspaces = placed.workspaces.map(shared::cells_of);
                spots.quit = quit.zip(placed.quit).map(|(cell, chip)| {
                    let (at, end) = shared::cells_of(chip);
                    (cell, (at, end.min(w)))
                });
            }
            // On the cell tier they keep their cells, as on frames.
            None => {
                spots.quit = quit.map(|cell| (cell, (cell.x, cell.right())));
                let before = |spot: Option<(u16, u16)>| spot.map(|(at, _)| at.saturating_sub(1));
                if quit.is_some() {
                    spots.settings = Some((last.saturating_sub(shared::BELL_WIDTH), last));
                }
                if foot.framed {
                    let wide = shared::BELL_WIDTH + digits.as_ref().map_or(0, |d| d.len() as u16);
                    let end = before(spots.settings).unwrap_or(last);
                    spots.bell = Some((end.saturating_sub(wide), end));
                }
                if let Some((name, needs)) = &words {
                    let wide = shared::compass_cells((*name, needs.as_deref()), &span);
                    let end = before(spots.bell.or(spots.settings)).unwrap_or(last);
                    spots.compass = Some((end.saturating_sub(wide), end));
                }
                if foot.framed {
                    let next = spots.compass.or(spots.bell).or(spots.settings);
                    let end = before(next).unwrap_or(last);
                    spots.workspaces = Some((end.saturating_sub(shared::BELL_WIDTH), end));
                    if let Some(width) = ends.sign {
                        let end = before(spots.workspaces).unwrap_or(last);
                        spots.sign = Some((end.saturating_sub(width as u16), end));
                    }
                }
            }
        }
        if let Some(words) = self.update_words(replica) {
            let end = spots.tail().map_or(last, |at| at.saturating_sub(1));
            let spot = shared::update_spot(measure, end, &words);
            spots.update = Some(spot);
            if let Some(placed) = &mut spots.placed {
                placed.words_end = shared::before_update(measure, spot.0);
            }
        }
        self.foot_spots = spots;
    }

    /// What the foot offers of a newer Cellix installed.
    fn update_words(&self, replica: &Replica) -> Option<(String, &'static str)> {
        let narrow = self.size.0 < crate::tree::COMPACT_WIDTH;
        (replica.shell.newer.as_deref()).map(|version| shared::update_words(version, narrow))
    }

    /// Where the status row's words and the caret's place end, as a column and where there
    /// are pixels as painted: the one gap before the items, and before the machine's name
    /// where the workspaces' bar put it there, as the frame route's `draw_status_row` has it.
    pub(super) fn foot_words_to(&self) -> (u16, f32) {
        let room = self.chrome.room.1;
        let spots = &self.foot_spots;
        match spots.words_end() {
            Some(end) => {
                let edge = (end - f32::from(room)).max(0.0);
                (edge.floor() as u16, edge)
            }
            None => {
                let last = spots
                    .quit
                    .map_or(self.size.0.saturating_sub(1), |(cell, _)| {
                        cell.x.saturating_sub(shared::QUIT_LEAD)
                    });
                let to =
                    (spots.tail().map_or(last, |at| at.saturating_sub(1))).saturating_sub(room);
                (to, f32::from(to))
            }
        }
    }

    /// What fills an item's chip: the tint while what it opens shows, the hover's colour
    /// under the pointer, except in Desktop, which lights what's under its own pointer.
    pub(super) fn foot_fill(&self, hovered: bool, showing: bool) -> Option<Rgb> {
        if showing {
            Some(self.theme.status_lit())
        } else if hovered && !self.foot.desktop {
            Some(self.theme.row_hover)
        } else {
            None
        }
    }

    /// Draws the branch and the count of problems at the row's start; gives where the words
    /// after them start.
    pub(super) fn draw_foot_start(
        &mut self,
        look: Look,
        replica: &Replica,
        (y, limit): (u16, u16),
        grid: &mut Grid,
    ) -> u16 {
        let spots = self.foot_spots;
        let on = |spot: (u16, u16)| {
            (self.hover).is_some_and(|(x, row)| row == y && x >= spot.0 && x < spot.1)
        };
        let theme_look = (look.theme, look.measure, !self.foot.bar_row);
        if let (Some(spot), Some(branch)) = (spots.branch, &replica.shell.branch) {
            let hovered = on(spot);
            let fill = self.foot_fill(hovered, false);
            shared::draw_branch(grid, spot, y, (branch, hovered, fill), theme_look);
            self.hits.push((
                Rect::new(spot.0, y, spot.1 - spot.0, 1),
                Hit::Foot(FootItem::Branch),
            ));
        }
        let start = 1 + u16::from(self.foot.desktop) + self.chrome.room.0;
        let mut x = spots.branch.map_or(start, |(_, end)| end + 1);
        if let Some(spot) = spots.problems {
            let (errors, rest) = replica.shell.problems;
            let count = (errors + rest).to_string();
            let fill = self.foot_fill(on(spot), false);
            let shown = (count.as_str(), errors > 0);
            let (after, _) =
                shared::draw_problems(grid, (x, y, limit), shown, Some((spot, fill)), theme_look);
            x = after;
            self.hits.push((
                Rect::new(spot.0, y, spot.1 - spot.0, 1),
                Hit::Foot(FootItem::Problems),
            ));
        }
        x
    }

    /// Draws the items at the row's end where `place_foot` put them.
    pub(super) fn draw_foot_end(&mut self, look: Look, replica: &Replica, y: u16, grid: &mut Grid) {
        let spots = self.foot_spots;
        let theme = look.theme;
        let theme_look = (look.theme, look.measure, !self.foot.bar_row);
        let on = |spot: (u16, u16)| {
            (self.hover).is_some_and(|(x, row)| row == y && x >= spot.0 && x < spot.1)
        };
        let above = self.foot.above;
        let mut hits = Vec::new();
        if let (Some(spot), Some(words)) = (spots.update, self.update_words(replica)) {
            let lit = (on(spot), self.foot_fill(on(spot), false));
            shared::draw_update(grid, (spot, y), &words, lit, theme_look);
            hits.push((spot, FootItem::Update));
        }
        if let Some(spot) = spots.sign {
            shared::draw_sign(
                grid,
                spot,
                y,
                (spots.placed.and_then(|e| e.sign), on(spot)),
                theme_look,
            );
            hits.push((spot, FootItem::Machine));
        }
        if let Some(spot) = spots.workspaces {
            let hovered = on(spot);
            let showing = above == Some(AboveTab::Workspaces);
            let item = shared::IconItem {
                icon: cellix_render::Icon::Workspaces,
                fallback: "⊞",
                cell_x: 0.0,
                width: shared::BELL_WIDTH,
                placed: spots.placed.and_then(|e| e.workspaces),
                fill: self.foot_fill(hovered, showing),
                color: if hovered || showing {
                    theme.text.fg
                } else {
                    theme.status.fg
                },
                cell_colored: false,
            };
            shared::draw_icon_item(grid, spot, y, &item, theme_look);
            hits.push((spot, FootItem::Workspaces));
        }
        if let (Some(spot), Some((name, needs))) = (spots.compass, self.compass_words(replica)) {
            let hovered = on(spot);
            let showing = self.compass.is_open() || above == Some(AboveTab::Projects);
            let placed = spots.placed.and_then(|e| e.compass);
            let lit = (hovered, showing, self.foot_fill(hovered, showing));
            let words = ((name, needs.as_deref()), placed);
            shared::draw_compass(grid, spot, y, words, lit, theme_look);
            hits.push((spot, FootItem::Compass));
        }
        if let Some(spot) = spots.bell {
            let hovered = on(spot);
            let bell = Bell {
                showing: above == Some(AboveTab::Notifications),
                ..self.foot.bell.clone()
            };
            let fill = self.foot_fill(hovered, bell.showing);
            let placed = spots.placed.and_then(|e| e.bell);
            shared::draw_bell(grid, spot, y, (&bell, placed, hovered, fill), theme_look);
            hits.push((spot, FootItem::Bell));
        }
        if let Some(spot) = spots.settings {
            let hovered = on(spot);
            let showing = self.settings.is_some();
            let color = if showing {
                theme.accent
            } else if hovered {
                theme.text.fg
            } else {
                theme.status.fg
            };
            let item = shared::IconItem {
                icon: cellix_render::Icon::Settings,
                fallback: "⚙",
                cell_x: 1.0,
                width: shared::BELL_WIDTH,
                placed: spots.placed.and_then(|e| e.settings),
                fill: self.foot_fill(hovered, showing),
                color,
                cell_colored: true,
            };
            shared::draw_icon_item(grid, spot, y, &item, theme_look);
            hits.push((spot, FootItem::Settings));
        }
        if let Some((cell, spot)) = spots.quit {
            let hovered = on(spot);
            let placed = spots.placed.and_then(|e| e.quit.zip(e.line));
            let lit = self.foot_fill(hovered, false).is_some();
            shared::draw_quit(grid, cell, lit, theme_look, placed);
            hits.push((spot, FootItem::Quit));
        }
        for ((at, end), item) in hits {
            // Compass's press is its own (`compass_input`), as before.
            let hit = match item {
                FootItem::Compass if !self.terminal_compass(replica) => Hit::CompassButton,
                item => Hit::Foot(item),
            };
            self.hits
                .push((Rect::new(at, y, end.saturating_sub(at).max(1), 1), hit));
        }
    }

    /// The item of the foot at (`x`, `y`), as the window last drew it.
    pub fn foot_at(&self, x: u16, y: u16) -> Option<FootItem> {
        if y + 1 != self.size.1 {
            return None;
        }
        let spots = &self.foot_spots;
        let on = |spot: Option<(u16, u16)>| spot.is_some_and(|(at, end)| x >= at && x < end);
        [
            (spots.branch, FootItem::Branch),
            (spots.problems, FootItem::Problems),
            (spots.update, FootItem::Update),
            (spots.sign, FootItem::Machine),
            (spots.workspaces, FootItem::Workspaces),
            (spots.compass, FootItem::Compass),
            (spots.bell, FootItem::Bell),
            (spots.settings, FootItem::Settings),
            (spots.quit.map(|(_, spot)| spot), FootItem::Quit),
        ]
        .into_iter()
        .find_map(|(spot, item)| on(spot).then_some(item))
    }

    /// The status row's paint, as a range of the grid's list, from the last draw: what a
    /// client raises with its bar's, as `App::view.status_paint` is.
    pub fn foot_paint(&self) -> (usize, usize) {
        self.foot_paint
    }

    /// Where the foot's items stand, as the window last drew them, for its client.
    pub fn foot_spots(&self) -> &Spots {
        &self.foot_spots
    }

    pub(super) fn show_machine(&mut self, replica: &Replica) -> Vec<Out> {
        self.act_on(
            replica,
            cellix_wire::state::SHELL,
            Action::Command("show_machine".into()),
        )
    }

    pub(super) fn memory_tip(&self, grid: &mut Grid, look: Look, replica: &Replica) {
        let Some((at, end)) = self.foot_spots.sign else {
            return;
        };
        let Some(text) = &replica.shell.memory_tip else {
            return;
        };
        self.foot_tip(grid, look, text, (at, end), |wide| f32::from(end) - wide);
    }

    /// What's under the pointer on the foot's columns from `at` to `end`, over them from where
    /// `left` puts a tip that wide.
    pub(super) fn foot_tip(
        &self,
        grid: &mut Grid,
        look: Look,
        text: &str,
        (at, end): (u16, u16),
        left: impl FnOnce(f32) -> f32,
    ) {
        use cellix_render::{Bounds, Font, Style};
        let (w, h) = self.size;
        if h < 4
            || !self
                .hover
                .is_some_and(|(x, y)| y + 1 == h && (at..end).contains(&x))
        {
            return;
        }
        let font = Font {
            size: 92,
            ..Font::default()
        };
        let cells = look.measure.in_cells();
        let wide = (look.measure.width(text, font) + 2.0).min(f32::from(w.saturating_sub(2)));
        if wide < 5.0 {
            return;
        }
        let left = left(wide).clamp(1.0, f32::from(w) - wide - 1.0);
        let y = h - 3;
        let right = (left + wide).ceil() as u16;
        let area = Rect::new(left as u16, y, right - left as u16, 1);
        let style = Style {
            fg: look.theme.text.fg,
            bg: look.theme.popup_ground(cells),
            ..look.theme.bar
        };
        grid.clear_paint_in(area);
        if cells {
            grid.fill(area, style);
        } else {
            // The same one-cell inset and rounded panel as the chart's tip.
            grid.panel(
                Bounds::cells(left, f32::from(y) - 0.1, wide, 1.2),
                22,
                Some(style.bg),
                Some(look.theme.popup_border),
            );
        }
        grid.label_at(left + 1.0, area.x + 1, y, text, style, right - 1, font.size);
    }

    /// A press on an item of the foot the client left to the window.
    pub(super) fn press_foot(&mut self, replica: &mut Replica, item: FootItem) -> Vec<super::Out> {
        match item {
            FootItem::Compass if self.terminal_compass(replica) => self.all_projects(replica),
            FootItem::Machine => self.show_machine(replica),
            FootItem::Update => (self.run_command(replica, cellix_input::Command::RestartServer))
                .unwrap_or_default(),
            FootItem::Settings => {
                match self.run_command(replica, cellix_input::Command::OpenSettings) {
                    Some(out) => out,
                    // A server before the page (1.37) has none to send.
                    None => {
                        self.said = Some("Settings isn't in this window yet".into());
                        Vec::new()
                    }
                }
            }
            // The list of what waits is the client's layer: where there's none, the bell says
            // where what waits is.
            FootItem::Bell => {
                self.said = Some(bell_said(self.foot.first.as_ref()));
                Vec::new()
            }
            FootItem::Branch => self.open_branches(replica),
            FootItem::Problems => self.toggle_problems(replica),
            // Compass's is its own (`compass_input`); Workspaces and Quit are the client's.
            FootItem::Compass | FootItem::Workspaces | FootItem::Quit | FootItem::Change => {
                Vec::new()
            }
        }
    }
}
