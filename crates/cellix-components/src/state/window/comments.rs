//! The Comments tab belongs to one window. Cards come from the replica,
//! with the same layout for drawing and hit testing as the frame pane.
mod checks;
mod delivery;
mod draft;
mod emoji;
mod pictures;
mod todo;
mod words;
use cellix_render::{Grid, Icon, Measure, Rect};
use cellix_wire::comments::Write;
use cellix_wire::comments::{Goes, Order, Shown};
use cellix_wire::review::threads::{About, Thread};
use cellix_wire::{Input, Key, MouseKind};
pub(super) use draft::Writing;
pub(super) use todo::Linked;

use super::link_menu::LinkPick;
use super::side::Panel;
use super::{Hit, Out, Replica, SideArea, Window};
use crate::menu::{Item, Menu};
use crate::threads::{self, Hit as Press, Sort};

impl threads::Docs for Shown {
    fn has_link(&self, file: &str) -> bool {
        self.threads
            .iter()
            .any(|c| c.thread.file == file && c.uncertain.as_ref().is_some_and(|u| u.linked))
    }
}

/// A new layout can put another comment's controls at exactly the same
/// coordinates. Drawing a back buffer alone does not authorize a click.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Picture {
    revision: u64,
    file: Option<String>,
    pane: Rect,
    top: usize,
    sort: Sort,
    resolved: bool,
    kind: Option<&'static str>,
    lit: Option<u32>,
    changes: Option<u32>,
    writing: bool,
}

#[derive(Default, Debug)]
pub(super) struct Part {
    pub(super) markdown: Option<&'static dyn crate::markdown::Markdown>,
    pub(super) writing: Option<Writing>,
    pub(super) draft_number: u64,
    can_attach: bool,
    pictures: pictures::Pictures,
    pub(super) inspecting: Option<String>,
    close_picture: Option<Rect>,
    pub(super) emoji: Option<crate::emoji::Picker>,
    emoji_drag: bool,
    recent_emoji: Vec<&'static str>,
    pub(super) reveal: bool,
    laid: threads::Laid,
    unsent: threads::Unsent,
    undo_key: threads::UndoKey,
    recipient: delivery::Recipient,
    choosing: Option<delivery::Choice>,
    sending: u64,
    pub(super) undo_keys: bool,
    last_undo: u64,
    /// The newest suggestion of an agent's the window has heard of.
    suggested: u32,
    warning: Option<String>,
    top: usize,
    last: usize,
    count: usize,
    sort: Option<Sort>,
    resolved: bool,
    kind: Option<&'static str>,
    changes: Option<u32>,
    words: Option<words::Selection>,
    pub(super) todo: Option<Box<Linked>>,
    task_picker: Option<todo::Picker>,
    /// File, revision and count behind the displayed Next and bulk buttons.
    suggestions: Option<(cellix_wire::state::ObjectId, u64, usize)>,
    pub(super) lit: Option<u32>,
    /// The comment whose words on a page the pointer rests on (`glance`).
    pub(super) glance: Option<super::glance::Glance>,
    pub(super) target: Option<(u32, u64)>,
    /// The card to bring into view at the next draw.
    pub(super) discussion: Option<u32>,
    pub(super) want: Option<(cellix_wire::state::ObjectId, cellix_wire::state::Lines)>,
    drawn: Option<Picture>,
    presented: Option<Picture>,
    pub(super) drew: bool,
}

fn output(t: &Thread) -> bool {
    matches!(t.about, Some(About::Output { .. }))
}

fn path(window: &Window, replica: &Replica) -> Option<String> {
    let file = window.file()?;
    replica
        .shell
        .tabs
        .iter()
        .find(|t| t.id == file && !t.path.is_empty())
        .map(|t| t.path.clone())
}

fn panel(area: SideArea) -> Rect {
    area.panel()
}

impl Part {
    pub(super) fn scroll_to(&mut self, top: usize) {
        self.top = top;
    }

    fn picture(&self, shown: &Shown, file: Option<String>, pane: Rect) -> Picture {
        Picture {
            revision: shown.revision,
            file,
            pane,
            top: self.top,
            sort: self.order(shown),
            resolved: self.resolved,
            kind: self.kind,
            lit: self.lit,
            changes: self.changes,
            writing: self.writing.is_some(),
        }
    }

    pub(super) fn presented(&mut self) {
        if self.drew {
            self.presented.clone_from(&self.drawn);
        } else {
            self.unseen();
        }
    }

    pub(super) fn unseen(&mut self) {
        self.presented = None;
        self.drew = false;
    }

    /// An upload belongs to one opening of a draft, including the exact selection.
    pub(super) fn picture_target(&self, shown: &Shown) -> Option<(u64, u64, (usize, usize))> {
        let writing = self.writing.as_ref()?;
        if self.emoji.is_some() || writing.hint(shown).is_some() {
            return None;
        }
        let text = &writing.draft.text;
        Some((self.draft_number, text.revision(), text.ends()))
    }

    pub(super) fn paste_literal(&mut self, text: &str) {
        if let Some(writing) = self.writing.as_mut() {
            writing.draft.text.insert(text);
            self.reveal = true;
        }
    }

    pub(super) fn add_pictures(&mut self, names: &[String]) {
        let Some(writing) = self.writing.as_mut() else {
            return;
        };
        let text = &mut writing.draft.text;
        let at = text
            .selection()
            .map_or_else(|| text.caret(), |(start, _)| start);
        let join = text[..at]
            .chars()
            .next_back()
            .is_some_and(|c| !c.is_whitespace());
        let lead = if join { " " } else { "" };
        text.insert(&format!("{lead}{} ", names.join(" ")));
        self.pictures.attached(names);
        self.reveal = true;
    }

    fn order(&self, shown: &Shown) -> Sort {
        self.sort.unwrap_or(match shown.order {
            Order::Newest => Sort::Newest,
            Order::Oldest => Sort::Oldest,
            _ => Sort::Document,
        })
    }

    fn with_list<T>(
        &self,
        shown: &Shown,
        file: Option<&str>,
        compact: bool,
        (area, measure): (SideArea, &dyn Measure),
        then: impl FnOnce(threads::Shown<'_>) -> T,
    ) -> T {
        let mut resolved = 0;
        let mut list: Vec<&Thread> = shown
            .threads
            .iter()
            .map(|card| &card.thread)
            .filter(|t| {
                output(t) || file.map_or_else(|| !shown.closed.contains(&t.id), |f| t.file == f)
            })
            .filter(|t| {
                resolved += usize::from(t.resolved);
                self.resolved || !t.resolved
            })
            .collect();
        // Preserve the original card while the draft is open. If an update
        // removes or replaces it, the words remain selectable and copyable.
        if let Some(card) = self.writing.as_ref().and_then(Writing::original) {
            let original = &card.thread;
            if let Some(at) = list.iter().position(|t| t.id == original.id) {
                list[at] = original;
            } else {
                list.push(original);
            }
        }
        let sort = self.order(shown);
        match sort {
            Sort::Newest => list.sort_by_key(|t| std::cmp::Reverse(t.id)),
            Sort::Oldest => list.sort_by_key(|t| t.id),
            Sort::Document if file.is_none() => list
                .sort_by_cached_key(|t| (output(t), threads::place_of(t).to_lowercase(), t.line)),
            Sort::Document => list.sort_by_key(|t| t.line),
        }
        self.unsent.set(shown.agent.unsent.clone());
        let validate = checks::pending(&shown.checks.validate);
        let polish = checks::pending(&shown.checks.polish);
        let view = threads::View {
            docs: Some(shown),
            markdown: self.markdown.unwrap_or(&crate::markdown::Plain),
            pictures: self.pictures.for_cards(measure),
            validate: Some(&validate),
            polish: Some(&polish),
            bulk: shown
                .checks
                .bulk
                .as_ref()
                .map(|b| (b.what.as_str(), b.started as usize, b.of as usize, b.stop)),
            picture_tool: self.can_attach,
            draft_hint: self.writing.as_ref().and_then(|w| w.hint(shown)),
            detached: self.writing.as_ref().is_some_and(Writing::detached),
            grouped: file.is_none(),
            sort,
            lit: self.lit,
            kind: self.kind,
            changes: self.changes,
            suggestions: self.suggestions.map(|(_, _, count)| (count, None)),
            compact,
            edge: edge(area, measure),
            quick: measure
                .shows_emoji()
                .then(|| crate::emoji::quick(&self.recent_emoji)),
            now: cellix_wire::review::threads::now(),
            goes: self.recipient.goes,
            send: self.recipient.send,
            unsent: Some(&self.unsent),
            undo: shown
                .checks
                .undo
                .as_deref()
                .zip(shown.checks.undo_token)
                .map(|(what, _)| (what, &self.undo_key)),
            unsaved: shown.checks.warning.as_ref().map(|w| w.reason),
            kept: shown.checks.warning.as_ref().and_then(|w| w.kept),
            laid: Some(&self.laid),
            ..Default::default()
        };
        then((
            &list,
            self.writing.as_ref().map(|w| &w.draft),
            &self.recipient.name,
            (resolved, self.resolved && resolved != 0),
            view,
        ))
    }

    fn scroll(&mut self, down: bool, by: usize) {
        self.top = if down {
            self.top.saturating_add(by).min(self.last)
        } else {
            self.top.saturating_sub(by)
        };
    }
}

fn edge(area: SideArea, measure: &dyn Measure) -> f32 {
    if area.divider.w == 0 || measure.in_cells() {
        0.0
    } else {
        0.5
    }
}

impl Window {
    /// The client supplies its renderer when the server starts a new window.
    /// Presses and selection use the same rows as drawing.
    pub(in crate::state) fn set_comment_markdown(
        &mut self,
        markdown: Option<&'static dyn crate::markdown::Markdown>,
    ) {
        self.comments.markdown = markdown;
    }

    /// How often this pane has laid out its cards, including while scrolling.
    pub fn comment_layouts(&self) -> usize {
        self.comments.laid.times()
    }

    /// Number of cards in the list last drawn in the open Comments pane.
    pub fn shown_comments(&self) -> Option<usize> {
        (self.side.shows(Panel::Comments)
            && self.layout().side.is_some()
            && self.comments.drawn.is_some())
        .then_some(self.comments.count)
    }

    /// Words still being edited in this window, including a refused edit.
    pub fn comment_draft(&self) -> Option<&str> {
        self.comments.writing.as_ref().map(|w| w.draft.text.text())
    }

    /// The card still being answered or edited, if it hasn't been detached.
    pub fn comment_draft_thread(&self) -> Option<u32> {
        self.comments.writing.as_ref()?.draft.thread
    }

    pub fn lit_comment(&self) -> Option<u32> {
        self.comments.lit
    }

    /// Keep the cards and backup path visible during comment questions.
    pub(super) fn question_screen(&self, replica: &Replica, whole: Rect) -> Rect {
        if replica.comments.as_ref().is_some_and(|s| {
            if replica.questions.is_empty() {
                s.checks.deleting.is_some()
            } else {
                s.checks.warning.is_some() && self.side.shows(Panel::Comments)
            }
        }) {
            let tabs = self.layout().tabs;
            if tabs.w >= crate::dialog::WIDTH + 2 {
                return Rect::new(tabs.x, whole.y, tabs.w, whole.h);
            }
        }
        whole
    }

    fn comment_undo_key(&self) -> Option<String> {
        (self.comments.undo_keys && self.comments.writing.is_none())
            .then(|| {
                self.bindings
                    .hint(cellix_input::Command::Undo, "Ctrl+Z", false)
            })
            .flatten()
    }

    /// The server names the action. Only this window knows whether the
    /// keyboard is in a draft and which shortcut reaches the Undo button.
    pub(super) fn comment_notice(&mut self, replica: &Replica, snapshot: bool) {
        self.turn_to_suggestion(replica, snapshot);
        let Some(checks) = replica.comments.as_ref().map(|s| &s.checks) else {
            return;
        };
        let warning = checks.warning.as_ref().map(|w| &w.detail);
        if self.comments.warning.as_ref() != warning {
            if warning.is_some() || self.said == self.comments.warning {
                self.said = warning.cloned();
            }
            self.comments.warning = warning.cloned();
        }
        let (Some(token), Some(what)) = (checks.undo_token, &checks.undo) else {
            return;
        };
        if token <= self.comments.last_undo {
            return;
        }
        self.comments.last_undo = token;
        if warning.is_none()
            && !snapshot
            && self.side.shows(Panel::Comments)
            && self.comments.undo_keys
        {
            let hint = self.comment_undo_key().map_or_else(
                || "Undo is at the top of Comments".to_string(),
                |key| format!("Undo ({key})"),
            );
            self.said = Some(format!("{what} · {hint}"));
        }
    }

    /// An agent's new suggestion turns an open side pane to the comments, as on frames. A pane
    /// that's shut stays shut, and the keyboard stays with the pane or the file, as it was.
    fn turn_to_suggestion(&mut self, replica: &Replica, snapshot: bool) {
        let newest = (replica.comments.iter())
            .flat_map(|shown| &shown.threads)
            .filter(|card| !card.thread.suggested_by.is_empty())
            .map(|card| card.thread.id)
            .max()
            .unwrap_or(0);
        if newest <= self.comments.suggested {
            return;
        }
        self.comments.suggested = newest;
        if !snapshot && self.side.open && !self.side.shows(Panel::Comments) {
            let focused = self.side.focused;
            self.side.show(Panel::Comments, focused);
        }
    }

    pub(super) fn toggle_comments(&mut self, replica: &Replica) {
        if self.side.shows(Panel::Comments) && (!self.side_covers() || self.side.focused) {
            self.close_comments(replica);
        } else {
            self.show_panel(Panel::Comments);
        }
    }

    fn close_comments(&mut self, replica: &Replica) {
        self.comments.words = None;
        self.side.close(Panel::Comments, &replica.shell.programs);
        self.comments.drawn = None;
        self.comments.discussion = None;
        self.comments.unseen();
    }

    pub(super) fn order_comments(&mut self, sort: Sort) {
        self.comments.sort = Some(sort);
        self.comments.top = 0;
    }

    /// The list as Find reads it: its place, its scroll and how far it goes.
    pub(super) fn look_comments(
        &self,
        replica: &Replica,
        area: SideArea,
        measure: &dyn Measure,
        grid: Option<&mut Grid>,
    ) -> Option<(Rect, usize, usize)> {
        let shown = replica.comments.as_ref()?;
        let (pane, top) = (panel(area), self.comments.top);
        let file = path(self, replica);
        let sized = (area, measure);
        let last =
            self.comments
                .with_list(shown, file.as_deref(), self.short_cards(), sized, |list| {
                    let last = threads::last_top(pane, list, measure);
                    if let Some(grid) = grid {
                        threads::draw(
                            grid,
                            pane,
                            list,
                            top.min(last),
                            None,
                            (measure, &self.theme),
                        );
                    }
                    last
                });
        Some((pane, top, last))
    }

    pub(super) fn draw_comments(
        &mut self,
        replica: &Replica,
        area: SideArea,
        grid: &mut Grid,
        measure: &dyn Measure,
        clear: bool,
    ) {
        let pane = panel(area);
        grid.fill(pane, self.theme.sidebar);
        let Some(shown) = &replica.comments else {
            self.comments.drawn = None;
            grid.label(
                pane.x + 2,
                pane.y,
                "Loading comments…",
                self.theme.sidebar,
                pane.right(),
            );
            return;
        };
        let file = path(self, replica);
        self.comments.suggestions = self.file().and_then(|id| {
            let doc = replica.doc(id).filter(|d| d.known)?;
            let &(_, count) = shown
                .checks
                .suggestions
                .iter()
                .find(|&&(file, _)| file == id)?;
            Some((id, doc.head.revision, count as usize))
        });
        self.comments.recipient = self.comment_recipient(replica, shown);
        let hint = self.comment_undo_key();
        self.comments.undo_key.set(hint);
        self.comments.pictures.take(shown);
        if self
            .comments
            .drawn
            .as_ref()
            .is_some_and(|old| old.file != file)
        {
            self.comments.top = 0;
            self.comments.lit = self.comments.lit.filter(|id| {
                shown
                    .card(*id)
                    .is_some_and(|c| file.as_ref() == Some(&c.thread.file))
            });
        }
        // The tab may arrive after the right-click. Scroll once, after
        // the card's own file is in front, using this window's layout.
        let discussion = if self.opening.is_none() {
            self.comments.discussion.take()
        } else {
            None
        };
        let (last, top, count) = self.comments.with_list(
            shown,
            file.as_deref(),
            self.short_cards(),
            (area, measure),
            |mut list| {
                if let Some(selection) = self.comments.words.filter(|s| !s.empty()) {
                    list.4.selected = selection.range(pane, list, measure);
                }
                let last = threads::last_top(pane, list, measure);
                let mut top = self.comments.top.min(last);
                if let Some(id) = discussion
                    && let Some(row) = threads::top_of(pane, list, id, measure)
                {
                    top = row.saturating_sub(1).min(last);
                }
                if self.comments.reveal
                    && let Some(row) = threads::draft_row(pane, list, measure)
                {
                    let room = usize::from(pane.h.saturating_sub(4));
                    top = top.clamp(row.saturating_sub(room), row).min(last);
                }
                threads::draw(
                    grid,
                    pane,
                    list,
                    top,
                    self.hover.filter(|_| clear),
                    (measure, &self.theme),
                );
                (last, top, list.0.len())
            },
        );
        self.comments.count = count;
        self.comments.last = last;
        self.comments.reveal = false;
        self.comments.top = top;
        self.comments.drawn = Some(self.comments.picture(shown, file, pane));
        self.comments.drew = true;
    }

    fn sort_menu(
        &mut self,
        shown: &Shown,
        (left, row, drop): (u16, u16, f32),
        measure: &dyn Measure,
    ) {
        let order = self.comments.order(shown);
        let items = Sort::ALL
            .into_iter()
            .map(|sort| {
                let item = Item::new(sort.label(), LinkPick::CommentOrder(sort));
                if sort == order {
                    item.icon(Icon::Check, self.theme.text.fg)
                } else {
                    item
                }
            })
            .collect();
        let screen = Rect::new(0, 0, self.size.0, self.size.1);
        let mut menu = Menu::new((left, row + 1), items, measure, screen);
        if let Some((_, tall)) = measure.cell_pixels() {
            let tall = tall as f32;
            let unit = cellix_render::UNIT as f32;
            let foot = (drop * unit).ceil() / unit * tall
                + cellix_render::button_in_row(tall, tall / measure.row_air().max(1.0)).1;
            menu.under(left.into(), tall - foot, measure, screen);
        }
        self.menu = Some(menu);
    }

    /// A private answer becomes public only on Make a Comment. The
    /// new list may still be on its way when the host returns the id.
    pub(super) fn reveal_answer_comment(&mut self, id: u32) {
        self.show_panel(Panel::Comments);
        self.comments.kind = None;
        self.comments.words = None;
        self.comments.lit = Some(id);
        self.comments.discussion = Some(id);
    }

    /// Resolve a task link against a comment this window actually holds.
    /// A file named only by the task log is never opened.
    pub(super) fn open_discussion(
        &mut self,
        replica: &Replica,
        link: &cellix_wire::review::todos::CommentLink,
    ) -> Vec<Out> {
        let Some(card) = replica
            .comments
            .as_ref()
            .and_then(|s| s.card(link.comment))
            .filter(|card| card.thread.file == link.file)
        else {
            self.said = Some("That discussion is no longer available".into());
            return Vec::new();
        };
        if self.pending() > 0 || self.opening.is_some() {
            self.said = Some("Wait for the file to finish opening or saving".into());
            return Vec::new();
        }
        self.show_panel(Panel::Comments);
        if self
            .comments
            .kind
            .is_some_and(|kind| card.thread.kind != kind)
        {
            self.comments.kind = None;
        }
        self.comments.words = None;
        self.comments.discussion = Some(link.comment);
        self.show_card(replica, card)
    }

    /// Follow the same words as the frame editor. The file or some of
    /// its lines can still be on the way. Only this pane should jump.
    pub(super) fn show_card(
        &mut self,
        replica: &Replica,
        card: &cellix_wire::comments::Card,
    ) -> Vec<Out> {
        let t = &card.thread;
        self.comments.lit = Some(t.id);
        self.comments.resolved |= t.resolved;
        if output(t) || t.file.is_empty() || self.pending() > 0 {
            return Vec::new();
        }
        // In a narrow window the selected card expands to show its
        // controls. Keep them reachable until the pane is put away.
        self.side.focused = self.side_covers();
        let out = self.open(replica, t.file.clone());
        self.comments.target = Some((t.id, card.revision));
        self.follow_comment(replica);
        out
    }

    /// Goes to the next or previous comment on the file in front, in the pane's order, and says
    /// which of them it is.
    pub(super) fn step_comment(&mut self, replica: &Replica, forward: bool) -> Vec<Out> {
        let (Some(id), Some(shown)) = (self.file(), replica.comments.as_ref()) else {
            self.said = Some("Open a file to go through its comments".into());
            return Vec::new();
        };
        let Some(file) = path(self, replica) else {
            return Vec::new();
        };
        let doc = replica.doc(id).filter(|d| d.known);
        // Where its words start, or its line's start where they aren't on it.
        let place = |t: &Thread| {
            let line = u32::try_from(t.line.saturating_sub(1)).unwrap_or(u32::MAX);
            let first = t.anchor().lines().next().unwrap_or_default();
            let at = (doc.and_then(|d| d.line(line)))
                .filter(|_| !first.is_empty())
                .and_then(|words| words.find(first).map(|i| words[..i].chars().count()));
            (line, at.unwrap_or(0))
        };
        let mut placed: Vec<_> = (shown.threads.iter())
            .filter(|c| c.thread.file == file && !c.thread.resolved && !output(&c.thread))
            .map(|c| (place(&c.thread), c))
            .collect();
        if placed.is_empty() {
            self.said = Some("No comments on this file".into());
            return Vec::new();
        }
        placed.sort_by_key(|(at, c)| (*at, c.thread.id));
        let pane = &self.panes[self.focus];
        let head = (pane.selection()).map_or_else(|| pane.view().caret, |(start, _)| start);
        let count = placed.len();
        let lit =
            (self.comments.lit).and_then(|id| placed.iter().position(|(_, c)| c.thread.id == id));
        let index = match (lit, forward) {
            (Some(at), true) => (at + 1) % count,
            (Some(at), false) => (at + count - 1) % count,
            (None, true) => placed.iter().position(|(at, _)| *at > head).unwrap_or(0),
            (None, false) => (placed.iter())
                .rposition(|(at, _)| *at < head)
                .unwrap_or(count - 1),
        };
        self.show_panel(super::side::Panel::Comments);
        self.comments.reveal = true;
        let out = self.show_card(replica, placed[index].1);
        self.said = Some(format!("Comment {} of {count}", index + 1));
        out
    }

    fn is_preview(&self, replica: &Replica, id: cellix_wire::state::ObjectId) -> bool {
        (replica.shell.tabs.iter()).any(|t| t.id == id && t.preview.is_some())
    }

    pub(super) fn follow_comment(&mut self, replica: &Replica) {
        if self.opening.is_some() {
            return;
        }
        self.comments.want = None;
        let Some((id, revision)) = self.comments.target.take() else {
            return;
        };
        let Some(card) = replica
            .comments
            .as_ref()
            .and_then(|s| s.card(id))
            .filter(|card| {
                card.revision == revision && path(self, replica).as_ref() == Some(&card.thread.file)
            })
        else {
            return;
        };
        let t = &card.thread;
        self.comments.lit = Some(id);
        let Some(file) = self.file() else { return };
        if self.is_preview(replica, file) {
            self.readers.seek = Some((file, super::preview::Seek::Thread(id, t.line)));
            return;
        }
        let doc = replica.doc(file).filter(|d| d.known);
        let line = u32::try_from(t.line.saturating_sub(1)).unwrap_or(u32::MAX - 1);
        let line = doc.map_or(line, |d| line.min(d.head.lines.saturating_sub(1)));
        let pane = &mut self.panes[self.focus];
        pane.place((line, 0), false);
        pane.show_caret();
        if t.gone || t.anchor().trim().is_empty() {
            return;
        }
        // As in Editor::quote_span, allow two extra lines for rewrapping.
        let end = line
            .saturating_add(t.anchor().lines().count() as u32)
            .saturating_add(2);
        let end = doc.map_or(end, |d| end.min(d.head.lines));
        let mut text = String::new();
        for row in line..end {
            let Some(words) = doc.and_then(|d| d.line(row)) else {
                self.comments.want = Some((file, cellix_wire::state::Lines::new(line, end)));
                self.comments.target = Some((id, revision));
                return;
            };
            if row > line {
                text.push('\n');
            }
            text.push_str(words);
        }
        if let Some((start, end)) = cellix_wire::review::threads::span_from(&text, t.anchor()) {
            let place = |at| {
                text.chars().take(at).fold((line, 0), |(row, col), c| {
                    if c == '\n' {
                        (row + 1, 0)
                    } else {
                        (row, col + 1)
                    }
                })
            };
            pane.place(place(start), false);
            pane.place(place(end), true);
            self.selection_bar.lit = Some((id, file, (place(start), place(end))));
            pane.show_caret();
        }
    }

    fn comment_action(
        &mut self,
        replica: &Replica,
        shown: &Shown,
        id: u32,
        press: cellix_wire::comments::Press,
    ) -> Vec<Out> {
        if replica.minor < cellix_wire::comments::PRESS_SINCE {
            self.said = Some("Update Cellix to act on this comment".into());
            return Vec::new();
        }
        let Some(card) = shown.card(id) else {
            return Vec::new();
        };
        use cellix_wire::comments::Press as Action;
        self.comments.undo_keys = replica.minor >= cellix_wire::comments::DELETE_SINCE
            && matches!(
                press,
                Action::Resolve(_)
                    | Action::Suggestion { .. }
                    | Action::Check {
                        step: cellix_wire::comments::CheckStep::DismissValidation
                            | cellix_wire::comments::CheckStep::UsePolish
                            | cellix_wire::comments::CheckStep::KeepMine,
                        ..
                    }
                    | Action::AskDelete(_)
                    | Action::Write {
                        mode: Write::Edit | Write::EditReply(_),
                        ..
                    }
            );
        self.serial += 1;
        vec![self.send(
            cellix_wire::state::COMMENTS,
            card.revision,
            cellix_wire::state::Action::Comment { thread: id, press },
        )]
    }

    /// Both a visible button and the same action behind More name the
    /// exact card on which the person saw it.
    pub(super) fn pick_comment(
        &mut self,
        replica: &Replica,
        id: u32,
        revision: u64,
        hit: Press,
    ) -> Vec<Out> {
        use cellix_wire::comments::{DELETE_SINCE, Press as Action};
        let Some(shown) = replica.comments.as_ref() else {
            return Vec::new();
        };
        let Some(card) = shown.card(id).filter(|c| c.revision == revision) else {
            self.said = Some("That comment has changed. Check it again".into());
            return Vec::new();
        };
        if let Some(action) = checks::on_card(hit) {
            if replica.minor < cellix_wire::comments::CHECK_SINCE {
                self.said = Some("Update Cellix to check comments".into());
                return Vec::new();
            }
            return self.comment_action(replica, shown, id, action);
        }
        match hit {
            Press::Post(..) | Press::OpenInDoc(_) => {
                let Some(document) = self
                    .remote_tab()
                    .filter(|tab| {
                        replica
                            .shell
                            .tabs
                            .iter()
                            .any(|t| t.id == tab.id && t.path == card.thread.file)
                    })
                    .cloned()
                else {
                    self.said = Some("Open the remote doc to act on this comment".into());
                    return Vec::new();
                };
                if let Press::Post(_, reply) = hit {
                    if replica.minor < cellix_wire::comments::POST_SINCE {
                        self.said = Some("Update Cellix to post this draft".into());
                        return Vec::new();
                    }
                    return self.comment_action(
                        replica,
                        shown,
                        id,
                        Action::Post {
                            document,
                            reply: reply.map(|n| n as u32),
                        },
                    );
                }
                return self
                    .remote_press(replica, cellix_wire::remote::Press::Browser(document.id));
            }
            Press::MakeTodo(_) if replica.minor >= cellix_wire::comments::TODO_SINCE => {
                self.comments.words = None;
                self.comments.task_picker = None;
                self.comments.todo = Some(Box::new(Linked::new(card)));
            }
            Press::Edit(_) | Press::EditReply(..) | Press::Reply(_) => {
                let mode = match hit {
                    Press::Edit(_) => Write::Edit,
                    Press::EditReply(_, n) => Write::EditReply(n as u32),
                    _ => Write::Reply,
                };
                return self.begin_comment(replica, id, revision, mode);
            }
            Press::CopyWords(_, reply) => {
                let text = match reply {
                    None => &card.thread.text,
                    Some(n) => {
                        let Some(r) = card.thread.replies.get(n) else {
                            return Vec::new();
                        };
                        &r.text
                    }
                };
                self.said = Some("Copied".into());
                return vec![Out::Clipboard(text.clone())];
            }
            Press::Keep(_) | Press::Dismiss(_) => {
                if replica.minor < cellix_wire::comments::SUGGESTED_SINCE {
                    self.said = Some("Update Cellix to keep or dismiss suggestions".into());
                    return Vec::new();
                }
                return self.comment_action(
                    replica,
                    shown,
                    id,
                    Action::Suggestion {
                        keep: matches!(hit, Press::Keep(_)),
                    },
                );
            }
            Press::Resolve(_) | Press::Reopen(_) => {
                return self.comment_action(
                    replica,
                    shown,
                    id,
                    Action::Resolve(matches!(hit, Press::Resolve(_))),
                );
            }
            Press::Delete(_) | Press::DeleteReply(..) => {
                if replica.minor < DELETE_SINCE {
                    self.said = Some("Update Cellix to delete comments".into());
                    return Vec::new();
                }
                let reply = if let Press::DeleteReply(_, n) = hit {
                    Some(n as u32)
                } else {
                    None
                };
                return self.comment_action(replica, shown, id, Action::AskDelete(reply));
            }
            _ => {}
        }
        Vec::new()
    }

    /// A shortcut immediately after an edit belongs to the comments.
    /// A later press or typing in the file gives its Undo back to the file.
    pub(super) fn comment_shortcut(
        &mut self,
        replica: &Replica,
        input: &Input,
        measure: &dyn Measure,
    ) -> Option<Vec<Out>> {
        if self.comments.words.is_some() && self.menu.is_none() {
            if let Input::Key { key, mods, .. } = input
                && let Some(command) = self.bindings.command(cellix_wire::key_event(*key, *mods))
                && let Some(out) = self.card_copy(replica, command, measure)
            {
                return Some(out);
            }
            if matches!(
                input,
                Input::Text(_)
                    | Input::Key { .. }
                    | Input::Mouse {
                        kind: MouseKind::Middle,
                        ..
                    }
            ) || matches!(input,Input::Mouse{kind:MouseKind::Left,x,y,..} if !self.side.shows(Panel::Comments) || self.layout().side.is_none_or(|a|!panel(a).contains(*x as u16,*y as u16)))
            {
                self.comments.words = None;
            }
        }
        if !self.comments.undo_keys {
            return None;
        }
        if let Input::Key { key, mods, repeat } = input
            && self.side.shows(Panel::Comments)
            && self.over().is_none()
            && self.menu.is_none()
            && self.bindings.command(cellix_wire::key_event(*key, *mods))
                == Some(cellix_input::Command::Undo)
        {
            return Some(if *repeat {
                Vec::new()
            } else {
                self.undo_in_comments(replica)
            });
        }
        if matches!(
            input,
            Input::Text(_)
                | Input::Key { .. }
                | Input::Mouse {
                    kind: MouseKind::Left | MouseKind::Middle | MouseKind::Right,
                    ..
                }
        ) {
            self.comments.undo_keys = false;
        }
        None
    }

    fn undo_in_comments(&mut self, replica: &Replica) -> Vec<Out> {
        let Some(shown) = &replica.comments else {
            return Vec::new();
        };
        let Some(token) = shown.checks.undo_token else {
            self.said = Some("No recent comment action to undo".into());
            return Vec::new();
        };
        if !self
            .comments
            .drawn
            .as_ref()
            .is_some_and(|picture| picture.revision == shown.revision)
        {
            return Vec::new();
        }
        self.comments.undo_keys = true;
        self.serial += 1;
        vec![self.send(
            cellix_wire::state::COMMENTS,
            shown.revision,
            cellix_wire::state::Action::Comment {
                thread: 0,
                press: cellix_wire::comments::Press::Undo(token),
            },
        )]
    }

    fn card_menu(&mut self, at: (u16, u16), items: Vec<Item<LinkPick>>, measure: &dyn Measure) {
        let screen = Rect::new(0, 0, self.size.0, self.size.1);
        let mut menu = Menu::new(at, items, measure, screen);
        menu.hang_under(measure, screen, 0.0);
        self.menu = Some(menu);
    }

    fn focus_comment_file(&mut self, replica: &Replica) {
        self.comments.undo_keys = false;
        self.comments.target = None;
        self.side.focused = false;
        if self.side_covers() {
            self.close_comments(replica);
        }
        self.clear_carets();
        self.suggesting = None;
    }

    pub(super) fn open_card_link(
        &mut self,
        replica: &Replica,
        shown: &Shown,
        id: u32,
        address: String,
    ) -> Vec<Out> {
        if let Some(target) = threads::comment_ref(&address) {
            if let Some(card) = shown.card(target) {
                return self.show_card(replica, card);
            }
        } else if threads::picture_spans(&address) == [(0, address.len())] {
            return self.inspect_picture(replica, shown, address);
        } else {
            // Pictures drawn inline no longer count as links. Send the
            // position in the original card, independent of the frame view.
            let Some(index) = shown.card(id).and_then(|c| {
                threads::links(&c.thread, threads::View::default())
                    .iter()
                    .position(|name| name == &address)
            }) else {
                return Vec::new();
            };
            return self.comment_action(
                replica,
                shown,
                id,
                cellix_wire::comments::Press::Web {
                    index: index as u32,
                    address,
                },
            );
        }
        Vec::new()
    }

    fn press_comment(
        &mut self,
        replica: &Replica,
        area: SideArea,
        measure: &dyn Measure,
        (x, y): (f32, f32),
        extend: bool,
    ) -> Vec<Out> {
        let Some(shown) = &replica.comments else {
            return Vec::new();
        };
        let pane = panel(area);
        let file = path(self, replica);
        let current = self.comments.picture(shown, file.clone(), pane);
        if self.comments.presented.as_ref() != Some(&current) {
            self.said = Some("Comments changed. Check the card and press again.".into());
            return Vec::new();
        }
        let (press, button, menu, batch) = self.comments.with_list(
            shown,
            file.as_deref(),
            self.short_cards(),
            (area, measure),
            |list| {
                let press = threads::hit(pane, list, self.comments.top, (x, y as u16, y), measure);
                let button = if press == Some(Press::Sort) {
                    threads::order_button(pane, list, self.comments.top, measure)
                } else {
                    None
                };
                let menu = match press {
                    Some(Press::More(id)) => threads::more_of(pane, list, id, measure),
                    Some(Press::ReplyMore(id, n)) => vec![
                        ("Edit", Press::EditReply(id, n)),
                        ("Delete", Press::DeleteReply(id, n)),
                    ],
                    _ => Vec::new(),
                };
                (
                    press,
                    button,
                    menu,
                    checks::batch(press, list, shown, self.remote_tab()),
                )
            },
        );
        if matches!(press, Some(Press::Open(_))) {
            if !self.point_on_card(shown, file.as_deref(), area, measure, (x, y as u16), extend) {
                return Vec::new();
            }
        } else {
            self.comments.words = None;
        }
        if let Some(action) = batch {
            return self.check_list(replica, shown, action);
        }
        match press {
            Some(hit @ (Press::Ask(_) | Press::Check | Press::SendAll)) => {
                return self.ask_on_card(replica, shown, hit, (x as u16, y as u16 + 1));
            }
            Some(hit @ (Press::AcceptAll | Press::RejectAll | Press::NextSuggestion)) => {
                let Some((id, revision, _)) = self.comments.suggestions else {
                    return Vec::new();
                };
                if self.file() != Some(id)
                    || self.pending() != 0
                    || self.opening.is_some()
                    || replica
                        .doc(id)
                        .is_none_or(|d| !d.known || d.head.revision != revision)
                {
                    self.said = Some("Check the suggestions again after the file updates".into());
                    return Vec::new();
                }
                let step = if hit == Press::NextSuggestion {
                    cellix_wire::state::CaretStep::StepChange { forward: true }
                } else {
                    cellix_wire::state::CaretStep::SettleChange {
                        accept: hit == Press::AcceptAll,
                        all: true,
                    }
                };
                self.focus_comment_file(replica);
                return self.caret_step(replica, step);
            }
            Some(hit @ (Press::Apply(id) | Press::AcceptRewrite(id) | Press::Decline(id))) => {
                let Some(card) = shown.card(id) else {
                    return Vec::new();
                };
                if replica.minor < cellix_wire::comments::REWRITE_SINCE {
                    self.said = Some("Update Cellix to decide a rewrite".into());
                    return Vec::new();
                }
                if matches!(hit, Press::Decline(_)) {
                    return self.comment_action(
                        replica,
                        shown,
                        id,
                        cellix_wire::comments::Press::DeclineRewrite,
                    );
                }
                if self.pending() != 0 || self.opening.is_some() {
                    self.said = Some("Wait for the file before applying a rewrite".into());
                    return Vec::new();
                }
                let Some(document) = self
                    .file()
                    .filter(|_| file.as_deref() == Some(&card.thread.file))
                else {
                    let out = self.show_card(replica, card);
                    self.said =
                        Some("Check the words in the file, then choose the rewrite again".into());
                    return out;
                };
                if !replica.doc(document).is_some_and(|d| d.known) {
                    self.said = Some("Wait for the file before applying a rewrite".into());
                    return Vec::new();
                }
                self.focus_comment_file(replica);
                let out = self.act_on(
                    replica,
                    document,
                    cellix_wire::state::Action::Rewrite {
                        thread: id,
                        card: card.revision,
                        accept: matches!(hit, Press::AcceptRewrite(_)),
                    },
                );
                self.expect_carets(document);
                return out;
            }
            Some(Press::NotDone(id)) => {
                if let Some(card) = shown.card(id) {
                    let out = self.begin_comment(replica, id, card.revision, Write::Reply);
                    self.comments.paste_literal("Not done: ");
                    return out;
                }
            }
            Some(Press::Sort) => {
                if let Some(button) = button {
                    self.sort_menu(shown, button, measure);
                }
            }
            Some(
                hit @ (Press::Reply(id)
                | Press::Edit(id)
                | Press::EditReply(id, _)
                | Press::Delete(id)
                | Press::DeleteReply(id, _)
                | Press::Validate(id, _)
                | Press::Polish(id, _)
                | Press::UsePolish(id, _)
                | Press::KeepMine(id, _)
                | Press::DismissValidation(id, _)
                | Press::CopyWords(id, _)
                | Press::Post(id, _)
                | Press::OpenInDoc(id)
                | Press::Keep(id)
                | Press::Dismiss(id)
                | Press::Resolve(id)
                | Press::Reopen(id)),
            ) => {
                if let Some(card) = shown.card(id) {
                    return self.pick_comment(replica, id, card.revision, hit);
                }
            }
            Some(Press::More(id) | Press::ReplyMore(id, _)) => {
                if let Some(card) = shown.card(id) {
                    let items: Vec<_> = menu
                        .into_iter()
                        .filter(|(_, hit)| {
                            self.comments.writing.is_none()
                                || matches!(hit, Press::Delete(_) | Press::DeleteReply(..))
                        })
                        .filter(|(_, hit)| match hit {
                            Press::Edit(_) => {
                                threads::Draft::on_card(&card.thread, Write::Edit).is_some()
                            }
                            Press::EditReply(_, n) => {
                                threads::Draft::on_card(&card.thread, Write::EditReply(*n as u32))
                                    .is_some()
                            }
                            Press::Post(..) => replica.minor >= cellix_wire::comments::POST_SINCE,
                            Press::OpenInDoc(_) => replica.minor >= cellix_wire::remote::SINCE,
                            Press::MakeTodo(_) => {
                                replica.minor >= cellix_wire::comments::TODO_SINCE
                            }
                            Press::Ask(_) => self.comments.recipient.to.is_some(),
                            hit if checks::on_card(*hit).is_some() => {
                                replica.minor >= cellix_wire::comments::CHECK_SINCE
                            }
                            Press::Reply(_)
                            | Press::Resolve(_)
                            | Press::Reopen(_)
                            | Press::CopyWords(..) => true,
                            Press::Delete(_) | Press::DeleteReply(..) => {
                                replica.minor >= cellix_wire::comments::DELETE_SINCE
                            }
                            _ => false,
                        })
                        .map(|(label, hit)| {
                            let action = if let (Press::Ask(_), Some(to)) =
                                (hit, &self.comments.recipient.to)
                            {
                                LinkPick::Deliver(
                                    shown.revision,
                                    id,
                                    cellix_wire::comments::SendWhat::One,
                                    to.clone(),
                                )
                            } else {
                                LinkPick::Comment(id, card.revision, hit)
                            };
                            Item::new(label, action)
                        })
                        .collect();
                    if !items.is_empty() {
                        self.card_menu((x as u16, y as u16 + 1), items, measure);
                    }
                }
            }
            Some(Press::ChooseComments) => {
                self.serial += 1;
                return vec![self.send(
                    cellix_wire::state::COMMENTS,
                    shown.revision,
                    cellix_wire::state::Action::Comment {
                        thread: 0,
                        press: cellix_wire::comments::Press::ChooseComments,
                    },
                )];
            }
            Some(Press::Undo) => return self.undo_in_comments(replica),
            Some(Press::ToggleResolved) => self.comments.resolved = !self.comments.resolved,
            Some(Press::Changes(id)) => {
                self.comments.changes = (self.comments.changes != Some(id)).then_some(id)
            }
            Some(Press::Kind(kind)) => {
                self.comments.kind = (self.comments.kind != Some(kind)).then_some(kind);
                self.comments.top = 0;
            }
            Some(Press::Picture(id, index)) => {
                if let Some(name) = shown.card(id).and_then(|card| {
                    let view = threads::View {
                        pictures: self.comments.pictures.for_cards(measure),
                        ..Default::default()
                    };
                    threads::pictures_of(&card.thread, view)
                        .into_iter()
                        .nth(index)
                }) {
                    return self.inspect_picture(replica, shown, name);
                }
            }
            Some(Press::Link(id, index)) => {
                if let Some(address) = shown.card(id).and_then(|c| {
                    threads::links(
                        &c.thread,
                        threads::View {
                            pictures: self.comments.pictures.for_cards(measure),
                            ..Default::default()
                        },
                    )
                    .into_iter()
                    .nth(index)
                }) {
                    return self.open_card_link(replica, shown, id, address);
                }
            }
            Some(Press::File(id) | Press::Open(id)) => {
                if let Some(card) = shown.card(id) {
                    return self.show_card(replica, card);
                }
            }
            Some(_) => {
                self.said = Some("This comment action isn’t available in this window yet".into())
            }
            None => {}
        }
        Vec::new()
    }

    pub(super) fn comments_input(
        &mut self,
        replica: &Replica,
        input: &Input,
        area: SideArea,
        measure: &dyn Measure,
    ) -> Option<Vec<Out>> {
        match input {
            Input::Mouse {
                kind,
                x,
                y,
                steps,
                mods,
            } => {
                let (col, row) = (*x as u16, *y as u16);
                if self.comments.words.is_some_and(|s| s.dragging) {
                    if *kind == MouseKind::Drag {
                        self.drag_card(replica, area, measure, (*x, row));
                        return Some(Vec::new());
                    }
                    if *kind == MouseKind::Up {
                        if let Some(words) = self.comments.words.as_mut() {
                            words.dragging = false;
                        }
                        return Some(Vec::new());
                    }
                }
                if matches!(kind, MouseKind::Left | MouseKind::Middle) {
                    match self.hit(col, row) {
                        Some(Hit::CommentsClose) => {
                            self.close_comments(replica);
                            return Some(Vec::new());
                        }
                        Some(Hit::Comments) => {
                            if *kind == MouseKind::Middle {
                                self.close_comments(replica);
                            } else {
                                self.show_panel(Panel::Comments);
                            }
                            return Some(Vec::new());
                        }
                        _ => {}
                    }
                }
                if !self.side.shows(Panel::Comments)
                    || area.divider.contains(col, row)
                    || !panel(area).contains(col, row)
                {
                    return None;
                }
                match kind {
                    MouseKind::Left => {
                        return Some(self.press_comment(
                            replica,
                            area,
                            measure,
                            (*x, *y),
                            mods.shift,
                        ));
                    }
                    MouseKind::Right => self.card_context(replica, area, measure, (*x, *y)),
                    MouseKind::ScrollUp | MouseKind::ScrollDown => self.comments.scroll(
                        *kind == MouseKind::ScrollDown,
                        3 * usize::from((*steps).max(1)),
                    ),
                    _ => {}
                }
            }
            Input::Key { key, .. } if self.side.shows(Panel::Comments) && self.side.focused => {
                match key {
                    Key::Esc => self.close_comments(replica),
                    Key::Down | Key::Up => self.comments.scroll(*key == Key::Down, 1),
                    Key::PageDown | Key::PageUp => self.comments.scroll(
                        *key == Key::PageDown,
                        area.body.h.saturating_sub(2) as usize,
                    ),
                    _ => {}
                }
            }
            _ => return None,
        }
        Some(Vec::new())
    }
}
