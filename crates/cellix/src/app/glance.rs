//! A comment's card over a page in a window the server draws (`cellix_components::glance`):
//! which words the pointer rests on, and what a press on the card does.
//!
//! It's for words a comment tints, which a page shows: code marks a commented line in its
//! gutter instead.

use super::*;
pub(super) use cellix_components::glance::Card;
use cellix_components::glance::{self, Spot};

/// The comment the pointer rests on, and the tab its words are in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Glance {
    pub id: u32,
    pub editor: usize,
}

impl App {
    /// The comment whose tinted words are under the pointer at `(x, y)`, and its tab: the
    /// shortest, where one's words are inside another's. Only with the pane shut and nothing
    /// over the file.
    fn commented_words_at(&self, x: u16, y: u16, fine_x: f32) -> Option<(u32, usize)> {
        if self.dock.open || !self.nothing_over() || self.review.is_some() {
            return None;
        }
        let pane = self.pane_at(x, y)?;
        let index = *self.panes.get(pane)?;
        let editor = self.editors.get(index).filter(|e| e.rendered)?;
        let file = self.relative(editor.buffer.path()?);
        let area = self.pane_area(pane);
        let ranges: Vec<((usize, usize), u32)> = self
            .threads
            .iter()
            .filter(|t| t.file == file && !t.resolved && t.earlier.is_none())
            .filter_map(|t| Some((quote_range(editor, t)?, t.id)))
            .collect();
        if ranges.is_empty() {
            return None;
        }
        let at = editor.position_at(area, fine_x, y);
        ranges
            .into_iter()
            .filter(|((start, end), _)| at >= *start && at <= *end)
            .filter(|(range, _)| spot(editor, area, *range).holds((fine_x, y)))
            .min_by_key(|((start, end), _)| end - start)
            .map(|(_, id)| (id, index))
    }

    /// The pointer moved. On the card it stays, so it can be pressed; on commented words it's
    /// theirs; anywhere else there's none.
    pub(super) fn follow_glance(&mut self, x: u16, y: u16, fine_x: f32) {
        if self
            .glance_card()
            .is_some_and(|card| card.area.contains(x, y))
        {
            return;
        }
        let found = self.commented_words_at(x, y, fine_x);
        self.view.glance = match (found, self.view.glance) {
            (Some((id, editor)), Some(glance)) if glance.id == id && glance.editor == editor => {
                Some(glance)
            }
            (Some((id, editor)), _) => Some(Glance { id, editor }),
            (None, _) => None,
        };
    }

    /// A press, the wheel or a drag while the card shows: a press on it opens the Comments
    /// on its comment, and anything else takes the card away. True when it took the press.
    pub(super) fn glance_mouse(&mut self, mouse: MouseEvent) -> bool {
        let card = self.glance_card();
        let id = self.view.glance.take().map(|glance| glance.id);
        let (Some(card), Some(id)) = (card, id) else {
            return false;
        };
        if !card.area.contains(mouse.x, mouse.y) {
            return false;
        }
        match mouse.kind {
            MouseKind::Left => {
                self.dock.open = true;
                self.dock.show_comments();
                self.dock.focused = false;
                // As a click on its card in the pane does: its words selected, its card lit,
                // the keyboard in the file.
                self.thread_hit(ThreadHit::Open(id));
                self.show_lit_comment(id);
                true
            }
            // The wheel moves the page under it.
            MouseKind::ScrollUp | MouseKind::ScrollDown => false,
            _ => true,
        }
    }

    /// Where the card stands and what it holds, while it's there to show: the pane shut, its
    /// comment still open and its words on screen.
    pub(super) fn glance_card(&self) -> Option<Card> {
        let glance = self.view.glance?;
        if self.dock.open || !self.nothing_over() {
            return None;
        }
        let pane = self.panes.iter().position(|i| *i == glance.editor)?;
        let editor = self.editors.get(glance.editor).filter(|e| e.rendered)?;
        let file = self.relative(editor.buffer.path()?);
        let thread = self
            .threads
            .iter()
            .find(|t| t.id == glance.id && t.file == file && !t.resolved)?;
        let area = self.pane_area(pane);
        let row_start = |row| {
            let at = editor.position_at(area, f32::from(area.x), row);
            editor.cell_of(area, at).map(|(x, _)| x)
        };
        glance::card(
            thread,
            (spot(editor, area, quote_range(editor, thread)?), area),
            &row_start,
            Some(&crate::card_page::Pages),
            &*self.view.measure,
        )
    }

    /// The card, over the page, under any menu or tip.
    pub(super) fn draw_glance(&self, grid: &mut Grid) {
        if let Some(card) = self.glance_card() {
            glance::draw(grid, &card, self.drag_look());
        }
    }
}

/// Where the words from `start` to `end` stand.
fn spot(editor: &Editor, area: Rect, (start, end): (usize, usize)) -> Spot {
    let last = end.saturating_sub(1).max(start);
    Spot {
        start: editor.cell_of(area, start),
        letter: editor.cell_of(area, last),
        end: editor.cell_of(area, end),
    }
}
