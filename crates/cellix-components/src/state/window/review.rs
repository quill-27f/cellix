//! Review in a state window (#134): the file the view's Review shows, drawn from its diff page
//! by the view the frame route draws it with, over the panes as Compass's page is. The window
//! watches the page's rows around what it shows, a screen either side, keeps its scroll on a
//! row as rows come and change, and asks again for rows that edits left it without. Keep is
//! sent for a hunk the person has had all of on the screen (`review_read`).

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;

use cellix_render::{Bounds, Grid, Icon, Rect};
use cellix_wire::review::{Basis, Change, Comment, DiffHead, ListPress, Press, Row};
use cellix_wire::state::{Action, Lines, ObjectId, Run, Token};
use cellix_wire::{ClientMsg, Input, Key, MouseKind};

use super::super::replica::{Applied, Diff, Replica};
use super::review_read::{self, Drawn, Read};
use super::{Hit, Layout, Out, Window, token_colour};
use crate::look::Look;
use crate::review::{Fixed, HunkButton, LineTokens, Offers, Page, View};
use crate::tabs;

/// Lines the wheel moves the cards a step.
const WHEEL_LINES: usize = 3;

/// The window's Review: the page it shows and where it stands on it.
pub struct ReviewPart {
    /// The page shown, once one is offered.
    pub id: Option<ObjectId>,
    /// The page closed here last: what the server sent of it before it heard doesn't bring
    /// it back.
    closed: Option<ObjectId>,
    /// The page it was asked for over, which stays till it's here: closed as it was asked for,
    /// what was typed meanwhile went to the file behind.
    pub(super) over: Option<super::Over>,
    /// The sidebar made way for its list, and comes back once it closes.
    lent: bool,
    /// The person's comments on the file shown that wait for their reader.
    notes: Vec<Comment>,
    /// The line a comment is being written on.
    pub(super) noting: Option<super::line_note::Noting>,
    /// What draws it: the frame route's view, given the page in place of the files.
    pub view: View<Token>,
    /// The row the cards' top line stands on, by its place, and how many drawn lines into it:
    /// the replica's rows find the row again by its identity as rows change before it.
    anchor: Option<(u32, usize)>,
    /// The rows asked for last.
    asked: Vec<Lines>,
    /// Page, rows and file list the window drew. Never interpret a click on newer data.
    painted: Option<(ObjectId, u64, u64)>,
    /// The page and the revision of what its list has beside the files, as drawn.
    listed: Option<(ObjectId, u64)>,
    /// Where the cards were drawn.
    pub area: Rect,
    /// What of the page the person has had on the screen.
    pub(super) read: Read,
    pub(super) asking: Option<super::review_discard::Prompt>,
    /// A reason typed for a rejection whose question closed as the change moved.
    unsent: String,
}

/// What's said as the words typed to reject a change go to the clipboard.
pub const WITHDRAWN_WITH_WORDS: &str =
    "That change was withdrawn. What you typed is on the clipboard";

impl ReviewPart {
    /// What was typed to reject a change and never sent, as its question closes for good.
    fn take_unsent(&mut self) -> Option<String> {
        let asked = self.asking.take().and_then(|q| q.unsent());
        let kept = std::mem::take(&mut self.unsent);
        asked.or((!kept.is_empty()).then_some(kept))
    }
}

impl std::fmt::Debug for ReviewPart {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ReviewPart")
            .field("id", &self.id)
            .field("top", &self.view.top)
            .field("anchor", &self.anchor)
            .field("asked", &self.asked)
            .finish()
    }
}

impl Default for ReviewPart {
    fn default() -> Self {
        Self {
            id: None,
            closed: None,
            over: None,
            lent: false,
            notes: Vec::new(),
            noting: None,
            // A state window is told what's kept, and never reads git's index.
            view: View::new(PathBuf::new(), token_colour, |_, _| String::new()),
            anchor: None,
            asked: Vec::new(),
            area: Rect::default(),
            painted: None,
            listed: None,
            read: Read::default(),
            asking: None,
            unsent: String::new(),
        }
    }
}

/// A side's runs, by byte within its text, as tokens by char, as the view draws them.
fn tokens(text: &str, runs: &[Run]) -> LineTokens<Token> {
    let at = |byte: u32| text.get(..byte as usize).map(|t| t.chars().count());
    (runs.iter())
        .filter_map(|r| Some((at(r.start)?, at(r.end)?, r.token)))
        .collect()
}

/// What a page compares the file with, in words, and what can be done with it. The server
/// words every basis but the tree's and a proposal's; one it left without words, or one from
/// a later server that this side doesn't know, is still said to be compared with something.
fn compared(head: &DiffHead) -> (String, Offers) {
    let (offers, plain) = match &head.basis {
        Basis::Tree => return ("since the last commit".into(), Offers::Keep),
        Basis::Proposal => return ("a proposed change".into(), Offers::Accept),
        Basis::Turn { until: None, .. } => (Offers::Keep, "since an earlier turn"),
        Basis::Turn { .. } => (Offers::Nothing, "in an earlier turn"),
        Basis::Commit(_) => (Offers::Nothing, "in a commit"),
        Basis::Stash(_) => (Offers::Nothing, "in a stash"),
        Basis::Branch { .. } => (Offers::Nothing, "in an agent's worktree"),
        Basis::File | Basis::Unknown(_) => (Offers::Nothing, "compared with another version"),
    };
    let said = Some(head.title.trim()).filter(|title| !title.is_empty());
    (said.unwrap_or(plain).into(), offers)
}

/// What the view draws of a page: its rows held, with holes, and its head's facts.
fn page_of(diff: &Diff) -> Page<Token> {
    let mut rows = BTreeMap::new();
    let (mut old, mut new) = (HashMap::new(), HashMap::new());
    for index in diff.rows.held() {
        let Some((id, row)) = diff.rows.row(index) else {
            continue;
        };
        if let (Row::Line { left, right, .. }, Some((was, now))) = (row, diff.colours(*id)) {
            if let Some(side) = left {
                old.insert(side.number, tokens(&side.text, was));
            }
            if let Some(side) = right {
                new.insert(side.number, tokens(&side.text, now));
            }
        }
        rows.insert(index as usize, row.clone());
    }
    let (compared, offers) = compared(&diff.head);
    Page {
        compared,
        offers,
        heading: match &diff.head.basis {
            Basis::Commit(_) => "IN THIS COMMIT",
            Basis::Stash(_) => "IN THIS STASH",
            Basis::Branch { .. } => "IN ITS WORKTREE",
            _ => "COMPARED",
        },
        len: diff.rows.len() as usize,
        rows,
        hunks: diff.head.hunks.clone(),
        new_lines: diff.head.new_lines as usize,
        drawn: diff.head.drawn as usize,
        tokens: (old, new),
    }
}

/// Gives the view what the list has beside the files, or takes it away.
fn take_around(view: &mut View<Token>, around: Option<&cellix_wire::review::Around>) {
    use crate::review::{BranchFiles, BranchWork, TestRun};
    use cellix_wire::review::Record;
    view.around = around.is_some();
    let blank = cellix_wire::review::Around::default();
    let around = around.unwrap_or(&blank);
    let record = |agent: &str, branch: &str| Record {
        agent: agent.into(),
        program: String::new(),
        branch: branch.into(),
        path: PathBuf::new(),
        into: String::new(),
    };
    view.turns.clone_from(&around.turns);
    // A turn older than those listed is none of their rows, nor the last commit's.
    view.base = (around.base.as_ref()).map(|base| {
        let at = around.turns.iter().position(|turn| turn.commit == *base);
        at.unwrap_or(usize::MAX)
    });
    view.until.clone_from(&around.until);
    view.waiting.clone_from(&around.waiting);
    view.tests = (around.tests.iter())
        .map(|run| TestRun {
            command: run.command.clone(),
            passed: run.passed,
        })
        .collect();
    view.evidence.clone_from(&around.evidence);
    view.agent_order.clone_from(&around.agents);
    let path = |index: u32| view.changes.get(index as usize).map(|c| c.path.clone());
    let authors = (around.authors.iter())
        .filter_map(|(file, by)| {
            let names = by.iter().filter_map(|a| around.agents.get(*a as usize));
            Some((path(*file)?, names.cloned().collect()))
        })
        .collect();
    let stats = (around.stats.iter())
        .filter_map(|(file, added, gone)| Some((path(*file)?, (*added as usize, *gone as usize))))
        .collect();
    let unread: Vec<_> = (around.work.iter())
        .flat_map(|work| &work.unread)
        .filter_map(|file| path(*file))
        .collect();
    (view.authors, view.stats) = (authors, stats);
    view.seen = (view.changes.iter())
        .map(|change| change.path.clone())
        .filter(|path| !unread.contains(path))
        .collect();
    view.staged = around.staged as usize;
    view.branches = (around.worktrees.iter())
        .map(|found| BranchFiles {
            record: record(&found.agent, &found.branch),
            base: String::new(),
            changes: found.changes.clone(),
        })
        .collect();
    view.fixed = around.work.as_ref().map(|work| {
        Fixed::Branch(Box::new(BranchWork {
            record: record(&work.agent, ""),
            base: String::new(),
            into: work.into.clone(),
            snapshot: None,
        }))
    });
}

/// What's said of a page's file, as the cards have it.
fn said_of(head: &DiffHead) -> (Vec<Comment>, Vec<crate::review::Suggested>) {
    let Some(said) = &head.said else {
        return Default::default();
    };
    let mine = said.mine.iter().map(|note| Comment {
        file: head.path.clone(),
        line: note.line as usize,
        text: note.text.clone(),
        removed: note.removed,
        ..Comment::default()
    });
    let theirs = said.suggested.iter().map(|s| crate::review::Suggested {
        id: s.id,
        file: head.path.clone(),
        line: s.line as usize,
        by: s.by.clone(),
        kind: s.kind.clone(),
        text: s.text.clone(),
    });
    (mine.collect(), theirs.collect())
}

/// The row of the list a press was on, where the server does what it asks.
fn list_press(pick: &crate::review::Hit) -> Option<ListPress> {
    use crate::review::Hit;
    Some(match pick {
        Hit::Base(base) => ListPress::Base(base.map(|i| i as u32)),
        Hit::Waiting(index) => ListPress::Waiting(*index as u32),
        Hit::Test(index) => ListPress::Test(*index as u32),
        Hit::Evidence(index) => ListPress::Evidence(*index as u32),
        Hit::BranchFile(work, file) => ListPress::Worktree(*work as u32, *file as u32),
        Hit::Merge => ListPress::Merge,
        Hit::Discard => ListPress::Discard,
        _ => return None,
    })
}

impl ReviewPart {
    fn reflow(&mut self, area: Rect, replica: &Replica, screen: u16) -> u16 {
        // As wide as the sidebar would be, or more where long names have the room, as on frames.
        let sidebar = (screen / 4).clamp(crate::tree::LEAST_WIDTH, crate::tree::WIDTH);
        self.view.fit_list(area, sidebar - 1);
        let width = self.view.layout(area).1.w;
        if self.view.set_card_width(width) {
            self.place(replica);
        }
        width
    }
    /// The drawn lines each row starts at, by its place: what the scroll goes by.
    fn starts(&self) -> Vec<(usize, u32)> {
        let mut starts = Vec::new();
        for (line, from) in self.view.rows_at(&self.notes).into_iter().enumerate() {
            if let Some(row) = from
                && starts.last().is_none_or(|(_, last)| *last != row as u32)
            {
                starts.push((line, row as u32));
            }
        }
        starts
    }

    /// Puts the cards' top where the anchor's row is now.
    fn place(&mut self, replica: &Replica) {
        let (Some(id), Some((at, within))) = (self.id, self.anchor) else {
            return;
        };
        let row = (replica.diff(id))
            .and_then(|d| d.rows.anchor_index())
            .unwrap_or(at);
        let starts = self.starts();
        let found = starts.iter().position(|(_, r)| *r >= row);
        let top = match found {
            Some(i) => {
                let (line, at) = starts[i];
                let next = starts.get(i + 1).map_or(line + 1, |(l, _)| *l);
                // Into the row as far as it was, where it's still that tall.
                if at == row {
                    (line + within).min(next.saturating_sub(1))
                } else {
                    line
                }
            }
            None => starts.last().map_or(0, |(line, _)| *line),
        };
        self.view.scroll_to(top);
    }

    /// The scroll stays where it was put, and not on a row it followed.
    pub(super) fn let_go_of_anchor(&mut self) {
        self.anchor = None;
    }

    /// The cards alone, as they stand scrolled.
    pub(super) fn draw_cards(&self, grid: &mut Grid, area: Rect, theme: &crate::theme::Theme) {
        self.view.draw(grid, area, None, theme, &self.notes);
    }

    /// Anchors the scroll to the row at the cards' top, as it stands now.
    fn anchor_here(&mut self, replica: &mut Replica) {
        let Some(id) = self.id else {
            return;
        };
        let top = self.view.top;
        let starts = self.starts();
        let Some((line, row)) = starts.iter().rev().find(|(line, _)| *line <= top).copied() else {
            self.anchor = None;
            return;
        };
        self.anchor = Some((row, top - line));
        if let Some(diff) = replica.diff_mut(id) {
            match diff.rows.row(row).map(|(held, _)| *held) {
                Some(held) => diff.rows.anchor(held, row),
                // It hasn't come: the scroll goes by its place till it does, and the row it
                // stood on before is let go of.
                None => diff.rows.unanchor(),
            }
        }
    }
}

impl Window {
    /// Takes in a batch's pages: the one offered, or the one shown changed or gone.
    pub(super) fn take_review(&mut self, replica: &mut Replica, applied: &Applied) -> Vec<Out> {
        let before = self.review.id;
        let mut words = Vec::new();
        if let Some(id) = before
            && replica.diff(id).is_none()
        {
            words.extend(self.review.take_unsent());
            self.review = ReviewPart {
                area: self.review.area,
                closed: self.review.closed,
                lent: self.review.lent,
                ..ReviewPart::default()
            };
        }
        if applied.snapshot {
            // A page it sends again starts again, whatever it's called: nothing asked for or
            // stood on before holds. The scroll keeps its line till the person moves it.
            self.review.asked.clear();
            self.review.anchor = None;
        }
        for id in &applied.pages {
            let shown = [self.review.id, self.review.closed].contains(&Some(*id));
            if !shown && replica.diff(*id).is_some() {
                // Another change's page: what was typed about the last isn't for it.
                words.extend(self.review.take_unsent());
                self.review.id = Some(*id);
                self.review.anchor = None;
                self.review.asked.clear();
                self.review.view.top = 0;
                self.lend_sidebar();
            }
        }
        self.take_shown_review(replica, applied);
        let proposal = (self.review.id.and_then(|id| replica.diff(id)))
            .is_some_and(|d| d.head.basis == Basis::Proposal);
        // Only the words kept: a question about the working tree stays open.
        if !proposal && !self.review.unsent.is_empty() {
            words.push(std::mem::take(&mut self.review.unsent));
        }
        // The change they were typed about has gone, and with it the question they stood in.
        words.pop().map_or_else(Vec::new, |words| {
            self.said = Some(WITHDRAWN_WITH_WORDS.into());
            vec![Out::Clipboard(words)]
        })
    }

    fn take_shown_review(&mut self, replica: &mut Replica, applied: &Applied) {
        let Some(id) = self.review.id else {
            return;
        };
        if applied.dropped.contains(&id) {
            // What was asked for won't come: ask again for what's shown.
            self.review.asked.clear();
        }
        if !applied.pages.contains(&id) {
            return;
        }
        let Some(diff) = replica.diff(id) else {
            return;
        };
        self.review.view.state_review_with = !diff.head.path.is_empty()
            && replica.minor >= cellix_wire::state::REVIEW_WITH_SINCE
            && matches!(
                diff.head.basis,
                Basis::Tree | Basis::Turn { until: None, .. }
            );
        let mut moved = false;
        if let Some(files) = diff
            .head
            .files
            .as_ref()
            .filter(|f| (f.selected as usize) < f.changes.len())
        {
            let view = &mut self.review.view;
            let selected = files.selected as usize;
            if view.selected != selected || view.changes != files.changes {
                view.changes.clone_from(&files.changes);
                view.selected = selected;
                moved = true;
            }
        } else {
            // A head that names no file is a Review with nothing to show, and draws as one.
            let path = Some(PathBuf::from(&diff.head.path)).filter(|p| !p.as_os_str().is_empty());
            let changes = path.map(|path| Change {
                path,
                status: 'M',
                carried: diff.head.carried,
            });
            self.review.view.changes = changes.into_iter().collect();
            self.review.view.selected = 0;
            self.review.view.first_file = 0;
        }
        take_around(&mut self.review.view, diff.head.around.as_deref());
        let (notes, suggested) = said_of(&diff.head);
        let held = self.review.view.suggested.replace(suggested);
        moved |= self.review.notes != notes || *self.review.view.suggested.borrow() != held;
        self.review.notes = notes;
        self.review.view.page = Some(page_of(diff));
        if moved {
            let view = &mut self.review.view;
            let (at, _, room) = view.files_room(self.review.area.h);
            view.first_file = view.first_file.min(at).max((at + 1).saturating_sub(room));
        }
        if self.review.view.state_undo != diff.head.undo {
            self.review.view.state_undo.clone_from(&diff.head.undo);
            self.review.anchor = None;
            self.review.view.top = 0;
        }
        let offered = diff.head.asking.as_ref();
        if self.review.asking.as_ref().map(|q| &q.ask) != offered {
            // The change it asked about moved: the words are in the question asked again.
            if let Some(words) = self.review.asking.as_ref().and_then(|q| q.unsent()) {
                self.review.unsent = words;
            }
            self.review.asking = offered.cloned().map(|ask| {
                let words = match ask.reject {
                    true => std::mem::take(&mut self.review.unsent),
                    false => String::new(),
                };
                super::review_discard::Prompt::new(ask, &words)
            });
        }
        self.review.place(replica);
        // The row it stands on by its place has come: from now on it's found by who it is.
        if replica.diff(id).is_some_and(|d| !d.rows.anchored()) {
            self.review.anchor_here(replica);
        }
    }

    /// Review's list stands where the sidebar is in a window with no room for both, as on
    /// frames: what to compare with, test runs and evidence are in it alone. A view's icon or
    /// Ctrl+B brings the sidebar back over it.
    fn lend_sidebar(&mut self) {
        let wide = |w: &Self| {
            Self::compass_area(&w.layout()).is_some_and(|a| a.w >= crate::review::MIN_SIDE_BY_SIDE)
        };
        let panel = self.source.beside && self.source.shown;
        if self.tree_hidden || panel || self.layout().tree.is_none() || wide(self) {
            return;
        }
        self.tree_hidden = true;
        self.review.lent = wide(self);
        self.tree_hidden = self.review.lent;
    }

    pub(super) fn take_sidebar_back(&mut self) {
        if self.review.lent && (self.review.id.is_none() || !self.tree_hidden) {
            self.review.lent = false;
            self.tree_hidden = false;
        }
    }

    pub(super) fn reflow_review(&mut self, replica: &Replica) {
        if let Some(area) = Self::compass_area(&self.layout()) {
            self.review.reflow(area, replica, self.size.0);
        }
    }

    /// Asks for the page's rows around what the cards show, a screen either side, once what's
    /// shown is past what was asked for or rows in it are missing and not on their way.
    pub(super) fn watch_review(&mut self, replica: &mut Replica) -> Vec<Out> {
        let Some(id) = self.review.id else {
            return Vec::new();
        };
        let Some(diff) = replica.diff(id) else {
            return Vec::new();
        };
        let len = diff.rows.len();
        // As tall as it's about to be drawn, which after a resize isn't as it was.
        let area = Self::compass_area(&self.layout()).unwrap_or(self.review.area);
        self.review.reflow(area, replica, self.size.0);
        let screen = u32::from(area.h.max(1));
        let from = self.review.view.rows_at(&self.review.notes);
        let top = self.review.view.top;
        let shown = (from.iter().skip(top).take(screen as usize)).flatten();
        let want = match (shown.clone().min(), shown.max()) {
            (Some(first), Some(last)) => Lines::new(*first as u32, *last as u32 + 1),
            _ => Lines::new(0, len.min(screen)),
        };
        // Find looks through all the page holds, as far as it reads.
        let want = if self.looked() == Some(crate::find::Looked::Review) {
            Lines::new(0, len.min(crate::find_screen::ROWS.into()))
        } else {
            want
        };
        let within = (self.review.asked.iter()).any(|a| a.start <= want.start && want.end <= a.end);
        let lacking = (diff.rows.missing(&[want]).iter())
            .any(|m| (m.start..m.end).any(|i| !diff.rows.coming(i)));
        if within && !lacking {
            return Vec::new();
        }
        // A screen further either way, so a run of wheel steps asks once a screen; past the
        // page's end too, for rows added there.
        let ranges = vec![Lines::new(
            want.start.saturating_sub(screen),
            want.end + screen,
        )];
        self.review.asked = ranges.clone();
        (replica.watch_diff(id, ranges))
            .map(|w| Out::Send(ClientMsg::Watch(w)))
            .into_iter()
            .collect()
    }

    /// Draws the page's tab on the tab row and the cards over the panes, while a page is
    /// shown. False when none is, for the panes to draw.
    pub(super) fn draw_review(
        &mut self,
        look: Look,
        replica: &Replica,
        layout: &Layout,
        grid: &mut Grid,
    ) -> bool {
        let Some(id) = self.review.id else {
            return false;
        };
        let Some(diff) = replica.diff(id) else {
            return false;
        };
        let Some(area) = Self::compass_area(layout) else {
            return false;
        };
        let row = layout.tabs;
        grid.fill(row, look.theme.tab);
        grid.hairline(
            Bounds::cells(
                f32::from(row.x),
                f32::from(row.y) + 1.0,
                f32::from(row.w),
                0.0,
            ),
            look.theme.border,
        );
        // Desktop has the button in its own bar.
        let row = if self.foot.framed {
            self.draw_sidebar_button(grid, look, row)
        } else {
            row
        };
        let tab = tabs::draw_page(grid, look, row, "Review", Icon::Git);
        let close = tab.right().saturating_sub(3).max(tab.x);
        let close = Rect::new(close, tab.y, tab.right() - close, 1);
        self.hits.push((close, Hit::Close(id)));
        self.hits.push((tab, Hit::Tab(id)));
        self.review.area = area;
        self.review.view.beside_panel =
            self.source.beside && self.source.shown && layout.tree.is_some();
        let width = self.review.reflow(area, replica, self.size.0);
        self.review.listed =
            (replica.diff(id)).and_then(|d| Some((id, d.head.around.as_ref()?.revision)));
        self.review.painted = replica.diff(id).and_then(|d| {
            d.head
                .files
                .as_ref()
                .map(|files| (id, d.rows.revision(), files.revision))
        });
        let (_, rows, room) = self.review.view.files_room(area.h);
        let last = rows.saturating_sub(room);
        self.review.view.first_file = self.review.view.first_file.min(last);
        let hover = self.hover.filter(|(x, y)| area.contains(*x, *y));
        let of = (id, diff.rows.revision());
        // Consume a due redraw even with an older server. A disabled Keep
        // must never leave the window waking for an expired timer.
        let mut ready = self.review.read.light(of, std::time::Instant::now());
        if replica.minor < cellix_wire::state::REVIEW_PRESS_SINCE
            || (matches!(diff.head.basis, Basis::Proposal)
                && replica.minor < cellix_wire::state::REVIEW_DECIDE_SINCE)
        {
            ready.clear();
        }
        self.review.view.ready.replace(ready);
        grid.with_cells(look.measure.in_cells(), |grid| {
            let notes = &self.review.notes;
            self.review.view.draw(grid, area, hover, look.theme, notes);
        });
        let (lines, heads) = self.review.view.page_drawn();
        let starts = (diff.rows.held())
            .filter_map(|index| match diff.rows.row(index)? {
                (_, Row::Header(hunk)) => Some((index as usize, *hunk)),
                _ => None,
            })
            .collect();
        self.review.read.drew(Some(Drawn {
            of,
            width,
            undo: diff.head.undo.as_ref().map(|u| u.number),
            lines,
            heads,
            starts,
            hunks: diff.head.hunks.len(),
            rows: diff.rows.len() as usize,
        }));
        true
    }

    /// Closes Review here at once, and on the server for this window alone: what it showed is
    /// neither answered nor changed.
    pub(super) fn close_review(&mut self, replica: &Replica) -> Vec<Out> {
        let Some(id) = self.review.id else {
            return Vec::new();
        };
        self.review = ReviewPart {
            area: self.review.area,
            closed: Some(id),
            lent: self.review.lent,
            ..ReviewPart::default()
        };
        self.act_on(replica, id, Action::Close)
    }

    /// Esc, or a press on its tab's x, closes the page. The wheel over the cards scrolls them;
    /// the scroll stays on the row at their top as the page changes. A press on Keep keeps its
    /// hunk. None for the window.
    pub(super) fn review_input(
        &mut self,
        replica: &mut Replica,
        input: &Input,
    ) -> Option<Vec<Out>> {
        let id = self.review.id?;
        let area = self.review.area;
        let view = &self.review.view;
        let (list, body) = view.layout(area);
        match input {
            Input::Key {
                key: Key::Char('z'),
                mods,
                repeat,
            } if (mods.ctrl || mods.cmd)
                && !mods.shift
                && !self.side.focused
                && view.state_undo.is_some() =>
            {
                Some(if *repeat {
                    Vec::new()
                } else {
                    self.review_undo(replica)
                })
            }
            Input::Key { key: Key::Esc, .. } if !self.side.focused => {
                Some(self.close_review(replica))
            }
            Input::Mouse {
                kind: kind @ (MouseKind::Left | MouseKind::Middle),
                x,
                y,
                ..
            } if self
                .layout()
                .tabs
                .contains(x.max(0.0) as u16, y.max(0.0) as u16) =>
            {
                match self.hit(x.max(0.0) as u16, y.max(0.0) as u16) {
                    Some(Hit::Close(on)) if on == id => Some(self.close_review(replica)),
                    Some(Hit::Tab(on)) if on == id && *kind == MouseKind::Middle => {
                        Some(self.close_review(replica))
                    }
                    _ => Some(Vec::new()),
                }
            }
            Input::Mouse {
                kind: MouseKind::Left,
                x,
                y,
                ..
            } if area.contains(x.max(0.) as u16, y.max(0.) as u16) => {
                use crate::review::Hit as Pick;
                let (x, y) = (x.max(0.) as u16, y.max(0.) as u16);
                let pick = if y == body.y && body.contains(x, y) {
                    view.title_hit(body, x)
                } else {
                    view.hit(area, x, y, &self.review.notes)
                };
                let n = view.changes.len();
                let index = match pick {
                    Some(Pick::ReviewWith(_)) => return Some(self.ask_reviewers(replica)),
                    Some(Pick::UndoDiscard) => return Some(self.review_undo(replica)),
                    Some(Pick::AcceptProposal) => {
                        return Some(self.answer_whole(replica, true, false));
                    }
                    Some(Pick::RejectProposal) => {
                        return Some(self.answer_whole(replica, false, true));
                    }
                    Some(Pick::Commit) => {
                        let commit = cellix_input::Command::Commit;
                        return Some(self.run_command(replica, commit).unwrap_or_default());
                    }
                    Some(Pick::Line(_, line, quote, removed)) => {
                        return Some(self.comment_on_line(replica, line, quote, removed));
                    }
                    Some(Pick::Text(_, line)) => {
                        let opens = self.count_press((x, y)) == 2;
                        return Some(if opens {
                            self.open_reviewed(replica, line)
                        } else {
                            Vec::new()
                        });
                    }
                    Some(Pick::KeepSuggestion(said)) => {
                        return Some(self.answer_suggestion(replica, said, true));
                    }
                    Some(Pick::DismissSuggestion(said)) => {
                        return Some(self.answer_suggestion(replica, said, false));
                    }
                    Some(pick) if list_press(&pick).is_some() => {
                        return Some(self.press_list(replica, id, list_press(&pick)));
                    }
                    _ if n <= 1 => return Some(self.press_review(replica, (x, y))),
                    Some(Pick::File(index)) => index,
                    Some(Pick::NextFile) => (view.selected + 1) % n,
                    Some(Pick::PreviousFile) => (view.selected + n - 1) % n,
                    _ => return Some(self.press_review(replica, (x, y))),
                };
                if let Some((drawn, revision, list)) = self.review.painted
                    && drawn == id
                    && replica.diff(id).is_some_and(|d| {
                        d.rows.revision() == revision
                            && d.head.files.as_ref().is_some_and(|f| f.revision == list)
                    })
                {
                    self.serial += 1;
                    return Some(vec![self.send(
                        id,
                        revision,
                        Action::ReviewFile {
                            list,
                            index: index as u32,
                        },
                    )]);
                }
                self.said = Some("Review changed. Pick the file again".into());
                Some(Vec::new())
            }
            Input::Mouse {
                kind: kind @ (MouseKind::ScrollDown | MouseKind::ScrollUp),
                x,
                y,
                steps,
                ..
            } if area.contains(x.max(0.0) as u16, y.max(0.0) as u16) => {
                let lines = (WHEEL_LINES * usize::from((*steps).max(1))) as isize;
                let down = *kind == MouseKind::ScrollDown;
                if let Some(list) = list
                    && list.contains(x.max(0.) as u16, y.max(0.) as u16)
                {
                    let (_, rows, room) = view.files_room(list.h);
                    let max = rows.saturating_sub(room);
                    self.review.view.first_file = view
                        .first_file
                        .saturating_add_signed(if down { lines } else { -lines })
                        .min(max);
                    return Some(Vec::new());
                }
                self.review
                    .view
                    .scroll_by(if down { lines } else { -lines });
                self.review.anchor_here(replica);
                Some(Vec::new())
            }
            Input::Mouse { kind, x, y, .. }
                if area.contains(x.max(0.0) as u16, y.max(0.0) as u16) =>
            {
                Some(match kind {
                    MouseKind::Left => self.press_review(replica, (*x as u16, *y as u16)),
                    _ => Vec::new(),
                })
            }
            _ => None,
        }
    }
    /// What the foot says while Review shows: how many files it has, those in agents'
    /// worktrees too, or how many changes an agent proposes.
    pub(super) fn reviewing_said(&self) -> String {
        let view = &self.review.view;
        let counted = |count: usize, one: &str| match count {
            1 => format!("1 {one}"),
            n => format!("{n} {one}s"),
        };
        match &view.page {
            Some(page) if page.offers == Offers::Accept => counted(page.hunks.len(), "change"),
            _ if view.around => {
                let elsewhere = view.branches.iter().map(|b| b.changes.len()).sum::<usize>();
                format!(
                    "Reviewing {}",
                    counted(view.changes.len() + elsewhere, "file")
                )
            }
            // A comparison, a commit or the like has all its files listed. The tree's from a
            // server that sends one file's page alone may have others.
            Some(page) if page.offers == Offers::Nothing || view.changes.len() > 1 => {
                format!("Reviewing {}", counted(view.changes.len(), "file"))
            }
            _ => String::new(),
        }
    }

    /// A press on a row of the list, sent with the revision of the list it was drawn from.
    fn press_list(
        &mut self,
        replica: &Replica,
        id: ObjectId,
        press: Option<ListPress>,
    ) -> Vec<Out> {
        let now = (replica.diff(id)).and_then(|d| Some(d.head.around.as_ref()?.revision));
        let list = (self.review.listed)
            .filter(|(drawn, list)| *drawn == id && Some(*list) == now)
            .map(|(_, list)| list);
        let (Some(press), Some(list)) = (press, list) else {
            self.said = Some("Review changed. Pick it again".into());
            return Vec::new();
        };
        self.act_on(replica, id, Action::ReviewList { list, press })
    }

    /// The page where Review shows an agent's work in its worktree, in front in this window.
    pub(super) fn branch_work(&self) -> Option<ObjectId> {
        let shown = matches!(self.review.view.fixed, Some(Fixed::Branch(_)));
        (self.review.id).filter(|_| shown && self.over() == Some(super::Over::Review))
    }

    /// Merges or discards it, as its buttons do: Merge once every file of it has been read.
    pub(super) fn settle_branch_work(&mut self, replica: &Replica, merge: bool) -> Vec<Out> {
        let Some(id) = self.branch_work() else {
            self.said = Some("Open an agent's work from Review first".into());
            return Vec::new();
        };
        if merge && !self.review.view.read_through() {
            self.said = Some("Read every file of its work first, then merge it".into());
            return Vec::new();
        }
        let press = if merge {
            ListPress::Merge
        } else {
            ListPress::Discard
        };
        self.press_list(replica, id, Some(press))
    }

    /// Accepts or rejects all of the change an agent proposes, where its page is what this
    /// window shows. Anywhere else the page opens, to be read first.
    pub(super) fn answer_proposal(&mut self, replica: &Replica, accept: bool) -> Vec<Out> {
        self.answer_whole(replica, accept, false)
    }

    /// The same, for the title's buttons: `why` asks for a reason first.
    fn answer_whole(&mut self, replica: &Replica, accept: bool, why: bool) -> Vec<Out> {
        if replica.minor < cellix_wire::review::AROUND_SINCE {
            self.said = Some("Update the server to answer a proposed change".into());
            return Vec::new();
        }
        let proposal = (self.review.view.page.as_ref()).is_some_and(|p| p.offers == Offers::Accept);
        let front = self.over() == Some(super::Over::Review);
        let Some(id) = self.review.id.filter(|_| proposal && front) else {
            let command = if accept {
                "accept_proposal"
            } else {
                "reject_proposal"
            };
            return self.act_on(
                replica,
                cellix_wire::state::SHELL,
                Action::Command(command.into()),
            );
        };
        let revision = replica.diff(id).map(|diff| diff.rows.revision());
        let Some(revision) =
            revision.filter(|revision| self.review.read.of() == Some((id, *revision)))
        else {
            self.said = Some(review_read::CHANGED.into());
            return Vec::new();
        };
        match (self.review.read).whole(accept, std::time::Instant::now()) {
            Ok(stood) => {
                let ms = u32::try_from(stood.as_millis()).unwrap_or(u32::MAX);
                self.serial += 1;
                let press = if why {
                    Press::AskReject { ms }
                } else {
                    Press::DecideAll { ms, accept }
                };
                vec![self.send(id, revision, Action::Review(press))]
            }
            Err(why) => {
                self.said = Some(why.into());
                Vec::new()
            }
        }
    }

    /// A press on the cards: Keep on a hunk whose every row has been on the screen, as it was
    /// there, is sent for the server to decide; else the window says what's missing.
    fn press_review(&mut self, replica: &Replica, (x, y): (u16, u16)) -> Vec<Out> {
        let Some((button, head)) = self.review.read.button(x, y) else {
            return Vec::new();
        };
        let Some(page) = &self.review.view.page else {
            return Vec::new();
        };
        let proposal = match page.offers {
            Offers::Keep => false,
            Offers::Accept => true,
            Offers::Nothing => return Vec::new(),
        };
        if proposal && replica.minor < cellix_wire::state::REVIEW_DECIDE_SINCE {
            self.said = Some("Update the server to answer a proposed change".into());
            return Vec::new();
        }
        if button == HunkButton::Drop && replica.minor < cellix_wire::state::REVIEW_DISCARD_SINCE {
            self.said = Some("Update the server to discard a change from Review".into());
            return Vec::new();
        }
        if replica.minor < cellix_wire::state::REVIEW_PRESS_SINCE {
            self.said = Some("Update the server to keep a change from Review".into());
            return Vec::new();
        }
        let header = (self.review.id)
            .and_then(|id| Some((id, replica.diff(id)?)))
            .filter(|(id, diff)| self.review.read.of() == Some((*id, diff.rows.revision())))
            .and_then(|(id, diff)| {
                Some((id, diff.rows.revision(), diff.rows.row(head.row as u32)?.0))
            });
        let stood = (self.review.read).keep(head, std::time::Instant::now());
        match (header, stood) {
            (Some((id, revision, header)), Ok(stood)) => {
                let ms = u32::try_from(stood.as_millis()).unwrap_or(u32::MAX);
                self.serial += 1;
                let press = match (proposal, button) {
                    (true, _) => Press::DecideHunk {
                        header,
                        ms,
                        accept: button == HunkButton::Take,
                    },
                    (false, HunkButton::Take) => Press::Keep { header, ms },
                    (false, HunkButton::Drop) => Press::AskDiscard { header, ms },
                };
                vec![self.send(id, revision, Action::Review(press))]
            }
            // It has changed since it was drawn: it's drawn again, and waits again.
            (None, _) => {
                self.said = Some(review_read::CHANGED.into());
                Vec::new()
            }
            (_, Err(why)) => {
                let verb = match (proposal, button) {
                    (true, HunkButton::Take) => "Accept",
                    (true, HunkButton::Drop) => "Reject",
                    (false, HunkButton::Take) => "Keep",
                    (false, HunkButton::Drop) => "Discard",
                };
                self.said = Some(why.replace("Keep", verb));
                Vec::new()
            }
        }
    }
}

impl Window {
    pub(super) fn ask_reviewers(&mut self, replica: &Replica) -> Vec<Out> {
        use cellix_wire::state::{ReviewWith, SHELL};
        if !matches!(self.over(), None | Some(super::Over::Review)) {
            self.said = Some("Close the page covering Review to choose a reviewer".into());
            return Vec::new();
        }
        self.side.focused = false;
        let out = self.act_on(replica, SHELL, Action::ReviewWith(ReviewWith::List));
        self.asking_reviewers = Some(self.serial);
        out
    }

    pub(super) fn reviewer_menu(&mut self, measure: &dyn cellix_render::Measure, clear: bool) {
        use super::{LinkPick, Over};
        use crate::menu::{Item, Menu};
        use cellix_wire::state::ReviewWith;
        let Some(shown) = self.reviewers.take() else {
            return;
        };
        if !clear || self.menu.is_some() || self.over() != Some(Over::Review) {
            return;
        }
        let serial = shown.serial;
        let area = self.review.area;
        let at = self.review.view.review_with_at(area);
        let mut items: Vec<_> = shown
            .agents
            .into_iter()
            .enumerate()
            .map(|(index, (name, like))| {
                let (icon, color) = crate::agents::mark(&like, &self.theme);
                Item::new(
                    name,
                    LinkPick::Reviewer(ReviewWith::Pick {
                        serial,
                        index: index as u32,
                    }),
                )
                .icon(icon, color)
            })
            .collect();
        let more = Item::new(
            "Set up more agents…",
            LinkPick::Reviewer(ReviewWith::Settings { serial }),
        )
        .icon(Icon::Settings, self.theme.activity.fg);
        items.push(if items.is_empty() {
            more
        } else {
            more.after_rule()
        });
        let screen = Rect::new(0, 0, self.size.0.saturating_sub(1), self.size.1);
        // Without a file list, hang the menu below the hunk controls
        // on the right so the start of the change stays readable.
        let origin = at.unwrap_or_else(|| {
            let width = Menu::width(&items, measure);
            (area.right().saturating_sub(width + 2), area.y + 4)
        });
        let mut menu = Menu::new(origin, items, measure, screen);
        if let Some((_, row)) = measure.cell_pixels().filter(|_| at.is_some()) {
            let row = row as f32;
            let clear = cellix_render::air_under_button(row, row / measure.row_air().max(1.0));
            menu.hang_under(measure, screen, clear);
        }
        self.menu = Some(menu);
    }

    pub(super) fn pick_reviewer(
        &mut self,
        replica: &Replica,
        press: cellix_wire::state::ReviewWith,
    ) -> Vec<Out> {
        if self.over() != Some(super::Over::Review) {
            return Vec::new();
        }
        let launch = matches!(press, cellix_wire::state::ReviewWith::Pick { .. });
        let out = self.act_on(
            replica,
            cellix_wire::state::SHELL,
            Action::ReviewWith(press),
        );
        if launch {
            self.launching = Some(super::launch::Launch::new(self.serial));
        } else {
            self.setting_up_reviewers = Some(self.serial);
        }
        out
    }
}
