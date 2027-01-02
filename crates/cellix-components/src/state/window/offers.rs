//! The card in the window's corner that offers to install what the file in front, or the browser,
//! needs (1.107).
use cellix_render::{Grid, Rect};
use cellix_wire::offer::{Answer, COPY_COMMAND, LINGER_TITLE, Offer, SINCE};
use cellix_wire::state::Action;
use cellix_wire::{Input, MouseKind};

use super::side::Side;
use super::{Out, Window, stopped};
use crate::look::Look;
use crate::offer::{Card, Place, WIDTH};
use crate::state::replica::{Applied, Replica};

#[derive(Debug, Default)]
pub(super) struct Part {
    epoch: u64,
    told: Vec<Offer>,
    drawn: Option<(Card, Offer)>,
}

impl Part {
    pub(super) fn clear(&mut self) {
        self.drawn = None;
    }
}

impl Window {
    pub(super) fn take_offers(&mut self, replica: &Replica, applied: &Applied) {
        if self.offers.epoch != replica.epoch {
            self.offers = Part {
                epoch: replica.epoch,
                ..Default::default()
            };
        }
        if let Some(offers) = &applied.offers {
            self.offers.told.clone_from(offers);
        }
    }

    pub(super) fn draw_offer(&mut self, grid: &mut Grid, look: Look, replica: &Replica) {
        if replica.minor < SINCE || self.over().is_some() || self.overlay_is_open(replica) {
            return;
        }
        let front = self.active();
        let Some(offer) = (self.offers.told.iter())
            .find(|offer| offer.file == 0 || Some(offer.file) == front)
            .cloned()
        else {
            return;
        };
        let layout = self.layout();
        let (tabs, rows) = (layout.tabs, layout.status.y);
        let side = layout.side;
        let beside = side
            .filter(|side| !side.under && !side.left)
            .map(Side::whole);
        let end = beside.map_or(self.size.0, |pane| pane.x);
        let foot = side.filter(|side| side.under);
        let main = match foot.map(Side::whole) {
            // Under the file, the pane has the corner.
            Some(under) => under,
            None => Rect::new(tabs.x, 0, end.saturating_sub(tabs.x), rows),
        };
        let place = {
            let surface = self.card_surface(look, None);
            Place::corner(&surface, WIDTH, self.size, (beside, main))
        };
        let in_pane = foot.is_some() || beside == Some(place.sheet);
        let agents = self.agents_layout();
        let edges = stopped::Edges::new(look, &layout, (self.size.0, agents, in_pane));
        let surface = self.card_surface(look, Some(&edges));
        let card = Card::new(&surface, place, &offer);
        // It waits while it would cover what the person is at: the card of a browser that
        // couldn't start, with its Install and Retry, or the words suggested as they type.
        let covers = |other: Rect| {
            let area = card.area;
            area.x < other.right()
                && other.x < area.right()
                && area.y < other.bottom()
                && other.y < area.bottom()
        };
        if [self.stopped_area(), self.suggest_area()]
            .into_iter()
            .flatten()
            .any(covers)
        {
            return;
        }
        card.draw(&surface, &offer, grid);
        // No caret shows through it.
        if grid.cursor.is_some_and(|(x, y)| card.area.contains(x, y)) {
            (grid.caret, grid.cursor) = (None, None);
        }
        self.offers.drawn = Some((card, offer));
    }

    /// Whether the pointer is on one of its buttons, for the hand, or on the card at all.
    pub(super) fn over_offer(&self) -> Option<bool> {
        let (card, offer) = self.offers.drawn.as_ref()?;
        let (x, y) = self.pointer;
        (card.area.contains(x as u16, y as u16))
            .then(|| offer.busy.is_none() && card.at(self.pointer).is_some())
    }

    /// A press on the card, which takes every press on it. None for one elsewhere.
    pub(super) fn press_offer(&mut self, replica: &Replica, input: &Input) -> Option<Vec<Out>> {
        let Input::Mouse {
            kind: MouseKind::Left,
            x,
            y,
            ..
        } = input
        else {
            return None;
        };
        let (card, offer) = self.offers.drawn.as_ref()?;
        if !card.area.contains(*x as u16, *y as u16) {
            return None;
        }
        let button = card.at((*x, *y)).filter(|_| offer.busy.is_none());
        let answer = button.map(|button| Answer {
            title: offer.title.clone(),
            button: button.into(),
        });
        let file = offer.file;
        let Some(answer) = answer else {
            return Some(Vec::new());
        };
        if answer.title == LINGER_TITLE && answer.button == COPY_COMMAND {
            let command = offer.words.split('`').nth(1)?.to_string();
            self.said =
                Some("Copied. Run it in a terminal here, then disconnect as you like".into());
            return Some(vec![Out::Clipboard(command)]);
        }
        // Once for each time it's drawn.
        self.offers.clear();
        Some(self.act_on(replica, file, Action::Offer(answer)))
    }
}
