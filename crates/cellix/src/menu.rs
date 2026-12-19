use std::borrow::Cow;

use std::path::PathBuf;

use cellix_doc::table::Edit as TableEdit;
use cellix_input::{Command, Key};
use cellix_render::{Bounds, Font, Grid, Icon, Measure, Paint, Rect, Rgb, Style, units};

use crate::palette::{keys_of, popup, raised};
use crate::theme::Theme;
use crate::toolbar::Tool;

/// Space from the menu's edge to its text: two columns, as text stands inside whatever
/// holds it.
const INSET: f32 = 2.0;
/// Space between a label and its keys.
const GAP: f32 = 3.0;
const KEYS_SIZE: u8 = 85;
/// How far the keys are dropped in their row, in rows, to share the words' baseline.
const KEYS_DROP: f32 = 0.035;
const MIN_WIDTH: u16 = 16;
/// How far a panel's shadow reaches, in rows, as the painter casts it.
const SHADOW_REACH: f32 = 0.35;
/// Air above the first row and below the last, in rows, the same in every menu: half a row,
/// 25 px of an airy row. Painted menus only; the cell tier has no fractions of a row. It was
/// a quarter, with what rounding to whole rows left over shared above and below, so a menu
/// had 26 px from its edge to its words or 39 by how many rules it had.
pub(crate) const PADDING: f32 = 0.5;
/// What a rule between groups takes at least, in rows, so a hover band never meets it. Where
/// the rules leave half a row over, they share it: the edges keep their air.
const RULE_ROOM: f32 = 0.5;
/// The hover band inside its row: 26 px of 32 tall, and a column in from each side, as a
/// wash is from a panel's edge.
const BAND_HEIGHT: f32 = crate::measures::BAND_HEIGHT;
const BAND_INSET: f32 = 1.0;
/// Columns a row's icon takes before its words, where any row of the menu has one: the
/// icon's two and some air, about what the tree leaves between a file's icon and its name.
const ICON_COLUMNS: f32 = 2.4;
/// Space between a row's words and the quieter words after them, and their size.
const DETAIL_GAP: f32 = 1.5;
const DETAIL_SIZE: u8 = 90;
/// A heading's size: a section's, small bold capitals.
const HEADING_SIZE: u8 = 80;

/// What a row of a menu does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    Run(Command),
    /// Lists the Comments pane in another order.
    SortComments(crate::threads::Sort),
    /// Sets the file in front at this zoom, in percent, from the bar's zoom.
    Zoom(u16),
    /// One of a comment card's buttons, from its "⋯" where it has no room on the card: Edit
    /// and Delete, and on a short card what doesn't fit its row.
    Card(crate::threads::Hit),
    /// A reply's: its comment, and its place among the replies.
    EditReply(u32, usize),
    DeleteReply(u32, usize),
    /// One of the language server's fixes, by its place in the list it sent.
    ServerFix(usize),
    NewFile(PathBuf),
    NewFolder(PathBuf),
    Rename(PathBuf),
    /// What's selected in the Explorer, one row or many, after one question.
    Delete(Vec<PathBuf>),
    CopyPath(PathBuf),
    CopyRelativePath(PathBuf),
    /// The paths of the rows selected in the Explorer, one a line, whole or from the project.
    CopyPaths {
        paths: Vec<PathBuf>,
        relative: bool,
    },
    /// The Explorer's own clipboard: the files selected, copied or cut, for a folder to
    /// paste into.
    CopyFile {
        paths: Vec<PathBuf>,
        cut: bool,
    },
    PasteFiles(PathBuf),
    Reveal(PathBuf),
    /// A file to reveal, open with its app or download, on the window's own computer (#106).
    OfferFile(cellix_wire::files::Open, PathBuf),
    /// Opens a link's address as a click on it does: in the side pane's browser where there
    /// is one, the system's otherwise.
    OpenLink(String),
    /// Puts a link's address on the clipboard: what it goes to, not the words it's shown as.
    CopyLink(String),
    /// Opens a file a link names, at a line counting from one where it names one.
    OpenFile(PathBuf, Option<usize>),
    /// Goes to a comment a mention of it names.
    ShowComment(u32),
    /// Puts words on the clipboard, as every copy goes, and says what they were.
    CopyWords(String, &'static str),
    CloseTab(usize),
    CloseOtherTabs(usize),
    CloseAllTabs,
    Tool(Tool),
    Table(TableEdit),
    /// Merges, splits or colours the cells a selection takes.
    Cells(cellix_doc::cells::CellEdit),
    /// Sizes the image at the caret, in percent of the page.
    ImageWidth(u32),
    ReplaceImage,
    RemoveImage,
    ChooseImage,
    PasteImage,
    TypeImagePath,
    /// Adds a picture to the comment being written: one of the project's, or the
    /// clipboard's.
    AttachPicture,
    AttachClipboard,
    /// Adds a new diagram from a template.
    Diagram(usize),
    /// Adds a drawing to a paper from a template.
    PaperDiagram(usize),
    /// Puts a suggested word in place of a range of the document.
    Fix(usize, usize, String),
    /// Stops counting a word as wrong.
    Learn(String),
    /// Undoes one line of a change in Review.
    RejectLine(cellix_review::LineUndo),
    AddCodeCell,
    /// Something on the Task page.
    Task(crate::app::TaskAct),
    /// Runs a program in the side pane, to set something up.
    InPane(String, Vec<String>),
    /// Opens the rows under this one, beside it.
    Submenu,
    /// Brings a file's tab to the front, from the list of those out of view.
    ShowTab(usize),
    /// Opens the to-do with this id in its dialog, whatever the list holds by now.
    OpenTodo(String),
    /// Opens the comment a to-do was made from, at its words.
    OpenDiscussion(String, u32),
    /// Opens a document's Notes entry in a tab: one per document, kept outside it.
    DocumentNotes(PathBuf),
    /// Removes the to-do with this id, whatever the list holds by now.
    RemoveTodo(String),
    /// Gives a to-do, or a recommendation that becomes one, to an agent: Give's ▾.
    Give(crate::give::Giving, crate::give::GiveTo),
    /// Says who answers for the to-do in the dialog under the menu: you, or an agent's tab.
    TodoOwner(String),
    /// Opens the transcript of the agent in a tab of the side pane, by its place there.
    Transcript(usize),
    /// Closes a tab of the side pane.
    CloseSession(usize),
    /// Asks for a name for a tab of the side pane.
    RenameSession(usize),
    PlaceSession(usize, usize, Option<bool>),
    /// Brings a tab of the side pane to the front, from the list of every tab.
    PaneTab(crate::dock::PaneTab),
    /// Lists what can be started in the side pane, as its + does.
    PaneNew,
    /// Starts a program in the side pane: an agent, or a terminal (`agents::SHELL.1`).
    Start(String),
    /// Starts an agent with a role's prompt as its first: the role's file name without
    /// `.md`, the program and the prompt.
    StartRole(String, &'static str, String),
    /// Writes a new role from a template where it's kept, and opens it.
    NewRole(crate::roles::Source),
    /// Opens a role's file to edit.
    EditRole(PathBuf),
    /// Copies a role to where `to` keeps them: from its file, or a built-in's text by its
    /// file's name. With `edit`, the copy opens: the binary's own is never edited.
    CopyRole {
        file: Option<PathBuf>,
        stem: String,
        to: crate::roles::Source,
        edit: bool,
    },
    /// Starts a role, by its place in the Agents tab's list.
    StartListedRole(usize),
    /// Asks to delete a role's file.
    DeleteRole(PathBuf),
    /// Starts this agent reviewing the changes.
    ReviewWith(String),
    /// Opens Settings at Integrations, where agents are set up.
    SetUpAgents,
    /// Reviews what changed in a worktree, as a click on its row does.
    ReviewWorktree(PathBuf),
    /// Asks to take a worktree away.
    RemoveWorktree(PathBuf),
    /// Reads remote docs through this MCP server, from now on.
    RemoteServer(String),
    /// Lists the MCP servers to read remote docs through.
    PickRemoteServer,
    /// Asks to take a remote doc and its comments off this machine, by its folder's name.
    EndReview(String),
    /// Approves the waiting plan to be carried out on this machine of the person's, by name.
    RunOn(String),
    /// Moves the agent in a tab of the side pane to another machine, with its conversation.
    MoveTo(usize, String),
    /// Brings the agent a tab shows from another machine to this one, with its conversation.
    MoveHere(usize),
    /// Reads what the agent a tab shows from another machine has changed there.
    ReviewAway(usize),
}

/// What a click or a key on a menu came to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    Chose(Action),
    /// It stays open: a greyed row, or a submenu opening.
    Stay,
    /// Outside every menu, which closes them.
    Outside,
}

/// One row. `None` for an action shows what can't be done here, rather than hiding it, so
/// the menu keeps its shape from file to file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    pub label: Cow<'static, str>,
    pub keys: Option<&'static str>,
    pub action: Option<Action>,
    /// A line above this row, starting a new group.
    pub rule: bool,
    /// The rows a submenu holds.
    pub sub: Vec<Item>,
    /// An icon before the words, in its own colour.
    pub icon: Option<(Icon, Rgb)>,
    /// Quieter words after the row's own, saying more of it.
    pub detail: Option<Cow<'static, str>>,
    /// A key that picks the row while the menu is open, shown at its end.
    pub accel: Option<char>,
    /// A heading over the rows after it, in small capitals: nothing to pick.
    pub heading: bool,
    pub(crate) layout_preview: Option<(crate::app::layouts::Miniature, bool)>,
    /// What its end says is a note, quiet but readable whether the row can be picked or
    /// not, rather than keys that go grey with it.
    pub noted: bool,
}

impl Item {
    pub fn new(label: impl Into<Cow<'static, str>>, action: Action) -> Self {
        let keys = match action {
            Action::Run(command) => keys_of(command),
            _ => None,
        };
        Self {
            label: label.into(),
            keys,
            action: Some(action),
            rule: false,
            sub: Vec::new(),
            icon: None,
            detail: None,
            accel: None,
            heading: false,
            layout_preview: None,
            noted: false,
        }
    }

    /// A heading over the rows after it.
    pub fn heading(label: &'static str) -> Self {
        Self {
            heading: true,
            action: None,
            ..Self::new(label, Action::Submenu)
        }
    }

    /// The icon before its words.
    pub fn icon(self, icon: Icon, color: Rgb) -> Self {
        Self {
            icon: Some((icon, color)),
            ..self
        }
    }

    /// Quieter words after its own.
    pub fn detail(self, detail: impl Into<Cow<'static, str>>) -> Self {
        let detail = detail.into();
        Self {
            detail: (!detail.is_empty()).then_some(detail),
            ..self
        }
    }

    /// The key that picks it while the menu's open, and what its end says of it.
    pub fn key(self, (key, shown): (char, &'static str)) -> Self {
        Self {
            accel: Some(key),
            keys: Some(shown),
            ..self
        }
    }

    /// What its end says, where keys would be, as an agent that isn't installed.
    pub fn note(self, note: &'static str) -> Self {
        Self {
            keys: Some(note),
            noted: true,
            ..self
        }
    }

    /// A row that opens `items` beside it, as Format › does.
    pub fn submenu(label: &'static str, mut items: Vec<Item>) -> Self {
        // Nothing above a submenu's first row to set it apart from.
        if let Some(first) = items.first_mut() {
            first.rule = false;
        }
        let usable = items.iter().any(|item| item.action.is_some());
        Self {
            sub: items,
            ..Self::new(label, Action::Submenu).when(usable)
        }
    }

    pub fn run(label: &'static str, command: Command) -> Self {
        Self::new(label, Action::Run(command))
    }

    /// Starts a new group.
    pub fn after_rule(self) -> Self {
        Self { rule: true, ..self }
    }

    /// Greys the row out unless `available`.
    pub fn when(self, available: bool) -> Self {
        Self {
            action: self.action.filter(|_| available),
            ..self
        }
    }
}

/// A menu at the pointer, for the mouse or the keyboard.
pub struct Menu {
    area: Rect,
    items: Vec<Item>,
    /// Whether each rule has a blank row of its own, which needs the room.
    spaced: bool,
    /// Painted: rows sit between the terminal's, padded and parted by half rows, and the
    /// menu is whole rows around them.
    fine: bool,
    /// Rows from the menu's top to its first item's.
    pad: f32,
    /// Rows each rule takes: `RULE_ROOM`, and a share of what whole rows leave over.
    rule_room: f32,
    /// How far down its first row its panel starts, where it opens under a line (`hang`).
    drop: f32,
    /// How much of its last row its panel leaves under it: a submenu set level with the row
    /// that opened it keeps the same air under its last row as over its first.
    foot: f32,
    /// How far into its first column its panel starts: a menu dropped from a button stands on
    /// the button's left edge, which needn't be a column's.
    shift: f32,
    /// Where it was opened from beside a menu, in columns: how far its own shadow is kept in
    /// from its edge on that side (`SHADOW_REACH`), and whether that side is its left.
    opener: Option<(f32, bool)>,
    /// Columns from the text edge to a row's words: an icon's, where any row has one.
    lead: f32,
    /// How wide each row's words are, for what comes after them.
    widths: Vec<f32>,
    /// The row the keyboard is on.
    pub selected: Option<usize>,
    /// Each row's submenu, placed beside it, and the one open.
    subs: Vec<Option<Menu>>,
    open: Option<usize>,
    /// Where the button that opened it is, which stands lit while it's open.
    pub from: Option<(u16, u16)>,
    /// Where the pointer is over it, its row with the fraction, while it's open. A menu takes
    /// the pointer, so nothing under it is lit by it: the app's own place for the pointer is
    /// cleared while one is open, and the menu keeps this one for itself.
    pub pointer: Option<(u16, f32)>,
}

impl Menu {
    /// Opens at `(x, y)`, or as near as fits on screen.
    pub fn new((x, y): (u16, u16), items: Vec<Item>, measure: &dyn Measure, screen: Rect) -> Self {
        let width = Self::width(&items, measure).min(screen.w);
        let room = screen.h.saturating_sub(2);
        let rules = items.iter().filter(|i| i.rule).count() as u16;
        // The cell tier has no hairline, so a blank row parts its groups instead.
        let fine = !measure.in_cells();
        let spaced = !fine && items.len() as u16 + rules <= room;
        // Painted, the rows and rules sit inside whole rows of their own, so the menu starts
        // and ends on a row line.
        let rows = items.len() as f32 + f32::from(rules) * RULE_ROOM;
        let height = if fine {
            ((rows + PADDING * 2.0).ceil() as u16).min(room)
        } else {
            (items.len() as u16 + if spaced { rules } else { 0 }).min(room)
        };
        // The same air over the first row and under the last in every menu. What rounding to
        // whole rows leaves over, half a row with an odd number of rules, goes to the rules.
        // A menu with no rules has none over, its rows and padding being whole.
        let spare = (f32::from(height) - rows - PADDING * 2.0).max(0.0);
        let (pad, rule_room) = match (fine, rules) {
            (false, _) => (0.0, RULE_ROOM),
            (true, 0) => (PADDING + spare / 2.0, RULE_ROOM),
            (true, rules) => (PADDING, RULE_ROOM + spare / f32::from(rules)),
        };
        let x = x.min(screen.right().saturating_sub(width));
        let bottom = screen.bottom().saturating_sub(1);
        // A menu that won't fit below the pointer opens upward from it.
        let y = if y + height > bottom {
            y.saturating_sub(height)
                .max(1)
                .min(bottom.saturating_sub(height))
        } else {
            y.max(1)
        };
        let lead = Self::lead(&items);
        let widths = items
            .iter()
            .map(|item| measure.width(&item.label, Font::default()))
            .collect();
        let mut menu = Self {
            area: Rect::new(x, y, width, height),
            items,
            spaced,
            fine,
            pad,
            rule_room,
            drop: 0.0,
            foot: 0.0,
            shift: 0.0,
            opener: None,
            lead,
            widths,
            selected: None,
            subs: Vec::new(),
            open: None,
            from: None,
            pointer: None,
        };
        menu.subs = (0..menu.items.len())
            .map(|row| menu.place_submenu(row, measure, screen))
            .collect();
        menu
    }

    /// A row's submenu, beside it: to the right where it fits, else to the left, else over
    /// this menu's right edge, as near the row as the screen allows.
    fn place_submenu(&self, row: usize, measure: &dyn Measure, screen: Rect) -> Option<Menu> {
        let items = self.items[row].sub.clone();
        if items.is_empty() {
            return None;
        }
        let width = Self::width(&items, measure).min(screen.w);
        // The side of it the menu that opened it is on, where there's one.
        let (x, opener) = if self.area.right() + width <= screen.right() {
            (self.area.right(), Some(true))
        } else if self.area.x >= screen.x + width {
            (self.area.x - width, Some(false))
        } else {
            (screen.right().saturating_sub(width), None)
        };
        // Its first row level with the row that opened it, as the pointer leaves that row:
        // its panel as far above that as every menu's first row is below its edge. On whole
        // rows its first row stood up to a row over the one that opened it, 16 px for Format.
        let first = self.top_of(row);
        let edge = if self.fine { first - PADDING } else { first };
        let top = edge.max(0.0).floor() as u16;
        let mut sub = Menu::new((x, top), items, measure, screen);
        if sub.area.y == top {
            sub.level(edge - f32::from(top), measure, screen);
        }
        if let (true, Some(left), Some((wide, row))) = (self.fine, opener, measure.cell_pixels()) {
            // Right against the other's edge, its border touching the other's, and with no
            // shadow on it. 4 px over it, it covered the other's border and its round corner,
            // and the two read as one shape (0.12.0's release review, finding 6).
            let (wide, row) = (wide.max(1) as f32, row.max(1) as f32);
            sub.opener = Some((SHADOW_REACH * row / wide, left));
        }
        Some(sub)
    }

    /// Its panel starts `drop` down its first row and its rows `PADDING` under that, so its
    /// first row is where `drop` puts it; what whole rows leave over stays under its last row,
    /// off the panel, so the air round its rows is every menu's. Painted menus only.
    pub(crate) fn level(&mut self, drop: f32, measure: &dyn Measure, screen: Rect) {
        if !self.fine || drop <= 0.0 {
            return;
        }
        let rules = self.items.iter().filter(|i| i.rule).count();
        let need = self.items.len() as f32 + rules as f32 * RULE_ROOM + PADDING * 2.0 + drop;
        let height = need.ceil() as u16;
        if self.area.y + height > screen.bottom().saturating_sub(1) {
            return;
        }
        self.area.h = height;
        self.drop = drop;
        self.foot = f32::from(height) - need;
        self.pad = drop + PADDING;
        self.rule_room = RULE_ROOM;
        self.subs = (0..self.items.len())
            .map(|row| self.place_submenu(row, measure, screen))
            .collect();
    }

    /// Dropped from under a button whose left edge is at `left`, in columns with their
    /// fraction, that leaves `clear` pixels of the menu's first row clear (`hang_under`): its
    /// panel stands on the button's left edge, `LINE_AIR` under its foot. Where the screen
    /// pushed it along, it keeps the column it has.
    pub fn under(&mut self, left: f32, clear: f32, measure: &dyn Measure, screen: Rect) {
        if !self.fine {
            return;
        }
        let column = left.max(0.0).floor();
        if f32::from(self.area.x) == column {
            self.shift = left - column;
        }
        self.hang_under(measure, screen, clear);
    }

    /// Opened upward from a button on the bar at the foot, whose chip's left edge is at
    /// `left`, in columns with their fraction: its panel stands on that edge, and stops
    /// `LINE_AIR` over the line at the foot of its last row, the sheets' over the bar, rather
    /// than on it, taking a row more above where it has to. Painted menus only.
    pub fn over(&mut self, left: f32, measure: &dyn Measure, screen: Rect) {
        let Some((_, row)) = measure.cell_pixels().filter(|_| self.fine) else {
            return;
        };
        let column = left.max(0.0).floor();
        if f32::from(self.area.x) == column {
            self.shift = left - column;
        }
        // The air, in whole sixty-fourths of a row, rounded up, as paint places it.
        let unit = cellix_render::UNIT as f32;
        let air = crate::measures::LINE_AIR + crate::measures::line_pixels(measure);
        let foot = (air / row.max(1) as f32 * unit).ceil() / unit;
        let rules = self.items.iter().filter(|i| i.rule).count();
        let rows = self.items.len() as f32 + rules as f32 * RULE_ROOM;
        let height = (rows + PADDING * 2.0 + foot).ceil() as u16;
        let bottom = self.area.bottom();
        if height + 1 > bottom.saturating_sub(screen.y) {
            return;
        }
        // What whole rows leave over goes where it goes in every menu: to the rules, or
        // shared over and under the rows where there are none.
        let spare = (f32::from(height) - rows - PADDING * 2.0 - foot).max(0.0);
        self.area.y = bottom - height;
        self.area.h = height;
        self.drop = 0.0;
        self.foot = foot;
        (self.pad, self.rule_room) = match rules {
            0 => (PADDING + spare / 2.0, RULE_ROOM),
            rules => (PADDING, RULE_ROOM + spare / rules as f32),
        };
        self.subs = (0..self.items.len())
            .map(|row| self.place_submenu(row, measure, screen))
            .collect();
    }

    /// Moves it `by` columns along, as far as the screen allows, its submenus with it.
    pub fn move_along(&mut self, by: i16, measure: &dyn Measure, screen: Rect) {
        let most = screen.right().saturating_sub(self.area.w);
        let x =
            (i32::from(self.area.x) + i32::from(by)).clamp(i32::from(screen.x), i32::from(most));
        self.area.x = x as u16;
        self.subs = (0..self.items.len())
            .map(|row| self.place_submenu(row, measure, screen))
            .collect();
    }

    /// Where its panel's edges are, in columns with their fractions.
    pub fn edges(&self) -> (f32, f32) {
        (self.left(), f32::from(self.area.right()))
    }

    /// The column its panel starts at, with its fraction.
    fn left(&self) -> f32 {
        f32::from(self.area.x) + self.shift
    }

    /// The submenu showing, if any.
    fn child(&self) -> Option<&Menu> {
        self.subs.get(self.open?)?.as_ref()
    }

    fn child_mut(&mut self) -> Option<&mut Menu> {
        self.subs.get_mut(self.open?)?.as_mut()
    }

    /// Rows it has, not counting any submenu's.
    #[cfg(test)]
    pub fn rows(&self) -> usize {
        self.items.len()
    }

    /// What each of its rows says, in order.
    #[cfg(test)]
    pub fn labels(&self) -> Vec<String> {
        self.items
            .iter()
            .map(|item| item.label.to_string())
            .collect()
    }

    /// Where it stands.
    pub fn area(&self) -> Rect {
        self.area
    }

    /// The label of the row the keyboard is on in this menu.
    #[cfg(test)]
    pub fn selected_label(&self) -> Option<&str> {
        Some(&self.items[self.selected?].label)
    }

    /// Whether the menu has a row `label` that does something, rather than one greyed out.
    #[cfg(test)]
    pub fn offers(&self, label: &str) -> bool {
        (self.items.iter()).any(|item| item.label == label && item.action.is_some())
    }

    /// The label the keyboard is on, in the submenu if it's there.
    #[cfg(test)]
    pub fn chosen_label(&self) -> Option<&str> {
        let inside = self.child().filter(|c| c.selected.is_some());
        inside.map_or_else(|| self.selected_label(), Menu::chosen_label)
    }

    /// Whether a point is on this menu or the submenu showing.
    pub fn contains(&self, x: u16, y: u16) -> bool {
        self.area.contains(x, y) || self.child().is_some_and(|c| c.contains(x, y))
    }

    /// The pointer moved: over a row with a submenu it opens, over another row it closes.
    pub fn hover(&mut self, x: u16, y: f32) {
        self.pointer = Some((x, y));
        if let Some(child) = self.child_mut().filter(|c| c.contains(x, y as u16)) {
            child.hover(x, y);
            return;
        }
        if let Some(row) = self.row_at(x, y) {
            let opens = self.subs[row].is_some() && self.items[row].action.is_some();
            if opens && self.open != Some(row) {
                self.open_submenu(row);
            } else if !opens {
                self.open = None;
            }
        }
    }

    fn open_submenu(&mut self, row: usize) {
        self.open = Some(row);
        if let Some(child) = self.child_mut() {
            child.selected = None;
            child.open = None;
        }
    }

    /// A click at a point, `y` with its fraction of a row.
    pub fn click(&mut self, x: u16, y: f32) -> Outcome {
        if let Some(child) = self.child_mut() {
            match child.click(x, y) {
                Outcome::Outside => {}
                done => return done,
            }
        }
        let Some(row) = self.row_at(x, y) else {
            return Outcome::Outside;
        };
        match self.items[row].action.clone() {
            Some(Action::Submenu) => {
                self.open_submenu(row);
                Outcome::Stay
            }
            Some(action) => Outcome::Chose(action),
            None => Outcome::Stay,
        }
    }

    /// A key while the menu is up: arrows move, Right and Enter open a submenu, Left and
    /// Escape close the one open. `Outside` means close the menu.
    pub fn key(&mut self, key: Key) -> Outcome {
        let inside = self.child().is_some_and(|c| c.selected.is_some());
        if inside {
            if key == Key::Left
                || (key == Key::Esc && self.child().is_some_and(|c| c.open.is_none()))
            {
                self.open = None;
                return Outcome::Stay;
            }
            if let Some(child) = self.child_mut() {
                return child.key(key);
            }
        }
        match key {
            Key::Up | Key::BackTab => self.step(-1),
            Key::Down | Key::Tab => self.step(1),
            Key::Right | Key::Enter => {
                let Some(row) = self.selected else {
                    return Outcome::Stay;
                };
                match self.items[row].action.clone() {
                    Some(Action::Submenu) => {
                        self.open_submenu(row);
                        if let Some(child) = self.child_mut() {
                            child.step(1);
                        }
                    }
                    Some(action) if key == Key::Enter => return Outcome::Chose(action),
                    _ => {}
                }
            }
            Key::Esc => return Outcome::Outside,
            // A row's own key picks it.
            Key::Char(typed) => {
                let picked = self
                    .items
                    .iter()
                    .find(|item| item.accel.is_some_and(|k| k.eq_ignore_ascii_case(&typed)));
                if let Some(action) = picked.and_then(|item| item.action.clone()) {
                    return Outcome::Chose(action);
                }
            }
            _ => {}
        }
        Outcome::Stay
    }

    /// Columns before a row's words: an icon's, where any row of `items` has one.
    fn lead(items: &[Item]) -> f32 {
        if items.iter().any(|item| item.icon.is_some()) {
            ICON_COLUMNS
        } else {
            0.0
        }
    }

    fn width(items: &[Item], measure: &dyn Measure) -> u16 {
        let plain = Font::default();
        let small = Font {
            size: KEYS_SIZE,
            ..Font::default()
        };
        let quiet = Font {
            size: DETAIL_SIZE,
            ..Font::default()
        };
        let lead = Self::lead(items);
        let row = |item: &Item| {
            let mark = (!item.sub.is_empty()).then_some("›");
            let keys = item
                .keys
                .or(mark)
                .map_or(0.0, |k| measure.width(k, small) + GAP);
            let detail = item
                .detail
                .as_deref()
                .map_or(0.0, |d| DETAIL_GAP + measure.width(d, quiet));
            let preview = if item.layout_preview.is_some() {
                7.0
            } else {
                0.0
            };
            let proportional = lead + preview + measure.width(&item.label, plain) + detail + keys;
            // A client that draws a row's words as cell text, as Desktop does before its own
            // font paints, gives each character a cell: the menu holds that many too, so the
            // longest item shows whole on every tier.
            let in_cells = lead
                + preview
                + item.label.chars().count() as f32
                + item
                    .detail
                    .as_deref()
                    .map_or(0.0, |d| DETAIL_GAP + d.chars().count() as f32)
                + item
                    .keys
                    .or(mark)
                    .map_or(0.0, |k| GAP + k.chars().count() as f32);
            if measure.in_cells() {
                proportional
            } else {
                proportional.max(in_cells)
            }
        };
        let widest = items.iter().map(row).fold(0.0, f32::max);
        // Leave a margin past the count and author on the comment
        // underneath. A console has no shadow to separate the two.
        let minimum = if measure.in_cells()
            && items
                .iter()
                .any(|i| matches!(i.action, Some(Action::SortComments(_))))
        {
            28
        } else if items.iter().any(|i| i.layout_preview.is_some()) {
            40
        } else {
            MIN_WIDTH
        };
        ((widest + INSET * 2.0).ceil() as u16 + 1).max(minimum)
    }

    /// Where an item's row starts, in rows, counting the room of the rules above it.
    fn top_of(&self, index: usize) -> f32 {
        let rules = self.items[..=index].iter().filter(|i| i.rule).count();
        if self.fine {
            f32::from(self.area.y) + self.pad + index as f32 + rules as f32 * self.rule_room
        } else {
            let blank = if self.spaced { rules } else { 0 };
            f32::from(self.area.y) + (index + blank) as f32
        }
    }

    /// Opened on the row under a line, as a tab's menu is under the tab row: its panel starts
    /// `LINE_AIR` down its first row, rather than on the line, and its rows keep their air
    /// under that. It takes another row where it has to and there's room below.
    pub fn hang(&mut self, measure: &dyn Measure, screen: Rect) {
        // The line reaches into its first row.
        self.hang_under(measure, screen, -crate::measures::line_pixels(measure));
    }

    /// Opened on the row under something that leaves `clear` pixels of its first row clear
    /// already, a button's foot or a line's (less than none, the line's thickness), its panel
    /// starts as far down that row as leaves `LINE_AIR` between them.
    pub fn hang_under(&mut self, measure: &dyn Measure, screen: Rect, clear: f32) {
        let Some((_, row)) = measure.cell_pixels().filter(|_| self.fine) else {
            return;
        };
        // The air, in whole sixty-fourths of a row, rounded up, as paint places it.
        let unit = cellix_render::UNIT as f32;
        let air = (crate::measures::LINE_AIR - clear).max(0.0);
        let drop = (air / row.max(1) as f32 * unit).ceil() / unit;
        let rules = self.items.iter().filter(|i| i.rule).count();
        let rows = self.items.len() as f32 + rules as f32 * RULE_ROOM;
        let mut height = (rows + PADDING * 2.0 + drop).ceil() as u16;
        // With no rules to take what whole rows leave over, it has the rows it would have
        // had, and the drop comes out of its air, where that's nearer every menu's half a
        // row than the air another row would leave: shared over and under, a whole row's
        // more made Review with…'s 56 px against every other menu's 40.
        let air = |height: u16| (f32::from(height) - rows - drop) / 2.0;
        if rules == 0 && (air(height - 1) - PADDING).abs() < (air(height) - PADDING).abs() {
            height -= 1;
        }
        if self.area.y + height > screen.bottom().saturating_sub(1) {
            return;
        }
        // The same air over its first row and under its last as every menu has, and what
        // whole rows leave over goes where it goes in every menu: to the rules, or shared
        // over and under where there are none. Given to the air, a tab's menu had 8 px more
        // of it than the others.
        let spare = (f32::from(height) - rows - PADDING * 2.0 - drop).max(0.0);
        self.area.h = height;
        self.drop = drop;
        (self.pad, self.rule_room) = match rules {
            0 => (drop + air(height), RULE_ROOM),
            rules => (drop + PADDING, RULE_ROOM + spare / rules as f32),
        };
        // Its rows moved down, and their submenus with them.
        self.subs = (0..self.items.len())
            .map(|row| self.place_submenu(row, measure, screen))
            .collect();
    }

    /// The row its top is on.
    pub fn top(&self) -> u16 {
        self.area.y
    }

    /// The item under the pointer, `y` with its fraction of a row.
    pub fn row_at(&self, x: u16, y: f32) -> Option<usize> {
        let area = self.area;
        let inside = x >= area.x
            && x < area.right()
            && y >= f32::from(area.y)
            && y < f32::from(area.bottom());
        if !inside {
            return None;
        }
        (0..self.items.len()).find(|i| {
            let top = self.top_of(*i);
            y >= top && y < top + 1.0
        })
    }

    #[cfg(test)]
    pub fn action(&self, row: usize) -> Option<&Action> {
        self.items.get(row)?.action.as_ref()
    }

    /// Moves to the next row that can be chosen, wrapping around.
    pub fn step(&mut self, delta: isize) {
        let count = self.items.len() as isize;
        let usable = self.items.iter().filter(|i| i.action.is_some()).count();
        if usable == 0 {
            return;
        }
        // Moving along this menu leaves the submenu its row opened.
        if self.child().is_some_and(|c| c.selected.is_none()) {
            self.open = None;
        }
        let start = match self.selected {
            Some(row) => row as isize,
            None if delta > 0 => -1,
            None => count,
        };
        let mut row = start;
        loop {
            row = (row + delta).rem_euclid(count);
            if self.items[row as usize].action.is_some() {
                self.selected = Some(row as usize);
                return;
            }
        }
    }

    /// `hover` is where the pointer is, its row with the fraction.
    pub fn draw(&self, grid: &mut Grid, hover: Option<(u16, f32)>, theme: &Theme) {
        use cellix_render::{RegionKind, region};
        let menu_start = grid.painted_so_far();
        let area = self.area;
        // Hung under a line, its first row's cells keep their ground, which shows over its
        // panel's top: the words its first row holds would have lit them in its colour. So do
        // its last row's where the panel stops short of it, and its first column's where the
        // panel starts part way into it.
        let last = area.bottom().saturating_sub(1);
        let behind: Vec<(u16, u16, Rgb)> = (area.y..area.bottom())
            .flat_map(|y| (area.x..area.right()).map(move |x| (x, y)))
            .filter(|&(x, y)| {
                (self.drop > 0.0 && y == area.y)
                    || (self.foot > 0.0 && y == last)
                    || (self.shift > 0.0 && x == area.x)
            })
            .filter(|&(x, y)| x < grid.width() && y < grid.height())
            .map(|(x, y)| (x, y, grid.cell(x, y).style.bg))
            .collect();
        let left = self.left();
        let width = f32::from(area.w) - self.shift;
        if self.fine && (self.drop > 0.0 || self.foot > 0.0 || self.shift != 0.0) {
            hung(grid, area, (self.drop, self.foot, self.shift), theme);
        } else if self.fine {
            // On its rows, covering each it touches whole: nothing reaches past its edges.
            popup(grid, area, theme);
        } else {
            raised(grid, area, theme);
        }
        if self.fine {
            self.over_its_opener(grid);
        }
        let base = Style {
            fg: theme.text.fg,
            bg: theme.popup,
            ..theme.bar
        };
        let keys_style = Style {
            fg: theme.popup_dim,
            ..base
        };
        let greyed = Style {
            fg: theme.disabled,
            ..base
        };
        for (row, item) in self.items.iter().enumerate() {
            let top = self.top_of(row);
            if top + 1.0 > f32::from(area.bottom()) + 0.01 {
                break;
            }
            if item.rule {
                let across = width - INSET * 2.0;
                // In the middle of its own room, painted or a blank row in cells.
                let above = if self.fine {
                    self.rule_room / 2.0
                } else if self.spaced {
                    0.5
                } else {
                    0.0
                };
                let rule = Bounds::cells(left + INSET, top - above, across, 0.0);
                grid.hairline(rule, theme.popup_border);
            }
            let item_start = grid.painted_so_far();
            let usable = item.action.is_some();
            let hovered = hover.is_some_and(|(x, y)| self.row_at(x, y) == Some(row));
            // The row whose submenu is open stays lit while the pointer is in the submenu.
            let opened = self.open == Some(row);
            let current = matches!(item.layout_preview, Some((_, true)));
            if usable && (self.selected == Some(row) || hovered || opened || current) {
                let fill = if self.selected == Some(row) || opened {
                    theme.pick
                } else {
                    theme.popup_hover
                };
                let band = Bounds::cells(
                    left + BAND_INSET,
                    top + (1.0 - BAND_HEIGHT) / 2.0,
                    width - BAND_INSET * 2.0,
                    BAND_HEIGHT,
                );
                grid.panel(band, 18, Some(fill), None);
            }
            // A row that can't be picked and says why, as an agent that isn't installed, has its
            // name as quiet as its note and no quieter: dimmed past it, the name read as less
            // than "not installed" after it.
            let unavailable = Style {
                fg: theme.unavailable(),
                ..base
            };
            let style = match (usable, item.noted) {
                (true, _) => base,
                (false, true) => unavailable,
                (false, false) => greyed,
            };
            let x = left + INSET;
            if item.heading {
                // A section's heading: small, bold, quiet capitals, from the text edge.
                let heading = Style {
                    bold: true,
                    fg: theme.popup_dim,
                    ..base
                };
                let shown = item.label.to_uppercase();
                words(
                    grid,
                    (x, top),
                    &shown,
                    heading,
                    (area.right(), HEADING_SIZE, false),
                );
                continue;
            }
            if let Some((icon, color)) = item.icon {
                let color = if usable { color } else { theme.disabled };
                mark(grid, (x, top), icon, color, style);
            }
            let mut x = x + self.lead;
            if let Some((preview, selected)) = &item.layout_preview {
                let accent = Style {
                    fg: theme.accent,
                    ..style
                };
                if *selected {
                    words(grid, (x, top), "✓", accent, (area.right(), 100, false));
                }
                if x + 7.0 < area.right() as f32 {
                    preview.draw(grid, x + 2.0, top, accent);
                    x += 7.0;
                }
            }
            let (end, row_at) = words(
                grid,
                (x, top),
                &item.label,
                style,
                (area.right(), 100, false),
            );
            // What follows the words keeps their row and their letters in the cells.
            let after_words = (end + 1, row_at);
            if let Some(detail) = item.detail.as_deref() {
                let after = x + self.widths[row] + DETAIL_GAP;
                let quiet = Style {
                    fg: if usable {
                        theme.popup_dim
                    } else {
                        theme.disabled
                    },
                    ..base
                };
                // Smaller than the words, so dropped a pixel to stand on their line.
                let end = area.right().saturating_sub(INSET as u16);
                let right = item.layout_preview.is_some();
                if !right || after + detail.chars().count() as f32 <= end as f32 {
                    words_in(
                        grid,
                        (if right { end as f32 } else { after }, top + KEYS_DROP),
                        detail,
                        quiet,
                        (end, DETAIL_SIZE, right),
                        after_words,
                    );
                }
            }
            if let Some(keys) = item.keys {
                // As far from the menu's far edge as its words are from the near one.
                let right = area.right().saturating_sub(INSET as u16);
                let shown = match (usable, item.noted) {
                    (true, _) => keys_style,
                    (false, true) => unavailable,
                    (false, false) => greyed,
                };
                // Smaller than the words, so dropped a pixel to stand on their line.
                words_in(
                    grid,
                    (right as f32, top + KEYS_DROP),
                    keys,
                    shown,
                    (right, KEYS_SIZE, true),
                    after_words,
                );
            }
            if !item.sub.is_empty() {
                // As far from the menu's far edge as its words are from the near one.
                let right = area.right().saturating_sub(INSET as u16);
                let shown = if usable { keys_style } else { greyed };
                words(grid, (right as f32, top), "›", shown, (right, 100, true));
            }
            let mut state = 0;
            if !usable {
                state |= region::DISABLED;
            }
            if hovered {
                state |= region::HOVER;
            }
            if self.selected == Some(row) || opened || current {
                state |= region::SELECTED;
            }
            grid.tag(
                item_start,
                RegionKind::MenuItem {
                    shortcut: item.keys.map(str::to_owned),
                    separator_before: item.rule,
                    checked: item.layout_preview.as_ref().map(|(_, on)| *on),
                },
                Bounds::cells(
                    left + BAND_INSET,
                    top + (1. - BAND_HEIGHT) / 2.,
                    width - 2. * BAND_INSET,
                    BAND_HEIGHT,
                ),
                region::key((area.x, area.y, row, &item.label)),
                state,
                Some(&item.label),
            );
        }
        for (x, y, bg) in behind {
            grid.set_style(Rect::new(x, y, 1, 1), |style| Style { bg, ..style });
        }
        let bounds = Bounds::cells(
            left,
            area.y as f32 + self.drop,
            width,
            area.h as f32 - self.drop - self.foot,
        );
        grid.tag_since(
            menu_start.min(grid.painted_so_far()),
            RegionKind::Menu,
            bounds,
            region::key((area.x, area.y, self.items.first().map(|item| &item.label))),
        );
        if let Some(child) = self.child() {
            child.draw(grid, hover, theme);
        }
    }
}

impl Menu {
    /// A submenu's panel, just painted beside the menu that opened it, casts its shadow down
    /// and away from that menu, not onto it: a panel as tall, kept in from that side by as far
    /// as a shadow reaches, casts it, and the panel itself, with none, covers it.
    fn over_its_opener(&self, grid: &mut Grid) {
        let Some((kept, left)) = self.opener else {
            return;
        };
        let Some(Paint::Panel {
            bounds,
            radius,
            fill,
            border,
            ..
        }) = grid.paint.pop()
        else {
            return;
        };
        let kept = units(kept).min(bounds.w / 2);
        let caster = Bounds {
            x: if left { bounds.x + kept } else { bounds.x },
            w: bounds.w - kept,
            ..bounds
        };
        grid.paint.push(Paint::Panel {
            bounds: caster,
            radius,
            fill,
            border,
            shadow: true,
            dashed: false,
            inset: false,
        });
        grid.panel(bounds, radius, fill, border);
    }
}

/// A menu's panel that starts `drop` down its first row, under a line, stops `foot` short of
/// its last row's end and starts `shift` into its first column: the rows between are its
/// own, and the cells it only partly covers keep what's behind them (`Menu::draw`).
fn hung(grid: &mut Grid, area: Rect, (drop, foot, shift): (f32, f32, f32), theme: &Theme) {
    let base = Style {
        fg: theme.text.fg,
        bg: theme.popup,
        ..theme.bar
    };
    // The rows and the column it only partly covers aren't filled.
    let first = area.y + u16::from(drop > 0.0);
    let end = area.bottom() - u16::from(foot > 0.0);
    let from = area.x + u16::from(shift > 0.0);
    for y in first..end {
        // Its first and last rows' corner cells keep what's behind them, under the round
        // corners.
        let corner = y + 1 == area.bottom() || y == area.y;
        let (x, w) = if corner {
            (from + 1, area.right().saturating_sub(from + 2))
        } else {
            (from, area.right().saturating_sub(from))
        };
        grid.fill(Rect::new(x, y, w, 1), base);
    }
    let bounds = Bounds::cells(
        f32::from(area.x) + shift,
        f32::from(area.y) + drop,
        f32::from(area.w) - shift,
        f32::from(area.h) - drop - foot,
    );
    grid.popup(bounds, 28, theme.popup, theme.popup_border);
}

/// An icon at a row's start, as `words` places words: painted where the row is, and in cells
/// a character for it on the nearest row.
fn mark(grid: &mut Grid, (x, top): (f32, f32), icon: Icon, color: Rgb, style: Style) {
    let side = cellix_render::GLYPH;
    let row = (top + 0.499).floor() as u16;
    let shown = Style {
        fg: color,
        painted: true,
        ..style
    };
    grid.put_str(
        x as u16,
        row,
        crate::toolbar::fallback(icon),
        shown,
        x as u16 + 2,
    );
    if row >= grid.area().bottom() {
        return;
    }
    grid.paint.push(Paint::Icon {
        bounds: Bounds::cells(x, top + (1.0 - side) / 2.0, side * 2.0, side),
        icon,
        color,
    });
}

/// Words on a row that may sit between the terminal's: painted where they belong, and in
/// cells on the nearest row. `right` is where they stop, or end when `align_right`.
fn words(
    grid: &mut Grid,
    (x, top): (f32, f32),
    text: &str,
    style: Style,
    (right, size, align_right): (u16, u8, bool),
) -> (u16, u16) {
    // The row holding most of it; a row starting halfway takes the upper one, whose middle
    // is still on it, so a click on the cells lands on the row they show.
    let row = (top + 0.499).floor() as u16;
    words_in(
        grid,
        (x, top),
        text,
        style,
        (right, size, align_right),
        (0, row),
    )
}

/// The same, its cells on `row` and no further left than `from`: what stands after a row's
/// words keeps their row and their letters, where its cells could land on the words' own and
/// take letters from what the screen's text says.
fn words_in(
    grid: &mut Grid,
    (x, top): (f32, f32),
    text: &str,
    style: Style,
    (right, size, align_right): (u16, u8, bool),
    (from, row): (u16, u16),
) -> (u16, u16) {
    let cells = text.chars().count() as u16;
    let column = if align_right {
        right.saturating_sub(cells)
    } else {
        x as u16
    }
    .max(from);
    let shown = Style {
        painted: true,
        ..style
    };
    let end = grid.put_str(column, row, text, shown, right);
    if row >= grid.area().bottom() {
        return (end, row);
    }
    let width = grid.area().w;
    grid.paint.push(Paint::Text {
        x: units(x),
        y: units(top),
        max_width: units(if align_right {
            x
        } else {
            f32::from(right.min(width)) - x
        }),
        text: text.to_string(),
        color: style.fg,
        font: Font {
            bold: style.bold,
            size,
            ..Font::default()
        },
        align_right,
        centred: false,
        underline: false,
        span_centred: false,
    });
    (end, row)
}

/// Filter submenus as well as root commands. A system browser on a
/// text-only client is still useful for a URL or rendered document.
pub fn for_client(mut items: Vec<Item>, client: cellix_components::support::Client) -> Vec<Item> {
    use cellix_components::support::Support;
    items.retain_mut(|item| {
        if !item.sub.is_empty() {
            item.sub = for_client(std::mem::take(&mut item.sub), client);
            if item.sub.is_empty() {
                return false;
            }
        }
        if let Some(Action::Run(command)) = item.action.as_ref() {
            match client.command(*command) {
                Support::Unavailable(_) | Support::WorkspaceSwitcher => return false,
                Support::SystemBrowser => item.label = "Open in System Browser".into(),
                _ => {}
            }
        }
        true
    });
    if let Some(first) = items.first_mut() {
        first.rule = false;
    }
    items
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nested_menus_offer_only_commands_the_client_can_use() {
        use cellix_components::support::Client;
        let items = || {
            vec![
                Item::submenu(
                    "View",
                    vec![
                        Item::run("Browser", Command::ShowBrowser),
                        Item::run("Open in Browser", Command::OpenInBrowser).after_rule(),
                    ],
                ),
                Item::submenu("Size", vec![Item::run("Larger", Command::LargerInterface)]),
                Item::run("Workspaces", Command::ShowWorkspaces),
            ]
        };
        let cells = for_client(items(), Client::Cell);
        assert_eq!(cells.len(), 2);
        assert_eq!(cells[0].sub.len(), 1);
        assert_eq!(cells[0].sub[0].label, "Open in System Browser");
        assert!(!cells[0].sub[0].rule);
        assert_eq!(cells[1].label, "Workspaces");
        let pixel = for_client(items(), Client::Pixel);
        assert_eq!(pixel.len(), 3);
        assert_eq!(pixel[0].sub.len(), 2);
        let desktop = for_client(items(), Client::Desktop { browser: true });
        assert_eq!(desktop.len(), 2);
        assert_eq!(desktop[0].sub.len(), 2);
        let external = for_client(items(), Client::Desktop { browser: false });
        assert_eq!(external[0].sub[0].label, "Open in System Browser");
    }
    use cellix_render::CellMeasure;

    /// Letters half a cell wide, as a narrow proportional face measures.
    struct Slim;

    impl cellix_render::Measure for Slim {
        fn advances(&self, text: &str, _font: cellix_render::Font) -> std::rc::Rc<Vec<f32>> {
            std::rc::Rc::new(text.chars().map(|_| 0.5).collect())
        }

        fn in_cells(&self) -> bool {
            false
        }
    }

    /// Where a client draws a row's words as cell text, a character a cell, the menu is as wide
    /// as its longest item's characters, so "Open with Default App" isn't cut to "...Ap".
    #[test]
    fn a_menu_holds_the_characters_of_its_longest_item_in_cells() {
        let label = "Open with Default App";
        let items = vec![Item::run(label, Command::ShowBrowser)];
        let width = Menu::width(&items, &Slim);
        assert!(usize::from(width) >= label.chars().count(), "{width}");
    }

    /// The middle of a row, where a terminal without pixels puts the pointer.
    fn on(row: u16) -> f32 {
        f32::from(row) + 0.5
    }

    const SCREEN: Rect = Rect {
        x: 0,
        y: 0,
        w: 80,
        h: 24,
    };

    fn items() -> Vec<Item> {
        vec![
            Item::run("Cut", Command::Cut),
            Item::run("Copy", Command::Copy).when(false),
            Item::run("Paste", Command::Paste).after_rule(),
        ]
    }

    #[test]
    fn it_stays_on_screen() {
        let menu = Menu::new((79, 23), items(), &CellMeasure, SCREEN);
        assert!(menu.area.right() <= SCREEN.right());
        assert!(
            menu.area.bottom() < SCREEN.bottom(),
            "clear of the status bar"
        );
        assert_eq!(menu.area.bottom(), 23, "and it opens up from the pointer");
    }

    #[test]
    fn the_keyboard_skips_what_cant_be_done() {
        let mut menu = Menu::new((1, 1), items(), &CellMeasure, SCREEN);
        menu.step(1);
        assert_eq!(menu.selected, Some(0));
        menu.step(1);
        assert_eq!(menu.selected, Some(2), "Copy is greyed out");
        menu.step(1);
        assert_eq!(menu.selected, Some(0), "and it wraps");
        menu.step(-1);
        assert_eq!(menu.selected, Some(2));
    }

    #[test]
    fn a_short_window_gives_up_the_blank_rows_first() {
        let short = Rect::new(0, 0, 80, 5);
        let menu = Menu::new((1, 1), items(), &CellMeasure, short);
        assert_eq!(menu.area.h, 3);
        assert_eq!(menu.row_at(2, on(menu.area.y + 2)), Some(2));
    }

    /// Painted, a menu is whole rows with half a row of air over its first row and under its
    /// last, whatever it holds: a rule has half a row at least, and where the rules leave half
    /// a row over, they share it, so its edges sit on row lines. The air at the edges was a
    /// quarter of a row or half by how many rules a menu had.
    #[test]
    fn with_paint_a_menu_is_whole_rows_and_a_rule_has_half_a_row() {
        let measure = cellix_render::FontMeasure::new(17, 37);
        let menu = Menu::new((1, 1), items(), &measure, SCREEN);
        // Three rows, a rule, and half a row above and below: the rule has a whole row.
        assert_eq!(menu.area.h, 5);
        assert_eq!(menu.top_of(0), 1.5);
        assert_eq!(menu.top_of(1), 2.5);
        assert_eq!(menu.top_of(2), 4.5, "past the rule's row");
        assert_eq!(
            f32::from(menu.area.bottom()) - (menu.top_of(2) + 1.0),
            0.5,
            "as much under the last"
        );
        // Each row is hit across all of it, by the fraction of a row the pointer's on.
        assert_eq!(menu.row_at(2, 1.6), Some(0));
        assert_eq!(menu.row_at(2, 3.4), Some(1));
        assert_eq!(menu.row_at(2, 4.0), None, "the rule's own room");
        assert_eq!(menu.row_at(2, 4.8), Some(2));
        assert_eq!(menu.row_at(2, 1.3), None, "the padding");
        // Any number of rules, or none: the same air at the edges.
        for rules in 0..4 {
            let list: Vec<Item> = (0..5)
                .map(|i| {
                    let item = Item::run("Cut", Command::Cut);
                    if i > 0 && i <= rules {
                        item.after_rule()
                    } else {
                        item
                    }
                })
                .collect();
            let menu = Menu::new((1, 1), list, &measure, SCREEN);
            let top = menu.top_of(0) - f32::from(menu.area.y);
            let under = f32::from(menu.area.bottom()) - (menu.top_of(4) + 1.0);
            let half = |air: f32| (air - 0.5).abs() < 0.001;
            assert!(
                half(top) && half(under),
                "{rules} rules: {top} over, {under} under"
            );
        }
        // Its frame is its rows: nothing painted reaches past them.
        let mut grid = Grid::new(SCREEN.w, SCREEN.h, Style::default());
        menu.draw(&mut grid, Some((2, 4.8)), &Theme::default());
        let (top, bottom) = (
            i32::from(menu.area.y) * 64,
            i32::from(menu.area.bottom()) * 64,
        );
        for paint in &grid.paint {
            if let Paint::Panel { bounds, .. } = paint {
                assert!(
                    bounds.y >= top && bounds.y + bounds.h <= bottom,
                    "{bounds:?}"
                );
            }
        }
        // The hover band stands clear of the rule above it.
        let band = grid.paint.iter().find_map(|p| match p {
            Paint::Panel {
                bounds,
                shadow: false,
                ..
            } => Some(*bounds),
            _ => None,
        });
        let band = band.expect("Paste is lit");
        let rule = grid.paint.iter().find_map(|p| match p {
            Paint::Hairline { bounds, .. } => Some(bounds.y),
            _ => None,
        });
        assert!(band.y > rule.expect("a rule"), "{band:?}");
    }

    /// Whatever the padding, the cells an item is shown in are on it: a click in their
    /// middle chooses that item.
    #[test]
    fn a_painted_rows_cells_are_on_it() {
        let measure = cellix_render::FontMeasure::new(17, 37);
        for count in 1..6 {
            let list: Vec<Item> = (0..count)
                .map(|i| {
                    let item = Item::run("Cut", Command::Cut);
                    if i == 2 { item.after_rule() } else { item }
                })
                .collect();
            let menu = Menu::new((1, 1), list, &measure, SCREEN);
            let mut grid = Grid::new(SCREEN.w, SCREEN.h, Style::default());
            menu.draw(&mut grid, None, &Theme::default());
            let rows: Vec<u16> = (0..SCREEN.h)
                .filter(|y| grid.row_text(*y).contains("Cut"))
                .collect();
            assert_eq!(rows.len(), count, "{rows:?}");
            for (index, row) in rows.into_iter().enumerate() {
                assert_eq!(
                    menu.row_at(2, on(row)),
                    Some(index),
                    "{count} items, row {row}"
                );
            }
        }
    }

    /// A row's own key picks it while the menu is open, wherever the keyboard is; a heading
    /// and a dimmed row are passed over. A row's icon stands at the text edge and its words
    /// after it, quieter words after those, and a note at the end.
    #[test]
    fn a_rows_own_key_picks_it_and_a_heading_is_passed_over() {
        let color = Rgb(1, 2, 3);
        let items = vec![
            Item::new("Terminal", Action::PaneNew)
                .icon(Icon::Terminal, color)
                .key(('t', "T")),
            Item::new("Codex", Action::Start("codex".to_string()))
                .key(('1', "1"))
                .after_rule(),
            Item::new("Claude Code", Action::Start("claude".to_string()))
                .note("not installed")
                .when(false),
            Item::heading("Roles").after_rule(),
            Item::new("Tester", Action::Start("codex".to_string())).detail("runs the tests"),
        ];
        let measure = cellix_render::FontMeasure::new(17, 37);
        let mut menu = Menu::new((1, 1), items, &measure, SCREEN);
        assert_eq!(
            menu.key(Key::Char('1')),
            Outcome::Chose(Action::Start("codex".to_string()))
        );
        assert_eq!(menu.key(Key::Char('T')), Outcome::Chose(Action::PaneNew));
        assert_eq!(menu.key(Key::Char('x')), Outcome::Stay);
        let picked: Vec<usize> = (0..4)
            .map(|_| {
                menu.step(1);
                menu.selected.unwrap()
            })
            .collect();
        assert_eq!(picked, [0, 1, 4, 0], "past the dimmed row and the heading");
        let mut grid = Grid::new(SCREEN.w, SCREEN.h, Style::default());
        menu.draw(&mut grid, None, &Theme::default());
        let texts: Vec<(String, i32)> = grid
            .paint
            .iter()
            .filter_map(|p| match p {
                Paint::Text { text, x, .. } => Some((text.clone(), *x)),
                _ => None,
            })
            .collect();
        let x_of = |words: &str| texts.iter().find(|(t, _)| t == words).map(|(_, x)| *x);
        let edge = units(f32::from(menu.area.x) + INSET);
        let icon = grid.paint.iter().find_map(|p| match p {
            Paint::Icon {
                bounds, color: c, ..
            } if *c == color => Some(bounds.x),
            _ => None,
        });
        assert_eq!(icon, Some(edge), "the icon at the text edge");
        assert_eq!(
            x_of("Terminal"),
            Some(edge + units(ICON_COLUMNS)),
            "its words after it"
        );
        assert_eq!(x_of("Codex"), x_of("Terminal"), "every row's words line up");
        assert_eq!(
            x_of("ROLES"),
            Some(edge),
            "a heading in capitals, from the edge"
        );
        assert!(x_of("runs the tests") > x_of("Tester"), "{texts:?}");
        assert!(x_of("not installed").is_some(), "{texts:?}");
    }

    /// An agent that isn't installed is a row that can't be picked and says why: its name is
    /// as strong as "not installed" after it, in both themes. It was dimmer than its note, which
    /// read as the row's main words.
    #[test]
    fn a_rows_name_is_no_quieter_than_its_note() {
        let measure = cellix_render::FontMeasure::new(17, 37);
        for theme in [Theme::default(), Theme::named(Some("light"))] {
            let items = vec![
                Item::new("Codex", Action::Start("codex".to_string())),
                Item::new("Claude Code", Action::Start("claude".to_string()))
                    .note("not installed")
                    .when(false),
            ];
            let menu = Menu::new((1, 1), items, &measure, SCREEN);
            let mut grid = Grid::new(SCREEN.w, SCREEN.h, Style::default());
            menu.draw(&mut grid, None, &theme);
            let colour = |words: &str| {
                grid.paint.iter().find_map(|p| match p {
                    Paint::Text { text, color, .. } if text == words => Some(*color),
                    _ => None,
                })
            };
            let (name, note) = (colour("Claude Code"), colour("not installed"));
            assert_eq!(name, Some(theme.unavailable()), "the name, readable");
            let contrast = crate::theme::contrast;
            let ratio = contrast(theme.unavailable(), theme.popup);
            assert!(ratio >= 4.5, "{ratio:.2} to 1");
            let ratio = contrast(theme.unavailable(), theme.text.fg);
            assert!(
                ratio >= 1.4,
                "and quieter than one that can be picked: {ratio:.2}"
            );
            assert_eq!(note, name, "as strong as its note");
            assert_eq!(
                colour("Codex"),
                Some(theme.text.fg),
                "one that can be picked"
            );
        }
    }

    /// A submenu's first row is level with the row that opened it, with every menu's air over
    /// its first row and under its last: on whole rows, Format's first row stood 16 px over
    /// Format.
    #[test]
    fn a_submenus_first_row_is_level_with_the_row_that_opened_it() {
        let measure = cellix_render::FontMeasure::new(17, 50).with_type_row(36);
        let format = vec![
            Item::run("Bold", Command::Cut),
            Item::run("Italic", Command::Copy),
            Item::run("Plain Text", Command::Paste).after_rule(),
        ];
        let items = vec![
            Item::run("Show Source", Command::Cut),
            Item::run("Cut", Command::Cut).after_rule(),
            Item::run("Copy", Command::Copy),
            Item::run("Paste", Command::Paste),
            Item::submenu("Format", format).after_rule(),
            Item::run("Insert", Command::Cut),
            Item::run("Add Comment", Command::Cut).after_rule(),
        ];
        let mut menu = Menu::new((1, 1), items, &measure, SCREEN);
        menu.open_submenu(4);
        let child = menu.child().expect("Format's rows");
        let level = child.top_of(0) - menu.top_of(4);
        assert!(level.abs() < 0.02, "{} px off", level * 50.0);
        let edge = f32::from(child.area.y) + child.drop;
        assert!(
            (child.top_of(0) - edge - PADDING).abs() < 0.001,
            "its air over"
        );
        let foot = f32::from(child.area.bottom()) - child.foot;
        let under = foot - (child.top_of(2) + 1.0);
        assert!(
            (under - PADDING).abs() < 0.001,
            "{under} rows under its last"
        );
        // Painted from there, over the cells it only partly covers.
        let mut grid = Grid::new(SCREEN.w, SCREEN.h, Style::default());
        menu.draw(&mut grid, None, &Theme::default());
        let panel = grid.paint.iter().rev().find_map(|p| match p {
            Paint::Panel {
                bounds,
                shadow: true,
                ..
            } => Some(*bounds),
            _ => None,
        });
        let panel = panel.expect("the submenu's panel");
        assert_eq!(panel.y, units(edge));
        assert_eq!(panel.y + panel.h, units(foot));
        // On cells, where there are no fractions of a row, it stays on its rows.
        let mut plain = Menu::new((1, 1), menu.items.clone(), &CellMeasure, SCREEN);
        plain.open_submenu(4);
        let child = plain.child().expect("Format's rows");
        assert_eq!(child.top_of(0), plain.top_of(4));
    }

    #[test]
    fn a_greyed_row_does_nothing() {
        let menu = Menu::new((1, 1), items(), &CellMeasure, SCREEN);
        assert_eq!(menu.action(1), None);
        assert_eq!(menu.action(0), Some(&Action::Run(Command::Cut)));
        assert_eq!(menu.row_at(2, on(2)), Some(1));
        assert_eq!(
            menu.row_at(2, on(3)),
            None,
            "the rule has this row to itself"
        );
        assert_eq!(menu.row_at(2, on(4)), Some(2));
        assert_eq!(menu.row_at(2, on(9)), None);
    }

    /// A submenu stands right against the menu that opened it, its border touching the
    /// other's, and nothing of that menu, its border, its round corner or its ground, is
    /// covered or shadowed. Side by side with its shadow on the menu, their borders merged
    /// into one line and the shadow darkened 10 px of the other (0.11.0's release review, B7);
    /// 4 px over its edge, it covered the menu's border and cut off its round corner, and the
    /// two read as one shape (0.12.0's release review, finding 6, 57-dock-menu-format).
    #[test]
    fn a_submenu_stands_against_its_menu_with_nothing_of_it_covered() {
        use cellix_render::{Rasterizer, SoftwareRasterizer};
        let measure = cellix_render::FontMeasure::new(17, 50).with_type_row(36);
        let items = || {
            let format = vec![
                Item::run("Bold", Command::Cut),
                Item::run("Italic", Command::Copy),
                Item::run("Strikethrough", Command::Copy),
                Item::run("Inline Code", Command::Copy),
                Item::run("Plain Text", Command::Paste).after_rule(),
            ];
            vec![
                Item::run("Show Source", Command::Cut),
                Item::run("Cut", Command::Cut).after_rule(),
                Item::run("Copy", Command::Copy),
                Item::run("Paste", Command::Paste),
                Item::submenu("Format", format).after_rule(),
                Item::run("Add Comment", Command::Cut),
            ]
        };
        let theme = Theme::default();
        let mut menu = Menu::new((1, 1), items(), &measure, SCREEN);
        // It opens on the pointer.
        menu.hover(3, menu.top_of(4) + 0.5);
        let mut grid = Grid::new(SCREEN.w, SCREEN.h, Style::default());
        menu.draw(&mut grid, None, &theme);
        let child = menu.child().expect("Format opened on the pointer");
        assert!(
            child.area.bottom() > menu.area.bottom() - 1,
            "it reaches past the menu's last row, beside its corner"
        );
        // The same menu with Format picked and nothing open.
        let mut alone = Menu::new((1, 1), items(), &measure, SCREEN);
        alone.selected = Some(4);
        let mut by_itself = Grid::new(SCREEN.w, SCREEN.h, Style::default());
        alone.draw(&mut by_itself, None, &theme);
        let edge = f32::from(menu.area.right()) * 17.0;
        let panels: Vec<Bounds> = (grid.paint.iter())
            .filter_map(|p| match p {
                Paint::Panel {
                    bounds,
                    border: Some(border),
                    ..
                } if *border == theme.popup_border => Some(*bounds),
                _ => None,
            })
            .collect();
        let px = |units: i32| units as f32 * 17.0 / units_of_cell();
        let sheet = *panels.last().expect("the submenu's panel");
        assert!(
            (px(sheet.x) - edge).abs() < 0.5,
            "its edge at {} px, the menu's at {edge}",
            px(sheet.x)
        );
        // Every pixel of the menu's rows up to its edge is as the menu has it by itself.
        let mut raster = SoftwareRasterizer::new(17, 50)
            .expect("fonts are in the binary")
            .with_type_row(36);
        for y in menu.area.y..menu.area.bottom() {
            let (open, shut) = (raster.row(&grid, y), raster.row(&by_itself, y));
            for line in 0..open.height {
                for x in 0..edge as usize {
                    let at = (line * open.width + x) * 3;
                    assert_eq!(
                        open.rgb[at..at + 3],
                        shut.rgb[at..at + 3],
                        "row {y}, {line} px down, {} px from the menu's edge",
                        edge - x as f32
                    );
                }
            }
        }
        // Its own border is drawn right at the menu's edge, touching the other's.
        let at = child.top_of(1) + 0.5;
        let image = raster.row(&grid, at.floor() as u16);
        let middle = ((at - at.floor()) * 50.0) as usize;
        let pixel = |x: usize| {
            let at = (middle * image.width + x) * 3;
            Rgb(image.rgb[at], image.rgb[at + 1], image.rgb[at + 2])
        };
        assert_ne!(pixel(edge as usize), theme.popup, "its border at the edge");
        assert_ne!(pixel(edge as usize - 1), theme.popup, "the menu's border");
        assert_eq!(pixel(edge as usize + 6), theme.popup, "its own ground");
    }

    fn units_of_cell() -> f32 {
        units(1.0) as f32
    }
}
