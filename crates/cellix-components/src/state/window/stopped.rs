//! The card over a program that stopped, or a browser that couldn't start, in the window that
//! has it in front (1.107). A press names the button it was drawn with, and the server holds it
//! to the card as this window was sent it.

use cellix_render::{Grid, Rect};
use cellix_wire::state::program::Stopped;
use cellix_wire::state::{Action, ObjectId};
use cellix_wire::{Input, MouseKind};

use super::side::Side;
use super::{Layout, Out, Window, sheet_edges};
use crate::ask::{Sheets, Surface};
use crate::look::Look;
use crate::state::replica::Replica;
use crate::stopped::{Card, Place};

#[derive(Debug)]
pub(super) struct Drawn {
    id: ObjectId,
    card: Card,
    offer: Stopped,
}

/// The sheets drawn again where the card covers only part of a row.
pub(super) struct Edges<'a> {
    look: Look<'a>,
    layout: &'a Layout,
    width: u16,
    agents: bool,
    /// The card is on the side pane's sheet, not the file's.
    pane: bool,
}

impl<'a> Edges<'a> {
    pub(super) fn new(
        look: Look<'a>,
        layout: &'a Layout,
        (width, agents, pane): (u16, bool, bool),
    ) -> Self {
        Self {
            look,
            layout,
            width,
            agents,
            pane,
        }
    }
}

impl Sheets for Edges<'_> {
    fn over_pane(&self, _: Rect) -> bool {
        self.pane
    }

    fn edges(&self, grid: &mut Grid) {
        if !self.agents {
            sheet_edges(self.look.theme, self.layout, self.width, grid);
        }
    }
}

impl Window {
    pub(super) fn card_surface<'a>(
        &self,
        look: Look<'a>,
        sheets: Option<&'a dyn Sheets>,
    ) -> Surface<'a> {
        Surface {
            measure: look.measure,
            theme: look.theme,
            markdown: self.comments.markdown.unwrap_or(&crate::markdown::Plain),
            pointer: self.hover.map(|_| self.pointer),
            sheets,
        }
    }

    pub(super) fn draw_stopped(&mut self, grid: &mut Grid, look: Look, replica: &Replica) {
        self.stopped = None;
        let layout = self.layout();
        let (Some(area), Some(id)) = (layout.side, self.side.active) else {
            return;
        };
        if !self.side.on_programs() {
            return;
        }
        let Some(offer) = replica.program(id).and_then(|p| p.head.stopped.as_deref()) else {
            return;
        };
        let groups = self.side.group_rects(area);
        let front = self.side.focus_group();
        let sheet = Side::whole(area);
        let pane = (groups.into_iter()).find_map(|(g, r)| (g == front).then_some(r));
        let place = Place {
            sheet,
            pane: pane.unwrap_or(sheet),
            screen: self.side.grouped(area).body,
        };
        let edges = Edges::new(look, &layout, (self.size.0, self.agents_layout(), true));
        let surface = self.card_surface(look, Some(&edges));
        let card = Card::new(&surface, place, offer);
        card.draw(&surface, place.screen, offer, grid);
        self.stopped = Some(Drawn {
            id,
            card,
            offer: offer.clone(),
        });
    }

    /// The card's cells, where one is drawn.
    pub(super) fn stopped_area(&self) -> Option<Rect> {
        self.stopped.as_ref().map(|drawn| drawn.card.area)
    }

    /// Whether `at` is on one of its buttons, for the hand.
    pub(super) fn over_stopped(&self) -> bool {
        self.stopped
            .as_ref()
            .is_some_and(|d| d.card.at(self.pointer).is_some())
    }

    /// A press on the card, once for each time it's drawn: a second one before the next, or on
    /// a card that changed, does nothing.
    pub(super) fn press_stopped(&mut self, replica: &Replica, input: &Input) -> Option<Vec<Out>> {
        let Input::Mouse {
            kind: MouseKind::Left,
            x,
            y,
            ..
        } = input
        else {
            return None;
        };
        let drawn = self.stopped.as_ref()?;
        let which = drawn.card.at((*x, *y))?;
        let drawn = self.stopped.take()?;
        let now = replica
            .program(drawn.id)
            .and_then(|p| p.head.stopped.as_deref());
        if self.side.active != Some(drawn.id) || now != Some(&drawn.offer) {
            return Some(Vec::new());
        }
        let label = drawn.offer.buttons[which].clone();
        // What's typed from here on is for what comes back: its last screen stands there until
        // it does, and looks as if it were running.
        let closes = label.starts_with("Close");
        let out = self.act_on(replica, drawn.id, Action::Revive(label));
        if !closes && replica.minor >= cellix_wire::state::LAUNCHED_SINCE {
            self.launching = Some(super::launch::Launch::new(self.serial));
        }
        Some(out)
    }
}
