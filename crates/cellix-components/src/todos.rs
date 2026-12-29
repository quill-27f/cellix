//! The To-dos view: what is left in the workspace, in progress first, then to do, then what's
//! done. It reads the same `.cellix/todos.jsonl` the hooks and `cellix todo` write, so the
//! list is shared with every agent in the folder. The drawing lives here so every client draws
//! it the same way (#115); the app reads the log into the `View`.
//!
//! Marks are one column of a 16 px box where there are pictures, and a glyph on cells: an
//! empty box, a half box for a parent some of whose children are done, a tick, and the
//! shared spinner for what's under way. A parent's box groups its children; a child stands
//! two columns in under an elbow, as the Agents list draws one. A parent's fold mark stands
//! at the row's end before its progress, so every row starts on the title's column.

pub mod form;

use std::collections::{HashMap, HashSet};

use cellix_render::{Bounds, Grid, Icon, Measure, Paint, Rect, Rgb, Style};
use cellix_wire::review::todos as store;
use cellix_wire::review::todos::{Item, Priority, State};

use crate::theme::Theme;

/// The title's count, set as the title is but not bold.
const COUNT_SIZE: u8 = 85;
/// The words a parent shows of how far it has got.
const PROGRESS_SIZE: u8 = 80;
/// What an item under way is doing, under its words.
const ACTIVE_SIZE: u8 = 80;
/// The owner at a row's end: quiet, and smaller than the words.
const OWNER_SIZE: u8 = 73;
/// A to-do's number, quiet before its title, set as the title's count is.
const NUMBER_SIZE: u8 = 85;
/// How far a number is lowered to stand on its title's baseline, in rows.
const NUMBER_DROP: f32 = 2.0 / 37.0;
/// The air between a number's column and the title, in columns.
const NUMBER_GAP: f32 = 0.55;
/// A priority's mark: a 16 px square, as a to-do's box is, and the air after it.
const PRIORITY_MARK: f32 = 16.0 / CELL;
const PRIORITY_GAP: f32 = 0.5;
/// A priority bar's width, and the air between two, in columns: three of them and their two
/// gaps fill the mark's square.
const BAR_WIDE: f32 = 0.2;
const BAR_GAP: f32 = (PRIORITY_MARK - 3.0 * BAR_WIDE) / 2.0;
/// How strong an unlit bar is toward its lit colour.
const BAR_UNLIT: f32 = 0.32;
const WORD_SIZE: u8 = 100;
/// A mark's box: 16 px on the canvas's 37 px row.
const MARK: f32 = 16.0 / 37.0;

/// The canvas's cell: 17 px across, so positions measured in pixels are columns when divided
/// by it. The words start 76 px from the sidebar's edge, a mark at 51 px and 16 px wide with
/// 9 px after it; a child's mark stands two columns further in.
const CELL: f32 = 17.0;
/// The marks, and so every row, start on the title's column: the user, 27 November, "we can
/// move tasks to the left more and could aligned with TO-DO title". The canvas had them a
/// column in.
const MARK_LEFT: f32 = 2.0;
const WORDS_LEFT: f32 = 59.0 / CELL;
const CHILD_WORDS_LEFT: f32 = 93.0 / CELL;
const INDENT: u16 = 2;
const MARK_CELL: u16 = 2;
const WORDS_CELL: u16 = 3;

/// The cell between a parent's fold mark and the progress's first letter. The mark stood
/// one column before the box until 28 November, reaching into the sidebar's left padding:
/// the only ragged edge in a list whose rows all start on the title's column.
const FOLD_LEAD: u16 = 1;

/// One column clear at the sidebar's far edge, and three for the owner at a row's end.
const RIGHT: u16 = 1;
const OWNER: u16 = 3;

/// How far the elbow over a child reaches into the row above, and how strong its line is
/// toward the words' colour, as the Agents list draws one.
const ELBOW_TOP: f32 = 0.04;
const ELBOW_SHARE: f32 = 0.21;

/// The fold's chip: its air either side of what it says, the gap before its chevron, and
/// the chevron's square, in columns and rows, as the canvas draws them.
const FOLD_ROOM: f32 = 0.7;
// The open chevron spans more of its square than the closed one.
const FOLD_END: f32 = 1.0;
const FOLD_GAP: f32 = 0.35;
const FOLD_MARK: f32 = 0.8;
/// The columns a row keeps for its title before Give, else Give says less or isn't shown.
const GIVE_TITLE_ROOM: u16 = 8;
/// What Clear done says where there are pictures, and on cells where the row is narrow.
const CLEAR: &str = "Clear done";
const CLEAR_CELLS: &str = "Clear";
/// The control at the list's end that opens a box for a new to-do.
const ADD: &str = "+ Add a To-do";

/// One line of the list, in the order it is drawn. An item under way with an active form
/// takes a second line under it, the form quiet.
enum Line {
    Section(&'static str, usize),
    Item(ItemRow),
    Active {
        at: usize,
    },
    Fold {
        count: usize,
        open: bool,
    },
    /// The finished sub-tasks of an open parent, folded under a chip after its open ones,
    /// one level in: the parent's place in the items, how many, and whether they show.
    ChildFold {
        parent: usize,
        count: usize,
        open: bool,
    },
    Add,
}

/// What a press in the view found: a box to tick, a row's words to rename, its remove mark,
/// its chevron for its children, the + that adds a child, the fold, Clear done, or the add
/// control.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hit {
    /// Give's words on the row under the pointer, and its ▾.
    Give {
        at: usize,
    },
    GiveMenu {
        at: usize,
    },
    Box {
        at: usize,
    },
    Words {
        at: usize,
    },
    Remove {
        at: usize,
    },
    Children {
        at: usize,
    },
    AddChild {
        at: usize,
    },
    Fold,
    /// The chip of an open parent's finished sub-tasks, by the parent's place.
    ChildFold {
        at: usize,
    },
    Clear,
    Add,
}

/// Where the fold's parts stand, in columns from the sidebar's left edge and on its cells.
struct FoldParts {
    /// What the chip says, and the cells that say it on the cell tier.
    label: String,
    cells: String,
    left: f32,
    cell: u16,
    wide: f32,
    /// The painted width of its words, to place the chevron.
    words: f32,
    /// Clear done, when the row can hold it: its cells, its painted left edge, and its words.
    clear: Option<(u16, f32, &'static str)>,
}

/// A row of the list: an item, its depth, and what its row needs to know.
struct ItemRow {
    /// Its place in the items read from the log.
    at: usize,
    depth: u8,
    /// The last of its parent's children, whose elbow stops at its row instead of going on.
    last: bool,
    /// A parent's children done of its children all told.
    progress: Option<(usize, usize)>,
    /// Done, so its words are quiet.
    muted: bool,
    /// Whether the active form follows on the next line.
    active: bool,
    /// Whether it can be given to an agent: to do, with no sub-tasks of its own.
    give: bool,
}

/// What a row of the list showed, as far as a press on it depends on it: a to-do's row, or
/// the fold of the done ones.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RowSeen {
    Todo(TodoSeen),
    /// The done to-dos the fold stood for, which its Clear done takes and no others.
    Fold(Vec<String>),
    /// The chip of an open parent's finished sub-tasks, by the parent's id.
    ChildFold(String),
}

/// What a to-do's row said that a press on it acts by. Its active words and its children's
/// progress change all the time as an agent works, and aren't here: a press isn't refused
/// for them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TodoSeen {
    pub id: String,
    pub title: String,
    pub state: State,
    pub owner: String,
    /// What its Give said, where it had one.
    pub give: Option<String>,
}

/// A row's buttons as drawn, each with the columns it takes, from and to.
pub type Buttons = Vec<(Button, u16, u16)>;

/// A row as drawn: its place, what it shows and its buttons.
pub type RowDrawn = (u16, RowSeen, Buttons);

/// A place on a row a press acts on, as the window keeps what it drew (`crate::rows_shown`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    Children,
    Give,
    GiveMenu,
    Box,
    Remove,
    AddChild,
    Words,
    Clear,
    ChildFold,
}

impl Button {
    /// The button a press found, where it's one on a row.
    pub fn of(hit: Hit) -> Option<Button> {
        Some(match hit {
            Hit::Children { .. } => Button::Children,
            Hit::Give { .. } => Button::Give,
            Hit::GiveMenu { .. } => Button::GiveMenu,
            Hit::Box { .. } => Button::Box,
            Hit::Remove { .. } => Button::Remove,
            Hit::AddChild { .. } => Button::AddChild,
            Hit::Words { .. } => Button::Words,
            Hit::Clear => Button::Clear,
            Hit::ChildFold { .. } => Button::ChildFold,
            Hit::Fold | Hit::Add => return None,
        })
    }
}

/// A row's `RowSeen` as the window keeps it (`crate::rows_shown`): one row is the same as
/// another while it's for the same to-do, or both are the fold, so the time a row has stood
/// starts again only when another to-do moves onto it, not when an agent edits the one there.
/// What a press compares is `RowSeen::holds`, on the `RowSeen` inside.
#[derive(Clone, Debug)]
pub struct Shown(pub RowSeen);

impl PartialEq for Shown {
    fn eq(&self, other: &Self) -> bool {
        match (&self.0, &other.0) {
            (RowSeen::ChildFold(a), RowSeen::ChildFold(b)) => a == b,
            (RowSeen::ChildFold(_), _) | (_, RowSeen::ChildFold(_)) => false,
            (a, b) => a.id() == b.id(),
        }
    }
}

impl RowSeen {
    /// The to-do the row was for: none for the fold.
    pub fn id(&self) -> Option<&str> {
        match self {
            RowSeen::Todo(todo) => Some(&todo.id),
            RowSeen::Fold(_) | RowSeen::ChildFold(_) => None,
        }
    }

    /// Whether `hit`, made on a row that showed `self`, still acts on what was seen with the
    /// row showing `now`: the same to-do by id and title for its ×, its words, its fold and
    /// its +; its state too for its box; and its owner and what Give says for Give.
    pub fn holds(&self, now: &RowSeen, hit: Hit) -> bool {
        let (RowSeen::Todo(was), RowSeen::Todo(is)) = (self, now) else {
            return match (self, now) {
                // The fold's Clear done takes the done to-dos it stood for, whatever came since.
                (RowSeen::Fold(_), RowSeen::Fold(_)) => true,
                // A parent's fold opens the one it was drawn for.
                (RowSeen::ChildFold(was), RowSeen::ChildFold(is)) => was == is,
                _ => false,
            };
        };
        let same = was.id == is.id && was.title == is.title;
        match hit {
            Hit::Box { .. } => same && was.state == is.state,
            Hit::Give { .. } | Hit::GiveMenu { .. } => {
                same && was.state == is.state && was.owner == is.owner && was.give == is.give
            }
            _ => same,
        }
    }
}

/// What Give says on the row under the pointer, and the mark of who it gives to: set by the
/// app, which knows the agents.
#[derive(Clone, Debug, PartialEq)]
pub struct GiveLabel {
    pub label: String,
    pub icon: Option<(Icon, Rgb)>,
}

/// The To-dos panel in the sidebar: what it draws from and where it stands. The app reads the
/// log into it.
#[derive(Debug, Default)]
pub struct View {
    pub items: Vec<Item>,
    /// Whether done items show under the fold.
    pub done_open: bool,
    /// The open parents whose finished sub-tasks show under their own fold, by the parent's
    /// id: kept as `done_open` is, for as long as Cellix runs.
    pub children_done_open: HashSet<String>,
    /// The first line drawn, for scrolling a list that does not fit.
    pub top: usize,
    /// The children of a parent folded away, by the parent's id.
    pub folded: HashSet<String>,
    /// What Give says on the row under the pointer; None where nothing can be given to.
    pub give: Option<GiveLabel>,
}

impl View {
    /// A cut-off title can always be read in full together with its owner,
    /// even where the progress count occupies the owner column.
    pub fn tip_lines(
        &self,
        at: usize,
        room: f32,
        wide: &dyn Fn(&str) -> f32,
    ) -> Option<Vec<String>> {
        let item = self.items.get(at)?;
        let owner = if item.owner.is_empty() {
            store::YOU
        } else {
            item.owner.as_str()
        };
        let mut lines = crate::measures::wrap_words(&item.text, room, wide);
        let number = number_label(item.number);
        let meta = if item.priority.is_none() {
            format!("{number} · {owner}")
        } else {
            format!("{number} · {} · {owner}", item.priority.label())
        };
        lines.extend(crate::measures::wrap_words(&meta, room, wide));
        Some(lines)
    }

    /// Unfolds a parent's children, so a new child under it shows.
    pub fn unfold(&mut self, parent: &str) {
        self.folded.remove(parent);
    }

    /// Every item's place in `items`, in the order the view lists them: what's under way
    /// first, then what's to do, then done, children under their parent, folded or not.
    pub fn ordered(&self) -> Vec<usize> {
        let kids = self.child_index();
        let shown = store::effective_states(&self.items);
        let empty: &[usize] = &[];
        let mut out = Vec::new();
        for state in [State::Doing, State::Todo, State::Done] {
            let mut tops: Vec<usize> = (0..self.items.len())
                .filter(|at| self.items[*at].parent.is_none() && shown[*at] == state)
                .collect();
            self.by_priority(&mut tops);
            for at in tops {
                let item = &self.items[at];
                out.push(at);
                out.extend(
                    kids.get(item.id.as_str())
                        .map_or(empty, Vec::as_slice)
                        .iter()
                        .copied(),
                );
            }
        }
        out
    }

    /// Turns a parent's children away, or back.
    pub fn toggle_children(&mut self, parent: &str) {
        if !self.folded.remove(parent) {
            self.folded.insert(parent.to_string());
        }
    }

    /// What each row of the list in `area` shows, by its row on the screen: a to-do's row
    /// what a press on it depends on, the fold the done to-dos it stands for. The app keeps
    /// what it drew, so a press acts only on what the person saw (`App::click_todos`).
    pub fn rows_seen(&self, area: Rect) -> Vec<(u16, RowSeen)> {
        if self.counts().is_none() {
            return Vec::new();
        }
        let lines = self.lines();
        let shown = store::effective_states(&self.items);
        let visible = area.h.saturating_sub(1) as usize;
        let top = self.top.min(lines.len().saturating_sub(1));
        let rows = lines.iter().skip(top).take(visible).enumerate();
        rows.filter_map(|(row, line)| {
            let seen = match line {
                Line::Item(ItemRow { at, give, .. }) => self.todo_seen(*at, *give, &shown)?,
                // Its active form is the to-do's own line.
                Line::Active { at } => self.todo_seen(*at, false, &shown)?,
                Line::Fold { .. } => RowSeen::Fold(self.done_ids(&shown)),
                Line::ChildFold { parent, .. } => {
                    RowSeen::ChildFold(self.items.get(*parent)?.id.clone())
                }
                _ => return None,
            };
            Some((area.y + 1 + row as u16, seen))
        })
        .collect()
    }

    /// Each row as drawn with the pointer at `hover`: what it shows, and its buttons where
    /// they're drawn, in the order a press finds them (`hit`), each with the columns it takes.
    /// The ×, the + and Give are drawn only on the row under the pointer, so only there are
    /// they listed: a press on one that wasn't in the frame shown takes nothing.
    pub fn rows_drawn(
        &self,
        area: Rect,
        hover: Option<(u16, u16)>,
        measure: &dyn Measure,
    ) -> Vec<RowDrawn> {
        if self.counts().is_none() {
            return Vec::new();
        }
        let lines = self.lines();
        let top = self.top.min(lines.len().saturating_sub(1));
        let seen = self.rows_seen(area);
        let line_at = |y: u16| lines.get(top + usize::from(y - area.y - 1));
        seen.into_iter()
            .map(|(y, row)| {
                let buttons = match line_at(y) {
                    Some(Line::Item(item)) => self.item_buttons(area, y, item, hover, measure),
                    Some(Line::ChildFold { count, open, .. }) => {
                        let fold = (*count, *open, true);
                        let (from, to) = self.chip_span(area, measure, fold);
                        vec![(Button::ChildFold, from, to)]
                    }
                    Some(Line::Fold { count, open }) => {
                        let parts = self.fold_parts(area, measure, (*count, *open, false));
                        let clear = parts.clear.map(|(cell, left, _)| {
                            let from = if measure.in_cells() {
                                cell
                            } else {
                                left.ceil() as u16
                            };
                            (Button::Clear, from, area.right())
                        });
                        clear.into_iter().collect()
                    }
                    _ => Vec::new(),
                };
                (y, row, buttons)
            })
            .collect()
    }

    /// A to-do's row's buttons, as `rows_drawn` lists them.
    fn item_buttons(
        &self,
        area: Rect,
        y: u16,
        item: &ItemRow,
        hover: Option<(u16, u16)>,
        measure: &dyn Measure,
    ) -> Buttons {
        // As `draw_item` finds it: the pointer on the row, or on its active form under it.
        let place = Rect::new(area.x, y, area.w, 1 + u16::from(item.active));
        let hovered = hover.is_some_and(|(x, hy)| place.contains(x, hy));
        let mut buttons = Vec::new();
        if let Some(progress) = item.progress {
            let at = fold_mark(area, measure, progress).0;
            buttons.push((Button::Children, at, at + 1));
        }
        if hovered && let Some((main, arrow)) = self.give_rects(area, y, item, measure) {
            buttons.push((Button::Give, main.x, main.right()));
            buttons.push((Button::GiveMenu, arrow.x, arrow.right()));
        }
        let (_, mark_cell) = mark_left(area, item.depth);
        buttons.push((Button::Box, mark_cell, mark_cell + 1));
        let right = area.right().saturating_sub(RIGHT);
        if hovered {
            buttons.push((Button::Remove, right.saturating_sub(1), area.right()));
            let add = if measure.in_cells() {
                right.saturating_sub(OWNER)
            } else {
                right.saturating_sub(2)
            };
            if item.depth == 0 {
                buttons.push((Button::AddChild, add, add + 1));
            }
        }
        let (_, words_cell) = words_left(item.depth);
        let words = words_right(area, measure, item.progress);
        buttons.push((Button::Words, area.x + words_cell, words));
        buttons
    }

    /// What the row at `y` of `area` shows now.
    pub fn row_seen(&self, area: Rect, y: u16) -> Option<RowSeen> {
        self.rows_seen(area)
            .into_iter()
            .find_map(|(at, seen)| (at == y).then_some(seen))
    }

    fn todo_seen(&self, at: usize, give: bool, shown: &[State]) -> Option<RowSeen> {
        let item = self.items.get(at)?;
        Some(RowSeen::Todo(TodoSeen {
            id: item.id.clone(),
            title: item.text.clone(),
            state: *shown.get(at)?,
            owner: item.owner.clone(),
            give: self.give.as_ref().filter(|_| give).map(|g| g.label.clone()),
        }))
    }

    /// The finished top-level to-dos, which Clear done takes.
    fn done_ids(&self, shown: &[State]) -> Vec<String> {
        let done = self.items.iter().zip(shown);
        done.filter(|(item, state)| item.parent.is_none() && **state == State::Done)
            .map(|(item, _)| item.id.clone())
            .collect()
    }

    /// The box, the words, the remove mark, the fold, Clear done or the add control at
    /// `(x, y)` of the panel, when one is there.
    pub fn hit(&self, area: Rect, x: u16, y: u16, measure: &dyn Measure) -> Option<Hit> {
        // Nothing outside the list is on it: a row's × is its last column, and a point
        // anywhere right of the list counted as that, so the pointer over the file beside it
        // lit whichever row it was level with and opened its tip.
        if !area.contains(x, y) {
            return None;
        }
        if self.counts().is_none() {
            let (_, button) = self.empty_parts(area, measure);
            if y != button {
                return None;
            }
            return self.add_hit(area, x, measure);
        }
        let row = y.checked_sub(area.y + 1)? as usize;
        let lines = self.lines();
        let top = self.top.min(lines.len().saturating_sub(1));
        let line = lines.get(top + row)?;
        match line {
            Line::Item(item) => {
                if let Some(progress) = item.progress
                    && x == fold_mark(area, measure, progress).0
                {
                    return Some(Hit::Children { at: item.at });
                }
                if let Some((main, arrow)) = self.give_rects(area, y, item, measure) {
                    if main.contains(x, y) {
                        return Some(Hit::Give { at: item.at });
                    }
                    if arrow.contains(x, y) {
                        return Some(Hit::GiveMenu { at: item.at });
                    }
                }
                let (_, mark_cell) = mark_left(area, item.depth);
                if x >= mark_cell && x < mark_cell + 1 {
                    return Some(Hit::Box { at: item.at });
                }
                let right = area.right().saturating_sub(RIGHT);
                if x >= right.saturating_sub(1) {
                    return Some(Hit::Remove { at: item.at });
                }
                // Where the + is drawn: the owner's place on cells, a column further in
                // from the row's end where it stands beside the ×.
                let add = if measure.in_cells() {
                    right.saturating_sub(OWNER)
                } else {
                    right.saturating_sub(2)
                };
                if item.depth == 0 && x == add {
                    return Some(Hit::AddChild { at: item.at });
                }
                let (_, words_cell) = words_left(item.depth);
                let words = words_right(area, measure, item.progress);
                (x >= area.x + words_cell && x < words).then_some(Hit::Words { at: item.at })
            }
            Line::ChildFold {
                parent,
                count,
                open,
            } => {
                let (from, to) = self.chip_span(area, measure, (*count, *open, true));
                (x >= from && x < to).then_some(Hit::ChildFold { at: *parent })
            }
            Line::Fold { count, open } => {
                let parts = self.fold_parts(area, measure, (*count, *open, false));
                let (from, to) = self.chip_span(area, measure, (*count, *open, false));
                if x >= from && x < to {
                    return Some(Hit::Fold);
                }
                parts.clear.and_then(|(cell, left, _)| {
                    let on = if measure.in_cells() {
                        x >= cell
                    } else {
                        x as f32 >= left
                    };
                    on.then_some(Hit::Clear)
                })
            }
            Line::Add => self.add_hit(area, x, measure),
            Line::Section(..) | Line::Active { .. } => None,
        }
    }

    /// Where Give stands on an item's row at `y`, its words and its ▾, and the words it says:
    /// before the + and the × at the row's end, as long as the row keeps room for its title.
    /// None on a row that can't be given, or where the sidebar is too narrow.
    fn give_place(
        &self,
        area: Rect,
        y: u16,
        row: &ItemRow,
        measure: &dyn Measure,
    ) -> Option<(Rect, Rect, String)> {
        let give = self.give.as_ref()?;
        if !row.give {
            return None;
        }
        let right = area.right().saturating_sub(RIGHT);
        // Clear of the + (on a top-level row) and the ×, a column's air before them.
        let end = match (measure.in_cells(), row.depth) {
            (true, 0) => right.saturating_sub(OWNER + 1),
            (true, _) => right.saturating_sub(2),
            (false, 0) => right.saturating_sub(3),
            (false, _) => right.saturating_sub(2),
        };
        let (_, words_cell) = words_left(row.depth);
        let start = area.x + words_cell;
        // The words, or Give alone where the row's title would have too little room.
        for label in [give.label.as_str(), "Give"] {
            let (main, arrow) = crate::give::widths(label, give.icon.is_some(), measure);
            let x = end.saturating_sub(main + arrow);
            if x >= start + GIVE_TITLE_ROOM {
                return Some((
                    Rect::new(x, y, main, 1),
                    Rect::new(x + main, y, arrow, 1),
                    label.to_string(),
                ));
            }
        }
        None
    }

    /// Give's two parts on the row of `at` at `y`.
    fn give_rects(
        &self,
        area: Rect,
        y: u16,
        row: &ItemRow,
        measure: &dyn Measure,
    ) -> Option<(Rect, Rect)> {
        self.give_place(area, y, row, measure)
            .map(|(main, arrow, _)| (main, arrow))
    }

    /// The add control at the words' column, when `x` is on its chip.
    fn add_hit(&self, area: Rect, x: u16, measure: &dyn Measure) -> Option<Hit> {
        let (left, cell, wide, _) = self.add_parts(area, measure);
        let on = if measure.in_cells() {
            x >= cell && x < cell + wide as u16
        } else {
            (x as f32) >= left && (x as f32) < left + wide
        };
        on.then_some(Hit::Add)
    }

    /// How many items are under way, for the views' badge.
    pub fn in_progress(&self) -> usize {
        self.items
            .iter()
            .filter(|item| item.state == State::Doing)
            .count()
    }

    pub fn scroll_by(&mut self, delta: isize) {
        let last = self.lines().len().saturating_sub(1);
        self.top = self.top.saturating_add_signed(delta).min(last);
    }

    /// The top-level items done, and there are, for the title's count.
    fn counts(&self) -> Option<(usize, usize)> {
        // The same one pass the rows use: `effective()` looks through every item for each
        // item's children, and a list of thousands paid that for each of its tops, twice a
        // draw, which its frames felt.
        let shown = store::effective_states(&self.items);
        let mut done = 0;
        let mut total = 0;
        for (at, item) in self.items.iter().enumerate() {
            if item.parent.is_some() {
                continue;
            }
            total += 1;
            if shown[at] == State::Done {
                done += 1;
            }
        }
        (total > 0).then_some((done, total))
    }

    /// The list, section by section, as lines to draw: in progress, to do, and done.
    fn lines(&self) -> Vec<Line> {
        // Each child listed once under its parent, and each item's shown state found once:
        // a list of thousands was looked through per item before, which its frames felt.
        let kids = self.child_index();
        let shown = store::effective_states(&self.items);
        let mut doing = Vec::new();
        let mut todo = Vec::new();
        let mut done = Vec::new();
        for (at, item) in self.items.iter().enumerate() {
            if item.parent.is_some() {
                continue;
            }
            match shown[at] {
                State::Doing => doing.push(at),
                State::Todo => todo.push(at),
                State::Done => done.push(at),
            }
        }
        // Within each state the list goes by priority, highest first, and as it was made.
        for bucket in [&mut doing, &mut todo, &mut done] {
            self.by_priority(bucket);
        }
        let mut lines = Vec::new();
        for (name, bucket) in [("IN PROGRESS", &doing), ("TO DO", &todo)] {
            if bucket.is_empty() {
                continue;
            }
            lines.push(Line::Section(name, bucket.len()));
            for &at in bucket {
                self.item_lines(&mut lines, at, 0, false, (&kids, &shown));
            }
        }
        // Done folds under one chip, as resolved comments do; open, the finished rows come
        // out under it, where it stays.
        if !done.is_empty() {
            lines.push(Line::Fold {
                count: done.len(),
                open: self.done_open,
            });
            if self.done_open {
                for &at in &done {
                    self.item_lines(&mut lines, at, 0, false, (&kids, &shown));
                }
            }
        }
        lines.push(Line::Add);
        lines
    }

    /// The children of every item, by its id, once for a whole draw: highest priority first
    /// under their parent, and as they were made.
    fn child_index(&self) -> HashMap<&str, Vec<usize>> {
        let mut kids: HashMap<&str, Vec<usize>> = HashMap::new();
        for (at, item) in self.items.iter().enumerate() {
            if let Some(parent) = item.parent.as_deref() {
                kids.entry(parent).or_default().push(at);
            }
        }
        for children in kids.values_mut() {
            self.by_priority(children);
        }
        kids
    }

    /// Puts items in priority order, highest first, keeping the order they were in among
    /// those of one priority.
    fn by_priority(&self, places: &mut [usize]) {
        places.sort_by_key(|at| std::cmp::Reverse(self.items[*at].priority));
    }

    /// One item's lines: its own, then its children's under it unless it is folded.
    fn item_lines(
        &self,
        lines: &mut Vec<Line>,
        at: usize,
        depth: u8,
        last: bool,
        (kids, shown): (&HashMap<&str, Vec<usize>>, &[State]),
    ) {
        let item = &self.items[at];
        let empty: &[usize] = &[];
        let children = kids.get(item.id.as_str()).map_or(empty, Vec::as_slice);
        let progress = (!children.is_empty()).then(|| {
            let done = children
                .iter()
                .filter(|index| self.items[**index].state == State::Done)
                .count();
            (done, children.len())
        });
        let active = item.state == State::Doing && !item.active.trim().is_empty();
        let muted = if depth == 0 {
            shown[at] == State::Done
        } else {
            item.state == State::Done
        };
        let give = progress.is_none() && shown[at] == State::Todo && item.state == State::Todo;
        lines.push(Line::Item(ItemRow {
            at,
            depth,
            last,
            progress,
            muted,
            active,
            give,
        }));
        if active {
            lines.push(Line::Active { at });
        }
        let folded = progress.is_some() && self.folded.contains(&item.id);
        if folded {
            return;
        }
        // Under a parent still open, its finished sub-tasks fold under a chip after the open
        // ones, as finished to-dos do under the list's own: what's left is what shows.
        let finished = |child: &usize| self.items[*child].state == State::Done;
        let done = children.iter().filter(|c| finished(c)).count();
        if shown[at] == State::Done || done == 0 {
            for (index, &child) in children.iter().enumerate() {
                let last = index + 1 == children.len();
                self.item_lines(lines, child, depth + 1, last, (kids, shown));
            }
            return;
        }
        for &child in children.iter().filter(|c| !finished(c)) {
            self.item_lines(lines, child, depth + 1, false, (kids, shown));
        }
        let open = self.children_done_open.contains(&item.id);
        lines.push(Line::ChildFold {
            parent: at,
            count: done,
            open,
        });
        if open {
            let finished: Vec<usize> = children.iter().copied().filter(finished).collect();
            for (index, &child) in finished.iter().enumerate() {
                let last = index + 1 == finished.len();
                self.item_lines(lines, child, depth + 1, last, (kids, shown));
            }
        }
    }

    /// Draws the panel: its title, its sections, and a row for each item and child.
    pub fn draw(
        &self,
        grid: &mut Grid,
        area: Rect,
        hover: Option<(u16, u16)>,
        (theme, measure): (&Theme, &dyn Measure),
    ) {
        grid.fill(area, theme.sidebar);
        crate::sidebar::title(grid, area, "To-dos", theme);
        let right = area.right().saturating_sub(RIGHT);
        let counts = self.counts();
        if let Some((done, total)) = counts {
            let count = format!("{done} of {total}");
            let style = Style {
                fg: theme.tab.fg,
                ..theme.sidebar
            };
            grid.label_right_at(right as f32, right, area.y, &count, style, COUNT_SIZE);
        }
        if counts.is_none() {
            self.draw_empty(grid, area, (theme, measure), hover);
            return;
        }
        let lines = self.lines();
        let visible = area.h.saturating_sub(1) as usize;
        if visible == 0 {
            return;
        }
        let numbers = self.number_room(measure);
        let priorities = self.priority_room();
        let top = self.top.min(lines.len().saturating_sub(1));
        for (row, line) in lines.iter().skip(top).take(visible).enumerate() {
            let y = area.y + 1 + row as u16;
            match line {
                Line::Section(name, count) => {
                    let count = count.to_string();
                    let look = (*name, Some((count.as_str(), theme.gutter.fg)));
                    crate::sidebar::section_heading(
                        grid,
                        (area.x + MARK_CELL, right, y),
                        look,
                        None,
                        theme,
                    );
                }
                Line::Item(row) => {
                    let room = (numbers, priorities);
                    self.draw_item(grid, area, y, row, hover, (theme, measure), room);
                }
                Line::Active { at } => {
                    self.draw_active(grid, area, y, *at, (theme, measure));
                }
                Line::Fold { count, open } => {
                    let fold = (*count, *open, false);
                    self.draw_fold(grid, area, y, fold, hover, (theme, measure));
                }
                Line::ChildFold { count, open, .. } => {
                    // On its parent's line, the last of it while what it holds is folded, and
                    // across to the chip, where a sub-task's goes to its box.
                    let fold = (*count, *open, true);
                    let chip_x = area.x as f32 + self.fold_parts(area, measure, fold).left;
                    draw_elbow(grid, area, y, (chip_x, !*open), (theme, measure));
                    self.draw_fold(grid, area, y, fold, hover, (theme, measure));
                }
                Line::Add => self.draw_add(grid, area, y, hover, (theme, measure)),
            }
        }
    }

    fn draw_empty(
        &self,
        grid: &mut Grid,
        area: Rect,
        (theme, measure): (&Theme, &dyn Measure),
        hover: Option<(u16, u16)>,
    ) {
        let right = area.right().saturating_sub(RIGHT);
        let x = area.x + WORDS_CELL;
        let x_px = area.x as f32 + WORDS_LEFT;
        let (lines, button) = self.empty_parts(area, measure);
        let note = Style {
            fg: theme.sidebar.fg,
            ..theme.sidebar
        };
        grid.label_at(
            x_px,
            x,
            area.y + 1,
            "No to-dos yet.",
            note,
            right,
            WORD_SIZE,
        );
        let quiet = Style {
            fg: theme.tab.fg,
            ..theme.sidebar
        };
        for (line, at) in lines.iter().zip(area.y + 2..button) {
            grid.label_at(x_px, x, at, line, quiet, right, ACTIVE_SIZE);
        }
        if button < area.bottom() {
            self.draw_add(grid, area, button, hover, (theme, measure));
        }
    }

    /// The empty list's quiet words, on as many lines as they take, and the row its button
    /// stands on, under them.
    fn empty_parts(&self, area: Rect, measure: &dyn Measure) -> (Vec<String>, u16) {
        let right = area.right().saturating_sub(RIGHT);
        let x = area.x + WORDS_CELL;
        let space = words_room(measure, right, x, area.x as f32 + WORDS_LEFT);
        // Wrapped in the size it's drawn in, not the interface's: measured in the row words'
        // size, the paragraph broke a line short and left its last two words alone.
        let font = cellix_render::Font {
            size: ACTIVE_SIZE,
            ..cellix_render::Font::default()
        };
        let lines = crate::wrap::wrap_in(
            "An agent's plan shows here as it works.",
            space,
            font,
            measure,
        );
        let button = area.y + 2 + lines.len() as u16;
        (lines, button)
    }

    /// The add control at the list's end, or the box it opens.
    fn draw_add(
        &self,
        grid: &mut Grid,
        area: Rect,
        y: u16,
        hover: Option<(u16, u16)>,
        (theme, measure): (&Theme, &dyn Measure),
    ) {
        let (left, cell, wide, cells) = self.add_parts(area, measure);
        let over = hover.is_some_and(|(hx, hy)| {
            if measure.in_cells() {
                hy == y && hx >= cell && hx < cell + wide as u16
            } else {
                hy == y && (hx as f32) >= left && (hx as f32) < left + wide
            }
        });
        // An empty list has one action, and it's a chip, as the canvas draws its button; in
        // a list of rows the fold stays the one filled pill and adding is quiet words, so a
        // disclosure and a create action don't read as a pair of buttons.
        let empty = self.counts().is_none();
        if !empty {
            let style = Style {
                fg: if over { theme.sidebar.fg } else { theme.tab.fg },
                ..theme.sidebar
            };
            let right = area.right().saturating_sub(RIGHT);
            if measure.in_cells() {
                grid.put_str(cell, y, ADD, style, right);
            } else {
                grid.label_at(
                    left,
                    cell,
                    y,
                    ADD,
                    style,
                    right,
                    crate::measures::BUTTON_TEXT,
                );
            }
            return;
        }
        let quiet = theme.quiet_button(theme.sidebar.bg);
        let fill = if over {
            theme.quiet_button(quiet)
        } else {
            quiet
        };
        let style = Style {
            bg: fill,
            fg: theme.text.fg,
            ..theme.sidebar
        };
        if measure.in_cells() {
            grid.button(cell, y, &cells, "", fill, style);
            return;
        }
        grid.chip(left, y, wide, fill);
        let under = Style {
            bg: theme.sidebar.bg,
            painted: true,
            ..style
        };
        let at = left + FOLD_ROOM;
        let end = (left + wide).ceil() as u16;
        let painted = grid.painted_so_far();
        grid.label_at(
            at,
            at as u16,
            y,
            ADD,
            under,
            end,
            crate::measures::BUTTON_TEXT,
        );
        grid.centre_span_since(painted);
    }

    /// Where the add control's chip is, and its cells: at the words' column.
    fn add_parts(&self, area: Rect, measure: &dyn Measure) -> (f32, u16, f32, String) {
        let cells = format!(" {ADD} ");
        let font = cellix_render::Font {
            size: crate::measures::BUTTON_TEXT,
            ..cellix_render::Font::default()
        };
        let wide = if measure.in_cells() {
            f32::from(cells.chars().count() as u16)
        } else {
            2.0 * FOLD_ROOM + measure.width(ADD, font)
        };
        (area.x as f32 + WORDS_LEFT, area.x + WORDS_CELL, wide, cells)
    }

    /// The column a row's number stands in before its title, as wide as the list's widest
    /// number and its air: in columns where there are pictures, and in cells. One width for
    /// every row, so the titles start together.
    fn number_room(&self, measure: &dyn Measure) -> (f32, u16) {
        // The longest number is the widest: a font's figures are as wide as each other.
        let most = self.items.iter().map(|item| item.number).max().unwrap_or(0);
        let label = number_label(most);
        let font = cellix_render::Font {
            size: NUMBER_SIZE,
            ..cellix_render::Font::default()
        };
        (
            measure.width(&label, font) + NUMBER_GAP,
            label.chars().count() as u16 + 1,
        )
    }

    /// The column a priority's mark takes after the number, when any to-do in the list has
    /// one: then every title starts after it, marked or not, so they still start together.
    fn priority_room(&self) -> (f32, u16) {
        if self.items.iter().all(|item| item.priority.is_none()) {
            return (0.0, 0);
        }
        (PRIORITY_MARK + PRIORITY_GAP, 2)
    }

    /// A row's number, quiet, at the start of its words.
    fn draw_number(
        &self,
        grid: &mut Grid,
        (x, cell, y): (f32, u16, u16),
        number: u64,
        (theme, right): (&Theme, u16),
    ) {
        let style = Style {
            fg: theme.tab.fg,
            ..theme.sidebar
        };
        let from = grid.painted_so_far();
        grid.label_at(x, cell, y, &number_label(number), style, right, NUMBER_SIZE);
        // Smaller than the title, it stood 2 px over the title's baseline on the 37 px row
        // (the ui-expert, 29 November): down onto it.
        grid.lift_since(from, -NUMBER_DROP);
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_item(
        &self,
        grid: &mut Grid,
        area: Rect,
        y: u16,
        row: &ItemRow,
        hover: Option<(u16, u16)>,
        (theme, measure): (&Theme, &dyn Measure),
        ((number_wide, number_cells), (priority_wide, priority_cells)): ((f32, u16), (f32, u16)),
    ) {
        let (at, depth, last, progress, muted, active) = (
            row.at,
            row.depth,
            row.last,
            row.progress,
            row.muted,
            row.active,
        );
        let item = &self.items[at];
        let tall = 1 + u16::from(active);
        let place = Rect::new(area.x, y, area.w, tall);
        let hovered = hover.is_some_and(|h| place.contains(h.0, h.1));
        let give = hovered
            .then(|| self.give_place(area, y, row, measure))
            .flatten();
        let row = place;
        if hovered {
            grid.panel(
                Bounds::inset(row, 0.5, 0.06),
                12,
                Some(theme.row_hover),
                None,
            );
        }
        if let Some(progress) = progress {
            self.draw_chevron(
                grid,
                y,
                self.folded.contains(&item.id),
                fold_mark(area, measure, progress).0,
                (theme, measure),
            );
        }
        let (mark_x, mark_cell) = mark_left(area, depth);
        if depth > 0 {
            draw_elbow(grid, area, y, (mark_x, last), (theme, measure));
        }
        self.draw_mark(grid, (mark_x, mark_cell), y, at, progress, (theme, measure));
        let (number_x, number_cell) = words_left(depth);
        let right = area.right().saturating_sub(RIGHT);
        let max_x = words_right(area, measure, progress);
        // Under the pointer, its words stop a column before Give.
        let max_x = give
            .as_ref()
            .map_or(max_x, |(main, _, _)| max_x.min(main.x.saturating_sub(1)));
        self.draw_number(
            grid,
            (area.x as f32 + number_x, area.x + number_cell, y),
            item.number,
            (theme, max_x),
        );
        let (mark_x, mark_cell) = (number_x + number_wide, number_cell + number_cells);
        if priority_cells > 0 {
            let place = (area.x as f32 + mark_x, area.x + mark_cell, y);
            priority_mark(grid, place, item.priority, (theme, measure), theme.sidebar);
        }
        let (words_x, words_cell) = (mark_x + priority_wide, mark_cell + priority_cells);
        let space = words_room(measure, max_x, area.x + words_cell, area.x as f32 + words_x);
        let style = Style {
            fg: if muted {
                theme.done_words()
            } else {
                theme.sidebar.fg
            },
            ..theme.sidebar
        };
        let shown = crate::measures::elide(&item.text, space, measure);
        grid.label_at(
            area.x as f32 + words_x,
            area.x + words_cell,
            y,
            &shown,
            style,
            max_x,
            WORD_SIZE,
        );
        if hovered {
            // Under the pointer the owner gives way to the + that adds a child, on a top-level
            // row, and the × that removes it; on cells the progress gives way too, there being
            // only the one column at the row's end.
            if depth == 0 {
                self.draw_add_child(grid, right, y, (theme, measure));
            }
            self.draw_remove(grid, right, y, (theme, measure));
            if let (Some((main, arrow, label)), Some(look)) = (&give, &self.give) {
                let on = |rect: &Rect| hover.is_some_and(|(hx, hy)| rect.contains(hx, hy));
                crate::give::draw(
                    grid,
                    (main.x, y),
                    &crate::give::Look {
                        label,
                        icon: look.icon,
                        primary: false,
                        // The cells under it are the sidebar's; the wash is painted over them.
                        ground: theme.sidebar.bg,
                        large: false,
                    },
                    (on(main), on(arrow)),
                    (theme, measure),
                );
            }
            if !measure.in_cells()
                && let Some((done, total)) = progress
            {
                self.draw_progress(grid, (right, y), (done, total), (theme, measure));
            }
            return;
        }
        if let Some((done, total)) = progress {
            self.draw_progress(grid, (right, y), (done, total), (theme, measure));
        }
        self.draw_owner(grid, (right, y), at, progress, (theme, measure));
    }

    /// The × that removes a row, at the owner's place at its end.
    fn draw_remove(
        &self,
        grid: &mut Grid,
        right: u16,
        y: u16,
        (theme, measure): (&Theme, &dyn Measure),
    ) {
        let colour = theme.tab.fg;
        let shown = Style {
            fg: colour,
            painted: true,
            ..theme.sidebar
        };
        if measure.in_cells() {
            grid.put_str(right.saturating_sub(1), y, "×", shown, right);
            return;
        }
        let x = f32::from(right) - 16.0 / CELL;
        grid.paint.push(Paint::Icon {
            bounds: Bounds::cells(x, y as f32 + (1.0 - MARK) / 2.0, 1.0, MARK),
            icon: Icon::Close,
            color: colour,
        });
    }

    /// The + that adds a child to the row under the pointer, one column in from its ×.
    fn draw_add_child(
        &self,
        grid: &mut Grid,
        right: u16,
        y: u16,
        (theme, measure): (&Theme, &dyn Measure),
    ) {
        let colour = theme.tab.fg;
        let cell = right.saturating_sub(OWNER);
        let shown = Style {
            fg: colour,
            painted: true,
            ..theme.sidebar
        };
        if measure.in_cells() {
            grid.put_str(cell, y, "+", shown, cell + 1);
            return;
        }
        // Beside the × at the row's end, a gap between them, and clear of the progress's ink
        // that ends where the owner's place begins: at the owner's edge the two read "1/3 +".
        let x = f32::from(right) - 2.05;
        let middle = y as f32 + 0.5;
        grid.hairline(Bounds::cells(x, middle, 0.55, 0.0), colour);
        grid.hairline(Bounds::cells(x + 0.27, middle - 0.18, 0.0, 0.36), colour);
    }

    /// A parent's chevron: down while its children show, turned right while they don't. It
    /// stands at `cell`, before the progress at the row's end.
    fn draw_chevron(
        &self,
        grid: &mut Grid,
        y: u16,
        folded: bool,
        cell: u16,
        (theme, measure): (&Theme, &dyn Measure),
    ) {
        // The row's words' colour, not the gutter's grey: a control the person can press.
        let colour = theme.sidebar.fg;
        let fallback = if folded { "▸" } else { "▾" };
        let shown = Style {
            fg: colour,
            painted: true,
            ..theme.sidebar
        };
        grid.put_str(cell, y, fallback, shown, cell + 1);
        if !measure.in_cells() {
            // Centred in its cell: a whole column of air either side of the ink.
            let x = f32::from(cell) + (1.0 - FOLD_MARK) / 2.0;
            grid.paint.push(Paint::Icon {
                bounds: Bounds::cells(x, y as f32 + (1.0 - FOLD_MARK) / 2.0, FOLD_MARK, FOLD_MARK),
                icon: if folded {
                    Icon::ChevronRight
                } else {
                    Icon::ChevronDown
                },
                color: colour,
            });
        }
    }

    fn draw_active(
        &self,
        grid: &mut Grid,
        area: Rect,
        y: u16,
        at: usize,
        (theme, measure): (&Theme, &dyn Measure),
    ) {
        // The wash belongs to the item's first line, which is the row above; the words here
        // are quiet under it, from the number's column: a sentence wants the room more than
        // it needs to line up with the title.
        let item = &self.items[at];
        let depth = if item.parent.is_some() { 1 } else { 0 };
        let (words_x, words_cell) = words_left(depth);
        let max_x = words_right(area, measure, None);
        let space = words_room(measure, max_x, area.x + words_cell, area.x as f32 + words_x);
        let style = Style {
            fg: theme.tab.fg,
            ..theme.sidebar
        };
        let mut active = item.active.trim().to_string();
        if !active.is_empty() && !active.ends_with(|c: char| ".!?…".contains(c)) {
            active.push('…');
        }
        let shown = crate::measures::elide(&active, space, measure);
        grid.label_at(
            area.x as f32 + words_x,
            area.x + words_cell,
            y,
            &shown,
            style,
            max_x,
            ACTIVE_SIZE,
        );
    }

    /// The fold's parts: its words, and where its chip and Clear done stand. "done" goes
    /// before Clear does when the row is too narrow for both, since the count is the point.
    /// The columns a fold's chip takes, as a press finds them.
    fn chip_span(
        &self,
        area: Rect,
        measure: &dyn Measure,
        fold: (usize, bool, bool),
    ) -> (u16, u16) {
        let parts = self.fold_parts(area, measure, fold);
        let left = if measure.in_cells() {
            f32::from(area.x + parts.cell)
        } else {
            area.x as f32 + parts.left
        };
        (left.ceil() as u16, (left + parts.wide).ceil() as u16)
    }

    fn fold_parts(
        &self,
        area: Rect,
        measure: &dyn Measure,
        (count, open, child): (usize, bool, bool),
    ) -> FoldParts {
        let verb = if open { "Hide" } else { "Show" };
        let full = format!("{verb} {count} done");
        let short = format!("{verb} {count}");
        let clear_label = if measure.in_cells() {
            CLEAR_CELLS
        } else {
            CLEAR
        };
        let chevron = if open { "▾" } else { "›" };
        let right = area.w.saturating_sub(RIGHT);
        // Clear keeps its cells, and one column's air, from the chip's room.
        let clear_cells = clear_label.chars().count() as u16;
        // A parent's fold has no Clear done: a finished sub-task under an open parent stays.
        let clear_room = if open && !child { clear_cells + 1 } else { 0 };
        // A parent's stands one level in, with its sub-tasks' words.
        let (words_left, words_cell) = words_left(u8::from(child));
        let font = cellix_render::Font {
            size: crate::measures::BUTTON_TEXT,
            ..cellix_render::Font::default()
        };
        let chip_fits = |label: &str| {
            let room = right.saturating_sub(clear_room);
            if measure.in_cells() {
                words_cell + label.chars().count() as u16 + 4 <= room
            } else {
                let wide = FOLD_ROOM + measure.width(label, font) + FOLD_GAP + FOLD_MARK + FOLD_END;
                words_left + wide <= f32::from(room)
            }
        };
        let label = if chip_fits(&full) {
            full
        } else if chip_fits(&short) {
            short
        } else {
            // Nothing else shortens; the chip is laid out at the row's whole width and the
            // Clear is left to the tip, if the row is ever this narrow.
            full
        };
        let clear = (open && !child).then_some(()).filter(|_| chip_fits(&label));
        let cells = format!(" {label} {chevron} ");
        let words = measure.width(&label, font);
        let wide = if measure.in_cells() {
            f32::from(cells.chars().count() as u16)
        } else {
            FOLD_ROOM + words + FOLD_GAP + FOLD_MARK + FOLD_END
        };
        let clear = clear.map(|_| {
            let at = right.saturating_sub(clear_cells);
            let edge = cellix_render::Font {
                size: OWNER_SIZE,
                ..cellix_render::Font::default()
            };
            (
                at,
                if measure.in_cells() {
                    f32::from(at)
                } else {
                    f32::from(right) - measure.width(clear_label, edge)
                },
                clear_label,
            )
        });
        FoldParts {
            label,
            cells,
            left: words_left,
            cell: words_cell,
            wide,
            words,
            clear,
        }
    }

    /// Draws the fold's chip with its chevron, and Clear done at the row's far end when the
    /// done items show and the row has room for both.
    fn draw_fold(
        &self,
        grid: &mut Grid,
        area: Rect,
        y: u16,
        (count, open, child): (usize, bool, bool),
        hover: Option<(u16, u16)>,
        (theme, measure): (&Theme, &dyn Measure),
    ) {
        let parts = self.fold_parts(area, measure, (count, open, child));
        let left = area.x as f32 + parts.left;
        let left_cell = area.x + parts.cell;
        let over_chip = hover.is_some_and(|(hx, hy)| {
            if measure.in_cells() {
                hy == y && hx >= left_cell && hx < left_cell + parts.wide as u16
            } else {
                hy == y && (hx as f32) >= left && (hx as f32) < left + parts.wide
            }
        });
        let quiet = theme.quiet_button(theme.sidebar.bg);
        let fill = if over_chip {
            theme.quiet_button(quiet)
        } else {
            quiet
        };
        let style = Style {
            bg: fill,
            fg: theme.text.fg,
            ..theme.sidebar
        };
        if measure.in_cells() {
            grid.button(left_cell, y, &parts.cells, "", fill, style);
        } else {
            grid.chip(left, y, parts.wide, fill);
            let under = Style {
                bg: theme.sidebar.bg,
                painted: true,
                ..style
            };
            let at = left + FOLD_ROOM;
            let end = (left + parts.wide).ceil() as u16;
            let painted = grid.painted_so_far();
            grid.label_at(
                at,
                at as u16,
                y,
                &parts.label,
                under,
                end,
                crate::measures::BUTTON_TEXT,
            );
            grid.centre_span_since(painted);
            let chevron = if open {
                Icon::ChevronDown
            } else {
                Icon::ChevronRight
            };
            grid.paint.push(Paint::Icon {
                bounds: Bounds::cells(
                    at + parts.words + FOLD_GAP,
                    y as f32 + (1.0 - FOLD_MARK) / 2.0,
                    FOLD_MARK,
                    FOLD_MARK,
                ),
                icon: chevron,
                color: theme.tab.fg,
            });
        }
        if let Some((cell, clear_left, label)) = parts.clear {
            let over_clear = hover.is_some_and(|(hx, hy)| {
                if measure.in_cells() {
                    hy == y && hx >= cell
                } else {
                    hy == y && (hx as f32) >= clear_left
                }
            });
            let look = Style {
                fg: if over_clear {
                    theme.sidebar.fg
                } else {
                    theme.tab.fg
                },
                ..theme.sidebar
            };
            let right = area.right().saturating_sub(RIGHT);
            if measure.in_cells() {
                grid.label_right(right, y, label, look, OWNER_SIZE);
            } else {
                grid.label_right_at(f32::from(right), right, y, label, look, OWNER_SIZE);
            }
        }
    }

    fn draw_mark(
        &self,
        grid: &mut Grid,
        (x, cell): (f32, u16),
        y: u16,
        at: usize,
        progress: Option<(usize, usize)>,
        (theme, measure): (&Theme, &dyn Measure),
    ) {
        let item = &self.items[at];
        match progress {
            Some((done, total)) if done == total => tick(grid, (x, cell), y, theme, measure),
            Some((done, _)) if done > 0 => {
                checkbox(grid, (x, cell), y, theme.tab.fg, "◐", theme, measure);
                if !measure.in_cells() {
                    // The line across the box that says part of the group is done.
                    let dash = Bounds::cells(x + 0.26, y as f32 + 0.5 - 0.027, 0.42, 0.054);
                    grid.panel(dash, 6, Some(theme.tab.fg), None);
                }
            }
            Some(_) => checkbox(grid, (x, cell), y, theme.gutter.fg, "☐", theme, measure),
            None => match item.state {
                State::Done => tick(grid, (x, cell), y, theme, measure),
                State::Doing => {
                    grid.spinner(x, y, MARK, theme.accent, theme.sidebar);
                }
                State::Todo => {
                    checkbox(grid, (x, cell), y, theme.gutter.fg, "☐", theme, measure);
                }
            },
        }
    }

    /// How far a parent has got: its children done of them all, at the right of its row.
    fn draw_progress(
        &self,
        grid: &mut Grid,
        (right, y): (u16, u16),
        (done, total): (usize, usize),
        (theme, measure): (&Theme, &dyn Measure),
    ) {
        let text = format!("{done}/{total}");
        let style = Style {
            fg: theme.gutter.fg,
            ..theme.sidebar
        };
        // Where there are pictures it stands three columns before the owner, its ink ending
        // there; on cells it takes the row's end, since the owner goes to the tip there.
        let at = if measure.in_cells() {
            right
        } else {
            right.saturating_sub(OWNER)
        };
        grid.label_right_at(at as f32, at, y, &text, style, PROGRESS_SIZE);
    }

    /// The owner at a row's end: who it is, marked rather than named where room is short.
    /// On cells a parent's progress takes that place, and the tip names the owner.
    fn draw_owner(
        &self,
        grid: &mut Grid,
        (right, y): (u16, u16),
        at: usize,
        progress: Option<(usize, usize)>,
        (theme, measure): (&Theme, &dyn Measure),
    ) {
        if measure.in_cells() && progress.is_some() {
            return;
        }
        let item = &self.items[at];
        if item.owner == store::YOU {
            let style = Style {
                fg: theme.gutter.fg,
                ..theme.sidebar
            };
            grid.label_right_at(right as f32, right, y, store::YOU, style, OWNER_SIZE);
            return;
        }
        let icon = crate::icons::program_icon(&item.owner, false, false);
        let colour = crate::icons::icon_colour(icon, theme);
        let initial = crate::icons::initial(icon, &item.owner);
        let mut buffer = [0; 4];
        let fallback = match initial {
            Some(letter) => &*letter.encode_utf8(&mut buffer),
            None => crate::icons::fallback(icon),
        };
        let shown = Style {
            fg: colour,
            painted: initial.is_none(),
            ..theme.sidebar
        };
        if measure.in_cells() {
            grid.put_str(right.saturating_sub(1), y, fallback, shown, right);
        } else {
            // Its ink ends where the owner's does, one column clear of the sidebar's edge.
            let x = f32::from(right) - 16.0 / CELL;
            crate::icons::paint_program_mark(
                grid,
                Bounds::cells(x, y as f32 + (1.0 - MARK) / 2.0, 1.0, MARK),
                (icon, colour, initial),
                theme.sidebar.bg,
            );
        }
    }
}

/// The title and owner shown beside a task in Open a To-do.
pub fn picker_words(item: &Item) -> (String, String) {
    let owner = if item.owner.is_empty() || item.owner == store::YOU {
        "you".to_string()
    } else {
        item.owner.clone()
    };
    (
        format!("{} · {}", number_label(item.number), item.text),
        owner,
    )
}

/// A number as the list says it: `#12`.
pub fn number_label(number: u64) -> String {
    format!("#{number}")
}

/// A priority's colour: urgent the error's red and high the warning's amber, which say it
/// clearly, medium and low the quiet words' grey; none has no mark.
pub fn priority_colour(priority: Priority, theme: &Theme) -> Rgb {
    match priority {
        Priority::Urgent => theme.error,
        Priority::High => theme.warning(),
        Priority::Medium | Priority::Low | Priority::None => theme.tab.fg,
    }
}

/// A priority's glyph on cells: urgent's `!`, and a block as tall as the bars lit for the
/// rest.
fn priority_glyph(priority: Priority) -> &'static str {
    match priority {
        Priority::Urgent => "!",
        Priority::High => "▆",
        Priority::Medium => "▄",
        Priority::Low => "▂",
        Priority::None => " ",
    }
}

/// A priority's mark, Cellix's own in the line icons' style, its shape and its colour both
/// saying it: for urgent a filled square with an `!` cut out, for the rest three bars
/// rising, as many lit as the priority is high, the others faint. `(x, cell, y)` is its
/// left edge where there are pictures, its cell, and its row; `ground` the row's colours.
pub fn priority_mark(
    grid: &mut Grid,
    (x, cell, y): (f32, u16, u16),
    priority: Priority,
    (theme, measure): (&Theme, &dyn Measure),
    ground: Style,
) {
    if priority.is_none() {
        return;
    }
    let colour = priority_colour(priority, theme);
    let shown = Style {
        fg: colour,
        bold: priority == Priority::Urgent,
        painted: true,
        ..ground
    };
    grid.put_str(cell, y, priority_glyph(priority), shown, cell + 1);
    if measure.in_cells() {
        return;
    }
    let top = y as f32 + (1.0 - MARK) / 2.0;
    if priority == Priority::Urgent {
        let square = Bounds::cells(x, top, PRIORITY_MARK, MARK);
        grid.panel(square, 8, Some(colour), None);
        // The `!`, cut out of it in the row's own colour: a stroke and a dot.
        let middle = x + PRIORITY_MARK / 2.0;
        let stroke = 0.13;
        let line = Bounds::cells(middle - stroke / 2.0, top + MARK * 0.2, stroke, MARK * 0.42);
        grid.panel(line, 3, Some(ground.bg), None);
        let dot = Bounds::cells(middle - stroke / 2.0, top + MARK * 0.7, stroke, MARK * 0.12);
        grid.panel(dot, 3, Some(ground.bg), None);
        return;
    }
    let lit = match priority {
        Priority::High => 3,
        Priority::Medium => 2,
        _ => 1,
    };
    let faint = crate::theme::mix(ground.bg, colour, BAR_UNLIT);
    for bar in 0..3u8 {
        // Bottoms together, each a third taller than the one before it.
        let tall = MARK * (0.45 + 0.275 * f32::from(bar));
        let left = x + f32::from(bar) * (BAR_WIDE + BAR_GAP);
        let bounds = Bounds::cells(left, top + MARK - tall, BAR_WIDE, tall);
        let fill = if bar < lit { colour } else { faint };
        grid.panel(bounds, 3, Some(fill), None);
    }
}

/// A mark's left edge, in columns and in cells, for an item at `depth`.
fn mark_left(area: Rect, depth: u8) -> (f32, u16) {
    let columns = f32::from(depth) * f32::from(INDENT);
    (
        area.x as f32 + MARK_LEFT + columns,
        area.x + MARK_CELL + u16::from(depth) * INDENT,
    )
}

/// Where an item's words start, in columns from the sidebar's edge and in its cells.
fn words_left(depth: u8) -> (f32, u16) {
    if depth == 0 {
        (WORDS_LEFT, WORDS_CELL)
    } else {
        (CHILD_WORDS_LEFT, WORDS_CELL + INDENT)
    }
}

/// The furthest column an item's words may reach: before the owner, or before a parent's
/// fold mark and progress, with a column's air.
fn words_right(area: Rect, measure: &dyn Measure, progress: Option<(usize, usize)>) -> u16 {
    if let Some(progress) = progress {
        return fold_mark(area, measure, progress).1;
    }
    let right = area.right().saturating_sub(RIGHT + OWNER);
    if measure.in_cells() {
        right.saturating_sub(1)
    } else {
        right
    }
}

/// Where a parent's fold mark stands: the cell just before the progress's letters at the
/// row's end, and the furthest column its words may reach, a column of air before it.
fn fold_mark(area: Rect, measure: &dyn Measure, (done, total): (usize, usize)) -> (u16, u16) {
    let text = format!("{done}/{total}");
    let at = if measure.in_cells() {
        area.right().saturating_sub(RIGHT)
    } else {
        area.right().saturating_sub(RIGHT + OWNER)
    };
    let cell = at
        .saturating_sub(text.chars().count() as u16 + FOLD_LEAD)
        .max(area.x);
    (cell, cell.saturating_sub(1))
}

/// How many columns there are for words from `x_px` (or cell `x`) to `max_x`.
fn words_room(measure: &dyn Measure, max_x: u16, x: u16, x_px: f32) -> f32 {
    let from = if measure.in_cells() {
        f32::from(x)
    } else {
        x_px
    };
    (f32::from(max_x) - from).max(1.0)
}

/// The box to tick, one column wide: a rounded outline on pictures and `fallback` on cells.
fn checkbox(
    grid: &mut Grid,
    (x, cell): (f32, u16),
    y: u16,
    colour: Rgb,
    fallback: &str,
    theme: &Theme,
    measure: &dyn Measure,
) {
    let shown = Style {
        fg: colour,
        painted: true,
        ..theme.sidebar
    };
    grid.put_str(cell, y, fallback, shown, cell + 1);
    if !measure.in_cells() {
        // The canvas's box: 16 px square in a 17 px column, its corners round as the icons'.
        let box_ = Bounds::cells(x, y as f32 + (1.0 - MARK) / 2.0, 16.0 / CELL, MARK);
        grid.panel(box_, 8, None, Some(colour));
    }
}

/// The tick that says a to-do is done: a check, with no box round it.
fn tick(grid: &mut Grid, (x, cell): (f32, u16), y: u16, theme: &Theme, measure: &dyn Measure) {
    let colour = theme.git_added;
    let shown = Style {
        fg: colour,
        painted: true,
        ..theme.sidebar
    };
    grid.put_str(cell, y, "☑", shown, cell + 1);
    if !measure.in_cells() {
        grid.paint.push(Paint::Icon {
            bounds: Bounds::cells(x, y as f32 + (1.0 - MARK) / 2.0, 1.0, MARK),
            icon: Icon::Check,
            color: colour,
        });
    }
}

/// The line from a parent's marks down and across to a child's: a corner on cells, and two
/// hairlines with a rounded ell where there are pictures.
fn draw_elbow(
    grid: &mut Grid,
    area: Rect,
    y: u16,
    (mark_x, last): (f32, bool),
    (theme, measure): (&Theme, &dyn Measure),
) {
    let line = crate::theme::mix(theme.sidebar.fg, theme.sidebar.bg, ELBOW_SHARE);
    if measure.in_cells() {
        let corner = if last { "╰" } else { "├" };
        let style = Style {
            fg: line,
            ..theme.sidebar
        };
        grid.put_str(area.x + MARK_CELL, y, corner, style, area.right());
        return;
    }
    let x = area.x as f32 + MARK_LEFT;
    let down = if last {
        0.5 + ELBOW_TOP
    } else {
        1.0 + ELBOW_TOP
    };
    grid.hairline(Bounds::cells(x, y as f32 - ELBOW_TOP, 0.0, down), line);
    let across = mark_x - 0.02 - x;
    if across > 0.0 {
        grid.hairline(Bounds::cells(x, y as f32 + 0.5, across, 0.0), line);
    }
}

#[cfg(test)]
mod tests {
    use cellix_render::{CellMeasure, Grid, Style};
    use cellix_wire::review::todos::{Item, Priority, State};

    use super::View;
    use crate::theme::Theme;

    fn item(number: u64, text: &str, state: State, parent: Option<&str>) -> Item {
        Item {
            id: format!("t{number}"),
            number,
            kept: true,
            text: text.into(),
            active: String::new(),
            state,
            effective: state,
            owner: "you".into(),
            source: "you".into(),
            parent: parent.map(Into::into),
            description: String::new(),
            comment: None,
            priority: Priority::None,
            at: number,
        }
    }

    /// The list draws from the items it was given, with no log to read: what lets a client
    /// that only holds the values, as a state window does, draw it as the app does (#115).
    #[test]
    fn a_todo_list_draws_from_what_it_was_given() {
        let mut doing = item(3, "Test the refunds", State::Doing, Some("t1"));
        doing.active = "Running the tests".into();
        let view = View {
            items: vec![
                item(1, "Ship refunds", State::Todo, None),
                item(2, "Write the route", State::Done, Some("t1")),
                doing,
                item(4, "Fix the docs", State::Todo, None),
            ],
            ..View::default()
        };
        let mut grid = Grid::new(48, 20, Style::default());
        let area = grid.area();
        view.draw(&mut grid, area, None, (&Theme::named(None), &CellMeasure));
        let shown: String = (0..grid.height())
            .map(|y| {
                let row: String = (0..grid.width())
                    .map(|x| grid.cell(x, y).symbol.to_string())
                    .collect();
                row + "\n"
            })
            .collect();
        for words in [
            "TO-DOS",
            "Ship refunds",
            "Test the refunds",
            "Running the tests",
            "Fix the docs",
        ] {
            assert!(shown.contains(words), "{words:?} missing from\n{shown}");
        }
    }
}
