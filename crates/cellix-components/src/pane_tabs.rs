//! The side pane's row of tabs, as every window has it: each whole while there's room, those
//! behind the one in front cut short together as it runs out, then the + and the button that
//! maximizes the pane, and at the far end the one that hides it. What a tab stands for, and
//! what a press on it does, is the caller's.
use cellix_render::{
    Bounds, Font, GLYPH, GLYPH_LEAD, Grid, Icon, Measure, Rect, RegionKind, Style, region,
};

use crate::icons::{ProgramMark, icon_colour, initial};
use crate::measures::{TAB_ROUNDING as ROUNDING, tab_columns as columns};
use crate::program_tabs::{
    ACTION_ICON, ACTION_PILL, ICON_SIZE, MARK_SIZE, TabMark, cut_to, draw_mark_in, elide_name,
    front_tab, numbered_name, tab_icon,
};
use crate::theme::Theme;

/// How full an agent's context is, in percent, when its tab warns of it, and when it's all but
/// full.
pub const CONTEXT_WARN: u8 = 80;
pub const CONTEXT_FULL: u8 = 95;

/// The pane's row: its tabs, and what stands round them.
pub struct Row<'a> {
    pub faces: Vec<Face>,
    /// The tab in front.
    pub front: Option<usize>,
    pub area: Rect,
    /// The column tabs stop at, for what stands past them.
    pub end: u16,
    /// The columns of air kept clear after `end`, before the icons at the top right. In a short
    /// row with no button after it, the + after the tabs may stand its own last column of air
    /// in them: both are air, and one column of it is enough.
    pub air: u16,
    /// The pane stands under the file, its tabs flush with no line beside them.
    pub under: bool,
    /// Whether the button that hides the pane is drawn at the row's end: not where it stands
    /// at the window's top right instead.
    pub hides: bool,
    /// The pane is kept at the window's left, which that button's icon shows.
    pub left: bool,
    /// Whether anything can be started from the +, which a view of a workspace may not.
    pub starts: bool,
    pub measure: &'a dyn Measure,
}

/// What a click in the row lands on, a tab by its place among them all.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowHit {
    Tab(usize),
    Close(usize),
    New,
    Maximize,
    Hide,
    /// The chevron on the tab in front, when the tabs don't all fit, which lists them all.
    Pick,
}

const CLOSE_WIDTH: u16 = 2;
const TAB_PADDING: u16 = 2;

/// The button that starts something, and the tab it becomes while that list shows.
const NEW_WIDTH: u16 = 3;

/// The button after it that maximizes the pane.
const MAXIMIZE_WIDTH: u16 = 3;

/// The column between it and the +, so the row keeps one step between its tabs and buttons.
const MAXIMIZE_GAP: u16 = 1;

/// Columns it keeps clear of the icons at the top right, so it isn't read as one of them.
const MAXIMIZE_CLEAR: u16 = 2;

/// Columns kept for it at the end of the pane's own part of its row, whatever the tabs do:
/// after the +, and in a row too short for the +, where it stands right at the row's end.
/// The column the icons keep clear before them and the air in its own cell and theirs put
/// 46 px between its strokes and the first icon's, where the icons are 28 px apart.
const MAXIMIZE_ROOM: u16 = MAXIMIZE_GAP + MAXIMIZE_WIDTH + MAXIMIZE_CLEAR;

const MAXIMIZE_SHORT: u16 = MAXIMIZE_WIDTH;

/// Where a tab's parts start, in cells: its mark's box where every tab's is
/// (`measures::TAB_MARK`), its ink about 18 px in, as far as its ×'s ink is from its other
/// end (`HUG_CLOSE`), and 8 px past the sheet's line for the first tab, whose sheet starts
/// half a column into it. At a column and a half the mark stood 21 to 27 px in and the × 9 to
/// 22 px from the end.
const TAB_TEXT: f32 = crate::measures::TAB_MARK + ICON_SIZE - ICON_MIDDLE;

/// The column between an agent's name and how full its context is.
const CONTEXT_GAP: u16 = 1;

/// Room between the name and the context, in cells: about 16 px.
const CONTEXT_AIR: f32 = 0.9;

/// The size the context is set at, smaller than the name it follows.
const CONTEXT_SIZE: u8 = 85;

/// Columns for the chevron on the tab in front that lists every tab, when they don't all fit.
const PICK_WIDTH: u16 = 2;

/// The fewest letters a tab behind the one in front shows of a name cut short, before its "…".
/// Tabs behind share the room evenly, so where three letters each have no room they go to
/// their marks together, and the marks tell them apart (the user's choice after 0.11.0's
/// release check, R3). Three, and one tab went to its mark beside another's name; then one,
/// and "p…" and "pr…" said nothing the mark didn't (the release review of 0.12.0, 14-agents,
/// m1-agent-tabs).
const CUT_LETTERS: usize = 3;

/// The air a tab behind the one in front has either side of its name, in cells: about 8 px.
/// Its chip under the pointer is exactly its name and that air.
const CUT_AIR: f32 = 0.5;

/// The air a tab cut to its mark has either side of it, in cells: 14 px to the mark's box and
/// about 16 to its ink, so three columns hold the mark centred, and five the mark and what its
/// program is doing. Its chip under the pointer is exactly that. A tab is cut this far before
/// the + after the tabs gives way, since marks tell tabs apart.
const MARK_AIR: f32 = 0.8;

/// What the tab in front has beside its name when the row is short, in cells: the lead a
/// tab's name always has, 12 px to its ×, the ×, and as much air after it as before the mark.
/// With room, a tab has more than this; without, the slack is what would cut its neighbours.
pub const HUG: f32 = TAB_TEXT + crate::measures::TAB_CLOSE_AIR + HUG_CLOSE;

/// How far before a tab's right edge its × is drawn, so its ink is as far from that edge as
/// the mark's is from the other: every tab's (`measures::TAB_CLOSE_END`).
const HUG_CLOSE: f32 = crate::measures::TAB_CLOSE_END;

/// Columns a program's mark takes before its name on its tab, as a file's icon does on its
/// own, and how tall it is in rows: 13 pt. On cells it's one letter and a space.
const ICON_ROOM: u16 = 2;

/// How far the mark's middle stands past where a tab's name would start without it, and how
/// far the name moves for it, in cells: where a file's tab has them.
const ICON_MIDDLE: f32 = 0.5;

pub const ICON_SHIFT: f32 = crate::measures::TAB_NAME - TAB_TEXT;

/// Columns an agent's tab has before its × on cells for what it's doing, while it shows it.
const MARK_ROOM: u16 = 2;

/// How far after the name, or its context, the state starts: half a cell, 8 px, so it reads as
/// the name's and never as the next tab's.
const STATE_AIR: f32 = 0.5;

/// The whole columns a tab gains while it shows what its agent is doing: that air and the
/// mark, 1.9 columns, and a tenth to spare after its ×.
const STATE_COLUMNS: u16 = 2;

/// What a whole tab has after its last part, in cells: 12 px to its ×, the ×, and 10 px to its
/// edge, as the tab in front hugs them in a short row. Its width is what's painted, so the ×
/// follows the last part closely and nothing stands idle before it.
const TAIL: f32 = HUG - TAB_TEXT;

/// Where the × stands after the last part, in cells: the glyph's own lead and 12 px of air.
const CLOSE_AIR: f32 = TAIL - HUG_CLOSE;

/// What a tab cut short gives its mark, or its state, at either end of its name, in cells:
/// from its edge to the mark's middle and half its width, and the air before the name.
const CUT_SIDE: f32 = CUT_ICON + ICON_SIZE;

/// A tab cut short behind the one in front: from its edge to its mark's middle, and from its
/// state's start to its other edge, in cells, so the ink at either end is about 16 px from
/// it, as a whole tab's and one cut to its mark are. At 10 and 11 px either side of the line
/// between two, they read as one tab (0.11.0's release review, m1-agent-tabs).
const CUT_ICON: f32 = 1.55;

const CUT_MARK: f32 = 2.25;

/// How wide that mark is, in cells, where a cell is 17 px and a line 37.
const MARK_WIDE: f32 = 1.4;

/// How far inside its square a ×'s ink ends, and the ink of the button that maximizes the
/// pane starts, as parts of it (`icon.rs`).
const CLOSE_INK: f32 = 5.6 / 24.0;

const MAXIMIZE_INK: f32 = 2.1 / 24.0;

/// The button that closes the pane.
const HIDE_WIDTH: u16 = 3;

/// The hover chip of the button that hides the pane, and of the one that shows it: as tall
/// and round as the icons' chips, narrower, so a column stays clear between it and the
/// sheet's edge.
pub const BESIDE_LINE_PILL: (f32, f32) = (1.95, 0.89);
const HIDE_PILL: (f32, f32) = BESIDE_LINE_PILL;

const HIDE_RADIUS: u8 = 30;

/// How much of a spinner's square a dot's ink and the air either side of it take: the ring's
/// ink starts 1.4 of its 24 parts in, and a dot's is 12 parts across from there.
const DOT_SHARE: f32 = (1.4 + 12.0 + 1.4) / 24.0;

const TAB_CHIP_RADIUS: u8 = 22;

/// How the pane's tabs stand in their row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fit {
    /// Every tab whole, and the + after them.
    Whole,
    /// Every tab there: those behind the one in front cut short, and where their marks leave
    /// it too little room, its name too. The + stays.
    Cut,
    /// Only the tab in front, with a chevron that lists them all.
    Front,
}

/// What a tab of the pane shows: its words, the mark before them, how full its agent's context
/// is, and what its program is doing.
pub struct Face {
    pub text: String,
    /// All of it, as its tip says it.
    pub whole: String,
    pub icon: Option<Icon>,
    /// The mark it's cut to where its name has no room, on cells too, where a view's tab is
    /// otherwise its name alone.
    pub mark: Icon,
    pub context: Option<String>,
    pub state: Option<TabMark>,
    /// A program's number here, and nothing for a view, such as Comments.
    pub serial: Option<u64>,
    pub exited: bool,
    /// The colour of the agent it helps.
    pub lead: Option<u8>,
    /// A helper never brought to a tab of its own has none.
    pub tabbed: bool,
    /// The columns a view takes whole on cells.
    pub columns: Option<u16>,
}

/// Where the parts of a whole tab stand, each as a place in cells and its column on cells.
struct Parts {
    icon: (f32, u16),
    name: (f32, u16),
    /// The column its words stop before.
    stop: u16,
    /// Its words as they fit, cut short with a "…" only where they don't.
    text: String,
    /// How full its agent's context is, and the column that stops before.
    context: Option<((f32, u16), u16)>,
    state: (f32, u16),
    pick: Option<(f32, u16)>,
    /// Where its × is painted, and the column a click on it starts at.
    close: (f32, u16),
    /// The column its × has on the cell tier.
    close_cell: u16,
}

/// Where a tab behind stands: its columns, where its mark and name stand from its start
/// (`cut_lead`), where its room starts and, at its marks beside others, where they start
/// (`even_marks`), and how many letters every name cut short shows.
type CutPlace = (Rect, (f32, f32), (f32, Option<f32>), Option<usize>);

impl Row<'_> {
    /// Columns a tab has besides its name on cells: its mark's, and its state's while it shows
    /// one. A tab whose program is idle has no room kept for a state it isn't showing.
    fn cell_extra(face: &Face) -> u16 {
        let icon = if face.icon.is_some() { ICON_ROOM } else { 0 };
        icon + if face.state.is_some() { MARK_ROOM } else { 0 }
    }

    /// How wide what a whole tab paints is, in cells: the lead, its mark and its words, how full
    /// its agent's context is where `context`, what it's doing half a cell after them, and the
    /// 12 px, × and 10 px after that.
    fn painted(&self, face: &Face, context: bool) -> f32 {
        let mark = if face.icon.is_some() { ICON_SHIFT } else { 0.0 };
        let said = (face.context.as_deref())
            .filter(|_| context)
            .map_or(0.0, |text| CONTEXT_AIR + self.small_width(text));
        let state = if face.state.is_some() {
            STATE_AIR + MARK_WIDE
        } else {
            0.0
        };
        TAB_TEXT + mark + self.text_width(&face.text) + said + state + TAIL
    }

    /// Columns a tab takes where there are pictures: what it paints with nothing to say, and
    /// two whole columns for what its agent is doing while it shows that, so the tab's slack,
    /// shared at its ends, is the same whether it shows it or not, and its name doesn't move
    /// as its agent starts and stops. Rounded with the state in it, a working tab had 9 px
    /// after its × and an idle one 25 (0.11.0's final review, P12).
    fn tab_columns(&self, face: &Face, context: bool) -> u16 {
        let state = if face.state.is_some() {
            STATE_AIR + MARK_WIDE
        } else {
            0.0
        };
        let room = if face.state.is_some() {
            STATE_COLUMNS
        } else {
            0
        };
        columns(self.painted(face, context) - state) + room
    }

    /// Columns a tab takes whole: where there are pictures, what it paints; on cells, its
    /// letters and the columns round them, and a view's own width.
    fn whole_width(&self, face: &Face, view: Option<u16>) -> u16 {
        if !self.in_cells() {
            return self.tab_columns(face, true);
        }
        if let Some(width) = view {
            return width;
        }
        let context = (face.context.as_ref()).map_or(0, |c| c.chars().count() as u16 + CONTEXT_GAP);
        let letters = face.text.chars().count() as u16;
        letters + TAB_PADDING * 2 + CLOSE_WIDTH + context + Self::cell_extra(face)
    }

    /// How wide `text` is at the size an agent's context is set, in cells.
    fn small_width(&self, text: &str) -> f32 {
        let small = Font {
            size: CONTEXT_SIZE,
            ..Font::default()
        };
        self.measure.width(text, small)
    }

    /// How wide each tab would like to be, views and then sessions.
    pub fn wanted_widths(&self) -> Vec<u16> {
        (self.faces.iter())
            .map(|face| {
                if face.tabbed {
                    self.whole_width(face, face.columns)
                } else {
                    0
                }
            })
            .collect()
    }

    fn in_cells(&self) -> bool {
        self.measure.in_cells()
    }

    /// How wide `text` is in the interface's font, in cells.
    fn text_width(&self, text: &str) -> f32 {
        self.measure.width(text, Font::default())
    }

    /// Columns the tab in front takes when the row is short: its mark, its name, what its
    /// agent is doing and its ×, with the air a chip has around them and none to spare.
    fn hugging(&self, face: &Face) -> u16 {
        if self.in_cells() {
            // A column either side, and one between the name and the ×.
            face.text.chars().count() as u16 + 4 + Self::cell_extra(face)
        } else {
            self.tab_columns(face, false)
        }
    }

    /// The fewest columns the tab in front is cut to: its name cut to `CUT_LETTERS` and the
    /// "…", its " (2)" kept, and what it has beside them while it hugs them. Its name is cut,
    /// as far as this, before the button that maximizes the pane gives way, and that before
    /// any tab goes into the chevron's list: kept whole, a name taken from what was asked
    /// ("Fix the login redirect… (2)") sent both tabs behind it and the + into the list with
    /// 141 px empty, and "Claude Code" beside a terminal left no room for the button (the
    /// release review of 0.12.0, m1-agent-names, w0-infra).
    fn front_least(&self, face: &Face) -> u16 {
        let head = numbered_name(&face.text).map_or(face.text.as_str(), |(head, _)| head);
        if head.chars().count() <= CUT_LETTERS {
            return self.hugging(face);
        }
        let cut = Face {
            text: cut_to(&face.text, CUT_LETTERS),
            context: None,
            whole: String::new(),
            ..*face
        };
        self.hugging(&cut).min(self.hugging(face))
    }

    /// Columns a tab behind the one in front takes to show its whole name, with no × and
    /// half a column of air either side, and an agent's mark and state either end of it.
    fn stub(&self, face: &Face) -> u16 {
        self.stub_of(&face.text, face)
    }

    /// Columns a tab behind takes to show `text` of its name. On cells a mark or a state
    /// keeps a column clear between it and the name, which the name's own column of air
    /// doesn't count: one short, a whole name came out cut ("Term…").
    fn stub_of(&self, text: &str, face: &Face) -> u16 {
        if self.in_cells() {
            let marked = face.icon.is_some() || face.state.is_some();
            let extra = Self::cell_extra(face) + u16::from(marked);
            return text.chars().count() as u16 + 1 + extra;
        }
        let measure: &dyn Measure = self.measure;
        // Its name where it stands in front, and half a column after it, or its state's side.
        let lead = if face.icon.is_some() {
            self.cut_lead(face, measure).1
        } else {
            CUT_AIR
        };
        let end = CUT_AIR + if face.state.is_some() { CUT_SIDE } else { 0.0 };
        (lead + self.text_width(text) + end).ceil() as u16
    }

    /// Where a tab's mark's middle and its name stand from its start while it's in front and
    /// hugs them, which a tab behind cut short keeps, so neither moves as it's brought forward:
    /// cut short, the first tab's mark stood 5 px nearer the pane's edge than in front, and
    /// jumped on a click (0.11.0's release check, A7). On cells, a column for the mark's letter
    /// and one after it.
    fn cut_lead(&self, face: &Face, measure: &dyn Measure) -> (f32, f32) {
        if measure.in_cells() {
            return (CUT_ICON, CUT_AIR + CUT_SIDE);
        }
        let tab = Rect::new(0, 0, self.hugging(face), 1);
        let parts = self.parts(face, tab, (true, false), measure);
        (parts.icon.0, parts.name.0)
    }

    /// Columns a tab behind takes to show `letters` of its name and the "…", or the whole
    /// name where that's no longer.
    fn letters_wide(&self, face: &Face, letters: usize) -> u16 {
        let head = numbered_name(&face.text).map_or(face.text.as_str(), |(head, _)| head);
        if letters >= head.chars().count() {
            return self.stub(face);
        }
        let cut = cut_to(&face.text, letters);
        self.stub_of(&cut, face).min(self.stub(face))
    }

    /// How many letters of its name a tab behind `width` columns wide shows, as `cut_tab`
    /// cuts it: all of them, or those before its "…".
    fn letters_shown(&self, face: &Face, width: u16) -> usize {
        let measure: &dyn Measure = self.measure;
        let (icon, marked) = (face.icon.is_some(), face.state.is_some());
        let room = if !icon && !marked {
            f32::from(width) - CUT_AIR * 2.0
        } else if measure.in_cells() {
            f32::from(width) - if icon { 3.0 } else { 1.0 } - if marked { 3.0 } else { 1.0 }
        } else {
            let lead = if icon {
                self.cut_lead(face, measure).1
            } else {
                CUT_AIR
            };
            let end = CUT_AIR + if marked { CUT_SIDE } else { 0.0 };
            f32::from(width) - lead - end
        };
        let text = elide_name(&face.text, room, measure);
        shown_letters(&face.text, &text)
    }

    /// What each tab behind the one in front gets in a row too short for them whole, `rest`
    /// columns, as VS Code's shrink mode shares a row: each shows the same number of letters,
    /// as many as fit, and one whose whole name is shorter keeps it and leaves the rest to the
    /// others; what the columns leave over goes a column at a time to the name cut shortest,
    /// so no room stands empty while a name is cut. Where even one letter each has no room,
    /// they go to their marks together (`least`). It was the widest giving a column at a
    /// time, one short of three letters going to its mark: Gemini CLI stood at its mark while
    /// Claude Code kept "pricing p…", and then "pri…" with the room it freed left after the +
    /// (0.11.0's release check, R3, m1-agent-tabs; the user's choice, 2026-11-19).
    fn shared(
        &self,
        (faces, behind): (&[Face], &[usize]),
        least: impl Fn(usize) -> u16,
        rest: u16,
    ) -> Vec<(usize, u16)> {
        let most = (behind.iter())
            .map(|index| faces[*index].text.chars().count())
            .max()
            .unwrap_or(0);
        let wide = |letters: usize| -> Vec<(usize, u16)> {
            (behind.iter())
                .map(|index| (*index, self.letters_wide(&faces[*index], letters)))
                .collect()
        };
        let total = |widths: &[(usize, u16)]| widths.iter().map(|w| w.1).sum::<u16>();
        let level = (CUT_LETTERS..=most)
            .rev()
            .find(|letters| total(&wide(*letters)) <= rest);
        let Some(level) = level else {
            return behind.iter().map(|index| (*index, least(*index))).collect();
        };
        let mut widths = wide(level);
        let mut spare = rest.saturating_sub(total(&widths));
        // To the one that a column leaves showing fewest letters: a column can hold two narrow
        // letters, and given to the shortest as it stood, it left one name two letters longer.
        while spare > 0 {
            let whole = |at: usize| self.stub(&faces[widths[at].0]);
            let shown = |at: usize, more: u16| {
                self.letters_shown(&faces[widths[at].0], widths[at].1 + more)
            };
            let cut = (0..widths.len())
                .filter(|at| widths[*at].1 < whole(*at))
                .min_by_key(|at| (shown(*at, 1), shown(*at, 0), *at));
            let Some(at) = cut else { break };
            widths[at].1 += 1;
            spare -= 1;
        }
        widths
    }

    /// Columns a tab behind takes cut to its mark: the mark, and what its program is doing
    /// beside it, with `MARK_AIR` either side. It's the least any tab behind is cut to, and
    /// the + after the tabs keeps its place while every tab behind has it.
    fn least(&self, face: &Face) -> u16 {
        if self.in_cells() {
            // A column either side of the letter, and the state's after another.
            return if face.state.is_some() { 5 } else { 3 };
        }
        // A sliver over a whole column is the float's, not the mark's.
        (marks_wide(face.state) + MARK_AIR * 2.0 - 0.01).ceil() as u16
    }

    /// Whether the tab at `index`, views first, is a session's with no tab of its own.
    fn untabbed(&self, index: usize) -> bool {
        self.faces.get(index).is_some_and(|face| !face.tabbed)
    }

    /// How the tabs stand in the row they have before the icons at the top right.
    pub fn fit(&self) -> Fit {
        self.fitted().1
    }

    /// What starts another agent or terminal as the tabs stand now, for the note under one
    /// that has ended: it never points at a + or a chevron that isn't drawn.
    pub fn another(&self) -> &'static str {
        match self.fit() {
            Fit::Whole | Fit::Cut => "press + for another",
            Fit::Front => "use ⌄ for another",
        }
    }

    /// The column the + after the tabs starts at, which its menu drops from.
    pub fn plus_x(&self) -> u16 {
        self.area.x + self.tab_widths().iter().sum::<u16>()
    }

    /// Whether the + after the tabs is drawn: whenever the row has tabs, whole or cut short,
    /// and not where the tab in front shows alone with its chevron, whose list starts the
    /// same things.
    pub fn plus_shows(&self) -> bool {
        self.starts && self.fit() != Fit::Front
    }

    /// What each tab gets, views and then sessions, and how they stand. When they don't all
    /// fit with the + after them, the one in front keeps its whole name, in a chip that
    /// hugs it, and those behind it stand as names alone: whole while there's room, and
    /// then cut short with a "…", sharing the room evenly, and short of three letters, cut
    /// to their marks. Then the one in front has its name cut short too, down to three
    /// letters and the "…". The + stays after them all the while, and the button that
    /// maximizes the pane until only that last cut leaves it room. Only when the marks and
    /// the name in front cut short don't fit does the one in front show alone, with a
    /// chevron that lists every tab.
    pub fn fitted(&self) -> (Vec<u16>, Fit) {
        let mut widths = self.wanted_widths();
        let end = self.end;
        // The button that maximizes the pane keeps its columns at the row's end: the tabs
        // and the + have what's before them. It used to go when the row was short, which is
        // every row of a pane 40 columns wide, as Cellix's is inside Claude Code.
        let start = self.area.x;
        let room = end.saturating_sub(start + MAXIMIZE_ROOM);
        if end == 0 || widths.iter().sum::<u16>() + NEW_WIDTH <= room {
            return (widths, Fit::Whole);
        }
        // Cut short, the + stands after the tabs and the button right at the row's end, with
        // no column before it, and the names have what's between. Neither gives way to a name:
        // a + that went whenever a name was cut left a row of agents with nothing to start
        // another from (m1-agent-tabs, 131, 132, 167), so a tab behind is cut to its mark
        // first, as herdr's are. Where even the marks fit only without the button, it goes,
        // since every tab staying in sight comes first; the + stays while any tab does.
        let front = self.front.unwrap_or(0);
        let faces = &self.faces;
        let behind: Vec<usize> = (0..faces.len())
            .filter(|index| *index != front && !self.untabbed(*index))
            .collect();
        // The tab in front keeps its whole name while the row has it besides the marks of
        // those behind; past that its name is cut, down to `front_least`, before the button
        // gives way or any tab goes into the list.
        let room = self.cut_fits().then(|| self.cut_room());
        let Some(room) = room else {
            let room = end.saturating_sub(start + MAXIMIZE_SHORT);
            for (index, width) in widths.iter_mut().enumerate() {
                *width = if index == front {
                    (*width + PICK_WIDTH).min(room)
                } else {
                    0
                };
            }
            return (widths, Fit::Front);
        };
        let (whole, floor) =
            (faces.get(front)).map_or((0, 0), |face| (self.hugging(face), self.front_least(face)));
        // The name in front comes before a first tab's column to stand its mark in the middle
        // of: taken from the name, it cut "og tags" to "og ta…" (m1-agent-tabs-narrow).
        let marks = (behind.iter())
            .map(|index| self.least(&faces[*index]))
            .sum::<u16>();
        let kept = whole.min(room.saturating_sub(marks)).max(floor);
        let rest = room.saturating_sub(kept);
        let stubs: Vec<u16> = faces.iter().map(|face| self.stub(face)).collect();
        for (index, width) in widths.iter_mut().enumerate() {
            *width = if index == front {
                kept
            } else if self.untabbed(index) {
                // A session with no tab of its own takes no columns, cut or whole.
                0
            } else {
                stubs[index]
            };
        }
        // The first tab's room to stand its mark in the middle of, where the row has it: where
        // it hasn't, every tab staying in the row comes first, as it did before (three agents
        // in the tour's narrow window, m1-agent-tabs-narrow).
        let widened = |index: usize| self.least_at(index, &faces[index]);
        let roomy = behind.iter().map(|index| widened(*index)).sum::<u16>() <= rest;
        let least = |index: usize| {
            if roomy {
                widened(index)
            } else {
                self.least(&faces[index])
            }
        };
        let taken = behind.iter().map(|index| widths[*index]).sum::<u16>();
        if taken > rest {
            for (index, width) in self.shared((faces, &behind), least, rest) {
                widths[index] = width;
            }
        }
        (widths, Fit::Cut)
    }

    /// Where a side pane's tabs start, the sheet's line ends, in columns from the first tab's
    /// start: beside the file, its sheet starts half way into the column before the tabs; under
    /// it, at the first tab's own edge.
    fn sheet_line_end(&self, measure: &dyn Measure) -> f32 {
        let line = crate::measures::columns(crate::measures::line_pixels(measure), measure);
        let line = line.unwrap_or(0.0);
        if self.under { line } else { line - 0.5 }
    }

    /// The first tab in the row, views and then sessions: the one beside the sheet's line.
    fn first_index(&self) -> Option<usize> {
        self.faces.iter().position(|face| face.tabbed)
    }

    /// Columns the tab at `index` takes cut to its mark. The first in the row has the sheet's
    /// line just before it, so it takes what it needs for its mark, and what its program is
    /// doing, to stand in the middle between that line and its end with its chip `LINE_AIR`
    /// from the line: in three columns, the first tab's mark stood 22 px from the line and 14
    /// from its end, and its chip, centred, would have come 4 px from the line (0.11.0's
    /// release review, A4, 131, 173-peek-narrow; the user's choice, a wider tab).
    fn least_at(&self, index: usize, face: &Face) -> u16 {
        let least = self.least(face);
        if self.in_cells() || Some(index) != self.first_index() {
            return least;
        }
        let measure: &dyn Measure = self.measure;
        let air = crate::measures::columns(crate::measures::LINE_AIR, measure).unwrap_or(0.5);
        let wide = marks_wide(face.state) + (MARK_AIR + air) * 2.0 + self.sheet_line_end(measure);
        ((wide - 0.01).ceil() as u16).max(least)
    }

    /// The columns tabs cut short have between them: the row up to the button that maximizes
    /// the pane, or where they fit only without it, up to the icons, less the + after them.
    fn cut_room(&self) -> u16 {
        if self.cut_keeps_the_button() {
            return (self.row_room()).saturating_sub(MAXIMIZE_SHORT + NEW_WIDTH);
        }
        (self.row_room() + self.air).saturating_sub(NEW_WIDTH)
    }

    /// The columns the pane's part of the row has before the icons at the top right.
    fn row_room(&self) -> u16 {
        (self.end).saturating_sub(self.area.x)
    }

    /// Columns the tabs take cut as far as they go: the one in front hugging its name cut
    /// short and its ×, and each behind it cut to its mark.
    fn cut_least(&self) -> u16 {
        let front = self.front.unwrap_or(0);
        let faces = &self.faces;
        let kept = (faces.get(front)).map_or(0, |face| self.front_least(face));
        let behind = (faces.iter().enumerate())
            .filter(|(index, _)| *index != front && !self.untabbed(*index))
            .map(|(_, face)| self.least(face));
        kept + behind.sum::<u16>()
    }

    /// Whether the tabs, each cut to its mark, leave room for the + after them, whose last
    /// column of air may be the one kept clear before the icons. Three agents in a pane of 44
    /// columns were a column short of it, and showed the tab in front alone with its chevron
    /// and 154 px empty (m1-agent-tabs-narrow).
    fn cut_fits(&self) -> bool {
        self.cut_least() + NEW_WIDTH <= self.row_room() + self.air
    }

    /// Whether they leave room for the button that maximizes the pane as well.
    fn cut_keeps_the_button(&self) -> bool {
        self.cut_least() + NEW_WIDTH + MAXIMIZE_SHORT <= self.row_room()
    }

    /// Which tabs stand as names alone, views and then sessions: every one behind the tab
    /// in front, when the row is too short for them all. One shows no ×, and a click
    /// anywhere on it brings it forward.
    pub fn cut_short(&self) -> Vec<bool> {
        let fit = self.fit();
        let front = self.front.unwrap_or(0);
        let count = self.wanted_widths().len();
        (0..count)
            .map(|index| fit == Fit::Cut && index != front)
            .collect()
    }

    /// What each tab gets, views and then sessions.
    pub fn tab_widths(&self) -> Vec<u16> {
        self.fitted().0
    }

    /// The full name of a tab that shows less of it, for a tooltip: one too narrow to show it,
    /// or an agent's named by its topic or what was first asked, cut short.
    pub fn cut_name(&self, x: u16) -> Option<String> {
        let wanted = self.wanted_widths();
        let widths = self.tab_widths();
        let mut at = self.area.x;
        let pick = if self.fit() == Fit::Front {
            PICK_WIDTH
        } else {
            0
        };
        let cutting = self.fit() == Fit::Cut;
        let cuts = self.cut_short();
        let faces = &self.faces;
        let tabs = widths.into_iter().zip(wanted).zip(cuts).zip(faces);
        for (((width, full), cut), face) in tabs {
            if x >= at && x < at + width {
                // Standing as a name alone, it's cut when that name has no room.
                let short = cut && self.stub(face) > width;
                let stub = pick > 0 && width < full + pick;
                // In front of tabs cut short, it's cut when its chip can't hug it whole.
                let squeezed = cutting && !cut && width < self.hugging(face);
                let shortened = face.serial.is_some() && face.whole != face.text;
                return (short || stub || squeezed || shortened).then(|| face.whole.clone());
            }
            at += width;
        }
        None
    }

    pub fn maximize_at(&self, plus: u16, fit: Fit) -> u16 {
        let end = self.end;
        let after = plus + NEW_WIDTH + MAXIMIZE_GAP;
        match fit {
            _ if end == 0 => after,
            Fit::Whole => after,
            Fit::Cut => after.min(end.saturating_sub(MAXIMIZE_SHORT)),
            Fit::Front => end.saturating_sub(MAXIMIZE_SHORT),
        }
    }

    pub fn shows_maximize(&self, fit: Fit) -> bool {
        let end = self.end;
        if end == 0 {
            return true;
        }
        match fit {
            Fit::Whole => true,
            Fit::Cut => self.cut_keeps_the_button(),
            // One tab and its chevron: the rest of the row is free.
            Fit::Front => end >= self.area.x + MAXIMIZE_SHORT,
        }
    }

    fn rects_for(&self, widths: Vec<u16>) -> Vec<Rect> {
        let mut x = self.area.x;
        let tabs = widths.into_iter().map(|width| {
            let tab = Rect::new(x, self.area.y, width, 1);
            x += width;
            tab
        });
        tabs.collect()
    }

    /// Every tab where it stands, views and then sessions.
    pub fn tab_rects(&self) -> Vec<Rect> {
        self.rects_for(self.tab_widths())
    }

    /// Where the parts of a whole tab stand, each as a place in cells and the column it has
    /// on cells. Where there are pictures they follow one another as they're painted: its mark,
    /// its words, how full its agent's context is, what it's doing half a cell after them, and
    /// 12 px on its chevron or its ×. Its words are cut short with a "…" only where the tab
    /// hasn't the width they're painted at.
    fn parts(
        &self,
        face: &Face,
        tab: Rect,
        (hugs, picking): (bool, bool),
        measure: &dyn Measure,
    ) -> Parts {
        let font = Font::default();
        let right = tab.right();
        // The cell a whole tab's name starts in: a column sooner where the chip hugs it.
        let name_cell = tab.x + if hugs { 1 } else { 2 };
        let first = name_cell + if face.icon.is_some() { ICON_ROOM } else { 0 };
        let lead = f32::from(tab.x) + TAB_TEXT;
        let (icon_x, name_x) = match face.icon {
            Some(_) => (lead + ICON_MIDDLE, lead + ICON_SHIFT),
            None => (lead, lead),
        };
        if measure.in_cells() {
            // The ×, in a chip that hugs its name, a column from its end and with a column
            // before it that the name stops short of.
            let (close, stop) = if hugs {
                (
                    (f32::from(right) - 2.0, right.saturating_sub(2)),
                    right.saturating_sub(3),
                )
            } else {
                let at = right.saturating_sub(CLOSE_WIDTH + 1);
                ((f32::from(at), at), at)
            };
            let pick = picking.then(|| close.1.saturating_sub(PICK_WIDTH));
            let end = pick.unwrap_or(stop);
            let stop = if face.state.is_some() {
                end.saturating_sub(MARK_ROOM)
            } else {
                end
            };
            let letters = |text: &str| text.chars().count() as u16;
            // In a squeezed tab borrow one leading space before letting
            // the name touch its close button. Keep the button's hit area.
            let shift = u16::from(!hugs && first + letters(&face.text) >= stop);
            let name_cell = name_cell - shift;
            let first = first - shift;
            let whole = tab.w >= self.whole_width(face, None) + pick.map_or(0, |_| PICK_WIDTH);
            let context = (face.context.as_deref()).filter(|_| whole).map(|_| {
                let x = (first + letters(&face.text) + CONTEXT_GAP).min(stop.saturating_sub(1));
                (f32::from(x), x)
            });
            let named = (first + letters(&face.text)).min(context.map_or(stop, |c| c.1));
            let after = match (&face.context, context) {
                (Some(text), Some((_, x))) => x + letters(text),
                _ => named,
            };
            let end_at = pick.map_or(close.0, f32::from);
            let state = f32::from(after + 1).min(end_at - 2.0);
            // A name with no room for all its letters ends in a "…", its " (2)" kept, as it
            // does where there are pictures: stopped at its last column, it read as whole.
            // What it says after its name runs to the room's end: stopped where it starts, as
            // the name is, it was never drawn on cells.
            let name_stop = context.map_or(stop, |c| c.1);
            let text = elide_name(
                &face.text,
                f32::from(name_stop.saturating_sub(first)),
                measure,
            );
            return Parts {
                icon: (icon_x, name_cell),
                name: (name_x, first),
                stop: name_stop,
                text,
                context: context.map(|c| (c, stop)),
                state: (state, state as u16),
                pick: pick.map(|x| (f32::from(x), x)),
                close,
                close_cell: close.0.floor() as u16,
            };
        }
        let state = if face.state.is_some() {
            STATE_AIR + MARK_WIDE
        } else {
            0.0
        };
        let chevron = if picking { f32::from(PICK_WIDTH) } else { 0.0 };
        // Its columns may have rounded away a sliver of the air after its ×.
        let room = f32::from(right) + ROUNDING - TAIL - chevron - state - name_x;
        let full = measure.width(&face.text, font);
        let said = (face.context.as_deref())
            .map(|text| (text, CONTEXT_AIR + self.small_width(text)))
            .filter(|(_, wide)| full + wide <= room);
        let text = elide_name(&face.text, room - said.map_or(0.0, |s| s.1), measure);
        let name_end = name_x + measure.width(&text, font);
        let mut after = name_end;
        let context = said.map(|(text, wide)| {
            let x = name_end + CONTEXT_AIR;
            after = name_end + wide;
            (x, text.chars().count() as u16)
        });
        let state_x = after + STATE_AIR;
        if face.state.is_some() {
            after = state_x + MARK_WIDE;
        }
        let close = after + chevron + CLOSE_AIR;
        // What its whole columns hold past what it paints is shared by its two ends, so the
        // air before its mark and after its × is the same in every tab, whatever it shows:
        // left after the ×, it made that air 9 px in one tab and 22 in the next, by how the
        // columns rounded, and shared as the tab stood with nothing to say, a working tab had
        // 9 px after its × and an idle one 25 (0.11.0's final review, P12). What it's doing
        // has its own room before the ×.
        // A third of it goes before the mark, a third between the name, or what it's doing,
        // and the ×, and a third after the ×: halved at its ends, the air before the mark ran
        // from 16 px to 24 by tab. What it's doing has its own two columns (`tab_columns`), so
        // the share is reckoned as the tab stands with nothing to say, and the name stays put.
        let slack = f32::from(right) - (close + HUG_CLOSE);
        let quiet = close + HUG_CLOSE - f32::from(tab.x) - state;
        let idle = f32::from(columns(quiet)) - quiet;
        let third = if text == face.text && (-1.0..1.0).contains(&slack) {
            idle / 3.0
        } else {
            0.0
        };
        // A name cut short leaves less than a letter over: half of it goes before the mark, so
        // the tab's two ends have the same air, as a whole tab's do. All of it after the ×, a
        // name cut in front had 17 px before its mark and 25 after its × (m1-agent-names).
        let (third, after_name) = if text != face.text && slack > 0.0 {
            (slack / 2.0, slack / 2.0)
        } else {
            (third, third * 2.0)
        };
        let (icon_x, name_x, name_end) = (icon_x + third, name_x + third, name_end + third);
        let context = context.map(|(x, letters)| (x + third, letters));
        let (state_x, after) = (state_x + third, after + third);
        let close = close + after_name;
        // What the cell tier's letters say, which the screen's text is: painted words are
        // narrower than their letters, so the parts' letters stand from the tab's end, its ×
        // in its last column, its chevron and what it's doing before that, its context before
        // those, and its name from where it's painted up to them. The cells keep what they can
        // of the name; a click goes by what's painted.
        let close_cell = right.saturating_sub(1);
        let pick_cell = close_cell.saturating_sub(1);
        let pick = picking.then_some((after + CLOSE_AIR, pick_cell));
        let state_cell = if picking { pick_cell } else { close_cell }.saturating_sub(1);
        let next = match (face.state, picking) {
            (Some(_), _) => state_cell,
            (None, true) => pick_cell,
            (None, false) => close_cell,
        };
        let first = tab.x + if face.icon.is_some() { 3 } else { 1 };
        let context = context.map(|(x, letters)| (x, next.saturating_sub(letters).max(first)));
        let named = context.map_or(next, |c| c.1);
        Parts {
            icon: (icon_x, tab.x + 1),
            name: (name_x, first),
            // What's painted runs to its own end, whatever its letters have.
            stop: named.max(name_end.ceil() as u16).max(first),
            text,
            context: context.map(|c| (c, next)),
            state: (state_x, state_cell),
            pick,
            close: (close, close.floor() as u16),
            close_cell,
        }
    }

    pub fn hit(&self, x: u16) -> Option<RowHit> {
        if x + HIDE_WIDTH >= self.area.right() {
            return Some(RowHit::Hide);
        }
        let fit = self.fit();
        let picking = fit == Fit::Front;
        let cuts = self.cut_short();
        let faces = &self.faces;
        let measure = self.measure;
        for (index, tab) in self.tab_rects().into_iter().enumerate() {
            if tab.w == 0 || x < tab.x || x >= tab.right() {
                continue;
            }
            let pick = |close: bool| {
                if close {
                    RowHit::Close(index)
                } else {
                    RowHit::Tab(index)
                }
            };
            // Behind the one in front, a tab has no × to miss: all of it brings it forward.
            if cuts[index] {
                return Some(pick(false));
            }
            let parts = self.parts(&faces[index], tab, (fit == Fit::Cut, picking), measure);
            let close = parts.close.1;
            if picking && x + PICK_WIDTH >= close && x < close {
                return Some(RowHit::Pick);
            }
            return Some(pick(x >= close));
        }
        let end = self.plus_x();
        // Out of room, the + gives way: the icons at the top right start the same things.
        if self.plus_shows() && x >= end && x < end + NEW_WIDTH {
            return Some(RowHit::New);
        }
        let maximize = self.maximize_at(end, fit);
        let on_it = x >= maximize && x < maximize + MAXIMIZE_WIDTH;
        (on_it && self.shows_maximize(fit)).then_some(RowHit::Maximize)
    }

    /// Where each tab at its marks starts what it paints, where two or more stand side by side
    /// behind the one in front: their ink with the same air from each to the next, and half of
    /// it at either end of them, so the line between two stands as far from both on every one.
    /// Each centred in its own whole columns, they had 14 to 21 px between their ink and the
    /// line beside it, by how their columns rounded (the release review of 0.12.0,
    /// m2-agents-urgency). The first tab in the row keeps its own middle from the sheet's line
    /// (`least_at`). None on cells, or for a tab that isn't at its marks.
    fn even_marks(
        &self,
        rects: &[Rect],
        (faces, cuts, letters): (&[Face], &[bool], Option<usize>),
        measure: &dyn Measure,
    ) -> Vec<Option<f32>> {
        let mut slots = vec![None; faces.len()];
        if measure.in_cells() {
            return slots;
        }
        let first = self.first_index();
        let at_marks = |index: usize| {
            let (tab, face) = (rects[index], &faces[index]);
            let lead = self.cut_lead(face, measure);
            cuts[index]
                && Some(index) != first
                && cut_words((tab, lead, letters), face, measure).is_none()
        };
        // The tabs in the row, without a session's that has no tab of its own.
        let shown: Vec<usize> = (0..faces.len().min(rects.len()))
            .filter(|index| rects[*index].w > 0)
            .collect();
        let mut at = 0;
        while at < shown.len() {
            if !at_marks(shown[at]) {
                at += 1;
                continue;
            }
            let mut end = at + 1;
            while end < shown.len() && at_marks(shown[end]) {
                end += 1;
            }
            let run = &shown[at..end];
            if run.len() > 1 {
                let inks: Vec<(f32, f32)> = (run.iter())
                    .map(|index| marks_ink(faces[*index].state, measure))
                    .collect();
                let from = f32::from(rects[run[0]].x);
                let to = f32::from(rects[run[run.len() - 1]].right());
                let inked: f32 = inks.iter().map(|(start, end)| end - start).sum();
                let gap = (to - from - inked) / run.len() as f32;
                let mut x = from + gap / 2.0;
                for (index, (start, end)) in run.iter().zip(inks) {
                    slots[*index] = Some(x - start);
                    x += end - start + gap;
                }
            }
            at = end;
        }
        slots
    }

    /// The title row, in the frame's colour, with tabs like the editor's.
    pub fn draw_tabs(
        &self,
        grid: &mut Grid,
        (hover, maximized): (Option<(u16, u16)>, bool),
        theme: &Theme,
    ) {
        let measure = self.measure;
        let area = self.area;
        let row = Rect::new(area.x, area.y, area.w, 1);
        grid.fill(row, theme.tab);
        // Fitting measures every tab. Use the same layout for their marks,
        // the names, the + and the maximize button throughout this frame.
        let (widths, fit) = self.fitted();
        let hugs = fit == Fit::Cut;
        let front = self.front.unwrap_or(0);
        let cuts: Vec<bool> = (0..widths.len()).map(|i| hugs && i != front).collect();
        let faces = &self.faces;
        // As many letters as the name cut shortest shows, which every name cut short shows,
        // so the tabs behind show the same number: what a column's rounding gives one more
        // than another stands as air (the user's choice after 0.11.0's release check, R3).
        let letters = (0..faces.len())
            .filter(|index| cuts[*index] && widths[*index] > 0)
            .filter_map(|index| {
                let shown = self.letters_shown(&faces[index], widths[index]);
                (shown < faces[index].text.chars().count()).then_some(shown)
            })
            .min()
            .filter(|letters| *letters >= CUT_LETTERS);
        let rects = self.rects_for(widths);
        let plus = rects.last().map_or(self.area.x, |tab| tab.right());
        let slots = self.even_marks(&rects, (faces, &cuts, letters), measure);
        let chevron = |grid: &mut Grid, at: (f32, u16), style: Style| {
            let quiet = Style {
                bold: false,
                ..style
            };
            grid.glyph_in(at, area.y, (Icon::ChevronDown, quiet.fg), "▾", quiet);
        };
        // The tab before, where it ended, and where its last ink ended unless it was in front
        // or under the pointer, for the line between two behind it side by side.
        let mut before: Option<(u16, Option<f32>)> = None;
        // Where the last tab's ink ends, its × where it keeps room for one, for the +.
        let mut last_ink: Option<f32> = None;
        let run_on = crate::measures::words_run_on(measure);
        for (index, (face, tab)) in faces.iter().zip(rects).enumerate() {
            // Out of room, only the tab in front has columns; the rest are in its list.
            if tab.w == 0 {
                continue;
            }
            use {RegionKind, region};
            let start = grid.painted_so_far();
            let on = self.front == Some(index);
            let hovered = hover.is_some_and(|h| tab.contains(h.0, h.1));
            // A tab in front, or under the pointer, has its words in the text's own colour,
            // whatever its program is doing: one that ended says so by its mark.
            let style = Style {
                fg: if on || hovered {
                    theme.text.fg
                } else {
                    theme.tab_behind()
                },
                bg: if on { theme.sidebar.bg } else { theme.tab.bg },
                ..theme.tab
            };
            let style = if on && measure.in_cells() {
                crate::console::selected(style, theme.accent)
            } else {
                style
            };
            let describe = |grid: &mut Grid| {
                let mut state = 0;
                if hovered {
                    state |= region::HOVER;
                }
                if on {
                    state |= region::SELECTED;
                }
                grid.tag(
                    start,
                    RegionKind::Tab {
                        closable: face.serial.is_some(),
                    },
                    Bounds::inset(tab, 0., 0.),
                    region::key(("side", face.serial, &face.text)),
                    state,
                    Some(&face.text),
                );
            };
            let marked = |icon: Icon| {
                let colour = match face.serial {
                    Some(_) if face.exited => theme.disabled,
                    Some(_) => icon_colour(icon, theme),
                    None => style.fg,
                };
                (icon, colour, initial(icon, &face.text))
            };
            let mark = face.icon.map(marked);
            let cut = cuts[index];
            // A helper's tab starts with its lead's colour, as in the agents layout.
            let slot = face.lead;
            let bar = |grid: &mut Grid| {
                if let Some(slot) = slot {
                    let at = (f32::from(tab.x) + 0.3, tab.x);
                    crate::program_tabs::lead_bar(grid, at, area.y, slot, (measure, theme), style);
                }
            };
            // Two tabs behind the one in front, side by side, have a hairline between them, so
            // the state at the end of one is never read as the next one's, and the room a tab
            // keeps for its × reads as its own: whole, an unselected tab's 54 px after its
            // dot stood with nothing to say where it ended. The tab in front is its own shape,
            // and one under the pointer has its chip there. The line stands in the middle of
            // the air between the ink of the two, as between two files' tabs: at their edge,
            // it stood nearer the next one's mark by as much as that tab's mark is set in.
            let after = before.filter(|(end, _)| *end == tab.x).and_then(|b| b.1);
            let quiet = !on && !hovered && !measure.in_cells();
            let line = |grid: &mut Grid, first: f32| {
                if let Some(last) = after.filter(|_| quiet) {
                    let x = (last + first) / 2.0;
                    let line = Bounds::cells(x, f32::from(area.y) + 0.28, 0.0, 0.44);
                    grid.hairline(line, theme.border);
                }
            };
            if cut {
                let marks = (mark, marked(face.mark));
                let lead = self.cut_lead(face, measure);
                // The first tab's room starts at the sheet's line just before it, where the
                // row gave it the room to stand in the middle of.
                let first = Some(index) == self.first_index();
                let edge = if first && tab.w >= self.least_at(index, face) {
                    f32::from(tab.x) + self.sheet_line_end(measure)
                } else {
                    f32::from(tab.x)
                };
                let ink = cut_tab(
                    grid,
                    (tab, lead, (edge, slots[index]), letters),
                    face,
                    (style, hovered, marks),
                    (measure, theme),
                );
                if let Some(ink) = ink {
                    line(grid, ink.0);
                }
                before = Some((tab.right(), ink.filter(|_| quiet).map(|ink| ink.1)));
                last_ink = ink.map(|ink| ink.1);
                bar(grid);
                describe(grid);
                continue;
            }
            // Where the views are icons, the one showing has a column and no tab to draw.
            if on && tab.w > CLOSE_WIDTH + 1 {
                front_tab(grid, tab, theme, measure.in_cells());
            }
            bar(grid);
            let parts = self.parts(face, tab, (hugs, fit == Fit::Front), measure);
            if let Some(mark) = mark {
                tab_icon(grid, mark, parts.icon, area.y, style);
            }
            grid.label_at(
                parts.name.0,
                parts.name.1,
                area.y,
                &parts.text,
                style,
                parts.stop,
                100,
            );
            if let (Some(text), Some(((px, cell), stop))) = (&face.context, parts.context) {
                let percent = text.trim_end_matches('%').parse::<u8>().ok();
                let fg = match percent {
                    Some(p) if p >= CONTEXT_FULL => theme.error,
                    Some(p) if p >= CONTEXT_WARN => theme.attention,
                    _ => theme.gutter.fg,
                };
                let quiet = Style { fg, ..style };
                grid.label_at(px, cell, area.y, text, quiet, stop, CONTEXT_SIZE);
            }
            // What its agent is doing stands in the room a spinner has before the ×, a dot in
            // its middle: at its start, a needs-you dot stood 24 to 28 px from the × against a
            // spinner's 19 (0.11.0's release check, m1-agent-tab-asking, 170).
            if let Some(state) = face.state {
                draw_mark_in(grid, (parts.state, area.y), state, style, theme);
            }
            // Where its ink starts and ends, for the line between it and a tab beside it.
            let first = match face.icon {
                Some(_) => parts.icon.0 - ICON_SIZE + mark_ink(measure),
                None => parts.name.0,
            };
            let last = match (face.state, &face.context, parts.context) {
                (Some(state), ..) => state_ink(state, parts.state.0, measure).1,
                (None, Some(text), Some(((px, _), _))) => px + self.small_width(text),
                _ => parts.name.0 + measure.width(&parts.text, Font::default()) - run_on,
            };
            line(grid, first);
            before = Some((tab.right(), quiet.then_some(last)));
            // Where its ink ends for the + after it: its × in front, where it's drawn; behind,
            // what it draws, as the + is placed by what's drawn in every row. Its ×, shown
            // only under the pointer, has the room the tab keeps: the + stood 79 px after a
            // tab behind's spinner and 47 before the button (the release review of 0.12.0, 172).
            let close = parts.close.0 - GLYPH_LEAD;
            last_ink = Some(if on {
                close + square(GLYPH, measure) * (1.0 - CLOSE_INK)
            } else {
                last
            });
            if let Some(at) = parts.pick {
                chevron(grid, at, style);
            }
            if on || hovered {
                let quiet = Style {
                    bold: false,
                    fg: if hovered {
                        theme.text.fg
                    } else {
                        theme.gutter.fg
                    },
                    ..style
                };
                let at = (parts.close.0, parts.close_cell);
                grid.glyph_in(at, area.y, (Icon::Close, quiet.fg), "×", quiet);
            }
            describe(grid);
        }
        let button = Rect::new(plus, area.y, NEW_WIDTH, 1);
        let on_it = hover.is_some_and(|h| button.contains(h.0, h.1));
        // Out of room, the + gives way: the icons at the top right start the same things.
        let plus_shows = self.starts && fit != Fit::Front;
        // The plus sign has less ink than a capital. Match the nearby controls.
        let font = Font {
            size: 125,
            ..Default::default()
        };
        let plus_wide = measure.width("+", font);
        let maximize = self.maximize_at(plus, fit);
        let shows_maximize = maximized || self.shows_maximize(fit);
        // With the button that maximizes the pane right after it, the + stands in the middle
        // of the air from the last tab's ink to that button's: at the start of its columns, it
        // stood 39 px after a tab's × and 34 before the button's ink (0.11.0's release check,
        // m1-agent-tabs), and 41 and 51 with a column between them.
        let middle = match last_ink {
            Some(ink)
                if !measure.in_cells()
                    && shows_maximize
                    && maximize <= plus + NEW_WIDTH + MAXIMIZE_GAP =>
            {
                let side = square(ACTION_ICON, measure);
                let icon = f32::from(maximize) + f32::from(MAXIMIZE_WIDTH) / 2.0 - ACTION_ICON;
                (ink + icon + side * MAXIMIZE_INK) / 2.0
            }
            _ => f32::from(plus + 1) + plus_wide / 2.0,
        };
        if on_it && plus_shows {
            let wide = f32::from(NEW_WIDTH) - 0.2;
            let at = (middle - wide / 2.0, area.y, wide);
            crate::measures::bar_chip(grid, at, (16, theme.row_hover), measure);
        }
        // Where chips can't be painted, the cells say what's lit, and what's on.
        let ground = |lit: Option<_>| Style {
            bg: lit.filter(|_| measure.in_cells()).unwrap_or(theme.tab.bg),
            ..theme.tab
        };
        let lit = ground(on_it.then_some(theme.row_hover));
        if on_it && plus_shows && measure.in_cells() {
            grid.fill(button, lit);
        }
        let style = Style {
            fg: if on_it {
                theme.text.fg
            } else {
                theme.gutter.fg
            },
            ..lit
        };
        if plus_shows {
            let at = middle - plus_wide / 2.0;
            grid.label_at(at, plus + 1, area.y, "+", style, area.right(), font.size);
        }
        // Maximized, it stands on the chip a selected icon has, so it's plain how to get back.
        // In a short row it keeps its place at the end of the pane's part of it, where it
        // gave way with the +: a pane that can't be maximized is stuck at its width.
        let button = Rect::new(maximize, area.y, MAXIMIZE_WIDTH, 1);
        if shows_maximize {
            let on_it = hover.is_some_and(|h| button.contains(h.0, h.1));
            if maximized || on_it {
                let fill = if maximized {
                    theme.tint
                } else {
                    theme.row_hover
                };
                // The chip the icons beside it have, around its middle.
                let wide = ACTION_PILL.0;
                let middle = button.x as f32 + button.w as f32 / 2.0;
                let at = (middle - wide / 2.0, area.y, wide);
                crate::measures::bar_chip(grid, at, (HIDE_RADIUS, fill), measure);
            }
            let icon = if maximized {
                Icon::Minimize
            } else {
                Icon::Maximize
            };
            let fg = if maximized || on_it {
                theme.text.fg
            } else {
                theme.gutter.fg
            };
            // The size of the icons at the top right, which it stands among.
            let lit = if maximized {
                Some(theme.tint)
            } else {
                on_it.then_some(theme.row_hover)
            };
            if lit.is_some() && measure.in_cells() {
                grid.fill(button, ground(lit));
            }
            crate::toolbar::draw_icon(grid, (icon, ACTION_ICON), button, fg, ground(lit));
        }
        // With the pane at the window's left the button stands at the top right instead.
        if !self.hides {
            return;
        }
        // Drawn last, over any tabs that reach this far, so it can always be found.
        let hide = Rect::new(
            area.right().saturating_sub(HIDE_WIDTH),
            area.y,
            HIDE_WIDTH,
            1,
        );
        grid.fill(hide, theme.tab);
        let on_it = hover.is_some_and(|h| hide.contains(h.0, h.1));
        // Two columns from the end of the pane's row, which is a column short of the
        // window's edge, so its chip keeps two columns clear of that.
        let middle = hide.x as f32 + 1.0;
        if on_it {
            // The chip the icons beside it have on hover.
            let wide = HIDE_PILL.0;
            let at = (middle - wide / 2.0, area.y, wide);
            crate::measures::bar_chip(grid, at, (HIDE_RADIUS, theme.row_hover), measure);
        }
        let fg = if on_it {
            theme.text.fg
        } else {
            theme.gutter.fg
        };
        // A window with its right part filled, not an ×: the pane hides, and nothing in the
        // corner reads as closing more than that. The size of the icons beside it.
        let cell = Rect::new(hide.x, area.y, 2, 1);
        debug_assert_eq!(cell.x as f32 + cell.w as f32 / 2.0, middle);
        // Standing under the file, the window's foot is the part filled, as VS Code's panel
        // button has it; beside the file, its right part.
        let icon = if self.under {
            Icon::HidePanel
        } else if self.left {
            Icon::HidePaneLeft
        } else {
            Icon::HidePane
        };

        crate::toolbar::draw_icon(grid, (icon, ACTION_ICON), cell, fg, theme.tab);
    }
}

/// A tab behind the one in front, in a row too short for every tab whole: its mark and what
/// its program is doing at either end of it, and as much of its name between as fits. Its
/// mark and name stand `lead` from its start, where they do while it's in front. Under the
/// pointer its chip is the tab's width. Where its ink starts and ends, for the line beside it.
/// What a tab behind shows of its name cut short to `tab`'s columns, with every name cut
/// short showing no more than `letters`: none where it stands at its marks, its name having
/// no room for `CUT_LETTERS` and a "…".
fn cut_words(
    (tab, lead, letters): (Rect, (f32, f32), Option<usize>),
    face: &Face,
    measure: &dyn Measure,
) -> Option<String> {
    let (x, right) = (f32::from(tab.x), f32::from(tab.right()));
    let (icon, marked) = (face.icon.is_some(), face.state.is_some());
    // As many letters as a name cut short shows at the least.
    let least = least_cut(&face.text).chars().count();
    let named = |text: &str| text == face.text || shown_letters(&face.text, text) + 1 >= least;
    // Cut short, no more letters than every name cut short shows.
    let alike = |text: String| match letters {
        Some(most) if text != face.text && shown_letters(&face.text, &text) > most => {
            cut_to(&face.text, most)
        }
        _ => text,
    };
    let room = if !icon && !marked {
        f32::from(tab.w) - CUT_AIR * 2.0
    } else if measure.in_cells() {
        let first = tab.x + if icon { 3 } else { 1 };
        let last = tab.right().saturating_sub(if marked { 3 } else { 1 });
        f32::from(last.saturating_sub(first))
    } else {
        let from = if icon { x + lead.1 } else { x + CUT_AIR };
        let to = right - CUT_AIR - if marked { CUT_SIDE } else { 0.0 };
        to - from
    };
    let text = alike(elide_name(&face.text, room, measure));
    named(&text).then_some(text)
}

/// Where a tab at its marks has its ink, from the start of what it paints, in cells: the
/// program's mark's ink, to the end of what its program is doing, or of the mark.
fn marks_ink(state: Option<TabMark>, measure: &dyn Measure) -> (f32, f32) {
    let from = mark_ink(measure);
    let to = match state {
        None => square(ICON_SIZE, measure) - mark_ink(measure),
        Some(state) => {
            let at = ICON_SIZE * 2.0 + CUT_AIR - dot_lead(state, measure);
            state_ink(state, at, measure).1
        }
    };
    (from, to)
}

fn cut_tab(
    grid: &mut Grid,
    (tab, lead, (edge, slot), letters): CutPlace,
    face: &Face,
    (style, hovered, (mark, cut_mark)): (Style, bool, (Option<ProgramMark>, ProgramMark)),
    (measure, theme): (&dyn Measure, &Theme),
) -> Option<(f32, f32)> {
    let (x, right) = (f32::from(tab.x), f32::from(tab.right()));
    let font = Font::default();
    let run_on = crate::measures::words_run_on(measure);
    let icon = mark.is_some();
    let marked = face.state.is_some();
    let chip = |grid: &mut Grid, from: f32, wide: f32| {
        let look = (TAB_CHIP_RADIUS, theme.row_hover);
        crate::measures::bar_chip(grid, (from, tab.y, wide), look, measure);
    };
    let Some(text) = cut_words((tab, lead, letters), face, measure) else {
        return Some(marks_alone(
            grid,
            (tab, edge, slot),
            face,
            (style, hovered, cut_mark),
            (measure, theme),
        ));
    };
    // A name alone, as a view's is on cells: as much of it as the stub holds, with half a
    // column of air either side, and under the pointer a chip that's that name and the air
    // around it.
    if !icon && !marked {
        let wide = measure.width(&text, font);
        if hovered {
            chip(grid, x, wide + CUT_AIR * 2.0);
        }
        let (from, cell) = (x + CUT_AIR, tab.x + 1);
        grid.label_at(from, cell, tab.y, &text, style, tab.right(), 100);
        return Some((from, from + wide - run_on));
    }
    // The name, between the mark and the state, where a letter and a "…" have room.
    let from = if icon { x + lead.1 } else { x + CUT_AIR };
    let to = if marked {
        right - CUT_AIR - CUT_SIDE
    } else {
        right - CUT_AIR
    };
    let first = tab.x + if icon { 3 } else { 1 };
    let last = tab.right().saturating_sub(if marked { 3 } else { 1 });
    if hovered {
        chip(grid, x, f32::from(tab.w));
    }
    // Painted, it runs to where its room ends, which isn't on a cell: stopped at the cell
    // before, the "…" lost its last dot.
    let end = if measure.in_cells() {
        last
    } else {
        last.max(to.ceil() as u16)
    };
    grid.label_at(from, first, tab.y, &text, style, end, 100);
    let name_end = from + measure.width(&text, font).min(to - from);
    // Either end of the name.
    let ink = match mark {
        Some(mark) => {
            tab_icon(grid, mark, (x + lead.0, tab.x + 1), tab.y, style);
            x + lead.0 - ICON_SIZE + mark_ink(measure)
        }
        None => from,
    };
    let Some(state) = face.state else {
        return Some((ink, name_end - run_on));
    };
    // On cells, its letter in the column before the last.
    let cell = tab.right().saturating_sub(2);
    if state == TabMark::Working || measure.in_cells() {
        // A spinner is the tab's last ink, as far from its end as its mark is from its start.
        let at = right - CUT_MARK;
        draw_mark_in(grid, ((at, cell), tab.y), state, style, theme);
        return Some((ink, state_ink(state, at, measure).1));
    }
    // A dot follows the name in the room a spinner would have there, in its middle, as on a
    // whole tab, so it doesn't move as the tab comes forward; the column's room the name
    // didn't need is after it. Put at the tab's end, the dot stood 33 px after "pricing page"
    // and 17 px before the next tab, and read as that one's (0.11.0's release check, R1).
    let at = name_end + STATE_AIR;
    draw_mark_in(grid, ((at, cell), tab.y), state, style, theme);
    Some((ink, state_ink(state, at, measure).1))
}

/// A tab behind cut to its mark, its name having no room for three letters: the mark, and
/// what its program is doing beside it, in the tab's middle with the same air either side,
/// and under the pointer a chip that's exactly them and that air. The mark stood at the left
/// of a chip five columns wide, 16 px before it and 47 after (0.11.0's final review, 166).
/// Where tabs side by side are all at their marks, `slot` is where this one's start, set so
/// the air between one's ink and the next one's is the same all along them (`even_marks`).
fn marks_alone(
    grid: &mut Grid,
    (tab, edge, slot): (Rect, f32, Option<f32>),
    face: &Face,
    (style, hovered, mark): (Style, bool, ProgramMark),
    (measure, theme): (&dyn Measure, &Theme),
) -> (f32, f32) {
    let x = f32::from(tab.x);
    if measure.in_cells() {
        // A column before the letter, and the state's a column after it.
        tab_icon(grid, mark, (x + CUT_ICON, tab.x + 1), tab.y, style);
        if let Some(state) = face.state {
            draw_mark_in(grid, ((x + 3.0, tab.x + 3), tab.y), state, style, theme);
        }
        return (x, f32::from(tab.right()));
    }
    let wide = marks_wide(face.state);
    // In the middle of its room, from `edge`: the first tab's starts at the sheet's line.
    let start = slot.unwrap_or(edge + (f32::from(tab.right()) - edge - wide) / 2.0);
    if hovered {
        // Inside its own columns, where a slot set its marks a pixel or two off their middle.
        let chip = wide + MARK_AIR * 2.0;
        let from = (start - MARK_AIR)
            .min(f32::from(tab.right()) - chip)
            .max(f32::from(tab.x));
        let at = (from, tab.y, chip);
        let look = (TAB_CHIP_RADIUS, theme.row_hover);
        crate::measures::bar_chip(grid, at, look, measure);
    }
    tab_icon(grid, mark, (start + ICON_SIZE, tab.x + 1), tab.y, style);
    let ink = start + mark_ink(measure);
    let Some(state) = face.state else {
        return (ink, start + square(ICON_SIZE, measure) - mark_ink(measure));
    };
    let at = start + ICON_SIZE * 2.0 + CUT_AIR - dot_lead(state, measure);
    draw_mark_in(grid, ((at, at.floor() as u16), tab.y), state, style, theme);
    (ink, state_ink(state, at, measure).1)
}

/// How many letters of `text` its cut form `shown` has, before its "…".
pub fn shown_letters(text: &str, shown: &str) -> usize {
    if shown == text {
        return text.chars().count();
    }
    shown
        .split('…')
        .next()
        .map_or(0, |kept| kept.chars().count())
}

/// The least of a name a tab cut short shows: `CUT_LETTERS` and the "…".
fn least_cut(text: &str) -> String {
    let letters: String = text.chars().take(CUT_LETTERS).collect();
    format!("{}…", letters.trim_end())
}

/// How wide a tab's mark is painted, with what its program is doing beside it, in cells: a
/// spinner the width of its square, a dot about half of that, from where a ring's ink would
/// start to as far past its own ink.
fn marks_wide(state: Option<TabMark>) -> f32 {
    let state = match state {
        None => 0.0,
        Some(TabMark::Working) => CUT_AIR + MARK_WIDE,
        Some(_) => CUT_AIR + MARK_WIDE * DOT_SHARE,
    };
    ICON_SIZE * 2.0 + state
}

/// How much sooner a dot starts than a spinner would, in cells, so its ink stands where the
/// spinner's ring would begin: a dot is half the ring's width in the same square, and stood
/// 5 px further from the name than a spinner.
fn dot_lead(state: TabMark, measure: &dyn Measure) -> f32 {
    if state == TabMark::Working || measure.in_cells() {
        return 0.0;
    }
    // The ring's ink starts 1.4 of the square's 24 parts in, the dot's 6.
    square(MARK_SIZE, measure) * (6.0 - 1.4) / 24.0
}

/// How wide a mark `size` rows tall is painted, in cells: a square on the terminal's line,
/// whatever the row it stands in.
fn square(size: f32, measure: &dyn Measure) -> f32 {
    size * crate::measures::rows_to_columns(measure) / measure.row_air()
}

/// How far into a program's mark's square its ink starts, in cells: about 2 of its 24.
fn mark_ink(measure: &dyn Measure) -> f32 {
    square(ICON_SIZE, measure) * 2.2 / 24.0
}

/// Where what an agent is doing has its ink, drawn at `at`, in cells: a spinner's ring from
/// 1.4 of its square's 24 parts to as far from its end, a dot from 6.
fn state_ink(state: TabMark, at: f32, measure: &dyn Measure) -> (f32, f32) {
    let side = square(MARK_SIZE, measure);
    let parts = if state == TabMark::Working { 1.4 } else { 6.0 };
    (at + side * parts / 24.0, at + side * (24.0 - parts) / 24.0)
}
