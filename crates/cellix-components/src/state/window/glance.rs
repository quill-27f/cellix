//! A comment's card over a page while the Comments pane is shut (`crate::glance`): which
//! commented words the pointer rests on, and what a press on the card does.
use cellix_render::{Grid, Measure};
use cellix_wire::state::ObjectId;
use cellix_wire::{Input, MouseKind};

use super::side::Panel;
use super::{Out, Place, Window};
use crate::glance::{self, Card, Spot};
use crate::look::Look;
use crate::state::replica::{Doc, Replica};

/// The comment the pointer rests on, and the pane its words are in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Glance {
    id: u32,
    pane: usize,
}

/// The open comments about a file whose words its text holds, each with where they start and
/// end: what a page tints, and where the pointer finds a comment.
pub(super) fn words(replica: &Replica, id: ObjectId, doc: &Doc) -> Vec<(u32, (u64, u64))> {
    let tab = replica.shell.tabs.iter().find(|t| t.id == id);
    let (Some(tab), Some(shown)) = (tab, &replica.comments) else {
        return Vec::new();
    };
    (shown.threads.iter())
        .map(|card| &card.thread)
        .filter(|t| t.file == tab.path && !t.resolved && !t.gone && t.earlier.is_none())
        .filter_map(|t| {
            let line = u32::try_from(t.line).ok()?.checked_sub(1)?;
            let anchor = t.anchor();
            // As in Editor::quote_span, allow two extra lines for rewrapping.
            let end = line.saturating_add(anchor.lines().count() as u32 + 2);
            let rows: Vec<&str> = (line..end.min(doc.head.lines))
                .map_while(|row| doc.line(row))
                .collect();
            let text = rows.join("\n");
            let (start, end) = cellix_wire::review::threads::span_from(&text, anchor)?;
            let from = doc.byte_at(line, 0)?;
            let byte = |at| text.chars().take(at).map(char::len_utf8).sum::<usize>() as u64;
            (end > start).then(|| (t.id, (from + byte(start), from + byte(end))))
        })
        .collect()
}

impl Window {
    /// Whether anything stands over the pages, or the pane that holds the comments is open.
    fn no_glance(&self) -> bool {
        self.layout().side.is_some()
            || self.over().is_some()
            || self.menu.is_some()
            || self.palette.is_open()
            || self.prompt.is_some()
            || self.ask.is_some()
    }

    /// The open comments whose words pane `i`'s file holds, each with where they start and end.
    fn commented_words(&self, replica: &Replica, i: usize) -> Vec<(u32, (u64, u64))> {
        let Some(id) = self.panes.get(i).and_then(|pane| pane.doc) else {
            return Vec::new();
        };
        let page = self.page.open.get(&(i, id)).map(|open| &open.doc);
        (page.or_else(|| replica.doc(id))).map_or_else(Vec::new, |doc| words(replica, id, doc))
    }

    /// A press that put the caret in words a comment is about lights that comment, and brings
    /// the Comments forward where the pane is open on something else; a press elsewhere in a
    /// file puts the light out. A pane that's shut stays shut. `caret` is where the keyboard's
    /// pane and its caret were before the press.
    pub(super) fn light_comment(&mut self, replica: &Replica, caret: (usize, Place)) {
        let focus = self.focus;
        let Some((id, view)) = (self.panes.get(focus)).and_then(|p| Some((p.doc?, p.view())))
        else {
            return;
        };
        let head = (self.page.open.get(&(focus, id)).map(|open| &open.doc))
            .or_else(|| replica.doc(id))
            .and_then(|doc| doc.byte_at(view.caret.0, view.caret.1));
        let Some(head) = head else { return };
        let found = (self.commented_words(replica, focus).into_iter())
            .filter(|(_, (start, end))| (*start..=*end).contains(&head))
            .min_by_key(|(_, (start, end))| end - start)
            .map(|(id, _)| id);
        self.comments.lit = found;
        if found.is_none() || self.layout().side.is_none() {
            return;
        }
        if caret != (focus, view.caret) {
            self.side.show(Panel::Comments, false);
        }
        self.comments.discussion = found;
    }

    fn spot(&self, i: usize, (start, end): (u64, u64)) -> Option<Spot> {
        let open = self.page.open.get(&(i, self.panes.get(i)?.doc?))?;
        Some(Spot {
            start: open.page.ask_cell(open.area, start, false),
            letter: open.page.ask_cell(open.area, end, true),
            end: open.page.ask_cell(open.area, end, false),
        })
    }

    /// The card while it's there to show: the pane shut, its comment still open and its words on
    /// the page.
    fn glance_card(&self, replica: &Replica, measure: &dyn Measure) -> Option<Card> {
        let glance = self.comments.glance?;
        if self.no_glance() {
            return None;
        }
        let words = self.commented_words(replica, glance.pane);
        let (_, range) = words.into_iter().find(|(id, _)| *id == glance.id)?;
        let thread = &replica.comments.as_ref()?.card(glance.id)?.thread;
        let open = (self.page.open).get(&(glance.pane, self.panes.get(glance.pane)?.doc?))?;
        let row_start = |row| {
            let at = open.page.place_at(open.area, (f32::from(open.area.x), row));
            open.page.ask_cell(open.area, at, false).map(|(x, _)| x)
        };
        glance::card(
            thread,
            (self.spot(glance.pane, range)?, open.area),
            &row_start,
            self.comments.markdown.map(|marks| marks as _),
            measure,
        )
    }

    /// The pointer moved, or something else was done. On the card it stays, so it can be
    /// pressed; on commented words it's theirs; anywhere else there's none. A press on the card
    /// opens the Comments on its comment, its words selected and the keyboard in the file.
    pub(super) fn glance_input(
        &mut self,
        replica: &Replica,
        input: &Input,
        measure: &dyn Measure,
    ) -> Option<Vec<Out>> {
        let Input::Mouse { kind, x, y, .. } = input else {
            self.comments.glance = None;
            return None;
        };
        if self.comments.glance.is_none() && *kind != MouseKind::Move {
            return None;
        }
        let at = (x.max(0.0) as u16, y.max(0.0) as u16);
        let on_card =
            (self.glance_card(replica, measure)).is_some_and(|card| card.area.contains(at.0, at.1));
        if *kind == MouseKind::Move {
            if !on_card {
                self.comments.glance = self.words_under(replica, (*x, at.1));
            }
            return None;
        }
        let glance = self.comments.glance.take()?;
        // The wheel moves the page under it.
        if !on_card || matches!(kind, MouseKind::ScrollUp | MouseKind::ScrollDown) {
            return None;
        }
        if *kind != MouseKind::Left {
            return Some(Vec::new());
        }
        let card = replica.comments.as_ref()?.card(glance.id)?;
        self.focus = glance.pane;
        self.side.show(Panel::Comments, false);
        self.comments.discussion = Some(glance.id);
        Some(self.show_card(replica, card))
    }

    /// The comment whose words are at a spot: the shortest, where one's are inside another's.
    fn words_under(&self, replica: &Replica, (x, y): (f32, u16)) -> Option<Glance> {
        if self.no_glance() {
            return None;
        }
        let at = (x.max(0.0) as u16, y);
        let pane = (0..self.panes.len()).find(|&i| {
            let open = self.panes[i]
                .doc
                .and_then(|id| self.page.open.get(&(i, id)));
            open.is_some_and(|open| open.area.contains(at.0, at.1))
        })?;
        (self.commented_words(replica, pane).into_iter())
            .filter(|(_, range)| self.spot(pane, *range).is_some_and(|s| s.holds((x, y))))
            .min_by_key(|(_, (start, end))| end - start)
            .map(|(id, _)| Glance { id, pane })
    }

    /// The card, over the page, under any menu or tip.
    pub(super) fn draw_glance(&self, grid: &mut Grid, look: Look, replica: &Replica) {
        if let Some(card) = self.glance_card(replica, look.measure) {
            glance::draw(grid, &card, look);
        }
    }
}
