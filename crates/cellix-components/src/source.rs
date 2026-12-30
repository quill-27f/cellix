//! Source Control in the sidebar: what's staged, what isn't, and a message to commit it with.
//! Review is for reading what changed. This is for deciding what goes in.

pub use crate::graph::Graph;
use cellix_render::{Bounds, Font, Grid, Icon, Measure, Rect, Style};
use cellix_wire::source::{Entry, Operation, Remote, Stash, Underway};
use std::path::{Path, PathBuf};

use crate::look::Look;
use crate::tree;

use crate::field::TextBox;
use crate::icons::file_color;
use crate::theme::Theme;
use crate::threads::wrap_spans;
use cellix_input::Command;

/// Below this width the status holds the count and the panel carries the advice.
pub(crate) const ADVICE_IN_PANEL_BELOW: u16 = 114;
const SIDE: u16 = 2;
/// Rows of the message box.
const MESSAGE_ROWS: u16 = 3;
/// Where a row's marks stand, from the panel's right edge.
const LETTER_FROM_RIGHT: u16 = 3;
pub const STAGE_FROM_RIGHT: u16 = 5;
pub const DISCARD_FROM_RIGHT: u16 = 7;
/// Columns from a row's icon to its name.
const NAME_FROM_ICON: u16 = 3;
/// Cells between a file's name and its folder.
const FOLDER_GAP: f32 = 0.8;
/// The most columns Abort's button takes: its words and a button's room.
const ABORT_WIDTH: u16 = 7;
/// How far the message box stands past its rows, so its text has air above it.
const BOX_ROOM: f32 = 0.12;
/// Where the ⋯ button stands in the title row, from the panel's right edge.
pub const MORE_FROM_RIGHT: u16 = 4;
/// The sidebar's title.
const TITLE: &str = "Source Control";

/// The title row up to a column before the menu's button: the room the title and the
/// branch's picker share.
fn title_room(row: Rect) -> Rect {
    let more = row.right().saturating_sub(MORE_FROM_RIGHT);
    Rect::new(row.x, row.y, more.saturating_sub(row.x), 1)
}

/// Whether column `x` of the title row, `area`'s first, is on the branch's picker.
pub fn on_branch(area: Rect, branch: Option<&str>, x: f32, measure: &dyn Measure) -> bool {
    let row = Rect::new(area.x, area.y, area.w, 1);
    tree::label_header(title_room(row), TITLE, branch, measure).on_branch(x)
}
/// The button beside Commit that has an agent review what Commit or Push would take.
pub const REVIEW: &str = "Review";
/// A stash row's actions on hover, each a word, from the right.
const STASH_ACTIONS: [(&str, StashAction); 3] = [
    ("Drop", StashAction::Drop),
    ("Pop", StashAction::Pop),
    ("Apply", StashAction::Apply),
];

/// What a click in the panel lands on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Hit {
    Message,
    Commit,
    Sync,
    /// Has an agent review what Commit or Push would take, before either.
    Review,
    StageAll,
    UnstageAll,
    Open(PathBuf),
    /// A file whose name can't be handed to git, which only says so.
    Unnameable,
    /// Each with all the names its change is of: two for a rename.
    Stage(Vec<PathBuf>),
    Unstage(Vec<PathBuf>),
    Discard(Box<Entry>),
    /// The ⋯ in the title row, which opens the panel's menu.
    More,
    /// Gives up the merge, rebase, cherry-pick or revert under way.
    Abort,
    /// A file with conflicts, to open in the editor.
    OpenConflict(PathBuf),
    /// Stages a file whose conflicts are all settled.
    Resolve(PathBuf),
    /// Opens or closes the list of stashes.
    ToggleStashes,
    /// What a stash holds, by its commit.
    ShowStash(String),
    Stash(StashAction, String),
    /// Opens or closes the graph.
    ToggleGraph,
    /// A commit in the graph, which opens to its files, or closes.
    OpenCommit(usize),
    /// A file a commit changed: the commit, and the file.
    CommitFile(usize, PathBuf),
}

/// What a stash row's words do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StashAction {
    Apply,
    Pop,
    Drop,
}

/// The groups files are listed in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Group {
    /// Both sides changed them and git couldn't merge them.
    Merge,
    Staged,
    Changes,
}

/// One row of the panel.
#[derive(Clone, Debug, PartialEq)]
enum Line {
    Title,
    Message(u16),
    Gap,
    Buttons,
    /// A merge or rebase stopped for conflicts, with Abort.
    Underway,
    Heading(Group, usize),
    Change(usize, Group),
    Clean,
    Omitted(String),
    Advice,
    StashHeading(usize),
    Stash(usize),
    GraphHeading,
    Commit(usize),
    /// A file the open commit changed, by its place in that commit's files.
    CommitFile(usize, usize),
}

/// Room a spinner takes before a button's words, with the air after it, in cells.
const SPIN_ROOM: f32 = 1.6;

#[derive(Clone, Default)]
pub struct Source {
    pub entries: Vec<Entry>,
    pub(crate) too_large: Option<usize>,
    pub(crate) can_finish: bool,
    staged_omitted: Option<usize>,
    /// The commit's message, with its caret or selection.
    pub message: TextBox,
    pub focused: bool,
    pub remote: Remote,
    /// Pushing or pulling, as what to say while it does.
    pub busy: Option<&'static str>,
    /// The file whose changes are showing beside the panel.
    pub shown: Option<PathBuf>,
    /// A merge, rebase, cherry-pick or revert waiting to be finished.
    pub underway: Option<Underway>,
    pub stashes: Vec<Stash>,
    /// Files listed as conflicted that no longer hold a conflict, ready to be marked resolved.
    pub settled: Vec<PathBuf>,
    /// Whether the stashes are listed or folded away.
    pub stashes_folded: bool,
    /// The repository's commits, drawn as a graph under everything else.
    pub graph: Graph,
    pub graph_folded: bool,
    /// Asked to show the graph before its commits were read: done once they are.
    pub graph_wanted: bool,
    /// Last drawn viewport. Both frame and state draws take &self.
    height: std::cell::Cell<u16>,
    top: std::cell::Cell<usize>,
}

impl Source {
    /// The identity of the row under a control, never its displayed (possibly
    /// clipped or lossy) name. The server resolves it against this revision.
    pub(crate) fn indices(&self, area: Rect, y: u16) -> Option<usize> {
        let lines = self.lines();
        match lines.get(self.line_at(&lines, usize::from(y.checked_sub(area.y)?)))? {
            Line::Change(i, _) | Line::Stash(i) | Line::CommitFile(_, i) => Some(*i),
            _ => None,
        }
    }

    pub(crate) fn offset(&self) -> usize {
        self.top.get()
    }

    /// Keep a file, stash or commit at the same place across a new read.
    /// This list has no automatic tail following.
    pub(crate) fn replace_list(&mut self, list: cellix_wire::source::List) {
        let before = self.lines();
        let at = Self::pinned(&before) + self.offset();
        let old = std::mem::take(self);
        *self = Self {
            entries: list.entries,
            too_large: list.too_large,
            remote: list.remote,
            settled: list.settled,
            underway: list.underway,
            stashes: list.stashes,
            can_finish: list.can_finish,
            staged_omitted: list.staged_omitted,
            graph: Graph::new(list.commits),
            busy: list.busy.as_deref().and_then(|b| {
                ["Pushing…", "Pulling…", "Syncing…", "Publishing…"]
                    .into_iter()
                    .find(|s| *s == b)
            }),
            stashes_folded: old.stashes_folded,
            graph_folded: old.graph_folded,
            graph_wanted: old.graph_wanted,
            height: old.height.clone(),
            focused: old.focused,
            message: old.message,
            ..Self::default()
        };
        self.graph.open = list.open;
        let now = self.lines();
        let pinned = Self::pinned(&now);
        self.scroll_to(&now, old.top.get());
        if self.graph_wanted {
            self.show_graph();
        } else if old.top.get() > 0
            && let Some(anchor) = before.get(at)
        {
            let same = |line: &Line| match (anchor, line) {
                (Line::Change(i, a), Line::Change(j, b)) => {
                    a == b && old.entries[*i].path == self.entries[*j].path
                }
                (Line::Commit(i), Line::Commit(j)) => {
                    old.graph.commits[*i].hash == self.graph.commits[*j].hash
                }
                (Line::Stash(i), Line::Stash(j)) => old.stashes[*i].hash == self.stashes[*j].hash,
                (Line::CommitFile(i, a), Line::CommitFile(j, b)) => {
                    a == b && old.graph.commits[*i].hash == self.graph.commits[*j].hash
                }
                (Line::Heading(a, _), Line::Heading(b, _)) => a == b,
                (Line::GraphHeading, Line::GraphHeading)
                | (Line::StashHeading(_), Line::StashHeading(_)) => true,
                _ => false,
            };
            if let Some(top) = now[pinned..].iter().position(same) {
                self.scroll_to(&now, top);
            }
        }
    }

    /// Files that still hold conflicts.
    pub fn conflicted(&self) -> Vec<PathBuf> {
        let conflicted = self.entries.iter().filter(|e| e.is_conflicted());
        conflicted.map(|e| e.path.clone()).collect()
    }

    pub fn staged(&self) -> Vec<PathBuf> {
        let staged = self.entries.iter().filter(|e| e.is_staged());
        staged.map(|e| e.path.clone()).collect()
    }

    /// What's staged and can be taken back out, both names of a rename.
    pub fn unstageable(&self) -> Vec<PathBuf> {
        let staged = self.entries.iter().filter(|e| e.is_staged());
        staged.flat_map(|e| e.files(true)).collect()
    }

    /// What isn't staged and can be.
    pub fn unstaged(&self) -> Vec<PathBuf> {
        let open = self.entries.iter().filter(|e| e.is_unstaged());
        open.flat_map(|e| e.files(false)).collect()
    }

    fn scroll_to(&self, lines: &[Line], top: usize) {
        let pinned = Self::pinned(lines);
        let visible = usize::from(self.height.get()).saturating_sub(pinned).max(1);
        self.top
            .set(top.min(lines.len().saturating_sub(pinned + visible)));
    }

    pub fn scroll_by(&mut self, delta: isize) {
        self.scroll_to(&self.lines(), self.offset().saturating_add_signed(delta));
    }

    fn lines(&self) -> Vec<Line> {
        let mut lines = vec![Line::Title, Line::Gap, Line::Message(0)];
        lines.extend((1..MESSAGE_ROWS).map(Line::Message));
        // What's under way comes before the button that finishes it, so it's read first.
        if self.underway.is_some() {
            lines.extend([Line::Gap, Line::Underway]);
        }
        lines.extend([Line::Gap, Line::Buttons, Line::Gap]);
        let list = |lines: &mut Vec<Line>, group: Group| {
            let matching = |entry: &&Entry| match group {
                Group::Merge => entry.is_conflicted(),
                Group::Staged => entry.is_staged(),
                Group::Changes => entry.is_unstaged(),
            };
            let count = self.entries.iter().filter(matching).count();
            if count == 0 {
                return;
            }
            lines.push(Line::Heading(group, count));
            let rows = self.entries.iter().enumerate();
            let rows = rows.filter(|(_, entry)| matching(entry));
            lines.extend(rows.map(|(index, _)| Line::Change(index, group)));
            lines.push(Line::Gap);
        };
        if let Some(count) = self.staged_omitted {
            let mut number = count.to_string();
            for at in (1..number.len()).rev().skip(2).step_by(3) {
                number.insert(at, ',');
            }
            let files = if count == 1 { "file" } else { "files" };
            lines.extend([
                Line::Omitted(format!("{number} {files} staged,")),
                Line::Omitted("too many to list.".into()),
                Line::Omitted("Review shows them.".into()),
            ]);
        } else if self.too_large.is_some() {
            lines.extend([Line::Clean, Line::Advice]);
        } else if self.entries.is_empty() {
            lines.extend([Line::Clean, Line::Gap]);
        }
        list(&mut lines, Group::Merge);
        list(&mut lines, Group::Staged);
        list(&mut lines, Group::Changes);
        if !self.stashes.is_empty() {
            lines.push(Line::StashHeading(self.stashes.len()));
            if !self.stashes_folded {
                lines.extend((0..self.stashes.len()).map(Line::Stash));
            }
            lines.push(Line::Gap);
        }
        if !self.graph.commits.is_empty() {
            lines.push(Line::GraphHeading);
            if !self.graph_folded {
                for index in 0..self.graph.commits.len() {
                    lines.push(Line::Commit(index));
                    if self.graph.is_open(index)
                        && let Some((_, files)) = &self.graph.open
                    {
                        lines.extend((0..files.len()).map(|f| Line::CommitFile(index, f)));
                    }
                }
            }
        }
        lines
    }

    /// How many lines at the top stay put while the lists under them scroll: the title, the
    /// commit box, its buttons and what's under way. A wheel never takes the box out of
    /// reach, nor leaves it half drawn.
    fn pinned(lines: &[Line]) -> usize {
        let fixed = |line: &Line| {
            matches!(
                line,
                Line::Title | Line::Gap | Line::Message(_) | Line::Buttons | Line::Underway
            )
        };
        lines.iter().position(|l| !fixed(l)).unwrap_or(lines.len())
    }

    /// The line shown at `row` of the panel, counting the pinned ones.
    fn line_at(&self, lines: &[Line], row: usize) -> usize {
        let pinned = Self::pinned(lines);
        if row < pinned {
            row
        } else {
            row + self.offset()
        }
    }

    /// Open the graph and bring its heading as near the top as the list allows.
    pub fn show_graph(&mut self) {
        self.graph_folded = false;
        let lines = self.lines();
        let at = lines.iter().position(|l| *l == Line::GraphHeading);
        self.graph_wanted = at.is_none();
        if let Some(at) = at {
            // Just under what stays put.
            self.scroll_to(&lines, at.saturating_sub(Self::pinned(&lines)));
        }
    }

    /// Whether Review stands beside Commit: there's something Commit or Push would take, and
    /// no merge or rebase is under way.
    pub fn reviewable(&self) -> bool {
        self.too_large.is_some()
            || self.underway.is_none()
                && (!self.entries.is_empty()
                    || self.remote.counts.is_some_and(|(ahead, _)| ahead > 0))
    }

    /// Where Commit, Review and Sync stand on their row: Commit from the panel's text edge,
    /// then Review and Sync each a button's gap on, where there's room for them.
    fn all_buttons(
        &self,
        area: Rect,
        y: u16,
        measure: &dyn Measure,
    ) -> (Rect, Option<Rect>, Option<Rect>) {
        let left = area.x + SIDE;
        let width = area.w.saturating_sub(SIDE * 2);
        // Each as wide as its words with a button's room.
        let wide = |label: &str| {
            let cells = crate::measures::button_cells(label, measure);
            (cells.chars().count() as u16).min(width)
        };
        let commit = Rect::new(left, y, wide(self.commit_label()), 1);
        let mut end = commit.right();
        let review = self.reviewable().then(|| {
            let x = end + crate::measures::BUTTON_GAP;
            Rect::new(x, y, wide(REVIEW), 1)
        });
        // Keep the only Push/Pull control reachable in a narrow sidebar.
        let review = review.filter(|r| {
            let reserve = self
                .sync_label()
                .map_or(0, |label| wide(&label) + crate::measures::BUTTON_GAP);
            r.right() + reserve <= left + width
        });
        if let Some(review) = review {
            end = review.right();
        }
        let sync = self.sync_label().and_then(|label| {
            let x = end + crate::measures::BUTTON_GAP;
            // Room for the spinner beside its words while it pushes or pulls.
            let w = wide(&label) + if self.busy.is_some() { 2 } else { 0 };
            (x + w <= left + width).then(|| Rect::new(x, y, w, 1))
        });
        (commit, review, sync)
    }

    fn commit_label(&self) -> &'static str {
        match self.underway.as_ref().map(|u| u.operation) {
            Some(Operation::Merge) => return "Commit Merge",
            Some(Operation::Rebase) => return "Continue Rebase",
            Some(Operation::CherryPick) => return "Continue Cherry-Pick",
            Some(Operation::Revert) => return "Continue Revert",
            None => {}
        }
        if self.too_large.is_none() && self.staged().is_empty() && !self.entries.is_empty() {
            "Commit All"
        } else {
            "Commit"
        }
    }

    /// What the button beside Commit says, if there's anything to do with the remote.
    /// While it pushes or pulls, a spinner stands before these words, in the room that
    /// `SPIN_ROOM` keeps.
    pub fn sync_label(&self) -> Option<String> {
        if let Some(busy) = self.busy {
            return Some(busy.to_string());
        }
        match self.remote.counts {
            Some((0, 0)) => None,
            Some((ahead, 0)) => Some(format!("Push {ahead}")),
            Some((0, behind)) => Some(format!("Pull {behind}")),
            Some(_) => Some("Sync".to_string()),
            None if self.remote.can_publish => Some("Publish".to_string()),
            None => None,
        }
    }

    pub fn hit(&self, area: Rect, (x, y): (u16, u16), measure: &dyn Measure) -> Option<Hit> {
        // The title row stays put while the rest scrolls under it.
        let offset = y.checked_sub(area.y)? as usize;
        let lines = self.lines();
        let row = self.line_at(&lines, offset);
        let line = lines.into_iter().nth(row)?;
        let right = area.right();
        match line {
            Line::Title => {
                let more = right.saturating_sub(MORE_FROM_RIGHT);
                (self.too_large.is_none() && x >= more && x < more + 2).then_some(Hit::More)
            }
            Line::Underway => {
                // As wide as the button gets, in cells or measured: what it's about is cut
                // two columns short of it, so a column either way takes nothing else.
                let abort = right.saturating_sub(SIDE + ABORT_WIDTH);
                (x >= abort).then_some(Hit::Abort)
            }
            Line::StashHeading(_) => Some(Hit::ToggleStashes),
            Line::GraphHeading => Some(Hit::ToggleGraph),
            Line::Commit(index) => Some(Hit::OpenCommit(index)),
            Line::CommitFile(index, file) => {
                let (_, files) = self.graph.open.as_ref()?;
                Some(Hit::CommitFile(index, files.get(file)?.path.clone()))
            }
            Line::Stash(index) => {
                let stash = self.stashes.get(index)?;
                let mut end = right.saturating_sub(SIDE);
                for (word, action) in STASH_ACTIONS {
                    let start = end.saturating_sub(word.len() as u16);
                    if x >= start && x < end {
                        return Some(Hit::Stash(action, stash.hash.clone()));
                    }
                    end = start.saturating_sub(1);
                }
                Some(Hit::ShowStash(stash.hash.clone()))
            }
            Line::Message(_) => Some(Hit::Message),
            Line::Buttons => {
                let (commit, review, sync) = self.all_buttons(area, y, measure);
                if sync.is_some_and(|b| b.contains(x, y)) {
                    return Some(Hit::Sync);
                }
                if review.is_some_and(|b| b.contains(x, y)) {
                    return Some(Hit::Review);
                }
                commit.contains(x, y).then_some(Hit::Commit)
            }
            Line::Heading(Group::Merge, _) => None,
            Line::Heading(group, _) => {
                let on_action = x + STAGE_FROM_RIGHT + 1 >= right;
                on_action.then_some(if group == Group::Staged {
                    Hit::UnstageAll
                } else {
                    Hit::StageAll
                })
            }
            Line::Change(index, _) if !self.entries.get(index)?.carried => Some(Hit::Unnameable),
            Line::Change(index, Group::Merge) => {
                let entry = self.entries.get(index)?;
                let path = entry.path.clone();
                let stage = right.saturating_sub(STAGE_FROM_RIGHT);
                let on_stage = x == stage || x == stage + 1;
                if on_stage && self.settled.contains(&path) {
                    return Some(Hit::Resolve(path));
                }
                Some(Hit::OpenConflict(path))
            }
            Line::Change(index, group) => {
                let staged = group == Group::Staged;
                let entry = self.entries.get(index)?;
                let path = entry.path.clone();
                let stage = right.saturating_sub(STAGE_FROM_RIGHT);
                let discard = right.saturating_sub(DISCARD_FROM_RIGHT);
                if x == stage || x == stage + 1 {
                    return Some(if staged {
                        Hit::Unstage(entry.files(true))
                    } else {
                        Hit::Stage(entry.files(false))
                    });
                }
                if !staged && (x == discard || x == discard + 1) {
                    return Some(Hit::Discard(Box::new(entry.clone())));
                }
                Some(Hit::Open(path))
            }
            _ => None,
        }
    }

    pub fn draw(
        &self,
        grid: &mut Grid,
        area: Rect,
        branch: Option<&str>,
        (hover, desktop): (Option<(u16, u16)>, bool),
        measure: &dyn Measure,
        theme: &Theme,
    ) {
        grid.fill(area, theme.sidebar);
        let quiet = Style {
            fg: theme.gutter.fg,
            ..theme.sidebar
        };
        let left = area.x + SIDE;
        let right = area.right();
        let lines = self.lines();
        let pinned = Self::pinned(&lines);
        // Resizing, folding or a fresh frame read may shorten the list.
        self.height.set(area.h);
        self.scroll_to(&lines, self.offset());
        let rest = lines.iter().skip(pinned + self.offset());
        let shown = lines.iter().take(pinned).chain(rest);
        for (row, line) in shown.take(area.h as usize).enumerate() {
            let y = area.y + row as u16;
            let whole = Rect::new(area.x, y, area.w, 1);
            let hovered = hover.is_some_and(|h| whole.contains(h.0, h.1));
            // The same band covers icons, labels and empty cells. Ref chips
            // mix their own wash over this background.
            let mut band = None;
            let mut mark = |grid: &mut Grid, tone| {
                if measure.in_cells() {
                    band = Some(tone);
                } else {
                    let wash = crate::measures::band(whole, 0.0, 0.06, measure);
                    grid.panel(wash, 14, Some(tone), None);
                }
            };
            match line {
                Line::Title => {
                    // The title and the branch's picker as the Explorer has them: the mark,
                    // the name and the chevron the same gap after the title (to-do 155), in
                    // the room left of the menu's button.
                    let look = Look { theme, measure };
                    let heading = title_room(whole);
                    // Its title stays whole, and the branch has what's left (to-do 155's review).
                    let header = tree::label_header(heading, TITLE, branch, measure);
                    tree::draw_laid_header(look, heading, &header, (hover, desktop), grid);
                    if self.too_large.is_some() {
                        continue;
                    }
                    let more = right.saturating_sub(MORE_FROM_RIGHT);
                    let on_more =
                        hover.is_some_and(|h| h.1 == y && (more..more + 2).contains(&h.0));
                    if on_more {
                        let chip = Bounds::cells(more as f32 - 0.2, y as f32 + 0.06, 2.4, 0.88);
                        grid.panel(chip, 30, Some(theme.row_hover), None);
                    }
                    grid.glyph(more as f32, y, Icon::More, quiet.fg, "⋯", quiet);
                }
                Line::Underway => self.draw_underway(grid, area, y, hover, (measure, theme)),
                Line::StashHeading(count) => {
                    let number = count.to_string();
                    crate::sidebar::section_heading(
                        grid,
                        (left + 1, right.saturating_sub(SIDE), y),
                        ("STASHES", Some((&number, quiet.fg))),
                        Some(self.stashes_folded),
                        theme,
                    );
                }
                Line::GraphHeading => {
                    crate::sidebar::section_heading(
                        grid,
                        (left + 1, right, y),
                        ("GRAPH", None),
                        Some(self.graph_folded),
                        theme,
                    );
                }
                Line::Commit(index) => {
                    let open = self.graph.is_open(*index);
                    let mut ground = theme.sidebar.bg;
                    if hovered || open {
                        let tone = if open {
                            theme.row_active
                        } else {
                            theme.row_hover
                        };
                        mark(grid, tone);
                        ground = tone;
                    }
                    let row = Rect::new(left, y, right.saturating_sub(left + SIDE), 1);
                    let place = (*index, row, now());
                    crate::graph::draw_commit(
                        grid,
                        &self.graph,
                        place,
                        measure,
                        theme,
                        (theme.sidebar, ground),
                    );
                }
                Line::CommitFile(index, file) => {
                    if let Some(lanes) = self.graph.rows.get(*index) {
                        let style = theme.sidebar;
                        crate::graph::draw_through(
                            grid,
                            (left, y),
                            &lanes.below,
                            crate::graph::lane_width(measure),
                            theme,
                            style,
                        );
                    }
                    let Some((_, files)) = &self.graph.open else {
                        continue;
                    };
                    let Some(change) = files.get(*file) else {
                        continue;
                    };
                    let showing = self.shown.as_ref() == Some(&change.path);
                    if hovered || showing {
                        let tone = if showing {
                            theme.row_active
                        } else {
                            theme.row_hover
                        };
                        mark(grid, tone);
                    }
                    let indent = left + self.graph.text_from(measure);
                    self.draw_file(
                        grid,
                        (indent, right, y),
                        &change.path,
                        change.status,
                        (measure, theme),
                    );
                }
                Line::Stash(index) => {
                    if let Some(stash) = self.stashes.get(*index) {
                        if hovered {
                            mark(grid, theme.row_hover);
                        }
                        self.draw_stash(grid, (area, y), stash, hover, (measure, theme));
                    }
                }
                Line::Message(0) => self.draw_message(grid, area, y, measure, theme),
                Line::Message(_) | Line::Gap => {}
                Line::Buttons => {
                    self.draw_buttons(grid, (area, y), hover, measure, theme);
                }
                Line::Advice => {
                    if grid.width() < ADVICE_IN_PANEL_BELOW {
                        grid.label(left, y, "Use .gitignore or Git.", quiet, right);
                    }
                }
                Line::Omitted(text) => {
                    grid.label(left, y, text, quiet, right);
                }
                Line::Clean => {
                    let text = match self.too_large {
                        Some(_) if self.entries.iter().any(Entry::is_conflicted) => {
                            "Only conflicts shown"
                        }
                        Some(_) if self.can_finish && self.entries.is_empty() => {
                            "No staged changes"
                        }
                        Some(_) if self.entries.is_empty() => "Too many changes",
                        Some(_) => "Only staged files shown",
                        None => "No changes",
                    };
                    grid.label(left, y, text, quiet, right);
                }
                Line::Heading(group, count) => {
                    let name = match group {
                        Group::Merge => "MERGE CHANGES",
                        Group::Staged => "STAGED CHANGES",
                        Group::Changes => "CHANGES",
                    };
                    let number = count.to_string();
                    crate::sidebar::section_heading(
                        grid,
                        (left + 1, right.saturating_sub(SIDE), y),
                        (name, Some((&number, quiet.fg))),
                        None,
                        theme,
                    );
                    if hovered && *group != Group::Merge {
                        let mark = if *group == Group::Staged { "−" } else { "+" };
                        let x = right.saturating_sub(STAGE_FROM_RIGHT);
                        grid.label(x, y, mark, theme.sidebar, right);
                    }
                }
                Line::Change(index, group) => {
                    let Some(entry) = self.entries.get(*index) else {
                        continue;
                    };
                    use cellix_render::{RegionKind, region};
                    let start = grid.painted_so_far();
                    let showing = self.shown.as_ref() == Some(&entry.path);
                    if hovered || showing {
                        let tone = if showing {
                            theme.row_active
                        } else {
                            theme.row_hover
                        };
                        mark(grid, tone);
                    }
                    let look = (measure, theme);
                    self.draw_change(grid, area, y, (entry, *group), hovered, look);
                    let state = if showing {
                        region::SELECTED
                    } else if hovered {
                        region::HOVER
                    } else {
                        0
                    };
                    grid.tag(
                        start,
                        RegionKind::ListRow,
                        crate::measures::band(whole, 0., 0.06, measure),
                        region::key(("source", &entry.path, *group as u8)),
                        state,
                        entry.path.to_str(),
                    );
                }
            }
            if let Some(bg) = band {
                grid.set_style(whole, |s| {
                    if s.bg == theme.sidebar.bg {
                        Style { bg, ..s }
                    } else {
                        s
                    }
                });
            }
        }
    }

    fn draw_message(
        &self,
        grid: &mut Grid,
        area: Rect,
        y: u16,
        measure: &dyn Measure,
        theme: &Theme,
    ) {
        let left = area.x + SIDE;
        let width = area.w.saturating_sub(SIDE * 2);
        let frame = Rect::new(left, y, width, MESSAGE_ROWS);
        // Without the keyboard it has the line every text box has, which shows on any
        // ground (`Theme::field_line`): the menu's line it had was 1.7 to 1 on the sidebar.
        let edge = if self.focused {
            theme.accent
        } else {
            theme.field_line()
        };
        let tall = MESSAGE_ROWS as f32 + BOX_ROOM * 2.0;
        let outline = Bounds::cells(left as f32, y as f32 - BOX_ROOM, width as f32, tall);
        grid.panel(outline, 22, Some(theme.text.bg), Some(edge));
        let hint = match width.saturating_sub(1) {
            0..=14 => "Message",
            15..=24 => "Message (Enter)",
            _ => "Message (Enter to commit)",
        };
        let writing = Style {
            bg: theme.text.bg,
            ..theme.text
        };
        if measure.in_cells() {
            grid.fill(
                Rect::new(left, y, width, MESSAGE_ROWS.min(area.bottom() - y)),
                writing,
            );
        }
        if self.message.is_empty() {
            let quiet = Style {
                fg: theme.gutter.fg,
                ..writing
            };
            grid.label(left + 1, y, hint, quiet, frame.right());
        }
        let (rows, on, shown) = self.message_rows(area, measure);
        let visible = rows.iter().skip(shown).take(MESSAGE_ROWS as usize);
        let selected = self.message.selection().filter(|_| self.focused);
        for (offset, (start, end)) in visible.enumerate() {
            let row = &self.message[*start..*end];
            let y = y + offset as u16;
            // What's selected on the row, as the file shows its selection.
            let on_row = selected
                .map(|(a, b)| (a.clamp(*start, *end) - start, b.clamp(*start, *end) - start));
            let mark = |grid: &mut Grid, drawn| {
                if let Some(range) = on_row {
                    let place = (f32::from(left + 1), left + 1, y);
                    let size = (100, frame.right(), crate::palette::ROWS_SELECTION_INSET);
                    let pair = (measure, theme);
                    crate::palette::box_selection(
                        grid, place, row, range, size, writing.bg, pair, drawn,
                    );
                }
            };
            mark(grid, false);
            grid.label(left + 1, y, row, writing, frame.right());
            mark(grid, true);
        }
        // Vim's mode at the box's foot on the right, as the status bar says the file's.
        if self.focused
            && let Some(word) = self.message.mode_word()
        {
            let quiet = Style {
                fg: theme.gutter.fg,
                ..writing
            };
            let last = y + MESSAGE_ROWS - 1;
            grid.label_right(frame.right().saturating_sub(1), last, word, quiet, 80);
        }
        if self.focused {
            // After the letters before it on its row, spaces too, so a space moves it.
            let caret = self.message_caret();
            let start = rows.get(on).map_or(0, |(start, _)| *start);
            let text = &self.message[start..rows.get(on).map_or(start, |(_, end)| *end)];
            let across = measure.width(&self.message[start..caret], Font::default());
            let edge = left as f32 + 1.0 + across;
            // Clear of the letters either side of it, as in every box.
            let advances = measure.advances(text, Font::default());
            let before = self.message[start..caret].chars().count();
            let selected = self.message.selection().is_some();
            let x = match crate::palette::caret_nudge_in(text, &advances, before, selected) {
                Some(nudge) if !measure.in_cells() => (edge + nudge).max(left as f32 + 1.0),
                _ => edge,
            };
            let row = (on - shown) as u16;
            grid.set_caret(x, y + row, 0.62);
        }
    }

    /// Where the caret is in the message, in bytes.
    pub fn message_caret(&self) -> usize {
        self.message.caret()
    }

    /// The message's rows as it wraps in its box, as byte ranges, with spaces kept where they
    /// were typed; the row the caret is on; and how many rows are out of sight over the box,
    /// which shows the rows up to the caret's.
    fn message_rows(
        &self,
        area: Rect,
        measure: &dyn Measure,
    ) -> (Vec<(usize, usize)>, usize, usize) {
        let width = area.w.saturating_sub(SIDE * 2);
        let inner = width.saturating_sub(2).max(1) as f32;
        let rows = wrap_spans(&self.message, inner, measure);
        let caret = self.message_caret();
        // The last row that starts at or before it: at a row's first letter, that row.
        let on = rows
            .iter()
            .rposition(|(start, _)| *start <= caret)
            .unwrap_or(0);
        let shown = (on + 1).saturating_sub(MESSAGE_ROWS as usize);
        (rows, on, shown)
    }

    /// A key for the message, which is written as any text box is: by letter, word and line,
    /// with the deletes a Mac or a shell has taught. Returns whether it meant anything here.
    pub fn message_key(&mut self, key: cellix_input::KeyEvent, command: Option<Command>) -> bool {
        self.message.key_as(key, command)
    }

    /// Puts what's pasted, or a line's end, in place of what's selected or at the caret.
    pub fn message_insert(&mut self, text: &str) {
        self.message.insert(text);
    }

    /// A press on the message's box at `x`, with its fraction of a column, on row `y`: the
    /// caret goes to the nearer edge of the letter pressed, on the row pressed.
    pub fn press_message(&mut self, area: Rect, (x, y): (f32, u16), measure: &dyn Measure) {
        if let Some(at) = self.message_place(area, (x, y), measure, false) {
            self.message.set_caret(at);
        }
    }

    /// The byte of the message a press at `x` on row `y` stands at, when it's on the message's
    /// box; with `clamp`, as a drag that's left it, the nearest place in what shows.
    pub fn message_place(
        &self,
        area: Rect,
        (x, y): (f32, u16),
        measure: &dyn Measure,
        clamp: bool,
    ) -> Option<usize> {
        let lines = self.lines();
        // The box's rows, as the lines show them.
        let boxed: Vec<(usize, u16)> = lines
            .iter()
            .enumerate()
            .filter_map(|(i, line)| match line {
                Line::Message(row) => Some((i, *row)),
                _ => None,
            })
            .collect();
        let offset = y.checked_sub(area.y).map(usize::from);
        let at = offset.map(|offset| self.line_at(&lines, offset));
        let row = match boxed.iter().find(|(i, _)| Some(*i) == at) {
            Some((_, row)) => *row,
            None if !clamp => return None,
            None => {
                let before = at.is_none_or(|at| boxed.first().is_some_and(|(i, _)| at < *i));
                if before {
                    0
                } else {
                    boxed.last().map_or(0, |(_, row)| *row)
                }
            }
        };
        let (rows, _, shown) = self.message_rows(area, measure);
        let Some(&(start, end)) = rows.get(shown + row as usize) else {
            return Some(self.message.len());
        };
        let text = &self.message[start..end];
        let advances = measure.advances(text, Font::default());
        let mut edge = f32::from(area.x + SIDE) + 1.0;
        let mut at = end;
        for ((i, _), advance) in text.char_indices().zip(advances.iter()) {
            if x < edge + advance / 2.0 {
                at = start + i;
                break;
            }
            edge += advance;
        }
        // Past the end of a row that wrapped is before its trailing space, on that row.
        if at == end && end < self.message.len() && !self.message[end..].starts_with('\n') {
            at = self.message[..end].trim_end_matches(' ').len().max(start);
        }
        Some(at)
    }

    /// Commit and Push or Pull. Painted, each is a chip inside its row on the sidebar's
    /// ground; in cells, the fill is all that shows a button.
    fn draw_buttons(
        &self,
        grid: &mut Grid,
        (area, y): (Rect, u16),
        hover: Option<(u16, u16)>,
        measure: &dyn Measure,
        theme: &Theme,
    ) {
        let in_cells = measure.in_cells();
        let ground = |fill| if in_cells { fill } else { theme.sidebar.bg };
        let (commit, review, sync) = self.all_buttons(area, y, measure);
        // Review, quiet as Sync is: an agent reads what Commit or Push would take first.
        if let Some(button) = review {
            let on_it = hover.is_some_and(|h| button.contains(h.0, h.1));
            let fill = if on_it {
                theme.row_hover
            } else {
                theme.quiet_button(theme.sidebar.bg)
            };
            let label = Style {
                bg: ground(fill),
                ..theme.sidebar
            };
            let cells = crate::measures::button_cells(REVIEW, measure);
            grid.large_button(button.x, y, &cells, REVIEW, fill, label);
        }
        let ready = if self.underway.is_some() && self.too_large.is_some() {
            self.can_finish
        } else {
            !self.entries.is_empty() && !self.entries.iter().any(Entry::is_conflicted)
        };
        let fill = if ready {
            theme.button
        } else {
            theme.quiet_button(theme.sidebar.bg)
        };
        let label = Style {
            fg: if ready {
                theme.button_text
            } else {
                theme.gutter.fg
            },
            bg: ground(fill),
            ..theme.sidebar
        };
        let name = self.commit_label();
        let cells = crate::measures::button_cells(name, measure);
        grid.large_button(commit.x, y, &cells, name, fill, label);
        if let (Some(button), Some(name)) = (sync, self.sync_label()) {
            let on_it = hover.is_some_and(|h| button.contains(h.0, h.1));
            let fill = if on_it {
                theme.row_hover
            } else {
                theme.quiet_button(theme.sidebar.bg)
            };
            let label = Style {
                bg: ground(fill),
                ..theme.sidebar
            };
            if self.busy.is_some() {
                // What it's doing, with a spinner before its words, the two in its middle.
                let cells = crate::measures::button_cells(&format!("  {name}"), measure);
                grid.large_button(button.x, y, &cells, "", fill, label);
                let font = cellix_render::Font {
                    size: crate::measures::BUTTON_TEXT,
                    ..cellix_render::Font::default()
                };
                let spin = crate::measures::WAIT_SPIN;
                let words = measure.width(&name, font);
                let middle = f32::from(button.x) + f32::from(button.w) / 2.0;
                let start = middle - (words + SPIN_ROOM) / 2.0;
                // On cells, the column after its bracket.
                let spin_at = if measure.in_cells() {
                    f32::from(button.x + 1)
                } else {
                    start
                };
                grid.spinner(spin_at, y, spin, theme.accent, label);
                let at = start + SPIN_ROOM;
                grid.button_label(
                    at + words / 2.0,
                    y as f32,
                    &name,
                    label.fg,
                    crate::measures::BUTTON_TEXT,
                );
            } else {
                let cells = crate::measures::button_cells(&name, measure);
                grid.large_button(button.x, y, &cells, &name, fill, label);
            }
        }
    }

    /// A file a commit changed: its icon, name, folder and letter.
    fn draw_file(
        &self,
        grid: &mut Grid,
        (left, right, y): (u16, u16, u16),
        path: &Path,
        status: char,
        (measure, theme): (&dyn Measure, &Theme),
    ) {
        let name = path
            .file_name()
            .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
        grid.glyph(
            left as f32,
            y,
            crate::icons::file_icon(&name),
            file_color(&name),
            "▪",
            theme.sidebar,
        );
        let end = right.saturating_sub(SIDE + 1);
        let at = left + NAME_FROM_ICON;
        grid.label(at, y, &name, theme.sidebar, end);
        if let Some(folder) = path.parent().filter(|f| !f.as_os_str().is_empty()) {
            let quiet = Style {
                fg: theme.gutter.fg,
                ..theme.sidebar
            };
            let x = at as f32 + measure.width(&name, Font::default()) + FOLDER_GAP;
            let folder = crate::measures::clip_path(
                &folder.to_string_lossy(),
                f32::from(end) - x,
                Font::default(),
                measure,
            );
            grid.label_at(x, x.ceil() as u16, y, &folder, quiet, end, 100);
        }
        let colour = match status {
            'A' => theme.git_added,
            'D' => theme.deleted(),
            _ => theme.git_modified,
        };
        let mark = Style {
            fg: colour,
            ..theme.sidebar
        };
        grid.label_right(
            right.saturating_sub(SIDE),
            y,
            status.encode_utf8(&mut [0; 4]),
            mark,
            100,
        );
    }

    fn draw_underway(
        &self,
        grid: &mut Grid,
        area: Rect,
        y: u16,
        hover: Option<(u16, u16)>,
        (measure, theme): (&dyn Measure, &Theme),
    ) {
        let Some(underway) = &self.underway else {
            return;
        };
        let left = area.x + SIDE;
        let width = area.w.saturating_sub(SIDE * 2);
        let card = Rect::new(left, y, width, 1);
        grid.fill(card, theme.sidebar);
        // What's under way says so in words, and Abort stands apart from them as a button
        // of its own, as VS Code has it.
        let ground = Style {
            fg: theme.gutter.fg,
            ..theme.sidebar
        };
        let cells = crate::measures::button_cells("Abort", measure);
        let abort = card.right().saturating_sub(cells.chars().count() as u16);
        let on_abort = hover.is_some_and(|h| h.1 == y && h.0 >= abort && h.0 < card.right());
        let verb = underway.operation.verb();
        // Up to two columns short of Abort, after the verb and its space.
        let room = abort.saturating_sub(left + 2) as f32
            - measure.width(&format!("{verb} "), Font::default());
        let text = format!("{verb} {}", clip_middle(&underway.incoming, room, measure));
        grid.label(left, y, &text, ground, abort.saturating_sub(2));
        let quiet = theme.quiet_button(theme.sidebar.bg);
        let fill = if on_abort {
            theme.quiet_button(quiet)
        } else {
            quiet
        };
        // Painted, the cells keep the row's ground and the chip alone is filled, as every
        // button is; in cells, the fill is all that shows it.
        let word = Style {
            bg: if measure.in_cells() {
                fill
            } else {
                theme.sidebar.bg
            },
            fg: theme.text.fg,
            ..theme.sidebar
        };
        // On the baseline of the words it stands beside, box and words moved down together:
        // it rode 3 px over "Merging…" (86, 89). Nothing else is near enough for 8 px.
        let from = grid.paint.len();
        grid.button(abort, y, &cells, "Abort", fill, word);
        grid.beside_words(from);
    }

    fn draw_stash(
        &self,
        grid: &mut Grid,
        (area, y): (Rect, u16),
        stash: &Stash,
        hover: Option<(u16, u16)>,
        (measure, theme): (&dyn Measure, &Theme),
    ) {
        let left = area.x + SIDE;
        let right = area.right().saturating_sub(SIDE);
        let quiet = Style {
            fg: theme.gutter.fg,
            ..theme.sidebar
        };
        let on_row = hover.is_some_and(|h| h.1 == y && area.contains(h.0, h.1));
        let mut end = right;
        if on_row {
            for (word, _) in STASH_ACTIONS {
                let start = end.saturating_sub(word.len() as u16);
                let on_word = hover.is_some_and(|h| h.0 >= start && h.0 < end);
                let style = if on_word { theme.sidebar } else { quiet };
                grid.label(start, y, word, style, end);
                end = start.saturating_sub(1);
            }
        } else {
            let age = cellix_wire::source::age(stash.time, now());
            grid.label_right(right, y, &age, quiet, 90);
            end = right.saturating_sub(age.chars().count() as u16 + 1);
        }
        let at = left + NAME_FROM_ICON;
        let title = clip(stash.title(), end.saturating_sub(at + 1) as f32, measure);
        grid.label(at, y, &title, theme.sidebar, end.saturating_sub(1));
    }

    fn draw_change(
        &self,
        grid: &mut Grid,
        area: Rect,
        y: u16,
        (entry, group): (&Entry, Group),
        hovered: bool,
        (measure, theme): (&dyn Measure, &Theme),
    ) {
        let right = area.right();
        let staged = group == Group::Staged;
        let letter = entry.letter(staged);
        // Greyed, with why in its folder's place and no marks: nothing here acts on it.
        let words = if entry.carried {
            theme.sidebar
        } else {
            Style {
                fg: theme.gutter.fg,
                ..theme.sidebar
            }
        };
        let hovered = hovered && entry.carried;
        let colour = match letter {
            _ if !entry.carried => words.fg,
            'A' | 'U' => theme.git_added,
            'D' | 'C' => theme.deleted(),
            _ => theme.git_modified,
        };
        let name = entry
            .path
            .file_name()
            .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
        let end = right.saturating_sub(if hovered {
            DISCARD_FROM_RIGHT + 1
        } else {
            LETTER_FROM_RIGHT + 1
        });
        let icon = area.x + SIDE;
        grid.glyph(
            icon as f32,
            y,
            crate::icons::file_icon(&name),
            if entry.carried {
                file_color(&name)
            } else {
                words.fg
            },
            "▪",
            theme.sidebar,
        );
        let at = icon + NAME_FROM_ICON;
        grid.label(at, y, &name, words, end);
        let renamed = entry.renamed_from(staged);
        let folder = if entry.carried {
            let folder = entry.path.parent().filter(|f| !f.as_os_str().is_empty());
            let folder = folder.map(|folder| folder.display().to_string());
            let old = renamed.map(|old| format!("from {}", old.display()));
            let said: Vec<_> = [folder, old].into_iter().flatten().collect();
            (!said.is_empty()).then(|| said.join("  "))
        } else {
            Some(cellix_wire::review::UNNAMEABLE.to_string())
        };
        if let Some(folder) = folder {
            let quiet = Style {
                fg: theme.gutter.fg,
                ..theme.sidebar
            };
            // Keep the nearest directory. A rename or explanation reads from the start.
            let x = at as f32 + measure.width(&name, Font::default()) + FOLDER_GAP;
            let room = f32::from(end) - x;
            let folder = if entry.carried && renamed.is_none() {
                crate::measures::clip_path(&folder, room, Font::default(), measure)
            } else {
                clip(&folder, room, measure)
            };
            grid.label_at(x, x.ceil() as u16, y, &folder, quiet, end, 100);
        }
        let mark = Style {
            fg: colour,
            ..theme.sidebar
        };
        let edge = right.saturating_sub(SIDE);
        grid.label_right(edge, y, letter.encode_utf8(&mut [0; 4]), mark, 100);
        if group == Group::Merge {
            if hovered && self.settled.contains(&entry.path) {
                let stage = right.saturating_sub(STAGE_FROM_RIGHT);
                grid.glyph(
                    stage as f32,
                    y,
                    Icon::Check,
                    theme.git_added,
                    "✓",
                    theme.sidebar,
                );
            }
            return;
        }
        if hovered {
            let stage = right.saturating_sub(STAGE_FROM_RIGHT);
            grid.label(
                stage,
                y,
                if staged { "−" } else { "+" },
                theme.sidebar,
                stage + 2,
            );
            if !staged {
                let discard = right.saturating_sub(DISCARD_FROM_RIGHT);
                grid.label(discard, y, "↺", theme.sidebar, discard + 2);
            }
        }
    }
}

/// Text cut to `room` cells as it's drawn, ending in an ellipsis when it doesn't fit.
pub fn clip(text: &str, room: f32, measure: &dyn Measure) -> String {
    clip_as(text, room, Font::default(), measure)
}

pub use crate::measures::{clip_as, clip_middle_as};

/// Text cut to `room` cells from the middle, so both ends of a branch's name still show.
fn clip_middle(text: &str, room: f32, measure: &dyn Measure) -> String {
    clip_middle_as(text, room, Font::default(), measure)
}

fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}
